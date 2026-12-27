//! Claude Code's bidirectional stream-json protocol; credentials stay with the CLI.

use crate::{Bridge, HistorySnapshot, host::ToolHost, live_mcp::LiveMcp, memory};
use futures::StreamExt;
use serde_json::{Value, json};
use std::{
    path::{Path, PathBuf},
    process::Stdio,
    time::Duration,
};
use tokio::{
    io::{AsyncRead, AsyncWrite, AsyncWriteExt},
    process::{Child, Command},
    sync::oneshot,
};
use tokio_util::codec::{FramedRead, LinesCodec};

const STARTUP_TIMEOUT: Duration = Duration::from_secs(30);
// The CLI may echo base64 images from a bounded 25 MiB reference turn.
const FRAME_LIMIT: usize = 40 * 1024 * 1024;
const NATIVE_TOOLS: &[&str] = &[
    "Bash",
    "Read",
    "Glob",
    "Grep",
    "Write",
    "Edit",
    "NotebookEdit",
];

fn native_operation(tool: &str) -> Option<&'static str> {
    match tool {
        "Bash" => Some("cli_command"),
        "Write" | "Edit" | "NotebookEdit" => Some("cli_file_change"),
        "Read" | "Glob" | "Grep" => Some("cli_file_read"),
        _ => None,
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct HostAccess {
    mcp: bool,
    skills: bool,
}

impl HostAccess {
    fn from_prefs(prefs: &auris_session::AgentPreferences, native: bool) -> Self {
        Self {
            mcp: native && super::inherit_cli_mcp(prefs),
            skills: native && super::inherit_cli_skills(prefs),
        }
    }
}

fn is_external_mcp_tool(name: &str) -> bool {
    name.starts_with("mcp__") && !name.starts_with("mcp__auris_live__")
}

fn format_external_mcp_tool(name: &str) -> Option<String> {
    let rest = name.strip_prefix("mcp__")?;
    let (server, tool) = rest.split_once("__")?;
    (server != "auris_live" && !server.is_empty() && !tool.is_empty())
        .then(|| format!("{server}/{tool}"))
}

fn tool_name(name: &str) -> Option<&str> {
    if native_operation(name).is_some() {
        return Some(name);
    }
    name.strip_prefix("mcp__auris_live__")
        .filter(|name| ToolHost::contains(name))
}

fn tool_allowed(name: &str, access: HostAccess) -> bool {
    tool_name(name).is_some()
        || (access.mcp && is_external_mcp_tool(name))
        || (access.skills && name == "Skill")
}

pub(crate) fn executable(prefs: &auris_session::AgentPreferences) -> Result<PathBuf, String> {
    if !prefs.claude_path.trim().is_empty() {
        let path = PathBuf::from(prefs.claude_path.trim());
        if cfg!(windows)
            && path
                .extension()
                .is_none_or(|ext| !ext.eq_ignore_ascii_case("exe"))
        {
            return Err(
                "Choose the native claude.exe executable, not a .cmd or .ps1 launcher".into(),
            );
        }
        return Ok(path);
    }
    let name = if cfg!(windows) {
        "claude.exe"
    } else {
        "claude"
    };
    let mut directories: Vec<_> =
        std::env::split_paths(&std::env::var_os("PATH").unwrap_or_default()).collect();
    if let Some(home) = std::env::var_os(if cfg!(windows) { "USERPROFILE" } else { "HOME" }) {
        directories.push(PathBuf::from(home).join(".local/bin"));
    }
    directories.into_iter().map(|dir| dir.join(name)).find(|path| path.is_file())
        .ok_or_else(|| "Claude Code CLI was not found. Install Claude Code, sign in with claude, or set its executable path in Agent settings".into())
}

/// Whether a Claude Code process keeps its own transcript of the conversation.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Session<'a> {
    /// Nothing is saved; earlier turns are replayed as text.
    Ephemeral,
    /// A new saved session under an identifier Auris chose, so it never has to be read back.
    Start(&'a str),
    /// The saved session with this identifier.
    Resume(&'a str),
}

fn command(
    prefs: &auris_session::AgentPreferences,
    cwd: &Path,
    native: bool,
    session: Session<'_>,
) -> Result<Command, String> {
    // A live conversation whose policy refuses the shell is started without one.
    let shell = native && super::native_tools(prefs);
    let access = HostAccess::from_prefs(prefs, native);
    let mut command = Command::new(executable(prefs)?);
    // A file, not an argument: the preamble outgrows Windows' 32 767-character command line.
    let prompt = cwd.join("system-prompt.md");
    std::fs::write(
        &prompt,
        if native {
            super::cli_preamble(prefs)
        } else {
            prefs.system_prompt.clone()
        },
    )
    .map_err(|error| format!("Cannot write the Claude Code system prompt: {error}"))?;
    let mut builtin_tools = Vec::new();
    if shell {
        builtin_tools.extend_from_slice(NATIVE_TOOLS);
    }
    if access.skills {
        builtin_tools.push("Skill");
    }
    command.args([
        "--print",
        "--input-format",
        "stream-json",
        "--output-format",
        "stream-json",
        "--verbose",
        "--include-partial-messages",
        if access.mcp || access.skills {
            "--setting-sources=user,project,local"
        } else {
            "--setting-sources="
        },
    ]);
    if !access.mcp {
        command.arg("--strict-mcp-config");
    }
    command
        .arg("--mcp-config")
        .arg(cwd.join("mcp.json"))
        .args(["--tools", &builtin_tools.join(",")]);
    if !access.skills {
        command.arg("--disable-slash-commands");
    }
    command
        .args([
            "--no-chrome",
            "--permission-mode",
            if native { "default" } else { "dontAsk" },
            "--permission-prompt-tool",
            "stdio",
            "--settings",
        ])
        .arg(
            json!({"disableAllHooks":true,"autoMemoryEnabled":false,"enabledPlugins":{},"fastMode":prefs.fast_mode,
            "permissions":{"allow":["mcp__auris_live__*"],"ask":if shell { NATIVE_TOOLS } else { &[] }}})
            .to_string(),
        )
        .arg("--system-prompt-file")
        .arg(&prompt)
        .current_dir(cwd)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .kill_on_drop(true);
    match session {
        Session::Ephemeral => command.arg("--no-session-persistence"),
        Session::Start(id) => command.args(["--session-id", id]),
        Session::Resume(id) => command.args(["--resume", id]),
    };
    if !prefs.model.is_empty() {
        command.arg(format!("--model={}", prefs.model));
    }
    use auris_session::ReasoningEffort;
    let effort = match prefs.effort {
        ReasoningEffort::Default => None,
        ReasoningEffort::None | ReasoningEffort::Minimal | ReasoningEffort::Low => Some("low"),
        ReasoningEffort::Medium => Some("medium"),
        ReasoningEffort::High => Some("high"),
        ReasoningEffort::Xhigh => Some("xhigh"),
        ReasoningEffort::Max => Some("max"),
    };
    if let Some(effort) = effort {
        command.args(["--effort", effort]);
    }
    // Keep CLI authentication, but do not inherit a parent agent's runtime or tool pipes.
    for (name, _) in std::env::vars_os() {
        let upper = name.to_string_lossy().to_ascii_uppercase();
        if upper == "CLAUDECODE"
            || upper.starts_with("CODEX_") && upper != "CODEX_HOME"
            || upper.starts_with("CLAUDE_AGENT_SDK_")
        {
            command.env_remove(name);
        }
    }
    #[cfg(windows)]
    command.creation_flags(0x08000000);
    Ok(command)
}

/// How long Claude Code waits for one live tool call, in milliseconds.
///
/// Without a `timeout` on the server, Claude Code gives an HTTP request sixty seconds to its
/// first byte and then cancels it. A live tool answers only when the host has finished, and
/// normalize_mix on a full song, a render or a long `sing` takes longer than that: the
/// cancellation ended the whole conversation in the middle of a mix. The per-server timeout
/// raises that per-request timer and the five-minute idle limit with it.
const LIVE_TOOL_TIMEOUT_MS: u64 = 30 * 60 * 1000;

fn write_mcp_config(cwd: &Path, mcp: Option<&LiveMcp>) -> Result<(), String> {
    let servers = match mcp {
        Some(mcp) => {
            json!({"auris_live":{"type":"http","url":mcp.url,"timeout":LIVE_TOOL_TIMEOUT_MS,
            "headers":{"Authorization":format!("Bearer {}", mcp.token)}}})
        }
        None => json!({}),
    };
    // The token lives only in the private temporary directory, never in process arguments.
    let mut file = tempfile::NamedTempFile::new_in(cwd).map_err(|error| error.to_string())?;
    std::io::Write::write_all(
        &mut file,
        json!({"mcpServers":servers}).to_string().as_bytes(),
    )
    .map_err(|error| error.to_string())?;
    file.persist_noclobber(cwd.join("mcp.json"))
        .map_err(|error| error.to_string())?;
    Ok(())
}

fn working_directory() -> Result<tempfile::TempDir, String> {
    let mut builder = tempfile::Builder::new();
    builder.prefix("auris-claude-");
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        builder.permissions(std::fs::Permissions::from_mode(0o700));
    }
    builder.tempdir().map_err(|error| error.to_string())
}

struct Cli {
    child: Option<Child>,
    input: Box<dyn AsyncWrite + Unpin + Send>,
    output: FramedRead<Box<dyn AsyncRead + Unpin + Send>, LinesCodec>,
    next_id: u64,
    /// The folder the CLI works in, with its links resolved: the one place it may read
    /// without asking. `None` when there is no process behind this transport.
    root: Option<PathBuf>,
}

impl Cli {
    fn transport(
        child: Option<Child>,
        input: impl AsyncWrite + Unpin + Send + 'static,
        output: impl AsyncRead + Unpin + Send + 'static,
    ) -> Self {
        Self {
            child,
            input: Box::new(input),
            output: FramedRead::new(
                Box::new(output),
                LinesCodec::new_with_max_length(FRAME_LIMIT),
            ),
            next_id: 0,
            root: None,
        }
    }

    async fn spawn(
        prefs: &auris_session::AgentPreferences,
        cwd: &Path,
        native: bool,
        project: Option<&Path>,
        session: Session<'_>,
    ) -> Result<(Self, Value), String> {
        let root = project.unwrap_or(cwd);
        let mut child = command(prefs, cwd, native, session)?
            .current_dir(root)
            .spawn()
            .map_err(|error| format!("Cannot start Claude Code: {error}"))?;
        let input = child
            .stdin
            .take()
            .ok_or("Claude Code stdin was not available")?;
        let output = child
            .stdout
            .take()
            .ok_or("Claude Code stdout was not available")?;
        let mut cli = Self::transport(Some(child), input, output);
        cli.root = std::fs::canonicalize(root).ok();
        let initialized = cli
            .request(json!({"subtype":"initialize","hooks":{},"agents":{},"skills":[]}))
            .await?;
        Ok((cli, initialized))
    }

    async fn send(&mut self, message: Value) -> Result<(), String> {
        let mut bytes = serde_json::to_vec(&message).map_err(|error| error.to_string())?;
        bytes.push(b'\n');
        self.input
            .write_all(&bytes)
            .await
            .map_err(|error| format!("Claude Code connection closed: {error}"))
    }

    async fn read(&mut self) -> Result<Value, String> {
        let line = self.output.next().await.ok_or("Claude Code exited or closed its connection. Check the CLI installation and sign in with claude")?
            .map_err(|error| error.to_string())?;
        serde_json::from_str(&line)
            .map_err(|error| format!("Invalid Claude Code protocol message: {error}"))
    }

    async fn reject_request(&mut self, message: &Value) -> Result<(), String> {
        if message["type"] == "control_request" {
            self.send(json!({"type":"control_response","response":{"subtype":"error",
                "request_id":message["request_id"],"error":"Unsupported or out-of-turn Claude Code request"}})).await?;
        }
        Ok(())
    }

    async fn request(&mut self, request: Value) -> Result<Value, String> {
        self.next_id += 1;
        let id = format!("auris-{}", self.next_id);
        self.send(json!({"type":"control_request","request_id":id,"request":request}))
            .await?;
        loop {
            let message = self.read().await?;
            self.reject_request(&message).await?;
            if message["type"] == "control_response" && message["response"]["request_id"] == id {
                let response = &message["response"];
                return if response["subtype"] == "success" {
                    Ok(response["response"].clone())
                } else {
                    Err(format!(
                        "Claude Code: {}",
                        response["error"]
                            .as_str()
                            .unwrap_or("control request failed")
                    ))
                };
            }
        }
    }

    async fn stop(&mut self) {
        // Revoke MCP first in the caller, then interrupt before terminating the child.
        let _ = tokio::time::timeout(
            Duration::from_millis(500),
            self.request(json!({"subtype":"interrupt"})),
        )
        .await;
        let _ = self.input.shutdown().await;
        if let Some(child) = self.child.as_mut() {
            let _ = child.kill().await;
        }
    }
}

pub(crate) async fn list_models(prefs: &auris_session::AgentPreferences) -> Result<String, String> {
    let cwd = working_directory()?;
    write_mcp_config(cwd.path(), None)?;
    let (mut cli, initialized) = tokio::time::timeout(
        STARTUP_TIMEOUT,
        Cli::spawn(prefs, cwd.path(), false, None, Session::Ephemeral),
    )
    .await
    .map_err(|_| "Claude Code startup timed out".to_string())??;
    cli.stop().await;
    let models = initialized["models"]
        .as_array()
        .ok_or("Claude Code did not return its supported models")?;
    let models: Vec<_> = models
        .iter()
        .filter_map(|model| model["value"].as_str().map(|name| json!({"name":name})))
        .collect();
    if models.is_empty() {
        return Err(
            "Claude Code returned no models. Sign in with claude before using this backend".into(),
        );
    }
    Ok(json!({"models":models}).to_string())
}

pub(crate) async fn complete(
    prefs: &auris_session::AgentPreferences,
    prompt: &str,
) -> Result<String, String> {
    let cwd = working_directory()?;
    write_mcp_config(cwd.path(), None)?;
    let (mut cli, _) = Cli::spawn(prefs, cwd.path(), false, None, Session::Ephemeral).await?;
    let result = async {
        cli.send(
            json!({"type":"user","session_id":"","parent_tool_use_id":null,
            "message":{"role":"user","content":prompt}}),
        )
        .await?;
        loop {
            let message = cli.read().await?;
            cli.reject_request(&message).await?;
            if message["type"] == "system"
                && message["subtype"] == "init"
                && message["tools"]
                    .as_array()
                    .is_none_or(|tools| !tools.is_empty())
            {
                return Err("Text-only agent exposed tools".into());
            }
            if message["type"] == "assistant"
                && message["message"]["content"]
                    .as_array()
                    .is_some_and(|parts| parts.iter().any(|part| part["type"] == "tool_use"))
            {
                return Err("Text-only agent attempted to use a tool".into());
            }
            if message["type"] == "result" {
                return if message["subtype"] == "success" && message["is_error"] != true {
                    message["result"]
                        .as_str()
                        .map(str::to_owned)
                        .ok_or("Missing text-only answer".into())
                } else {
                    Err("Text-only agent failed".into())
                };
            }
        }
    }
    .await;
    cli.stop().await;
    result
}

pub(crate) async fn run(
    prefs: &auris_session::AgentPreferences,
    bridge: &Bridge,
    history_path: Option<PathBuf>,
    fresh: bool,
    history: Option<HistorySnapshot>,
    cancelled: oneshot::Receiver<()>,
) -> Result<(), String> {
    let cwd = working_directory()?;
    let project = super::native_project_directory(history_path.as_deref());
    let opened = Opened::open(bridge, history_path.clone(), fresh, history)?;
    let resume = super::NativeResume::new(
        "claude",
        &opened.memory,
        project.is_some() && opened.generation.is_some(),
    );
    let mcp = LiveMcp::start(ToolHost::new(bridge.clone())).await?;
    write_mcp_config(cwd.path(), Some(&mcp))?;
    let mut cancelled = cancelled;
    let start = |session| {
        tokio::time::timeout(
            STARTUP_TIMEOUT,
            Cli::spawn(prefs, cwd.path(), true, project, session),
        )
    };
    let mut session = None;
    let mut resumed = None;
    let mut cli = None;
    if let Some(previous) = resume.previous.as_deref() {
        tokio::select! {
            biased;
            _ = &mut cancelled => return Ok(()),
            result = start(Session::Resume(previous)) => match result {
                Ok(Ok((resumed_cli, _))) => {
                    cli = Some(resumed_cli);
                    session = Some(previous.to_owned());
                    resumed = Some(previous.to_owned());
                }
                // A session Claude Code no longer has is recovered, not reported as a failure:
                // a new one starts with the conversation handed over as text.
                _ => bridge.emit(json!({"event":"notice","message":"Claude Code could not resume this conversation's earlier session; continuing in a new one with the conversation so far."})),
            },
        }
    }
    let mut cli = match cli {
        Some(cli) => cli,
        None => {
            let id = resume.enabled.then(|| uuid::Uuid::new_v4().to_string());
            let mode = id.as_deref().map_or(Session::Ephemeral, Session::Start);
            let (cli, _) = tokio::select! {
                biased;
                _ = &mut cancelled => return Ok(()),
                result = start(mode) =>
                    result.map_err(|_| "Claude Code startup timed out".to_string())??,
            };
            session = id;
            cli
        }
    };
    let native = Native {
        resume,
        session,
        resumed,
    };
    let result = tokio::select! {
        biased;
        _ = &mut cancelled => Ok(()),
        _ = mcp.cancelled() => Err("Claude Code cancelled a pending live tool request. Inspect the document before continuing".into()),
        result = conversation(&mut cli, prefs, bridge, &mcp, opened, native) => result,
    };
    mcp.abort_calls();
    cli.stop().await;
    result
}

/// The conversation's model history, opened before the CLI starts so its saved session is known.
struct Opened {
    memory: memory::Memory,
    generation: Option<crate::worker::HistoryGeneration>,
    preloaded: bool,
}

impl Opened {
    fn open(
        bridge: &Bridge,
        path: Option<PathBuf>,
        fresh: bool,
        snapshot: Option<HistorySnapshot>,
    ) -> Result<Self, String> {
        let preloaded = snapshot.is_some();
        let (memory, generation) = match (snapshot, path) {
            (Some(snapshot), _) => {
                let (memory, generation) = snapshot.into_parts();
                (memory, Some(generation))
            }
            (None, Some(path)) => {
                let (memory, generation) = bridge.open_history(&path, fresh)?;
                (memory, Some(generation))
            }
            _ => (memory::Memory::default(), None),
        };
        Ok(Self {
            memory,
            generation,
            preloaded,
        })
    }
}

/// Which Claude Code session this process runs, and whether it is the conversation's saved one.
struct Native {
    resume: super::NativeResume,
    /// The saved session this process writes to, or `None` when it saves nothing.
    session: Option<String>,
    /// Set when `session` is the one resumed from the conversation's history.
    resumed: Option<String>,
}

async fn conversation(
    cli: &mut Cli,
    prefs: &auris_session::AgentPreferences,
    bridge: &Bridge,
    mcp: &LiveMcp,
    opened: Opened,
    native: Native,
) -> Result<(), String> {
    let Opened {
        mut memory,
        mut generation,
        preloaded,
    } = opened;
    bridge.bind_production_history(generation.as_ref())?;
    if !preloaded {
        bridge.emit(json!({"event":"history","summary":memory.summary,"turns":memory.turns}));
    }
    let access = HostAccess::from_prefs(prefs, true);
    let status = wait_for_mcp_connection(cli, access.mcp).await?;
    validate_servers_with_access(&status, access.mcp)?;
    bridge.emit(json!({"event":"ready","model":prefs.model}));
    let mut context = native
        .resume
        .opening_context(&memory, native.resumed.as_deref());
    while let Some(line) = bridge.receive().await {
        let wire: Value = serde_json::from_str(&line).map_err(|error| error.to_string())?;
        if wire["compact"] == true {
            bridge.emit(json!({"event":"compacted","ok":false,"manual":true,"message":"Manual compaction is not available for the Claude Code backend yet"}));
            continue;
        }
        let (said, attachments) = crate::parse_say(&line)?;
        bridge.checkpoint_turn(
            generation.as_mut(),
            &memory,
            wire["display"].as_str().unwrap_or(&said),
        );
        let policy_context =
            serde_json::from_value::<auris_session::agent_policy::Policy>(wire["policy"].clone())
                .map(|policy| crate::toolbox::live_agent::permission_context(&policy))
                .unwrap_or_default();
        let prompt = format!("{context}\n{policy_context}\n{said}");
        let content = match crate::attachments::cli_input(prompt, attachments, bridge, true).await {
            Ok(content) => content,
            Err(message) => {
                bridge.emit(json!({"event":"error","message":message}));
                continue;
            }
        };
        context.clear();
        mcp.set_active(true);
        cli.send(
            json!({"type":"user","session_id":"","parent_tool_use_id":null,"client_composed":true,
            "message":{"role":"user","content":content}}),
        )
        .await?;
        let completed =
            complete_turn_with_access(cli, bridge, prefs.tool_failure_limit(), access).await;
        let answer = completed.answer;
        mcp.set_active(false);
        let display = wire["display"].as_str().unwrap_or(&said);
        match &answer {
            Ok(text) => memory.push(display, text),
            Err(error) => memory.push_interrupted(display, error),
        }
        native.resume.record(&mut memory, native.session.as_deref());
        if let Some(generation) = generation.as_mut()
            && let Err(error) = bridge.save_history(generation, &memory)
        {
            bridge.emit(json!({"event":"notice","message":format!("Conversation history was not saved: {error}")}));
        }
        match answer {
            Ok(text) => bridge.emit(json!({"event":"answer","text":text})),
            Err(message) if completed.terminal_result => {
                bridge.emit(json!({"event":"error","message":message}));
            }
            Err(message) => return Err(message),
        }
    }
    Ok(())
}

/// Whether a native `Read`, `Glob` or `Grep` stays inside `root`, the folder the CLI works in.
///
/// What it may read without asking. The path it names is resolved against `root` and through
/// every link; a glob may not climb out with `..` or start somewhere absolute. Anything that
/// cannot be shown to stay inside — a path that does not exist yet, an unknown tool — is not.
fn read_stays_inside(root: &Path, tool: &str, input: &Value) -> bool {
    let inside = |path: Option<&str>| {
        let path = path.map_or_else(|| root.to_path_buf(), |path| root.join(path));
        std::fs::canonicalize(path).is_ok_and(|path| path.starts_with(root))
    };
    let confined = |pattern: Option<&str>| {
        pattern.is_none_or(|pattern| {
            !pattern.starts_with(['/', '\\', '~'])
                && !Path::new(pattern).is_absolute()
                && !pattern.split(['/', '\\']).any(|part| part == "..")
        })
    };
    match tool {
        "Read" => input["file_path"]
            .as_str()
            .is_some_and(|path| inside(Some(path))),
        "Glob" => inside(input["path"].as_str()) && confined(input["pattern"].as_str()),
        "Grep" => inside(input["path"].as_str()) && confined(input["glob"].as_str()),
        _ => false,
    }
}

/// Polls `mcp_status` until `auris_live` finishes connecting or `STARTUP_TIMEOUT` expires.
///
/// Newer Claude Code CLI releases connect HTTP MCP servers asynchronously and can briefly report
/// `"status": "pending"` on the first `mcp_status` call after initialization.
async fn wait_for_mcp_connection(cli: &mut Cli, allow_external_mcp: bool) -> Result<Value, String> {
    tokio::time::timeout(STARTUP_TIMEOUT, async {
        loop {
            let status = cli.request(json!({"subtype":"mcp_status"})).await?;
            if !is_pending_live_server(&status, allow_external_mcp) {
                return Ok::<Value, String>(status);
            }
            tokio::time::sleep(Duration::from_millis(150)).await;
        }
    })
    .await
    .map_err(|_| "Claude Code MCP startup timed out".to_string())?
}

fn is_pending_live_server(status: &Value, allow_external_mcp: bool) -> bool {
    status["mcpServers"].as_array().is_some_and(|servers| {
        if allow_external_mcp {
            servers
                .iter()
                .any(|server| server["name"] == "auris_live" && server["status"] == "pending")
        } else {
            servers.len() == 1
                && servers[0]["name"] == "auris_live"
                && servers[0]["status"] == "pending"
        }
    })
}

#[cfg(test)]
fn validate_servers(status: &Value) -> Result<(), String> {
    validate_servers_with_access(status, false)
}

fn validate_servers_with_access(status: &Value, allow_external_mcp: bool) -> Result<(), String> {
    let servers = status["mcpServers"]
        .as_array()
        .ok_or("Claude Code did not return its MCP catalog")?;
    let connected = if allow_external_mcp {
        servers
            .iter()
            .any(|server| server["name"] == "auris_live" && server["status"] == "connected")
    } else {
        servers.len() == 1
            && servers[0]["name"] == "auris_live"
            && servers[0]["status"] == "connected"
    };
    if !connected {
        return Err(
            "Claude Code could not verify an exclusive connection to the Auris live MCP tools"
                .into(),
        );
    }
    Ok(())
}

#[cfg(test)]
fn validate_tools(message: &Value, expect_tools: bool) -> Result<(), String> {
    validate_tools_with_access(message, expect_tools, HostAccess::default())
}

fn validate_tools_with_access(
    message: &Value,
    expect_tools: bool,
    access: HostAccess,
) -> Result<(), String> {
    let tools = message["tools"]
        .as_array()
        .ok_or("Claude Code did not return its tool catalog")?;
    if (expect_tools && tools.is_empty())
        || tools
            .iter()
            .any(|tool| tool.as_str().is_none_or(|name| !tool_allowed(name, access)))
    {
        return Err("Claude Code exposed tools outside the Auris live catalog".into());
    }
    Ok(())
}

/// A completed CLI result can leave its stream available for another user request.
struct CompletedTurn {
    answer: Result<String, String>,
    terminal_result: bool,
}

#[derive(Default)]
struct ToolRecovery {
    failures: crate::tool_failures::ToolFailures,
    last_failure: Option<(String, String)>,
    fresh_failure: bool,
    terminal_result: bool,
    continuations: usize,
}

impl ToolRecovery {
    fn observe(&mut self, tool: &str, args: &str, ok: bool, auris_tool: bool) {
        self.last_failure = if !ok && auris_tool {
            self.failures.record(tool, args, true);
            self.fresh_failure = true;
            Some((tool.to_owned(), args.to_owned()))
        } else {
            self.failures.record(tool, args, false);
            None
        };
    }
}

#[cfg(test)]
async fn complete_turn(cli: &mut Cli, bridge: &Bridge, limit: usize) -> CompletedTurn {
    complete_turn_with_access(cli, bridge, limit, HostAccess::default()).await
}

async fn complete_turn_with_access(
    cli: &mut Cli,
    bridge: &Bridge,
    limit: usize,
    access: HostAccess,
) -> CompletedTurn {
    let mut recovery = ToolRecovery::default();
    loop {
        recovery.fresh_failure = false;
        recovery.terminal_result = false;
        let answer = receive_turn_tracked(cli, bridge, &mut recovery, access).await;
        let finish = |answer| CompletedTurn {
            answer,
            terminal_result: recovery.terminal_result,
        };
        if answer.is_err() || !recovery.fresh_failure || !bridge.can_recover_tools() {
            return finish(answer);
        }
        let Some((tool, args)) = &recovery.last_failure else {
            return finish(answer);
        };
        if recovery.failures.exhausted(tool, args, limit)
            || recovery.continuations >= limit.saturating_sub(1)
        {
            return finish(Err(format!(
                "Claude Code tool recovery reached the configured limit of {limit}. Earlier edits remain in the document. Send a new instruction to continue."
            )));
        }
        recovery.continuations += 1;
        bridge.emit(json!({"event":"notice","message":"Claude Code ended immediately after a tool error; asking it to correct the call and continue the unfinished request."}));
        // Continue the existing CLI transcript. Never replay an edit or manufacture a result.
        let text = "Auris runtime recovery: the last Auris tool call failed. Continue only the unfinished original user request. Read tool_help and inspect the current document as needed, then correct the arguments or choose a valid alternative. Earlier successful edits remain applied: do not blindly replay them. Tool argument errors do not consume the musical polishing budget. Do not bypass any refusal or expand permissions. If user input or an unavailable resource is required, explain that and finish.";
        if let Err(error) = cli.send(json!({"type":"user","session_id":"","parent_tool_use_id":null,"client_composed":true,"message":{"role":"user","content":text}})).await {
            return CompletedTurn { answer: Err(error), terminal_result: false };
        }
    }
}

#[cfg(test)]
async fn receive_turn(cli: &mut Cli, bridge: &Bridge) -> Result<String, String> {
    receive_turn_tracked(
        cli,
        bridge,
        &mut ToolRecovery::default(),
        HostAccess::default(),
    )
    .await
}

async fn receive_turn_tracked(
    cli: &mut Cli,
    bridge: &Bridge,
    recovery: &mut ToolRecovery,
    access: HostAccess,
) -> Result<String, String> {
    let mut answer = String::new();
    let mut streamed = false;
    let mut calls = std::collections::HashMap::new();
    loop {
        let message = cli.read().await?;
        if message["type"] == "control_request" {
            let request = &message["request"];
            if request["subtype"] == "can_use_tool"
                && request["input"].is_object()
                && let Some(requested_tool) = request["tool_name"].as_str()
            {
                if let Some(operation) = native_operation(requested_tool) {
                    let _guard = bridge.tool_lock().await;
                    let within = cli.root.as_deref().is_some_and(|root| {
                        read_stays_inside(root, requested_tool, &request["input"])
                    });
                    let origin = crate::permissions::call_origin(
                        request["tool_use_id"].as_str(),
                        tool_name(requested_tool).unwrap_or(operation),
                        "claude_approval",
                    );
                    let result = crate::permissions::with_origin(origin, crate::permissions::authorize(Some(bridge), operation,
                        &json!({"backend":"claude","tool":requested_tool,"input":request["input"],
                            "within_project":within}).to_string())).await;
                    let response = match result {
                        Ok(()) => json!({"behavior":"allow","updatedInput":request["input"]}),
                        Err(reason) => json!({"behavior":"deny","message":reason}),
                    };
                    cli.send(
                        json!({"type":"control_response","response":{"subtype":"success",
                        "request_id":message["request_id"],"response":response}}),
                    )
                    .await?;
                } else if access.mcp && is_external_mcp_tool(requested_tool) {
                    let _guard = bridge.tool_lock().await;
                    let display = format_external_mcp_tool(requested_tool)
                        .unwrap_or_else(|| requested_tool.to_owned());
                    let origin = crate::permissions::call_origin(
                        request["tool_use_id"].as_str(),
                        &display,
                        "claude_mcp_approval",
                    );
                    let result = crate::permissions::with_origin(
                        origin,
                        crate::permissions::authorize(
                            Some(bridge),
                            "external_mcp",
                            &json!({"backend":"claude","tool":display,"input":request["input"]})
                                .to_string(),
                        ),
                    )
                    .await;
                    let response = match result {
                        Ok(()) => json!({"behavior":"allow","updatedInput":request["input"]}),
                        Err(reason) => json!({"behavior":"deny","message":reason}),
                    };
                    cli.send(
                        json!({"type":"control_response","response":{"subtype":"success",
                        "request_id":message["request_id"],"response":response}}),
                    )
                    .await?;
                } else if access.skills && requested_tool == "Skill" {
                    let response = json!({"behavior":"allow","updatedInput":request["input"]});
                    cli.send(
                        json!({"type":"control_response","response":{"subtype":"success",
                        "request_id":message["request_id"],"response":response}}),
                    )
                    .await?;
                } else {
                    cli.reject_request(&message).await?;
                }
            } else {
                cli.reject_request(&message).await?;
            }
            continue;
        }
        if !message["parent_tool_use_id"].is_null() {
            continue;
        }
        match message["type"].as_str().unwrap_or_default() {
            "system" if message["subtype"] == "init" => {
                let expect_tools = !ToolHost::new(bridge.clone()).offered().is_empty();
                validate_tools_with_access(&message, expect_tools, access)?;
            }
            "system" if message["subtype"] == "compact_boundary" => {
                let meta = &message["compact_metadata"];
                // Keep only counters and the trigger, never the summary or message IDs.
                bridge.emit(json!({"event":"context_compaction","backend":"claude",
                    "trigger":meta["trigger"].as_str(), "pre_tokens":meta["pre_tokens"].as_u64(),
                    "post_tokens":meta["post_tokens"].as_u64(), "duration_ms":meta["duration_ms"].as_u64()}));
            }
            "stream_event" => {
                // Result usage sums many requests. Only a single model call describes
                // the input on either side of an automatic compaction.
                if message["event"]["type"] == "message_start" {
                    let usage = &message["event"]["message"]["usage"];
                    if let Some(input) = usage["input_tokens"].as_u64() {
                        let read = usage["cache_read_input_tokens"].as_u64().unwrap_or(0);
                        let write = usage["cache_creation_input_tokens"].as_u64().unwrap_or(0);
                        bridge.emit(json!({"event":"context_sample","backend":"claude",
                            "input_tokens":input.saturating_add(read).saturating_add(write)}));
                    }
                }
                let delta = &message["event"]["delta"];
                match delta["type"].as_str().unwrap_or_default() {
                    "text_delta" => {
                        let text = delta["text"].as_str().unwrap_or_default();
                        streamed = true;
                        bridge.emit(json!({"event":"text_delta","text":text}));
                    }
                    "thinking_delta" => {
                        bridge.emit(json!({"event":"reasoning_delta","text":delta["thinking"]}))
                    }
                    _ => {}
                }
            }
            "assistant" => {
                if let Some(content) = message["message"]["content"].as_array() {
                    for part in content {
                        match part["type"].as_str().unwrap_or_default() {
                            "text" => {
                                let text = part["text"].as_str().unwrap_or_default();
                                answer.push_str(text);
                                if !streamed {
                                    bridge.emit(json!({"event":"text_delta","text":text}));
                                }
                            }
                            "tool_use" => {
                                // A name the CLI does not offer cannot run: the CLI answers it
                                // with "No such tool available" and the model corrects itself.
                                // It is reported under the name it asked for, as the failed
                                // call it is, so the log says what was asked.
                                let requested = part["name"].as_str().unwrap_or_default();
                                let formatted;
                                let tool = if let Some(name) = tool_name(requested) {
                                    name
                                } else if let Some(external) = format_external_mcp_tool(requested) {
                                    formatted = external;
                                    &formatted
                                } else {
                                    requested
                                };
                                let id = part["id"]
                                    .as_str()
                                    .ok_or("Claude Code omitted a tool call ID")?;
                                calls.insert(
                                    id.to_owned(),
                                    (
                                        tool.to_owned(),
                                        part["input"].to_string(),
                                        part["name"].as_str().is_some_and(|name| {
                                            name.starts_with("mcp__auris_live__")
                                        }),
                                    ),
                                );
                                bridge.emit(json!({"event":"phase","phase":"tool"}));
                                bridge.emit(json!({"event":"call","call_id":id,"tool":tool,"args":part["input"]}));
                            }
                            _ => {}
                        }
                    }
                }
                streamed = false;
            }
            "user" => {
                if let Some(content) = message["message"]["content"].as_array() {
                    for part in content.iter().filter(|part| part["type"] == "tool_result") {
                        let id = part["tool_use_id"].as_str().unwrap_or_default();
                        if let Some((tool, args, auris_tool)) = calls.remove(id) {
                            let text = match &part["content"] {
                                Value::String(text) => text.clone(),
                                Value::Array(parts) => parts
                                    .iter()
                                    .filter_map(|part| part["text"].as_str())
                                    .collect::<Vec<_>>()
                                    .join("\n"),
                                _ => String::new(),
                            };
                            let ok = part["is_error"] != true;
                            recovery.observe(&tool, &args, ok, auris_tool);
                            let images = super::result_images(&part["content"]);
                            bridge.emit(json!({"event":"result","call_id":id,"tool":tool,"ok":ok,"text":text,"images":images}));
                        }
                    }
                }
            }
            "result" => {
                recovery.terminal_result = true;
                bridge.emit(usage_event(&message));
                if message["is_error"] == true || message["subtype"] != "success" {
                    return Err(format!(
                        "Claude Code turn failed: {}",
                        message["errors"]
                            .as_array()
                            .map(|errors| errors
                                .iter()
                                .filter_map(Value::as_str)
                                .collect::<Vec<_>>()
                                .join("\n"))
                            .filter(|text| !text.is_empty())
                            .or_else(|| message["result"].as_str().map(str::to_owned))
                            .unwrap_or_else(|| message["subtype"]
                                .as_str()
                                .unwrap_or("unknown error")
                                .to_owned())
                    ));
                }
                if answer.is_empty() {
                    answer = message["result"].as_str().unwrap_or_default().to_owned();
                }
                return Ok(answer);
            }
            _ => {}
        }
    }
}

/// What a turn cost, from Claude Code's closing `result` message, in the shape every
/// backend reports. Claude counts cached and freshly cached input apart from the rest and
/// its thinking inside the output, so `input` is the sum and `reasoning` is unknown.
fn usage_event(result: &Value) -> Value {
    let usage = &result["usage"];
    let count = |key: &str| usage[key].as_u64().unwrap_or(0);
    let cached = count("cache_read_input_tokens");
    let written = count("cache_creation_input_tokens");
    json!({
        "event": "usage",
        "input": count("input_tokens") + cached + written,
        "cached_input": cached,
        "cache_write": written,
        "output": count("output_tokens"),
        "reasoning": null,
        "cost_usd": result["total_cost_usd"],
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_turn_reports_its_tokens_with_cached_input_counted_as_input() {
        let event = usage_event(&json!({"type":"result","total_cost_usd":0.25,"usage":{
            "input_tokens":10,"cache_read_input_tokens":900,"cache_creation_input_tokens":90,
            "output_tokens":40}}));
        assert_eq!(event["input"], 1000);
        assert_eq!(event["cached_input"], 900);
        assert_eq!(event["cache_write"], 90);
        assert_eq!(event["output"], 40);
        assert_eq!(event["cost_usd"], 0.25);
    }

    fn test_history(bridge: &Bridge, path: Option<PathBuf>) -> Opened {
        Opened::open(bridge, path, false, None).unwrap()
    }

    fn ephemeral() -> Native {
        Native {
            resume: super::super::NativeResume::new("claude", &memory::Memory::default(), false),
            session: None,
            resumed: None,
        }
    }
    use tokio::io::{AsyncBufReadExt, BufReader};

    async fn reply(writer: &mut (impl AsyncWrite + Unpin), value: Value) {
        writer
            .write_all(format!("{value}\n").as_bytes())
            .await
            .unwrap();
    }

    fn prefs() -> auris_session::AgentPreferences {
        auris_session::AgentPreferences {
            backend: "claude".into(),
            model: "sonnet".into(),
            ..Default::default()
        }
    }

    #[test]
    fn only_reads_that_stay_in_the_working_folder_are_free() {
        let folder = tempfile::tempdir().unwrap();
        let root = std::fs::canonicalize(folder.path()).unwrap();
        std::fs::create_dir(root.join("Audio")).unwrap();
        std::fs::write(root.join("Song.auris"), b"{}").unwrap();
        let outside = tempfile::NamedTempFile::new().unwrap();

        assert!(read_stays_inside(
            &root,
            "Read",
            &json!({"file_path":"Song.auris"})
        ));
        assert!(read_stays_inside(
            &root,
            "Read",
            &json!({"file_path": root.join("Song.auris")})
        ));
        assert!(!read_stays_inside(
            &root,
            "Read",
            &json!({"file_path": outside.path()})
        ));
        assert!(!read_stays_inside(
            &root,
            "Read",
            &json!({"file_path":"Audio/../../elsewhere"})
        ));
        assert!(!read_stays_inside(
            &root,
            "Read",
            &json!({"file_path":"missing.txt"})
        ));
        assert!(read_stays_inside(
            &root,
            "Glob",
            &json!({"pattern":"**/*.wav"})
        ));
        assert!(!read_stays_inside(
            &root,
            "Glob",
            &json!({"pattern":"../**/*.pem"})
        ));
        assert!(!read_stays_inside(
            &root,
            "Glob",
            &json!({"pattern":"~/.ssh/*"})
        ));
        assert!(read_stays_inside(
            &root,
            "Grep",
            &json!({"pattern":"tempo","path":"Audio"})
        ));
        assert!(!read_stays_inside(
            &root,
            "Grep",
            &json!({"pattern":"key","path": outside.path()})
        ));
        assert!(!read_stays_inside(
            &root,
            "Bash",
            &json!({"command":"cat Song.auris"})
        ));
    }

    #[test]
    fn catalogs_reject_unrelated_tools_and_disconnected_servers() {
        assert!(
            validate_servers(&json!({"mcpServers":[{"name":"auris_live","status":"connected"}]}))
                .is_ok()
        );
        for servers in [
            json!([]),
            json!([{"name":"auris_live","status":"failed"}]),
            json!([{"name":"auris_live","status":"connected"},{"name":"other","status":"connected"}]),
        ] {
            assert!(validate_servers(&json!({"mcpServers":servers})).is_err());
        }
        assert!(
            validate_tools(
                &json!({"tools":["mcp__auris_live__add_track", "mcp__auris_live__generate_phrase", "mcp__auris_live__inspect_performance", "mcp__auris_live__set_performance"]}),
                true,
            )
            .is_ok()
        );
        assert!(validate_tools(&json!({"tools":[]}), false).is_ok());
        assert!(validate_tools(&json!({"tools":["mcp__other__add_track"]}), false).is_err());
        for tools in [
            json!([]),
            json!(["Agent"]),
            json!(["mcp__other__add_track"]),
            json!(["mcp__auris_live__missing"]),
        ] {
            assert!(validate_tools(&json!({"tools":tools}), true).is_err());
        }
    }

    #[test]
    fn command_limits_tools_and_keeps_the_mcp_token_out_of_arguments() {
        let cwd = tempfile::tempdir().unwrap();
        let prefs = auris_session::AgentPreferences {
            system_prompt: "Custom music instructions\n二番も作る".into(),
            claude_path: if cfg!(windows) {
                "C:/Tools/claude.exe"
            } else {
                "/usr/local/bin/claude"
            }
            .into(),
            ..prefs()
        };
        let command = command(&prefs, cwd.path(), false, Session::Ephemeral).unwrap();
        let args: Vec<_> = command
            .as_std()
            .get_args()
            .map(|arg| arg.to_string_lossy().into_owned())
            .collect();
        assert!(args.windows(2).any(|args| args == ["--tools", ""]));
        assert!(args.iter().any(|arg| arg == "--strict-mcp-config"));
        assert!(args.iter().any(|arg| arg == "--setting-sources="));
        assert!(args.iter().any(|arg| arg == "--no-session-persistence"));
        assert!(
            !args
                .iter()
                .any(|arg| arg.contains("Bearer") || arg.contains("bypassPermissions"))
        );
        assert_eq!(command.as_std().get_current_dir(), Some(cwd.path()));
        let prompt = |args: &[String]| {
            let pair = args
                .windows(2)
                .find(|pair| pair[0] == "--system-prompt-file")
                .unwrap();
            std::fs::read_to_string(&pair[1]).unwrap()
        };
        assert_eq!(prompt(&args), prefs.system_prompt);
        assert!(!args.iter().any(|arg| arg == "--system-prompt"));
        let native = super::command(&prefs, cwd.path(), true, Session::Ephemeral).unwrap();
        let args: Vec<_> = native
            .as_std()
            .get_args()
            .map(|arg| arg.to_string_lossy().into_owned())
            .collect();
        assert_eq!(prompt(&args), super::super::cli_preamble(&prefs));
        assert!(prompt(&args).starts_with(&prefs.system_prompt));
        // The whole command line stays far below Windows' 32 767-character limit.
        assert!(args.iter().map(|arg| arg.len() + 1).sum::<usize>() < 8 * 1024);
        assert!(
            args.windows(2)
                .any(|args| args == ["--permission-mode", "default"])
        );
        let settings = args
            .windows(2)
            .find(|args| args[0] == "--settings")
            .unwrap();
        let settings: Value = serde_json::from_str(&settings[1]).unwrap();
        assert_eq!(settings["permissions"]["ask"], json!(NATIVE_TOOLS));
        assert_eq!(settings["fastMode"], false);
        // A workshop composer's policy refuses the shell, so it is neither offered nor described.
        let mut composer = prefs.clone();
        composer.policy.deny = vec!["cli_command".into()];
        let args: Vec<_> = super::command(&composer, cwd.path(), true, Session::Ephemeral)
            .unwrap()
            .as_std()
            .get_args()
            .map(|arg| arg.to_string_lossy().into_owned())
            .collect();
        assert!(args.windows(2).any(|args| args == ["--tools", ""]));
        assert!(prompt(&args).contains("no shell or file tools"));
        assert!(!prompt(&args).contains("Native shell and file tools are available"));
        assert!(
            validate_tools(
                &json!({"tools":["Bash","Read","Edit","mcp__auris_live__inspect_project"]}),
                true,
            )
            .is_ok()
        );
    }

    #[test]
    fn fast_mode_is_passed_in_session_settings_without_reducing_effort() {
        let cwd = tempfile::tempdir().unwrap();
        let prefs = auris_session::AgentPreferences {
            claude_path: if cfg!(windows) {
                "C:/Tools/claude.exe"
            } else {
                "/usr/local/bin/claude"
            }
            .into(),
            fast_mode: true,
            effort: auris_session::ReasoningEffort::High,
            ..prefs()
        };
        let command = command(&prefs, cwd.path(), true, Session::Ephemeral).unwrap();
        let args: Vec<_> = command
            .as_std()
            .get_args()
            .map(|arg| arg.to_string_lossy())
            .collect();
        let settings = args
            .windows(2)
            .find(|pair| pair[0] == "--settings")
            .unwrap();
        let settings: Value = serde_json::from_str(&settings[1]).unwrap();
        assert_eq!(settings["fastMode"], true);
        assert!(args.windows(2).any(|pair| pair == ["--effort", "high"]));
    }

    #[tokio::test]
    async fn native_permissions_wait_for_the_desktop_and_preserve_exact_input() {
        for allowed in [true, false] {
            tokio::time::timeout(Duration::from_secs(5), async {
                let (bridge, commands, events) = crate::worker::test_bridge();
                let (client, server) = tokio::io::duplex(32768);
                let (reader, writer) = tokio::io::split(client);
                let mut cli = Cli::transport(None, writer, reader);
                let input = json!({"command":"python export.py","description":"Export the requested WAV"});
                let peer = async {
                    let (reader, mut writer) = tokio::io::split(server);
                    let mut lines = BufReader::new(reader).lines();
                    reply(&mut writer, json!({"type":"control_request","request_id":"native-1","request":{"subtype":"can_use_tool","tool_name":"Bash","input":input}})).await;
                    let response: Value = serde_json::from_str(&lines.next_line().await.unwrap().unwrap()).unwrap();
                    assert_eq!(response["response"]["request_id"], "native-1");
                    assert_eq!(response["response"]["response"]["behavior"], if allowed { "allow" } else { "deny" });
                    if allowed { assert_eq!(response["response"]["response"]["updatedInput"], input); }
                    reply(&mut writer, json!({"type":"result","subtype":"success","result":"Finished"})).await;
                };
                let owner = async {
                    let event = loop {
                        match events.try_recv() { Ok(event) => break event, Err(std::sync::mpsc::TryRecvError::Empty) => tokio::task::yield_now().await, Err(error) => panic!("{error}") }
                    };
                    assert_eq!(event["tool"], "cli_command");
                    assert_eq!(event["args"]["input"], input);
                    commands.send(json!({"event":"permission_result","id":event["id"],"ok":allowed,"reason":"fixture"}).to_string()).unwrap();
                };
                let (answer, (), ()) = tokio::join!(receive_turn(&mut cli, &bridge), peer, owner);
                assert_eq!(answer.unwrap(), "Finished");
            }).await.unwrap();
        }
    }

    #[tokio::test]
    async fn mcp_configuration_keeps_credentials_in_a_private_temporary_file() {
        let (bridge, _commands, _events) = crate::worker::test_bridge();
        let mcp = LiveMcp::start(ToolHost::new(bridge)).await.unwrap();
        let cwd = working_directory().unwrap();
        write_mcp_config(cwd.path(), Some(&mcp)).unwrap();
        let path = cwd.path().join("mcp.json");
        let config: Value = serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
        assert_eq!(
            config["mcpServers"]["auris_live"]["headers"]["Authorization"],
            format!("Bearer {}", mcp.token)
        );
        assert_eq!(config["mcpServers"].as_object().unwrap().len(), 1);
        // Long host work must not hit Claude Code's sixty-second default for HTTP servers.
        assert!(
            config["mcpServers"]["auris_live"]["timeout"]
                .as_u64()
                .unwrap()
                >= 15 * 60 * 1000
        );
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            assert_eq!(
                std::fs::metadata(&path).unwrap().permissions().mode() & 0o077,
                0
            );
            assert_eq!(
                std::fs::metadata(cwd.path()).unwrap().permissions().mode() & 0o077,
                0
            );
        }
        drop(cwd);
        assert!(!path.exists());
    }

    #[tokio::test]
    async fn streaming_text_thinking_and_tool_results_are_normalized_without_duplicates() {
        let (bridge, _commands, events) = crate::worker::test_bridge();
        let (client, server) = tokio::io::duplex(32768);
        let (reader, writer) = tokio::io::split(client);
        let mut cli = Cli::transport(None, writer, reader);
        let drive = async { receive_turn(&mut cli, &bridge).await.unwrap() };
        let peer = async {
            let (_, mut writer) = tokio::io::split(server);
            reply(
                &mut writer,
                json!({"type":"system","subtype":"init","tools":["mcp__auris_live__add_track"]}),
            )
            .await;
            reply(&mut writer, json!({"type":"system","subtype":"compact_boundary","compact_metadata":{"trigger":"auto","pre_tokens":65000,"post_tokens":1900,"duration_ms":3000},"content":"private summary"})).await;
            reply(&mut writer, json!({"type":"stream_event","event":{"type":"message_start","message":{"usage":{"input_tokens":50,"cache_read_input_tokens":2000,"cache_creation_input_tokens":300}}}})).await;
            reply(&mut writer, json!({"type":"stream_event","event":{"delta":{"type":"thinking_delta","thinking":"Planning"}}})).await;
            reply(&mut writer, json!({"type":"stream_event","event":{"delta":{"type":"text_delta","text":"Added."}}})).await;
            reply(&mut writer, json!({"type":"assistant","message":{"content":[{"type":"text","text":"Added."},{"type":"tool_use","id":"call","name":"mcp__auris_live__add_track","input":{"name":"Lead"}}]}})).await;
            reply(&mut writer, json!({"type":"user","message":{"content":[{"type":"tool_result","tool_use_id":"call","content":[{"type":"text","text":"Done"},{"type":"image","source":{"type":"base64","media_type":"image/png","data":"QQ=="}}]}]}})).await;
            reply(&mut writer, json!({"type":"assistant","parent_tool_use_id":"other","message":{"content":[{"type":"text","text":"Ignore"}]}})).await;
            reply(
                &mut writer,
                json!({"type":"result","subtype":"success","is_error":false,"result":"Added."}),
            )
            .await;
        };
        let (answer, ()) = tokio::join!(drive, peer);
        assert_eq!(answer, "Added.");
        let events: Vec<_> = events.try_iter().collect();
        assert!(events.iter().any(|e| e
            == &json!({"event":"context_compaction",
            "backend":"claude","trigger":"auto","pre_tokens":65000,"post_tokens":1900,"duration_ms":3000})));
        assert!(events.iter().any(|e| e
            == &json!({"event":"context_sample",
            "backend":"claude","input_tokens":2350})));
        assert_eq!(
            events
                .iter()
                .filter(|event| event["event"] == "text_delta")
                .count(),
            1
        );
        assert!(
            events
                .iter()
                .any(|event| event["event"] == "reasoning_delta" && event["text"] == "Planning")
        );
        assert!(events.iter().any(|event| event["event"] == "result"
            && event["tool"] == "add_track"
            && event["text"] == "Done"
            && event["images"] == json!([{"media_type":"image/png","data":"QQ=="}])
            && event["ok"] == true));
    }

    #[tokio::test]
    async fn a_tool_the_cli_does_not_offer_is_a_failed_call_not_the_end_of_the_turn() {
        let (bridge, _commands, events) = crate::worker::test_bridge();
        let (client, server) = tokio::io::duplex(32768);
        let (reader, writer) = tokio::io::split(client);
        let mut cli = Cli::transport(None, writer, reader);
        let drive = async { receive_turn(&mut cli, &bridge).await.unwrap() };
        let peer = async {
            let (_, mut writer) = tokio::io::split(server);
            reply(
                &mut writer,
                json!({"type":"system","subtype":"init","tools":["mcp__auris_live__add_track"]}),
            )
            .await;
            // What the installed CLI sends back for a name outside its catalog.
            reply(&mut writer, json!({"type":"assistant","message":{"content":[{"type":"tool_use","id":"missing","name":"TodoWrite","input":{"todos":[]}}]}})).await;
            reply(&mut writer, json!({"type":"user","message":{"content":[{"type":"tool_result","tool_use_id":"missing","is_error":true,"content":"<tool_use_error>Error: No such tool available: TodoWrite</tool_use_error>"}]}})).await;
            emit_tool_result(
                &mut writer,
                "call",
                "mcp__auris_live__add_track",
                json!({"name":"Lead"}),
                true,
            )
            .await;
            reply(
                &mut writer,
                json!({"type":"result","subtype":"success","is_error":false,"result":"Added."}),
            )
            .await;
        };
        let (answer, ()) = tokio::join!(drive, peer);
        assert_eq!(answer, "Added.");
        let events: Vec<_> = events.try_iter().collect();
        assert!(
            events
                .iter()
                .any(|event| event["event"] == "call" && event["tool"] == "TodoWrite")
        );
        assert!(events.iter().any(|event| {
            event["event"] == "result"
                && event["tool"] == "TodoWrite"
                && event["ok"] == false
                && event["text"]
                    .as_str()
                    .unwrap()
                    .contains("No such tool available")
        }));
        assert!(events.iter().any(|event| event["event"] == "result"
            && event["tool"] == "add_track"
            && event["ok"] == true));
    }

    async fn emit_tool_result(
        writer: &mut (impl AsyncWrite + Unpin),
        id: &str,
        name: &str,
        args: Value,
        ok: bool,
    ) {
        reply(writer, json!({"type":"assistant","message":{"content":[{"type":"tool_use","id":id,"name":name,"input":args}]}})).await;
        reply(writer, json!({"type":"user","message":{"content":[{"type":"tool_result","tool_use_id":id,"is_error":!ok,"content":if ok {"Done"} else {"Invalid arguments"}}]}})).await;
    }

    #[tokio::test]
    async fn tool_failures_resume_claude_within_the_budget_but_never_after_a_denial() {
        tokio::time::timeout(Duration::from_secs(10), async {
            for (limit, denied, recover) in [(5, false, true), (2, false, false), (5, true, false)] {
                let (bridge, _commands, events) = crate::worker::test_bridge();
                if denied { bridge.block_tool_recovery(); }
                let (client, server) = tokio::io::duplex(65536);
                let (reader, writer) = tokio::io::split(client);
                let mut cli = Cli::transport(None, writer, reader);
                let peer = async {
                    let (reader, mut writer) = tokio::io::split(server);
                    let mut lines = BufReader::new(reader).lines();
                    for id in ["bad-1", "bad-2"] {
                        emit_tool_result(&mut writer, id, "mcp__auris_live__add_track", json!({"kind":17}), false).await;
                    }
                    reply(&mut writer, json!({"type":"result","subtype":"success","is_error":false,"result":"Stopped after errors"})).await;
                    if recover {
                        let request: Value = serde_json::from_str(&lines.next_line().await.unwrap().unwrap()).unwrap();
                        let text = request["message"]["content"].as_str().unwrap();
                        assert!(text.contains("do not blindly replay"));
                        assert!(text.contains("Do not bypass any refusal"));
                        emit_tool_result(&mut writer, "fixed", "mcp__auris_live__add_track", json!({"name":"Lead","kind":"instrument"}), true).await;
                        reply(&mut writer, json!({"type":"result","subtype":"success","is_error":false,"result":"Recovered"})).await;
                    }
                };
                let (completed, ()) = tokio::join!(complete_turn(&mut cli, &bridge, limit), peer);
                assert!(completed.terminal_result);
                if recover { assert_eq!(completed.answer.unwrap(), "Recovered"); }
                else if denied { assert_eq!(completed.answer.unwrap(), "Stopped after errors"); }
                else { assert!(completed.answer.unwrap_err().contains("limit of 2")); }
                assert_eq!(events.try_iter().filter(|event| event["event"] == "notice").count(), usize::from(recover));
            }
        }).await.unwrap();
    }

    #[tokio::test]
    async fn a_reply_without_new_failed_tools_and_a_native_command_failure_are_not_repeated() {
        tokio::time::timeout(Duration::from_secs(10), async {
        for native in [false, true] {
            let (bridge, _commands, events) = crate::worker::test_bridge();
            let (client, server) = tokio::io::duplex(65536);
            let (reader, writer) = tokio::io::split(client);
            let mut cli = Cli::transport(None, writer, reader);
            let peer = async {
                let (reader, mut writer) = tokio::io::split(server);
                let mut lines = BufReader::new(reader).lines();
                emit_tool_result(
                    &mut writer,
                    "bad",
                    if native {
                        "Bash"
                    } else {
                        "mcp__auris_live__add_track"
                    },
                    json!({}),
                    false,
                )
                .await;
                reply(&mut writer, json!({"type":"result","subtype":"success","is_error":false,"result":"Need user input"})).await;
                if !native {
                    lines.next_line().await.unwrap().unwrap();
                    reply(&mut writer, json!({"type":"result","subtype":"success","is_error":false,"result":"Need user input"})).await;
                }
            };
            let (completed, ()) = tokio::join!(complete_turn(&mut cli, &bridge, 5), peer);
            assert_eq!(completed.answer.unwrap(), "Need user input");
            assert_eq!(
                events
                    .try_iter()
                    .filter(|event| event["event"] == "notice")
                    .count(),
                usize::from(!native)
            );
        }
        }).await.unwrap();
    }

    #[tokio::test]
    async fn changing_failed_arguments_cannot_extend_automatic_recovery_forever() {
        tokio::time::timeout(Duration::from_secs(10), async {
            let (bridge, _commands, events) = crate::worker::test_bridge();
            let (client, server) = tokio::io::duplex(65536);
            let (reader, writer) = tokio::io::split(client);
            let mut cli = Cli::transport(None, writer, reader);
            let peer = async {
                let (reader, mut writer) = tokio::io::split(server);
                let mut lines = BufReader::new(reader).lines();
                for attempt in 0..3 {
                    if attempt > 0 {
                        lines.next_line().await.unwrap().unwrap();
                    }
                    emit_tool_result(
                        &mut writer,
                        &format!("bad-{attempt}"),
                        "mcp__auris_live__add_track",
                        json!({"kind":attempt}),
                        false,
                    )
                    .await;
                    reply(
                        &mut writer,
                        json!({"type":"result","subtype":"success",
                        "is_error":false,"result":"Stopped after an error"}),
                    )
                    .await;
                }
            };
            let (completed, ()) = tokio::join!(complete_turn(&mut cli, &bridge, 3), peer);
            assert!(completed.terminal_result);
            assert!(completed.answer.unwrap_err().contains("limit of 3"));
            assert_eq!(
                events
                    .try_iter()
                    .filter(|event| event["event"] == "notice")
                    .count(),
                2
            );
        })
        .await
        .unwrap();
    }

    #[tokio::test]
    async fn a_cli_turn_error_keeps_the_conversation_available_for_the_next_request() {
        tokio::time::timeout(Duration::from_secs(10), async {
            let (bridge, commands, events) = crate::worker::test_bridge();
            let mcp = LiveMcp::start(ToolHost::new(bridge.clone())).await.unwrap();
            let (client, server) = tokio::io::duplex(65536);
            let (reader, writer) = tokio::io::split(client);
            let mut cli = Cli::transport(None, writer, reader);
            commands.send(json!({"say":"First request"}).to_string()).unwrap();
            commands.send(json!({"say":"Second request"}).to_string()).unwrap();
            let peer = async {
                let (reader, mut writer) = tokio::io::split(server);
                let mut lines = BufReader::new(reader).lines();
                let request: Value = serde_json::from_str(&lines.next_line().await.unwrap().unwrap()).unwrap();
                reply(&mut writer, json!({"type":"control_response","response":{"subtype":"success","request_id":request["request_id"],"response":{"mcpServers":[{"name":"auris_live","status":"connected"}]}}})).await;
                lines.next_line().await.unwrap().unwrap();
                reply(&mut writer, json!({"type":"result","subtype":"error_during_execution","is_error":true,"errors":["recoverable fixture turn error"]})).await;
                lines.next_line().await.unwrap().unwrap();
                reply(&mut writer, json!({"type":"result","subtype":"success","is_error":false,"result":"Second request finished"})).await;
                drop(commands);
            };
            let preferences = prefs();
            let (result, ()) = tokio::join!(conversation(&mut cli, &preferences, &bridge, &mcp, test_history(&bridge, None), ephemeral()), peer);
            result.unwrap();
            let events: Vec<_> = events.try_iter().collect();
            assert!(events.iter().any(|event| event["event"] == "error" && event["message"].as_str().is_some_and(|text| text.contains("fixture turn error"))));
            assert!(events.iter().any(|event| event["event"] == "answer" && event["text"] == "Second request finished"));
        }).await.unwrap();
    }

    #[tokio::test]
    async fn control_requests_are_refused_and_turn_errors_are_reported() {
        let (bridge, _commands, _events) = crate::worker::test_bridge();
        let (client, server) = tokio::io::duplex(32768);
        let (reader, writer) = tokio::io::split(client);
        let mut cli = Cli::transport(None, writer, reader);
        let peer = async {
            let (reader, mut writer) = tokio::io::split(server);
            let mut lines = BufReader::new(reader).lines();
            reply(&mut writer, json!({"type":"control_request","request_id":"unexpected","request":{"subtype":"can_use_tool","tool_name":"Bash"}})).await;
            let response: Value =
                serde_json::from_str(&lines.next_line().await.unwrap().unwrap()).unwrap();
            assert_eq!(response["response"]["request_id"], "unexpected");
            assert_eq!(response["response"]["subtype"], "error");
            reply(&mut writer, json!({"type":"result","subtype":"error_during_execution","is_error":true,"errors":["Please sign in"]})).await;
        };
        let (result, ()) = tokio::join!(receive_turn(&mut cli, &bridge), peer);
        assert!(result.unwrap_err().contains("Please sign in"));
    }

    #[tokio::test]
    async fn stop_interrupts_the_cli_before_closing_its_input() {
        let (client, server) = tokio::io::duplex(4096);
        let (reader, writer) = tokio::io::split(client);
        let mut cli = Cli::transport(None, writer, reader);
        let peer = async {
            let (reader, mut writer) = tokio::io::split(server);
            let mut lines = BufReader::new(reader).lines();
            let request: Value =
                serde_json::from_str(&lines.next_line().await.unwrap().unwrap()).unwrap();
            assert_eq!(request["request"]["subtype"], "interrupt");
            reply(&mut writer, json!({"type":"control_response","response":{"subtype":"success","request_id":request["request_id"],"response":{}}})).await;
            assert!(lines.next_line().await.unwrap().is_none());
        };
        tokio::join!(cli.stop(), peer);
    }

    #[tokio::test]
    async fn restored_history_is_sent_once_and_completed_turns_are_saved() {
        tokio::time::timeout(Duration::from_secs(10), async {
            let folder = tempfile::tempdir().unwrap();
            let path = folder.path().join("history.json");
            let mut memory = memory::Memory::default();
            memory.push("Remember the old request", "Old response");
            memory.save(&path).unwrap();
            let (bridge, commands, _events) = crate::worker::test_bridge();
            let mcp = LiveMcp::start(ToolHost::new(bridge.clone())).await.unwrap();
            let (client, server) = tokio::io::duplex(32768);
            let (reader, writer) = tokio::io::split(client);
            let mut cli = Cli::transport(None, writer, reader);
            commands.send(json!({"say":"First request","display":"First display"}).to_string()).unwrap();
            commands.send(json!({"say":"Second request"}).to_string()).unwrap();
            let peer = async {
                let (reader, mut writer) = tokio::io::split(server);
                let mut lines = BufReader::new(reader).lines();
                let request: Value = serde_json::from_str(&lines.next_line().await.unwrap().unwrap()).unwrap();
                reply(&mut writer, json!({"type":"control_response","response":{"subtype":"success","request_id":request["request_id"],"response":{"mcpServers":[{"name":"auris_live","status":"connected"}]}}})).await;
                for index in 0..2 {
                    let prompt: Value = serde_json::from_str(&lines.next_line().await.unwrap().unwrap()).unwrap();
                    let text = prompt["message"]["content"].as_str().unwrap();
                    assert_eq!(text.contains("Remember the old request"), index == 0);
                    let checkpoint = memory::Memory::load(&path).unwrap();
                    assert!(checkpoint.turns.last().unwrap().answer.contains("no final answer was recorded"));
                    reply(&mut writer, json!({"type":"result","subtype":"success","is_error":false,"result":format!("Response {index}")})).await;
                }
                drop(commands);
            };
            let preferences = prefs();
            let (result, ()) = tokio::join!(conversation(&mut cli, &preferences, &bridge, &mcp, test_history(&bridge, Some(path.clone())), ephemeral()), peer);
            result.unwrap();
            let memory = memory::Memory::load(&path).unwrap();
            assert_eq!(memory.turns.len(), 3);
            assert_eq!(memory.turns[1].user, "First display");
            assert_eq!(memory.turns[2].answer, "Response 1");
        }).await.unwrap();
    }

    #[test]
    fn a_saved_conversation_starts_or_resumes_its_own_session_and_others_save_none() {
        let cwd = tempfile::tempdir().unwrap();
        let prefs = auris_session::AgentPreferences {
            claude_path: if cfg!(windows) {
                "C:/Tools/claude.exe"
            } else {
                "/usr/local/bin/claude"
            }
            .into(),
            ..prefs()
        };
        let args = |session| -> Vec<String> {
            command(&prefs, cwd.path(), true, session)
                .unwrap()
                .as_std()
                .get_args()
                .map(|arg| arg.to_string_lossy().into_owned())
                .collect()
        };
        let pair = |args: &[String], flag: &str| {
            args.windows(2)
                .find(|pair| pair[0] == flag)
                .map(|pair| pair[1].clone())
        };
        let ephemeral = args(Session::Ephemeral);
        assert!(
            ephemeral
                .iter()
                .any(|arg| arg == "--no-session-persistence")
        );
        assert!(
            pair(&ephemeral, "--session-id").is_none() && pair(&ephemeral, "--resume").is_none()
        );
        let start = args(Session::Start("chosen-id"));
        assert_eq!(pair(&start, "--session-id").as_deref(), Some("chosen-id"));
        assert!(!start.iter().any(|arg| arg == "--no-session-persistence"));
        let resume = args(Session::Resume("chosen-id"));
        assert_eq!(pair(&resume, "--resume").as_deref(), Some("chosen-id"));
        assert!(
            !resume
                .iter()
                .any(|arg| arg == "--no-session-persistence" || arg == "--session-id")
        );
    }

    /// A resumed session is handed only the turns another backend answered, and every completed
    /// turn records that the session has seen it.
    #[tokio::test]
    async fn a_resumed_session_hears_only_the_missed_turns_and_is_recorded() {
        tokio::time::timeout(Duration::from_secs(10), async {
            let folder = tempfile::tempdir().unwrap();
            let path = folder.path().join("history.json");
            let mut memory = memory::Memory::default();
            memory.push("Sketch the melody on Claude", "Melody sketched");
            memory.record_native("claude", "session-a");
            memory.push("Harmonize on Codex", "Harmonized");
            memory.save(&path).unwrap();
            let (bridge, commands, _events) = crate::worker::test_bridge();
            let mcp = LiveMcp::start(ToolHost::new(bridge.clone())).await.unwrap();
            let (client, server) = tokio::io::duplex(32768);
            let (reader, writer) = tokio::io::split(client);
            let mut cli = Cli::transport(None, writer, reader);
            commands.send(json!({"say":"Add a countermelody"}).to_string()).unwrap();
            drop(commands);
            let opened = test_history(&bridge, Some(path.clone()));
            let native = Native {
                resume: super::super::NativeResume::new("claude", &opened.memory, true),
                session: Some("session-a".into()),
                resumed: Some("session-a".into()),
            };
            let peer = async {
                let (reader, mut writer) = tokio::io::split(server);
                let mut lines = BufReader::new(reader).lines();
                let request: Value = serde_json::from_str(&lines.next_line().await.unwrap().unwrap()).unwrap();
                reply(&mut writer, json!({"type":"control_response","response":{"subtype":"success","request_id":request["request_id"],"response":{"mcpServers":[{"name":"auris_live","status":"connected"}]}}})).await;
                let prompt: Value = serde_json::from_str(&lines.next_line().await.unwrap().unwrap()).unwrap();
                let text = prompt["message"]["content"].to_string();
                assert!(text.contains("Harmonize on Codex"), "{text}");
                assert!(!text.contains("Sketch the melody"), "{text}");
                assert!(text.contains("Add a countermelody"), "{text}");
                reply(&mut writer, json!({"type":"result","subtype":"success","is_error":false,"result":"Countermelody added"})).await;
            };
            let preferences = prefs();
            let (result, ()) = tokio::join!(conversation(&mut cli, &preferences, &bridge, &mcp, opened, native), peer);
            result.unwrap();
            let saved = memory::Memory::load(&path).unwrap();
            let thread = saved.native_thread("claude").unwrap();
            assert_eq!((thread.id.as_str(), thread.seen), ("session-a", 3));
        }).await.unwrap();
    }

    /// A scripted Claude peer uses the real MCP endpoint, permission gate and document history.
    #[tokio::test]
    async fn claude_mcp_imports_external_notes_and_respects_denied_permissions() {
        for allowed in [true, false] {
            tokio::time::timeout(Duration::from_secs(10), async {
                let (bridge, commands, events) = crate::worker::test_bridge();
                let mcp = LiveMcp::start(ToolHost::new(bridge.clone())).await.unwrap();
                let (client, server) = tokio::io::duplex(32768);
                let (reader, writer) = tokio::io::split(client);
                let mut cli = Cli::transport(None, writer, reader);
                let references = tempfile::tempdir().unwrap();
                let audio = references.path().join("reference.wav");
                crate::attachments::tests::reference_wav(&audio);
                commands.send(json!({"say":"Add a track","attachments":[audio]}).to_string()).unwrap();
                let preferences = prefs();
                let drive = async { conversation(&mut cli, &preferences, &bridge, &mcp, test_history(&bridge, None), ephemeral()).await.unwrap() };
                let peer = async {
                    let (reader, mut writer) = tokio::io::split(server);
                    let mut lines = BufReader::new(reader).lines();
                    let request: Value = serde_json::from_str(&lines.next_line().await.unwrap().unwrap()).unwrap();
                    assert_eq!(request["request"]["subtype"], "mcp_status");
                    reply(&mut writer, json!({"type":"control_response","response":{"subtype":"success","request_id":request["request_id"],"response":{"mcpServers":[{"name":"auris_live","status":"connected"}]}}})).await;
                    let prompt: Value = serde_json::from_str(&lines.next_line().await.unwrap().unwrap()).unwrap();
                    assert_eq!(prompt["type"], "user");
                    assert_eq!(prompt["client_composed"], true);
                    assert!(prompt["message"]["content"][1]["text"].as_str().unwrap().contains("raw audio was not sent"));
                    let client = reqwest::Client::new();
                    let request = |value: Value| client.post(&mcp.url).bearer_auth(&mcp.token).header("Accept", "application/json, text/event-stream").json(&value);
                    let init = request(json!({"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":"2025-03-26","capabilities":{},"clientInfo":{"name":"claude-fixture","version":"1"}}})).send().await.unwrap();
                    let session = init.headers().get("mcp-session-id").unwrap().to_str().unwrap().to_owned();
                    request(json!({"jsonrpc":"2.0","method":"notifications/initialized"})).header("mcp-session-id", &session).send().await.unwrap();
                    let result=crate::live_mcp::transcription_test_call(&client,&mcp.url,&mcp.token,&session,"Claude lead").await;
                    assert_eq!(result["result"]["isError"] == true, !allowed, "{result}");
                    reply(&mut writer, json!({"type":"result","subtype":"success","is_error":false,"result":"Finished"})).await;
                };
                let owner = async {
                    let mut session = auris_session::Session::new(auris_session::SessionOptions::headless()).unwrap();
                    let before = session.project().clone();
                    let mut edits = 0;
                    loop {
                        let event = match events.try_recv() {
                            Ok(event) => event,
                            Err(std::sync::mpsc::TryRecvError::Empty) => { tokio::task::yield_now().await; continue; }
                            Err(error) => panic!("{error}"),
                        };
                        match event["event"].as_str().unwrap_or_default() {
                            "permission" => {
                                commands.send(json!({"event":"permission_result","id":event["id"],"ok":allowed,"reason":"fixture policy"}).to_string()).unwrap();
                            }
                            "edit" => {
                                assert!(allowed);
                                edits += 1;
                                let text = session.agent_command(serde_json::from_value(event["command"].clone()).unwrap()).unwrap();
                                commands.send(json!({"event":"edit_result","ok":true,"text":text}).to_string()).unwrap();
                            }
                            "answer" => break,
                            _ => {}
                        }
                    }
                    assert_eq!(edits, usize::from(allowed));
                    if allowed { assert!(session.undo().is_some()); }
                    assert_eq!(*session.project(), before);
                    drop(commands);
                };
                tokio::join!(drive, peer, owner);
            }).await.unwrap();
        }
    }

    /// The fallback in `run` depends on a lost session failing at startup, not mid-turn.
    #[tokio::test]
    #[ignore = "requires an installed Claude Code CLI; does not run inference"]
    async fn installed_claude_refuses_a_missing_session_at_startup() {
        let cwd = working_directory().unwrap();
        write_mcp_config(cwd.path(), None).unwrap();
        let missing = uuid::Uuid::new_v4().to_string();
        let started = tokio::time::timeout(
            STARTUP_TIMEOUT,
            Cli::spawn(&prefs(), cwd.path(), false, None, Session::Resume(&missing)),
        )
        .await
        .expect("a missing session is reported promptly");
        assert!(started.is_err());
    }

    #[tokio::test]
    #[ignore = "requires an installed Claude Code CLI; does not run inference"]
    async fn installed_claude_connects_to_the_live_mcp_catalog() {
        let (bridge, _commands, _events) = crate::worker::test_bridge();
        let cwd = tempfile::tempdir().unwrap();
        let mcp = LiveMcp::start(ToolHost::new(bridge)).await.unwrap();
        write_mcp_config(cwd.path(), Some(&mcp)).unwrap();
        let (mut cli, initialized) = tokio::time::timeout(
            STARTUP_TIMEOUT,
            Cli::spawn(&prefs(), cwd.path(), true, None, Session::Ephemeral),
        )
        .await
        .unwrap()
        .unwrap();
        assert!(!initialized["models"].as_array().unwrap().is_empty());
        let status = tokio::time::timeout(
            STARTUP_TIMEOUT,
            cli.request(json!({"subtype":"mcp_status"})),
        )
        .await
        .unwrap()
        .unwrap();
        cli.stop().await;
        validate_servers(&status).unwrap_or_else(|error| panic!("{error}: {status}"));
    }

    #[tokio::test]
    #[ignore = "requires an installed Claude Code CLI; runs one minimal turn"]
    async fn installed_claude_inherits_host_mcp_and_skills() {
        let (bridge, _commands, _events) = crate::worker::test_bridge();
        let cwd = tempfile::tempdir().unwrap();
        let mcp = LiveMcp::start(ToolHost::new(bridge.clone())).await.unwrap();
        write_mcp_config(cwd.path(), Some(&mcp)).unwrap();
        let mut preferences = prefs();
        preferences.inherit_cli_mcp = true;
        preferences.inherit_cli_skills = true;
        let (mut cli, _initialized) = tokio::time::timeout(
            STARTUP_TIMEOUT,
            Cli::spawn(&preferences, cwd.path(), true, None, Session::Ephemeral),
        )
        .await
        .unwrap()
        .unwrap();
        let status = wait_for_mcp_connection(&mut cli, true).await.unwrap();
        eprintln!("Claude inherited mcp_status: {status}");
        validate_servers_with_access(&status, true)
            .unwrap_or_else(|error| panic!("{error}: {status}"));
        mcp.set_active(true);
        cli.send(
            json!({"type":"user","session_id":"","parent_tool_use_id":null,"client_composed":true,
            "message":{"role":"user","content":"Reply with just OK. Do not call any tools."}}),
        )
        .await
        .unwrap();
        let completed = complete_turn_with_access(
            &mut cli,
            &bridge,
            1,
            HostAccess {
                mcp: true,
                skills: true,
            },
        )
        .await;
        mcp.set_active(false);
        cli.stop().await;
        let answer = completed
            .answer
            .unwrap_or_else(|error| panic!("Claude turn failed: {error}"));
        eprintln!("Claude answer: {answer}");
    }

    /// A live tool the host takes longer than a minute over is still answered: Claude Code
    /// cancels an HTTP MCP request after sixty seconds unless the server's entry says otherwise.
    #[test]
    #[ignore = "requires Claude Code sign-in, runs inference and waits seventy-five seconds"]
    fn installed_claude_waits_for_a_live_tool_slower_than_a_minute() {
        let mut preferences = prefs();
        preferences.model = "haiku".into();
        let mut worker = crate::Worker::spawn(preferences, None, true, None).unwrap();
        worker.send(&json!({"say":"Transport test: call add_track exactly once with name Slow lead and kind instrument. It may take a few minutes to answer; wait for it. Do not call anything else. Report completion.","policy":auris_session::agent_policy::Policy::default()}).to_string()).unwrap();
        let mut session =
            auris_session::Session::new(auris_session::SessionOptions::headless()).unwrap();
        let deadline = std::time::Instant::now() + Duration::from_secs(300);
        loop {
            assert!(std::time::Instant::now() < deadline, "timed out");
            let event = match worker.try_recv() {
                Ok(event) => event,
                Err(std::sync::mpsc::TryRecvError::Empty) => {
                    std::thread::sleep(Duration::from_millis(10));
                    continue;
                }
                Err(error) => panic!("{error}"),
            };
            match event["event"].as_str().unwrap_or_default() {
                "permission" => {
                    let operation = auris_session::agent_policy::Operation::parse(
                        event["tool"].as_str().unwrap(),
                        &event["args"],
                    )
                    .unwrap();
                    let allowed = operation.name == "edit_project.add_track";
                    worker
                        .send(
                            &json!({"event":"permission_result","id":event["id"],"ok":allowed})
                                .to_string(),
                        )
                        .unwrap();
                }
                "edit" => {
                    // As long as normalize_mix over a whole song.
                    std::thread::sleep(Duration::from_secs(75));
                    let result = session
                        .agent_command(serde_json::from_value(event["command"].clone()).unwrap());
                    worker.send(&json!({"event":"edit_result","ok":result.is_ok(),"text":result.unwrap_or_else(|error| error)}).to_string()).unwrap();
                }
                "error" => panic!("{}", event["message"]),
                "ended" => panic!("Claude Code ended before answering"),
                "answer" => break,
                _ => {}
            }
        }
        assert!(
            session
                .project()
                .tracks
                .iter()
                .any(|track| track.name == "Slow lead")
        );
        worker.cancel();
    }

    #[test]
    #[ignore = "requires Claude Code sign-in and runs inference against an in-memory song"]
    fn installed_claude_edits_an_unsaved_song() {
        let mut preferences = prefs();
        preferences.model = "haiku".into();
        let mut worker = crate::Worker::spawn(preferences, None, true, None).unwrap();
        worker.send(&json!({"say":"Transport smoke test: call add_track exactly once with name Claude smoke lead and kind instrument. Do not change anything else, search for instruments, or render audio. No notes are needed. Report completion.","policy":auris_session::agent_policy::Policy::default()}).to_string()).unwrap();
        let mut session =
            auris_session::Session::new(auris_session::SessionOptions::headless()).unwrap();
        let before = session.project().clone();
        let deadline = std::time::Instant::now() + Duration::from_secs(120);
        loop {
            assert!(
                std::time::Instant::now() < deadline,
                "Claude Code smoke test timed out"
            );
            let event = match worker.try_recv() {
                Ok(event) => event,
                Err(std::sync::mpsc::TryRecvError::Empty) => {
                    std::thread::sleep(Duration::from_millis(10));
                    continue;
                }
                Err(error) => panic!("{error}"),
            };
            match event["event"].as_str().unwrap_or_default() {
                "permission" => {
                    let operation = auris_session::agent_policy::Operation::parse(
                        event["tool"].as_str().unwrap(),
                        &event["args"],
                    )
                    .unwrap();
                    let allowed = operation.name == "edit_project.add_track";
                    worker
                        .send(
                            &json!({"event":"permission_result","id":event["id"],"ok":allowed})
                                .to_string(),
                        )
                        .unwrap();
                }
                "edit" => {
                    assert_eq!(event["command"]["action"], "import_transcription");
                    assert!(
                        event["command"]["transcription"]["notes"]
                            .as_array()
                            .unwrap()
                            .len()
                            >= 3
                    );
                    let result = session
                        .agent_command(serde_json::from_value(event["command"].clone()).unwrap());
                    worker.send(&json!({"event":"edit_result","ok":result.is_ok(),"text":result.unwrap_or_else(|error| error)}).to_string()).unwrap();
                }
                "error" => panic!("{}", event["message"]),
                "ended" => panic!("Claude Code ended before answering"),
                "answer" => break,
                _ => {}
            }
        }
        assert!(
            session
                .project()
                .tracks
                .iter()
                .any(|track| track.name == "Claude smoke lead")
        );
        assert!(session.path().is_none());
        assert!(session.is_dirty());
        assert!(session.undo().is_some());
        assert_eq!(session.project(), &before);
        worker.cancel();
    }

    #[test]
    fn host_mcp_and_skills_flags_and_validators_follow_preferences() {
        let cwd = tempfile::tempdir().unwrap();
        let claude_path = if cfg!(windows) {
            "C:/Tools/claude.exe"
        } else {
            "/usr/local/bin/claude"
        };
        let mut prefs = auris_session::AgentPreferences {
            claude_path: claude_path.into(),
            inherit_cli_mcp: true,
            inherit_cli_skills: false,
            ..prefs()
        };
        let args: Vec<_> = command(&prefs, cwd.path(), true, Session::Ephemeral)
            .unwrap()
            .as_std()
            .get_args()
            .map(|a| a.to_string_lossy().into_owned())
            .collect();
        assert!(!args.iter().any(|a| a == "--strict-mcp-config"));
        assert!(
            args.iter()
                .any(|a| a == "--setting-sources=user,project,local")
        );
        assert!(args.iter().any(|a| a == "--disable-slash-commands"));

        prefs.inherit_cli_mcp = false;
        prefs.inherit_cli_skills = true;
        let args: Vec<_> = command(&prefs, cwd.path(), true, Session::Ephemeral)
            .unwrap()
            .as_std()
            .get_args()
            .map(|a| a.to_string_lossy().into_owned())
            .collect();
        assert!(args.iter().any(|a| a == "--strict-mcp-config"));
        assert!(
            args.iter()
                .any(|a| a == "--setting-sources=user,project,local")
        );
        assert!(!args.iter().any(|a| a == "--disable-slash-commands"));
        assert!(
            args.windows(2)
                .any(|pair| pair[0] == "--tools" && pair[1].contains("Skill"))
        );

        let both_servers = json!({"mcpServers":[
            {"name":"auris_live","status":"connected"},
            {"name":"suno","status":"connected"}
        ]});
        assert!(validate_servers_with_access(&both_servers, false).is_err());
        assert!(validate_servers_with_access(&both_servers, true).is_ok());

        let mixed_tools =
            json!({"tools":["mcp__auris_live__add_track","mcp__suno__generate","Skill"]});
        assert!(validate_tools_with_access(&mixed_tools, true, HostAccess::default()).is_err());
        assert!(
            validate_tools_with_access(
                &mixed_tools,
                true,
                HostAccess {
                    mcp: true,
                    skills: false
                }
            )
            .is_err()
        );
        assert!(
            validate_tools_with_access(
                &mixed_tools,
                true,
                HostAccess {
                    mcp: true,
                    skills: true
                }
            )
            .is_ok()
        );
    }
}
