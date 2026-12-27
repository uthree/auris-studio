//! OpenCode's ACP v1 stdio transport; provider authentication stays with the CLI.

use crate::{Bridge, HistorySnapshot, host::ToolHost, live_mcp::LiveMcp, memory};
use futures::StreamExt;
use serde_json::{Value, json};
use std::{
    collections::HashMap,
    path::{Path, PathBuf},
    process::Stdio,
    time::Duration,
};
use tokio::{
    io::{AsyncRead, AsyncWrite, AsyncWriteExt},
    process::{Child, Command},
    sync::{mpsc, oneshot},
};
use tokio_util::codec::{FramedRead, LinesCodec};

const STARTUP_TIMEOUT: Duration = Duration::from_secs(30);
const FRAME_LIMIT: usize = 40 * 1024 * 1024;
/// How long a turn may make no progress after the provider failed before the failure is
/// taken as its end. OpenCode retries a provider error internally and tells the ACP client
/// nothing while it does: a transient one recovers well inside this, while a quota
/// ("Free usage limit reached") would otherwise hold the prompt open for hours.
const PROVIDER_GRACE: Duration = Duration::from_secs(60);
const NATIVE_TOOLS: &[&str] = &[
    "bash",
    "shell",
    "read",
    "glob",
    "grep",
    "list",
    "write",
    "edit",
    "patch",
    "apply_patch",
];

pub(crate) fn executable(prefs: &auris_session::AgentPreferences) -> Result<PathBuf, String> {
    if !prefs.opencode_path.trim().is_empty() {
        let path = PathBuf::from(prefs.opencode_path.trim());
        if cfg!(windows)
            && path
                .extension()
                .is_none_or(|ext| !ext.eq_ignore_ascii_case("exe"))
        {
            return Err(
                "Choose the native opencode.exe executable, not a .cmd or .ps1 launcher".into(),
            );
        }
        return Ok(path);
    }
    let name = if cfg!(windows) {
        "opencode.exe"
    } else {
        "opencode"
    };
    let mut directories: Vec<_> =
        std::env::split_paths(&std::env::var_os("PATH").unwrap_or_default()).collect();
    if cfg!(target_os = "macos") {
        directories.extend([
            PathBuf::from("/opt/homebrew/bin"),
            PathBuf::from("/usr/local/bin"),
        ]);
    }
    if let Some(home) = std::env::var_os(if cfg!(windows) { "USERPROFILE" } else { "HOME" }) {
        let home = PathBuf::from(home);
        directories.extend([home.join(".opencode/bin"), home.join(".local/bin")]);
    }
    directories.into_iter().map(|dir| dir.join(name)).find(|path| path.is_file())
        .ok_or_else(|| "OpenCode CLI was not found. Install OpenCode, run opencode auth login, or set its executable path in Agent settings".into())
}

fn cli_major(version: &str) -> Result<u32, String> {
    let number = version
        .trim()
        .strip_prefix("opencode ")
        .unwrap_or(version.trim())
        .trim_start_matches('v');
    match number.split('.').next() {
        Some("1") => Ok(1),
        Some("2") => Ok(2),
        _ => Err(format!(
            "Unsupported OpenCode version: {} (expected 1.x or 2.x)",
            version.trim()
        )),
    }
}

fn working_directory() -> Result<tempfile::TempDir, String> {
    let mut builder = tempfile::Builder::new();
    builder.prefix("auris-opencode-");
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        builder.permissions(std::fs::Permissions::from_mode(0o700));
    }
    builder.tempdir().map_err(|error| error.to_string())
}

fn opencode_preamble(prefs: &auris_session::AgentPreferences) -> String {
    format!(
        "{}\nOpenCode exposes the live tools as auris_live_<tool name>, for example auris_live_inspect_project. Call them directly. Do not use native shell commands or directory scans to discover Auris tools. If the live tools are unavailable, report the connection problem instead.",
        super::cli_preamble(prefs)
    )
}

fn read_host_mcp_servers(path: Option<&Path>) -> serde_json::Map<String, Value> {
    let Some(path) = path else {
        return serde_json::Map::new();
    };
    let Ok(bytes) = std::fs::read(path) else {
        return serde_json::Map::new();
    };
    let bytes = bytes.strip_prefix(b"\xEF\xBB\xBF").unwrap_or(&bytes);
    let Ok(Value::Object(root)) = serde_json::from_slice::<Value>(bytes) else {
        return serde_json::Map::new();
    };
    let Some(mcp) = root.get("mcp").and_then(Value::as_object) else {
        return serde_json::Map::new();
    };
    let source = mcp.get("servers").and_then(Value::as_object).unwrap_or(mcp);
    source
        .iter()
        .filter(|(name, value)| {
            value.is_object()
                && !matches!(
                    name.as_str(),
                    "auris_live" | auris_session::external_mcp::AURIS_LIVE_SERVER_NAME
                )
        })
        .map(|(name, value)| (name.clone(), value.clone()))
        .collect()
}

fn host_mcp_servers() -> serde_json::Map<String, Value> {
    let Some(home) =
        std::env::var_os(if cfg!(windows) { "USERPROFILE" } else { "HOME" }).map(PathBuf::from)
    else {
        return serde_json::Map::new();
    };
    let xdg = std::env::var_os("XDG_CONFIG_HOME").map(PathBuf::from);
    let path = auris_session::external_mcp::resolve_opencode_mcp_config_path(xdg.as_deref(), &home);
    read_host_mcp_servers(Some(&path))
}

#[cfg(test)]
fn configuration(prefs: &auris_session::AgentPreferences, native: bool, major: u32) -> Value {
    configuration_with_mcp(prefs, native, major, &serde_json::Map::new())
}

fn configuration_with_mcp(
    prefs: &auris_session::AgentPreferences,
    native: bool,
    major: u32,
    external_mcp: &serde_json::Map<String, Value>,
) -> Value {
    // A live conversation whose policy refuses the shell keeps only the live tools.
    let shell = native && super::native_tools(prefs);
    let inherit_mcp = native && super::inherit_cli_mcp(prefs);
    let inherit_skills = native && super::inherit_cli_skills(prefs);
    if major == 2 {
        let mut permissions = vec![json!({"action":"*","resource":"*","effect":"deny"})];
        if shell {
            for action in [
                "shell",
                "read",
                "glob",
                "grep",
                "edit",
                "external_directory",
            ] {
                permissions.push(json!({"action":action,"resource":"*","effect":"ask"}));
            }
        }
        if inherit_skills {
            permissions.push(json!({"action":"skill","resource":"*","effect":"allow"}));
        }
        if inherit_mcp {
            for server in external_mcp.keys() {
                permissions
                    .push(json!({"action":format!("{server}_*"),"resource":"*","effect":"ask"}));
            }
        }
        if native {
            permissions.push(json!({"action":"auris_live_*","resource":"*","effect":"allow"}));
        }
        return json!({"$schema":"https://opencode.ai/config.json", "update":"disable",
            "share":"disabled", "snapshots":false, "lsp":false, "formatter":false,
            "default_agent":"auris", "permissions":permissions,
            "agents":{"auris":{"mode":"primary", "system":if native { opencode_preamble(prefs) } else { prefs.system_prompt.clone() },
                "permissions":permissions}}});
    }
    let mut tools = json!({"*":false});
    let mut permission = json!({"*":"deny"});
    if shell {
        for tool in NATIVE_TOOLS {
            tools[tool] = json!(true);
            permission[tool] = json!("ask");
        }
        permission["external_directory"] = json!("ask");
    }
    if inherit_skills {
        tools["skill"] = json!(true);
        permission["skill"] = json!("allow");
    }
    if inherit_mcp {
        for server in external_mcp.keys() {
            let pattern = format!("{server}_*");
            tools[&pattern] = json!(true);
            permission[&pattern] = json!("ask");
        }
    }
    if native {
        tools["auris_live_*"] = json!(true);
        // ToolHost still authorizes each exact live call through the desktop.
        permission["auris_live_*"] = json!("allow");
    }
    json!({"$schema":"https://opencode.ai/config.json", "autoupdate":false,
        "share":"disabled", "snapshot":false, "lsp":false, "formatter":false,
        "default_agent":"auris", "permission":permission, "tools":tools,
        "agent":{"auris":{"mode":"primary", "prompt":if native { opencode_preamble(prefs) } else { prefs.system_prompt.clone() },
            "permission":permission, "tools":tools}}})
}

fn command(
    prefs: &auris_session::AgentPreferences,
    cwd: &Path,
    native: bool,
    major: u32,
    mcp: Option<&LiveMcp>,
) -> Result<Command, String> {
    let inherit_mcp = native && super::inherit_cli_mcp(prefs);
    let inherit_skills = native && super::inherit_cli_skills(prefs);
    let external_mcp = if inherit_mcp {
        host_mcp_servers()
    } else {
        serde_json::Map::new()
    };
    // Keep XDG_DATA_HOME untouched: OpenCode can use its own authentication store. An
    // isolated config home excludes inherited MCP servers, custom tools and user plugins
    // unless explicitly inherited via preferences.
    let config_home = cwd.join("config");
    std::fs::create_dir_all(&config_home).map_err(|error| error.to_string())?;
    let mut file = tempfile::NamedTempFile::new_in(cwd).map_err(|error| error.to_string())?;
    let mut config = configuration_with_mcp(prefs, native, major, &external_mcp);
    if major == 2 {
        let mut servers = external_mcp.clone();
        if let Some(mcp) = mcp {
            // ACP-added V2 servers always enable Code Mode. Configure the server here
            // to retain direct tool names; only the child environment carries its token.
            servers.insert(
                "auris_live".into(),
                json!({"type":"remote","url":mcp.url,"oauth":false,"codemode":false,
                    "headers":{"Authorization":"Bearer {env:AURIS_OPENCODE_MCP_TOKEN}"}}),
            );
        }
        if !servers.is_empty() {
            config["mcp"] = json!({"servers": servers});
        }
    } else if !external_mcp.is_empty() {
        config["mcp"] = Value::Object(external_mcp.clone());
    }
    std::io::Write::write_all(&mut file, config.to_string().as_bytes())
        .map_err(|error| error.to_string())?;
    let config_path = cwd.join("opencode.json");
    file.persist_noclobber(&config_path)
        .map_err(|error| error.to_string())?;
    let mut command = Command::new(executable(prefs)?);
    command
        .arg("acp")
        .current_dir(cwd)
        .env("XDG_CONFIG_HOME", &config_home)
        .env("OPENCODE_CONFIG", config_path)
        .env("OPENCODE_CONFIG_DIR", config_home.join("opencode"))
        .env(
            "OPENCODE_PERMISSION",
            configuration_with_mcp(prefs, native, 1, &external_mcp)["permission"].to_string(),
        )
        .env("OPENCODE_DISABLE_PROJECT_CONFIG", "true")
        .env("OPENCODE_CONFIG_PROJECT_DISABLE", "true")
        .env("OPENCODE_DISABLE_AUTOUPDATE", "true")
        .env("OPENCODE_AUTO_SHARE", "false")
        // The log is the only place a provider error appears: see `provider_error`.
        .env("OPENCODE_PRINT_LOGS", "1")
        .env_remove("OPENCODE_CONFIG_CONTENT")
        .env_remove("OPENCODE_CLI_CONFIG_CONTENT")
        .env_remove("OPENCODE_TEST_MANAGED_CONFIG_DIR")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true);
    if !inherit_skills {
        // OpenCode also scans ~/.opencode independently of XDG_CONFIG_HOME.
        command
            .env("OPENCODE_TEST_HOME", cwd)
            .env("OPENCODE_DISABLE_EXTERNAL_SKILLS", "true")
            .env("OPENCODE_DISABLE_CLAUDE_CODE", "true");
    } else {
        command
            .env_remove("OPENCODE_TEST_HOME")
            .env_remove("OPENCODE_DISABLE_EXTERNAL_SKILLS")
            .env_remove("OPENCODE_DISABLE_CLAUDE_CODE");
    }
    if major == 2
        && let Some(mcp) = mcp
    {
        command.env("AURIS_OPENCODE_MCP_TOKEN", &mcp.token);
    } else {
        command.env_remove("AURIS_OPENCODE_MCP_TOKEN");
    }
    #[cfg(windows)]
    command.creation_flags(0x08000000);
    Ok(command)
}

struct Cli {
    child: Option<Child>,
    input: Box<dyn AsyncWrite + Unpin + Send>,
    output: FramedRead<Box<dyn AsyncRead + Unpin + Send>, LinesCodec>,
    next_id: u64,
    session: String,
    image: bool,
    allow_external_mcp: bool,
    allow_skills: bool,
    /// Provider failures read from OpenCode's log, as (session ID, message).
    provider_errors: Option<mpsc::UnboundedReceiver<(String, String)>>,
    provider_grace: Duration,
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
            session: String::new(),
            image: false,
            allow_external_mcp: false,
            allow_skills: false,
            provider_errors: None,
            provider_grace: PROVIDER_GRACE,
        }
    }

    /// Drain OpenCode's log stream, passing on the provider failures in it.
    ///
    /// The stream is read to its end whatever it holds: a pipe nobody empties would
    /// eventually block OpenCode on its next log line.
    fn watch_log(&mut self, log: impl AsyncRead + Unpin + Send + 'static) {
        let (sender, receiver) = mpsc::unbounded_channel();
        self.provider_errors = Some(receiver);
        tokio::spawn(async move {
            let mut log = tokio::io::BufReader::new(log);
            let mut line = Vec::new();
            loop {
                line.clear();
                match tokio::io::AsyncBufReadExt::read_until(&mut log, b'\n', &mut line).await {
                    Ok(0) | Err(_) => break,
                    Ok(_) => {
                        if let Some(error) = provider_error(&String::from_utf8_lossy(&line)) {
                            // The receiver goes with the CLI; the rest is still drained.
                            let _ = sender.send(error);
                        }
                    }
                }
            }
        });
    }

    async fn spawn(
        prefs: &auris_session::AgentPreferences,
        cwd: &Path,
        project: Option<&Path>,
        mcp: Option<&LiveMcp>,
        native: bool,
    ) -> Result<(Self, Value), String> {
        let mut version_command = Command::new(executable(prefs)?);
        #[cfg(windows)]
        version_command.creation_flags(0x08000000);
        let version = tokio::time::timeout(
            Duration::from_secs(5),
            version_command.arg("--version").kill_on_drop(true).output(),
        )
        .await
        .map_err(|_| "OpenCode version check timed out".to_string())?
        .map_err(|error| format!("Cannot check OpenCode version: {error}"))?;
        let major = cli_major(&String::from_utf8_lossy(&version.stdout))?;
        let mut child = command(prefs, cwd, native, major, mcp)?
            .current_dir(project.unwrap_or(cwd))
            .spawn()
            .map_err(|error| format!("Cannot start OpenCode: {error}"))?;
        let input = child
            .stdin
            .take()
            .ok_or("OpenCode stdin was not available")?;
        let output = child
            .stdout
            .take()
            .ok_or("OpenCode stdout was not available")?;
        let log = child
            .stderr
            .take()
            .ok_or("OpenCode stderr was not available")?;
        let mut cli = Self::transport(Some(child), input, output);
        cli.allow_external_mcp = native && super::inherit_cli_mcp(prefs);
        cli.allow_skills = native && super::inherit_cli_skills(prefs);
        cli.watch_log(log);
        let session = cli
            .initialize(project.unwrap_or(cwd), if major == 1 { mcp } else { None })
            .await?;
        if let Some(mcp) = mcp {
            tokio::time::timeout(STARTUP_TIMEOUT, mcp.wait_for_catalog())
                .await
                .map_err(|_| {
                    "OpenCode did not connect to the Auris live tool catalogue".to_string()
                })?;
        }
        Ok((cli, session))
    }

    async fn initialize(&mut self, root: &Path, mcp: Option<&LiveMcp>) -> Result<Value, String> {
        let initialized = self.request("initialize", json!({"protocolVersion":1,
            "clientCapabilities":{"fs":{"readTextFile":false,"writeTextFile":false},"terminal":false},
            "clientInfo":{"name":"auris-studio","version":env!("CARGO_PKG_VERSION")}}), None).await?;
        if initialized["protocolVersion"] != 1 {
            return Err("OpenCode requires a compatible ACP v1 CLI".into());
        }
        if mcp.is_some() && initialized["agentCapabilities"]["mcpCapabilities"]["http"] != true {
            return Err(
                "OpenCode does not support the HTTP MCP transport required by Auris".into(),
            );
        }
        self.image = initialized["agentCapabilities"]["promptCapabilities"]["image"] == true;
        let servers = mcp.map_or_else(
            || json!([]),
            |mcp| {
                json!([{"type":"http","name":"auris_live","url":mcp.url,
            "headers":[{"name":"Authorization","value":format!("Bearer {}", mcp.token)}]}])
            },
        );
        let root = std::fs::canonicalize(root).map_err(|error| error.to_string())?;
        let session = self
            .request(
                "session/new",
                json!({"cwd":root,"mcpServers":servers}),
                None,
            )
            .await?;
        self.session = session["sessionId"]
            .as_str()
            .filter(|id| !id.is_empty())
            .ok_or("OpenCode did not return an ACP session ID")?
            .to_owned();
        // Use the configured primary agent, independently of the CLI's default mode.
        if session["modes"]["availableModes"]
            .as_array()
            .is_some_and(|modes| modes.iter().any(|mode| mode["id"] == "auris"))
        {
            self.request(
                "session/set_mode",
                json!({"sessionId":self.session,"modeId":"auris"}),
                None,
            )
            .await?;
        }
        Ok(session)
    }

    async fn send(&mut self, message: Value) -> Result<(), String> {
        let mut bytes = serde_json::to_vec(&message).map_err(|error| error.to_string())?;
        bytes.push(b'\n');
        self.input
            .write_all(&bytes)
            .await
            .map_err(|error| format!("OpenCode connection closed: {error}"))
    }

    /// Read one ACP message; a free function of the stream so a turn can wait on it
    /// alongside the log.
    async fn frame(
        output: &mut FramedRead<Box<dyn AsyncRead + Unpin + Send>, LinesCodec>,
    ) -> Result<Value, String> {
        let line = output.next().await.ok_or("OpenCode exited or closed its connection. Check its installation and run opencode auth login")?.map_err(|error| error.to_string())?;
        let message: Value = serde_json::from_str(&line)
            .map_err(|error| format!("Invalid OpenCode ACP message: {error}"))?;
        if message["jsonrpc"] != "2.0" {
            return Err("Invalid OpenCode JSON-RPC version".into());
        }
        Ok(message)
    }

    async fn request(
        &mut self,
        method: &str,
        params: Value,
        bridge: Option<&Bridge>,
    ) -> Result<Value, String> {
        self.next_id += 1;
        let id = format!("auris-{}", self.next_id);
        self.send(json!({"jsonrpc":"2.0","id":id,"method":method,"params":params}))
            .await?;
        let mut turn = Turn::default();
        // A provider failure OpenCode is retrying behind the ACP stream, and when its
        // grace runs out. Any sign of progress clears it.
        let mut failure: Option<(String, tokio::time::Instant)> = None;
        loop {
            let deadline = failure.as_ref().map(|(_, deadline)| *deadline);
            let message = tokio::select! {
                message = Self::frame(&mut self.output) => message?,
                Some((session, error)) = async {
                    match self.provider_errors.as_mut() {
                        Some(errors) => errors.recv().await,
                        None => std::future::pending().await,
                    }
                } => {
                    if session == self.session {
                        let deadline = deadline.unwrap_or_else(|| {
                            tokio::time::Instant::now() + self.provider_grace
                        });
                        failure = Some((error, deadline));
                    }
                    continue;
                }
                () = async {
                    match deadline {
                        Some(deadline) => tokio::time::sleep_until(deadline).await,
                        None => std::future::pending().await,
                    }
                } => {
                    let error = failure.take().map(|(error, _)| error).unwrap_or_default();
                    return Err(format!("OpenCode provider error: {error}"));
                }
            };
            if message["method"].is_string() {
                if message.get("id").is_some() {
                    failure = None;
                    self.server_request(&message, bridge, &turn).await?;
                } else if message["method"] == "session/update"
                    && message["params"]["sessionId"] == self.session
                {
                    failure = None;
                    turn.update(&message["params"]["update"], bridge)?;
                }
                continue;
            }
            if message["id"] != id {
                continue;
            }
            if let Some(error) = message.get("error") {
                return Err(format!(
                    "OpenCode: {}",
                    error["message"].as_str().unwrap_or("ACP request failed")
                ));
            }
            let mut result = message
                .get("result")
                .cloned()
                .ok_or("OpenCode omitted the ACP result")?;
            if method == "session/prompt" {
                // OpenCode ends a turn whose provider error it will not retry as an
                // ordinary, empty one; the log is what says why.
                if let Some((error, _)) = failure
                    && turn.answer.is_empty()
                {
                    return Err(format!("OpenCode provider error: {error}"));
                }
                if result["stopReason"] != "end_turn" {
                    return Err(format!(
                        "OpenCode turn did not complete: {}",
                        result["stopReason"].as_str().unwrap_or("unknown reason")
                    ));
                }
                result["answer"] = json!(turn.answer);
            }
            return Ok(result);
        }
    }

    async fn server_request(
        &mut self,
        message: &Value,
        bridge: Option<&Bridge>,
        turn: &Turn,
    ) -> Result<(), String> {
        let params = &message["params"];
        if message["method"] != "session/request_permission" {
            return self.send(json!({"jsonrpc":"2.0","id":message["id"],"error":{"code":-32601,"message":"Unsupported OpenCode client request"}})).await;
        }
        let tool = &params["toolCall"];
        let tool_title = tool["title"].as_str().unwrap_or_default();
        let tool_name_raw = tool["name"].as_str().unwrap_or_default();
        let is_skill = self.allow_skills && (tool_title == "skill" || tool_name_raw == "skill");
        let operation = match tool["kind"].as_str().unwrap_or_default() {
            "execute" => Some("cli_command"),
            "edit" | "delete" | "move" => Some("cli_file_change"),
            "read" | "search" => Some("cli_file_read"),
            // This grants directory access once; the actual command or edit still
            // requires its own permission decision. Never make the grant persistent.
            _ if tool_title == "external_directory" => Some("cli_file_read"),
            _ if self.allow_external_mcp
                && !tool_title.starts_with("auris_live_")
                && !tool_name_raw.starts_with("auris_live_") =>
            {
                Some("external_mcp")
            }
            _ => None,
        };
        let mut allowed = is_skill && params["sessionId"] == self.session;
        if !allowed
            && params["sessionId"] == self.session
            && let (Some(bridge), Some(operation)) = (bridge, operation)
        {
            let _guard = bridge.tool_lock().await;
            let call_id = tool["toolCallId"].as_str();
            let original_tool = call_id
                .and_then(|id| turn.calls.get(id))
                .map(|(name, _, _)| name.as_str())
                .or_else(|| {
                    tool["name"]
                        .as_str()
                        .filter(|name| NATIVE_TOOLS.contains(name) || operation == "external_mcp")
                })
                .or_else(|| {
                    tool["title"]
                        .as_str()
                        .filter(|name| NATIVE_TOOLS.contains(name) || operation == "external_mcp")
                });
            let origin = match original_tool {
                Some(name) => crate::permissions::call_origin(call_id, name, "opencode_approval"),
                None => crate::permissions::PermissionOrigin::Independent {
                    source: "opencode_approval_without_tool_identity".into(),
                },
            };
            allowed = crate::permissions::with_origin(origin, crate::permissions::authorize(Some(bridge), operation,
                &json!({"backend":"opencode","tool":tool["title"],"input":tool["rawInput"],"request":tool,"within_project":false}).to_string())).await.is_ok();
        }
        let kind = if allowed { "allow_once" } else { "reject_once" };
        let option = params["options"].as_array().and_then(|options| {
            options
                .iter()
                .find(|option| option["kind"] == kind && option["optionId"].is_string())
        });
        let outcome = option.map_or_else(
            || json!({"outcome":"cancelled"}),
            |option| json!({"outcome":"selected","optionId":option["optionId"]}),
        );
        self.send(json!({"jsonrpc":"2.0","id":message["id"],"result":{"outcome":outcome}}))
            .await
    }

    async fn select_model(
        &mut self,
        prefs: &auris_session::AgentPreferences,
        session: &Value,
    ) -> Result<(), String> {
        if prefs.model.is_empty() {
            return Ok(());
        }
        if session["models"]["availableModels"].is_array() {
            self.request(
                "session/set_model",
                json!({"sessionId":self.session,"modelId":prefs.model}),
                None,
            )
            .await?;
        } else {
            let config =
                model_config(session).ok_or("OpenCode did not advertise model selection")?;
            self.request(
                "session/set_config_option",
                json!({"sessionId":self.session,"configId":config["id"],"value":prefs.model}),
                None,
            )
            .await?;
        }
        Ok(())
    }

    async fn prompt(&mut self, content: Value, bridge: Option<&Bridge>) -> Result<String, String> {
        let answer = self
            .request(
                "session/prompt",
                json!({"sessionId":self.session,"prompt":content}),
                bridge,
            )
            .await?;
        Ok(answer["answer"].as_str().unwrap_or_default().to_owned())
    }

    async fn stop(&mut self) {
        if !self.session.is_empty() {
            let _ = tokio::time::timeout(Duration::from_millis(500), self.send(json!({"jsonrpc":"2.0","method":"session/cancel","params":{"sessionId":self.session}}))).await;
        }
        let _ = self.input.shutdown().await;
        if let Some(child) = self.child.as_mut() {
            let _ = child.kill().await;
        }
    }
}

#[derive(Default)]
struct Turn {
    answer: String,
    calls: HashMap<String, (String, bool, Value)>,
}

impl Turn {
    fn update(&mut self, update: &Value, bridge: Option<&Bridge>) -> Result<(), String> {
        match update["sessionUpdate"].as_str().unwrap_or_default() {
            "agent_message_chunk" | "agent_thought_chunk"
                if update["content"]["type"] == "text" =>
            {
                let text = update["content"]["text"].as_str().unwrap_or_default();
                let thought = update["sessionUpdate"] == "agent_thought_chunk";
                if !thought {
                    self.answer.push_str(text);
                }
                if let Some(bridge) = bridge {
                    bridge.emit(json!({"event":if thought { "reasoning_delta" } else { "text_delta" },"text":text}));
                }
            }
            "tool_call" | "tool_call_update" => {
                let bridge = bridge.ok_or("Text-only agent attempted to use a tool")?;
                let id = update["toolCallId"]
                    .as_str()
                    .ok_or("OpenCode omitted a tool call ID")?;
                if update["sessionUpdate"] == "tool_call" {
                    let name = update["name"]
                        .as_str()
                        .or_else(|| update["title"].as_str())
                        .ok_or("OpenCode omitted a tool name")?;
                    // The configuration switches every other tool off and denies it, so a
                    // name outside the catalog fails inside OpenCode, which tells the model.
                    // It is reported under the name it asked for, as the failed call it is.
                    let name = name
                        .strip_prefix("auris_live_")
                        .filter(|name| ToolHost::contains(name))
                        .unwrap_or(name);
                    self.calls
                        .insert(id.to_owned(), (name.to_owned(), false, json!({})));
                }
                if let Some((name, emitted, args)) = self.calls.get_mut(id) {
                    if let Some(input) = update["rawInput"].as_object() {
                        for (key, value) in input {
                            args[key] = value.clone();
                        }
                    }
                    let done = matches!(update["status"].as_str(), Some("completed" | "failed"));
                    if !*emitted
                        && (done
                            || update["status"] == "in_progress"
                                && args.as_object().is_some_and(|input| !input.is_empty()))
                    {
                        bridge.emit(json!({"event":"phase","phase":"tool"}));
                        bridge.emit(json!({"event":"call","call_id":id,"tool":name,"args":args}));
                        *emitted = true;
                    }
                    if done {
                        let text = update["content"]
                            .as_array()
                            .map(|parts| {
                                parts
                                    .iter()
                                    .filter_map(|part| part["content"]["text"].as_str())
                                    .collect::<Vec<_>>()
                                    .join("\n")
                            })
                            .unwrap_or_default();
                        let images = super::result_images(&update["content"]);
                        bridge.emit(json!({"event":"result","call_id":id,"tool":name,"ok":update["status"] == "completed","text":text,"images":images}));
                        self.calls.remove(id);
                    }
                }
            }
            _ => {}
        }
        Ok(())
    }
}

/// The session ID and message of a provider failure in one line of OpenCode's log.
///
/// OpenCode 1.x relays nothing over ACP while it retries a failed model request, so its
/// log line is the only account of what went wrong. The lines are logfmt, a value quoted
/// as a JSON string when it holds spaces:
/// `level=ERROR message="stream error" … session.id=ses_… small=false … error.error="AI_APICallError: Free usage limit reached. …"`.
/// The small model's failures (titles) are not the turn's, and are left out.
fn provider_error(line: &str) -> Option<(String, String)> {
    let mut fields = HashMap::new();
    let mut rest = line.trim();
    while let Some(equals) = rest.find('=') {
        let key = rest[..equals].trim();
        let value = &rest[equals + 1..];
        let (value, next) = if value.starts_with('"') {
            let mut escaped = false;
            let end = value
                .char_indices()
                .skip(1)
                .find(|&(_, c)| {
                    let quote = c == '"' && !escaped;
                    escaped = c == '\\' && !escaped;
                    quote
                })
                .map(|(index, _)| index + 1)?;
            (
                serde_json::from_str::<String>(&value[..end]).ok()?,
                &value[end..],
            )
        } else {
            let end = value.find(char::is_whitespace).unwrap_or(value.len());
            (value[..end].to_owned(), &value[end..])
        };
        fields.insert(key, value);
        rest = next.trim_start();
    }
    if fields.get("level")? != "ERROR"
        || fields.get("message")? != "stream error"
        || fields.get("small").is_some_and(|small| small == "true")
    {
        return None;
    }
    let error = fields.get("error.error").or_else(|| fields.get("error"))?;
    // Drop the SDK's class name: "AI_APICallError: Free usage limit reached."
    let error = match error.split_once(": ") {
        Some((name, message)) if name.ends_with("Error") && !name.contains(' ') => message,
        _ => error,
    };
    Some((fields.get("session.id")?.clone(), error.trim().to_owned()))
}

fn model_config(session: &Value) -> Option<&Value> {
    session["configOptions"]
        .as_array()?
        .iter()
        .find(|config| config["category"] == "model" || config["id"] == "model")
}

fn models(session: &Value) -> Result<String, String> {
    let mut result = Vec::new();
    if let Some(entries) = session["models"]["availableModels"].as_array() {
        for entry in entries {
            if let Some(id) = entry["modelId"].as_str().filter(|id| !id.is_empty()) {
                result.push(json!({"name":id,"display_name":entry["name"].as_str().unwrap_or(id),"efforts":[]}));
            }
        }
    } else if let Some(config) = model_config(session) {
        fn collect(options: &Value, result: &mut Vec<Value>) {
            if let Some(options) = options.as_array() {
                for option in options {
                    if let Some(id) = option["value"].as_str().filter(|id| !id.is_empty()) {
                        result.push(json!({"name":id,"display_name":option["name"].as_str().unwrap_or(id),"efforts":[]}));
                    } else {
                        collect(&option["options"], result);
                    }
                }
            }
        }
        collect(&config["options"], &mut result);
    }
    if result.is_empty() {
        return Err(
            "OpenCode returned no models. Run opencode auth login to configure a provider".into(),
        );
    }
    Ok(json!({"models":result}).to_string())
}

/// Convert the bounded, locally prepared CLI references to ACP content blocks.
fn acp_content(content: Value, image: bool) -> Result<Value, String> {
    let parts = content
        .as_array()
        .ok_or("Invalid prepared reference content")?;
    let mut result = Vec::with_capacity(parts.len());
    for part in parts {
        if part["type"] == "image" {
            if !image {
                return Err("This OpenCode CLI does not support image attachments".into());
            }
            result.push(json!({"type":"image","mimeType":part["source"]["media_type"],"data":part["source"]["data"]}));
        } else {
            result.push(part.clone());
        }
    }
    Ok(json!(result))
}

pub(crate) async fn list_models(prefs: &auris_session::AgentPreferences) -> Result<String, String> {
    let cwd = working_directory()?;
    let (mut cli, session) = tokio::time::timeout(
        STARTUP_TIMEOUT,
        Cli::spawn(prefs, cwd.path(), None, None, false),
    )
    .await
    .map_err(|_| "OpenCode startup timed out".to_string())??;
    let result = models(&session);
    cli.stop().await;
    result
}

pub(crate) async fn complete(
    prefs: &auris_session::AgentPreferences,
    prompt: &str,
) -> Result<String, String> {
    let cwd = working_directory()?;
    let (mut cli, session) = Cli::spawn(prefs, cwd.path(), None, None, false).await?;
    let result = async {
        cli.select_model(prefs, &session).await?;
        cli.prompt(json!([{"type":"text","text":prompt}]), None)
            .await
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
    mut cancelled: oneshot::Receiver<()>,
) -> Result<(), String> {
    let cwd = working_directory()?;
    let project = super::native_project_directory(history_path.as_deref());
    let mcp = LiveMcp::start(ToolHost::new(bridge.clone())).await?;
    let (mut cli, session) = tokio::select! {
        biased;
        _ = &mut cancelled => return Ok(()),
        result = tokio::time::timeout(STARTUP_TIMEOUT, Cli::spawn(prefs, cwd.path(), project, Some(&mcp), true)) => result.map_err(|_| "OpenCode startup timed out".to_string())??,
    };
    let result = tokio::select! {
        biased;
        _ = &mut cancelled => Ok(()),
        _ = mcp.cancelled() => Err("OpenCode cancelled a pending live tool request. Inspect the document before continuing".into()),
        result = async {
            cli.select_model(prefs, &session).await?;
            conversation(&mut cli, bridge, &mcp, history_path, fresh, history, &prefs.model).await
        } => result,
    };
    mcp.abort_calls();
    cli.stop().await;
    result
}

async fn conversation(
    cli: &mut Cli,
    bridge: &Bridge,
    mcp: &LiveMcp,
    history_path: Option<PathBuf>,
    fresh: bool,
    history: Option<HistorySnapshot>,
    model: &str,
) -> Result<(), String> {
    let preloaded = history.is_some();
    let (mut memory, mut generation) = match (history, history_path) {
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
    bridge.bind_production_history(generation.as_ref())?;
    if !preloaded {
        bridge.emit(json!({"event":"history","summary":memory.summary,"turns":memory.turns}));
    }
    bridge.emit(json!({"event":"ready","model":model}));
    let mut context = super::memory_context(&memory);
    while let Some(line) = bridge.receive().await {
        let wire: Value = serde_json::from_str(&line).map_err(|error| error.to_string())?;
        if wire["compact"] == true {
            bridge.emit(json!({"event":"compacted","ok":false,"manual":true,"message":"Manual compaction is not available for the OpenCode backend yet"}));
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
        // A leading slash belongs to the Auris request, never to OpenCode's
        // command dispatcher (which also runs before the model/tool loop).
        let prompt = format!("[Auris message]\n{context}\n{policy_context}\n{said}");
        let content = match crate::attachments::cli_input(prompt, attachments, bridge, true)
            .await
            .and_then(|content| {
                // Claude's fast path returns a string when there are no attachments.
                let content = if content.is_string() {
                    json!([{"type":"text","text":content}])
                } else {
                    content
                };
                acp_content(content, cli.image)
            }) {
            Ok(content) => content,
            Err(message) => {
                bridge.emit(json!({"event":"error","message":message}));
                continue;
            }
        };
        context.clear();
        mcp.set_active(true);
        let answer = cli.prompt(content, Some(bridge)).await;
        mcp.set_active(false);
        let display = wire["display"].as_str().unwrap_or(&said);
        match &answer {
            Ok(text) => memory.push(display, text),
            Err(error) => memory.push_interrupted(display, error),
        }
        if let Some(generation) = generation.as_mut()
            && let Err(error) = bridge.save_history(generation, &memory)
        {
            bridge.emit(json!({"event":"notice","message":format!("Conversation history was not saved: {error}")}));
        }
        bridge.emit(json!({"event":"answer","text":answer?}));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use tokio::io::{AsyncBufReadExt, BufReader};

    async fn reply(writer: &mut (impl AsyncWrite + Unpin), message: Value) {
        writer
            .write_all(format!("{message}\n").as_bytes())
            .await
            .unwrap();
    }

    fn transport() -> (Cli, tokio::io::DuplexStream) {
        let (client, server) = tokio::io::duplex(32768);
        let (reader, writer) = tokio::io::split(client);
        let mut cli = Cli::transport(None, writer, reader);
        cli.session = "session".into();
        cli.image = true;
        (cli, server)
    }

    fn notification(update: Value) -> Value {
        json!({"jsonrpc":"2.0","method":"session/update","params":{"sessionId":"session","update":update}})
    }

    #[test]
    fn catalogs_preserve_provider_and_variant_ids_and_support_grouped_options() {
        for session in [
            json!({"models":{"availableModels":[{"modelId":"provider/model/high","name":"Model (High)"},{"modelId":""}]}}),
            json!({"configOptions":[{"id":"model","category":"model","options":[{"group":"Provider","options":[{"value":"provider/model/high","name":"Model (High)"}]}]}]}),
        ] {
            let result: Value = serde_json::from_str(&models(&session).unwrap()).unwrap();
            assert_eq!(result["models"].as_array().unwrap().len(), 1);
            assert_eq!(result["models"][0]["name"], "provider/model/high");
            assert_eq!(result["models"][0]["display_name"], "Model (High)");
            assert_eq!(result["models"][0]["efforts"], json!([]));
        }
        assert!(
            models(&json!({}))
                .unwrap_err()
                .contains("opencode auth login")
        );
    }

    #[test]
    fn references_are_encoded_as_acp_images_without_changing_text() {
        let content = json!([{"type":"text","text":"Reference data"},{"type":"image","source":{"type":"base64","media_type":"image/png","data":"aW1hZ2U="}}]);
        let acp = acp_content(content.clone(), true).unwrap();
        assert_eq!(acp[0], content[0]);
        assert_eq!(
            acp[1],
            json!({"type":"image","mimeType":"image/png","data":"aW1hZ2U="})
        );
        assert!(
            acp_content(content, false)
                .unwrap_err()
                .contains("image attachments")
        );
    }

    #[test]
    fn configuration_is_private_and_native_launchers_are_required_on_windows() {
        let cwd = working_directory().unwrap();
        let prefs = auris_session::AgentPreferences {
            opencode_path: if cfg!(windows) {
                "C:/Tools/opencode.exe"
            } else {
                "/usr/local/bin/opencode"
            }
            .into(),
            ..Default::default()
        };
        let command = command(&prefs, cwd.path(), true, 1, None).unwrap();
        let args: Vec<_> = command.as_std().get_args().collect();
        assert_eq!(args, ["acp"]);
        let env: HashMap<_, _> = command.as_std().get_envs().collect();
        assert_eq!(
            env.get(std::ffi::OsStr::new("XDG_CONFIG_HOME"))
                .unwrap()
                .unwrap(),
            cwd.path().join("config").as_os_str()
        );
        assert!(!env.contains_key(std::ffi::OsStr::new("XDG_DATA_HOME")));
        assert_eq!(
            env.get(std::ffi::OsStr::new("OPENCODE_CONFIG_CONTENT")),
            Some(&None)
        );
        let config: Value =
            serde_json::from_slice(&std::fs::read(cwd.path().join("opencode.json")).unwrap())
                .unwrap();
        assert_eq!(config["permission"]["bash"], "ask");
        assert_eq!(config["permission"]["auris_live_*"], "allow");
        assert_eq!(config["permission"]["*"], "deny");
        assert_eq!(config["tools"]["*"], false);
        let review = configuration(&auris_session::AgentPreferences::default(), false, 1);
        assert_eq!(review["permission"], json!({"*":"deny"}));
        assert_eq!(review["tools"], json!({"*":false}));
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            for path in [cwd.path().to_path_buf(), cwd.path().join("opencode.json")] {
                assert_eq!(
                    std::fs::metadata(path).unwrap().permissions().mode() & 0o077,
                    0
                );
            }
        }
        let launcher = auris_session::AgentPreferences {
            opencode_path: "opencode.cmd".into(),
            ..Default::default()
        };
        assert_eq!(executable(&launcher).is_err(), cfg!(windows));
        assert!(matches!(
            super::super::Backend::from_preferences(&auris_session::AgentPreferences {
                backend: "opencode".into(),
                ..Default::default()
            })
            .unwrap(),
            super::super::Backend::OpenCode(_)
        ));
    }

    #[test]
    fn tool_free_configuration_uses_only_the_supplied_instructions() {
        let prefs = auris_session::AgentPreferences {
            system_prompt: "Keep the motif.\n二番も作る。".into(),
            ..Default::default()
        };
        for major in [1, 2] {
            let (agents, prompt) = if major == 1 {
                ("agent", "prompt")
            } else {
                ("agents", "system")
            };
            let native = configuration(&prefs, true, major);
            assert!(
                native[agents]["auris"][prompt]
                    .as_str()
                    .unwrap()
                    .starts_with(&prefs.system_prompt)
            );
            let review = configuration(&prefs, false, major);
            assert_eq!(review[agents]["auris"][prompt], prefs.system_prompt);
        }
    }

    #[test]
    fn version_two_uses_current_agent_and_permission_fields() {
        assert_eq!(cli_major("2.1.3\n").unwrap(), 2);
        assert_eq!(cli_major("opencode v2.1.3\n").unwrap(), 2);
        assert_eq!(cli_major("1.19.3").unwrap(), 1);
        assert!(cli_major("3.0.0").is_err());
        assert!(cli_major("not a version").is_err());
        let config = configuration(&auris_session::AgentPreferences::default(), true, 2);
        assert!(
            config["agents"]["auris"]["system"]
                .as_str()
                .unwrap()
                .contains("Auris")
        );
        assert!(config.get("agent").is_none());
        assert!(config.get("tools").is_none());
        let rules = config["permissions"].as_array().unwrap();
        assert_eq!(
            rules[0],
            json!({"action":"*","resource":"*","effect":"deny"})
        );
        assert!(rules.contains(&json!({"action":"shell","resource":"*","effect":"ask"})));
        assert!(rules.contains(&json!({"action":"auris_live_*","resource":"*","effect":"allow"})));
        assert_eq!(
            config["agents"]["auris"]["permissions"],
            config["permissions"]
        );
        let review = configuration(&auris_session::AgentPreferences::default(), false, 2);
        assert_eq!(
            review["permissions"],
            json!([{ "action":"*","resource":"*","effect":"deny" }])
        );
        assert_eq!(
            review["agents"]["auris"]["permissions"],
            review["permissions"]
        );
    }

    #[tokio::test]
    async fn version_two_exposes_direct_mcp_tools_and_keeps_token_out_of_config() {
        let (bridge, _commands, _events) = crate::worker::test_bridge();
        let mcp = LiveMcp::start(ToolHost::new(bridge)).await.unwrap();
        let cwd = working_directory().unwrap();
        let prefs = auris_session::AgentPreferences {
            opencode_path: if cfg!(windows) {
                "C:/Tools/opencode.exe"
            } else {
                "/usr/local/bin/opencode"
            }
            .into(),
            ..Default::default()
        };
        let command = command(&prefs, cwd.path(), true, 2, Some(&mcp)).unwrap();
        let bytes = std::fs::read(cwd.path().join("opencode.json")).unwrap();
        assert!(!String::from_utf8_lossy(&bytes).contains(&mcp.token));
        let config: Value = serde_json::from_slice(&bytes).unwrap();
        let server = &config["mcp"]["servers"]["auris_live"];
        assert_eq!(server["codemode"], false);
        assert_eq!(server["oauth"], false);
        assert_eq!(server["url"], mcp.url);
        let env: HashMap<_, _> = command.as_std().get_envs().collect();
        assert_eq!(
            env.get(std::ffi::OsStr::new("AURIS_OPENCODE_MCP_TOKEN"))
                .unwrap()
                .unwrap(),
            std::ffi::OsStr::new(&mcp.token)
        );
        assert_eq!(
            env.get(std::ffi::OsStr::new("OPENCODE_CONFIG_PROJECT_DISABLE"))
                .unwrap()
                .unwrap(),
            "true"
        );
    }

    #[tokio::test]
    async fn initialization_passes_only_the_authenticated_live_server() {
        let (mut cli, server) = transport();
        cli.session.clear();
        let (bridge, _commands, _events) = crate::worker::test_bridge();
        let mcp = LiveMcp::start(ToolHost::new(bridge)).await.unwrap();
        let root = working_directory().unwrap();
        let peer = async {
            let (reader, mut writer) = tokio::io::split(server);
            let mut lines = BufReader::new(reader).lines();
            let init: Value =
                serde_json::from_str(&lines.next_line().await.unwrap().unwrap()).unwrap();
            assert_eq!(init["method"], "initialize");
            assert_eq!(init["params"]["protocolVersion"], 1);
            assert_eq!(init["params"]["clientCapabilities"]["terminal"], false);
            reply(&mut writer, json!({"jsonrpc":"2.0","id":init["id"],"result":{"protocolVersion":1,"agentCapabilities":{"mcpCapabilities":{"http":true},"promptCapabilities":{"image":true}}}})).await;
            let new: Value =
                serde_json::from_str(&lines.next_line().await.unwrap().unwrap()).unwrap();
            assert_eq!(new["method"], "session/new");
            assert!(Path::new(new["params"]["cwd"].as_str().unwrap()).is_absolute());
            let servers = new["params"]["mcpServers"].as_array().unwrap();
            assert_eq!(servers.len(), 1);
            assert_eq!(servers[0]["type"], "http");
            assert_eq!(servers[0]["url"], mcp.url);
            assert_eq!(
                servers[0]["headers"][0]["value"],
                format!("Bearer {}", mcp.token)
            );
            reply(&mut writer, json!({"jsonrpc":"2.0","id":new["id"],"result":{"sessionId":"created","models":{"availableModels":[{"modelId":"provider/model","name":"Model"}]},"modes":{"availableModes":[{"id":"auris"}]}}})).await;
            let mode: Value =
                serde_json::from_str(&lines.next_line().await.unwrap().unwrap()).unwrap();
            assert_eq!(mode["method"], "session/set_mode");
            assert_eq!(mode["params"]["modeId"], "auris");
            reply(
                &mut writer,
                json!({"jsonrpc":"2.0","id":mode["id"],"result":{}}),
            )
            .await;
        };
        let (session, ()) = tokio::join!(cli.initialize(root.path(), Some(&mcp)), peer);
        models(&session.unwrap()).unwrap();
        assert_eq!(cli.session, "created");
        assert!(cli.image);
    }

    #[tokio::test]
    async fn streamed_text_reasoning_and_tool_results_are_not_duplicated() {
        let (mut cli, server) = transport();
        let (bridge, _commands, events) = crate::worker::test_bridge();
        let peer = async {
            let (reader, mut writer) = tokio::io::split(server);
            let mut lines = BufReader::new(reader).lines();
            let request: Value =
                serde_json::from_str(&lines.next_line().await.unwrap().unwrap()).unwrap();
            assert_eq!(request["method"], "session/prompt");
            let mut stale = notification(
                json!({"sessionUpdate":"agent_message_chunk","content":{"type":"text","text":"Wrong session"}}),
            );
            stale["params"]["sessionId"] = json!("old");
            reply(&mut writer, stale).await;
            reply(&mut writer, notification(json!({"sessionUpdate":"agent_thought_chunk","content":{"type":"text","text":"Planning"}}))).await;
            reply(&mut writer, notification(json!({"sessionUpdate":"tool_call","toolCallId":"call","title":"auris_live_add_track","rawInput":{},"status":"pending"}))).await;
            reply(&mut writer, notification(json!({"sessionUpdate":"tool_call_update","toolCallId":"call","rawInput":{"name":"Lead","kind":"instrument"},"status":"in_progress"}))).await;
            reply(&mut writer, notification(json!({"sessionUpdate":"tool_call_update","toolCallId":"call","title":"Added lead","status":"completed","content":[{"type":"content","content":{"type":"text","text":"Done"}},{"type":"content","content":{"type":"image","data":"do not store"}}]}))).await;
            for text in ["Added", "."] {
                reply(&mut writer, notification(json!({"sessionUpdate":"agent_message_chunk","content":{"type":"text","text":text}}))).await;
            }
            reply(
                &mut writer,
                json!({"jsonrpc":"2.0","id":request["id"],"result":{"stopReason":"end_turn"}}),
            )
            .await;
        };
        let (answer, ()) = tokio::join!(
            cli.prompt(json!([{"type":"text","text":"Compose"}]), Some(&bridge)),
            peer
        );
        assert_eq!(answer.unwrap(), "Added.");
        let events: Vec<_> = events.try_iter().collect();
        assert_eq!(
            events
                .iter()
                .filter(|event| event["event"] == "call")
                .count(),
            1
        );
        assert!(
            events
                .iter()
                .any(|event| event["event"] == "call" && event["args"]["name"] == "Lead")
        );
        assert!(
            events
                .iter()
                .any(|event| event["event"] == "reasoning_delta" && event["text"] == "Planning")
        );
        assert!(events.iter().any(|event| event["event"] == "result"
            && event["tool"] == "add_track"
            && event["text"] == "Done"
            && event["ok"] == true));
    }

    /// OpenCode 1.19.1's own log line for an exhausted free tier, as it was written.
    const QUOTA_LINE: &str = r#"timestamp=2026-11-12T18:10:16.594Z level=ERROR run=825200e6 message="stream error" providerID=opencode modelID=deepseek-v4.1-flash-free session.id=session small=false agent=auris mode=primary error.error="AI_APICallError: Free usage limit reached. Free models work in OpenCode (https://opencode.ai); subscribe to OpenCode Go to keep going: https://opencode.ai/go""#;

    fn with_log(cli: &mut Cli) -> tokio::io::DuplexStream {
        let (log, server) = tokio::io::duplex(4096);
        cli.watch_log(log);
        cli.provider_grace = Duration::from_millis(200);
        server
    }

    #[test]
    fn provider_errors_are_read_from_the_main_model_stream_errors_only() {
        let (session, error) = provider_error(QUOTA_LINE).unwrap();
        assert_eq!(session, "session");
        assert!(error.starts_with("Free usage limit reached. Free models work"));
        assert!(error.ends_with("https://opencode.ai/go"));
        let title = QUOTA_LINE.replace("small=false", "small=true");
        assert_eq!(provider_error(&title), None);
        assert_eq!(
            provider_error(&QUOTA_LINE.replace("level=ERROR", "level=INFO")),
            None
        );
        assert_eq!(
            provider_error(
                r#"level=ERROR message="stream error" session.id=s error.error="say \"no\"""#
            ),
            Some(("s".into(), r#"say "no""#.into()))
        );
        assert_eq!(provider_error("not logfmt at all"), None);
    }

    /// OpenCode retries the failed request behind a silent ACP stream and never answers the
    /// prompt; the turn used to wait for the workshop's 900-second timeout.
    #[tokio::test]
    async fn a_provider_error_opencode_keeps_retrying_ends_the_turn_with_its_message() {
        let (mut cli, server) = transport();
        let mut log = with_log(&mut cli);
        let peer = async {
            let (reader, _writer) = tokio::io::split(server);
            let mut lines = BufReader::new(reader).lines();
            let request: Value =
                serde_json::from_str(&lines.next_line().await.unwrap().unwrap()).unwrap();
            assert_eq!(request["method"], "session/prompt");
            for line in [
                "timestamp=2026-11-12T18:10:16.150Z level=INFO message=process session.id=session"
                    .into(),
                QUOTA_LINE.replace("small=false", "small=true"),
                QUOTA_LINE.replace("session.id=session", "session.id=other"),
                QUOTA_LINE.into(),
            ] {
                log.write_all(format!("{line}\n").as_bytes()).await.unwrap();
            }
            // Never answer, never close: what OpenCode does while it retries.
            std::future::pending::<()>().await;
        };
        let started = tokio::time::Instant::now();
        let error = tokio::time::timeout(Duration::from_secs(10), async {
            tokio::select! {
                answer = cli.prompt(json!([{"type":"text","text":"Compose"}]), None) => answer,
                () = peer => unreachable!(),
            }
        })
        .await
        .expect("the turn must not wait for the provider to recover")
        .unwrap_err();
        assert!(error.contains("Free usage limit reached"), "{error}");
        assert!(started.elapsed() >= Duration::from_millis(200));
    }

    #[tokio::test]
    async fn a_provider_error_followed_by_progress_is_only_a_retry() {
        let (mut cli, server) = transport();
        let mut log = with_log(&mut cli);
        let peer = async {
            let (reader, mut writer) = tokio::io::split(server);
            let mut lines = BufReader::new(reader).lines();
            let request: Value =
                serde_json::from_str(&lines.next_line().await.unwrap().unwrap()).unwrap();
            log.write_all(format!("{QUOTA_LINE}\n").as_bytes())
                .await
                .unwrap();
            tokio::time::sleep(Duration::from_millis(50)).await;
            reply(&mut writer, notification(json!({"sessionUpdate":"agent_message_chunk","content":{"type":"text","text":"Recovered"}}))).await;
            // Well past the grace: the update cleared the failure.
            tokio::time::sleep(Duration::from_millis(400)).await;
            reply(
                &mut writer,
                json!({"jsonrpc":"2.0","id":request["id"],"result":{"stopReason":"end_turn"}}),
            )
            .await;
        };
        let (answer, ()) = tokio::join!(
            cli.prompt(json!([{"type":"text","text":"Compose"}]), None),
            peer
        );
        assert_eq!(answer.unwrap(), "Recovered");
    }

    /// A failure OpenCode does not retry ends the prompt as an ordinary, empty turn.
    #[tokio::test]
    async fn an_empty_turn_after_a_provider_error_reports_the_error() {
        let (mut cli, server) = transport();
        let mut log = with_log(&mut cli);
        let peer = async {
            let (reader, mut writer) = tokio::io::split(server);
            let mut lines = BufReader::new(reader).lines();
            let request: Value =
                serde_json::from_str(&lines.next_line().await.unwrap().unwrap()).unwrap();
            log.write_all(format!("{QUOTA_LINE}\n").as_bytes())
                .await
                .unwrap();
            tokio::time::sleep(Duration::from_millis(50)).await;
            reply(
                &mut writer,
                json!({"jsonrpc":"2.0","id":request["id"],"result":{"stopReason":"end_turn"}}),
            )
            .await;
        };
        let (answer, ()) = tokio::join!(
            cli.prompt(json!([{"type":"text","text":"Compose"}]), None),
            peer
        );
        assert!(answer.unwrap_err().contains("Free usage limit reached"));
    }

    #[test]
    fn version_two_stream_keeps_the_tool_name_and_complete_arguments() {
        let (bridge, _commands, events) = crate::worker::test_bridge();
        let mut turn = Turn::default();
        turn.update(&json!({"sessionUpdate":"tool_call","toolCallId":"shell-id","name":"shell","title":"Run script","status":"pending","rawInput":{"cwd":"/project"}}), Some(&bridge)).unwrap();
        assert!(!events.try_iter().any(|event| event["event"] == "call"));
        turn.update(&json!({"sessionUpdate":"tool_call_update","toolCallId":"shell-id","title":"Inspect output","status":"in_progress","rawInput":{"command":"printf proof"}}), Some(&bridge)).unwrap();
        turn.update(&json!({"sessionUpdate":"tool_call_update","toolCallId":"shell-id","status":"completed"}), Some(&bridge)).unwrap();
        let events: Vec<_> = events.try_iter().collect();
        let call = events
            .iter()
            .find(|event| event["event"] == "call")
            .unwrap();
        assert_eq!(call["tool"], "shell");
        assert_eq!(
            call["args"],
            json!({"cwd":"/project","command":"printf proof"})
        );
        assert_eq!(
            events
                .iter()
                .filter(|event| event["event"] == "result")
                .count(),
            1
        );
    }

    #[test]
    fn a_tool_outside_the_catalog_is_a_failed_call_not_the_end_of_the_turn() {
        let (bridge, _commands, events) = crate::worker::test_bridge();
        let mut turn = Turn::default();
        turn.update(&json!({"sessionUpdate":"tool_call","toolCallId":"missing","title":"webfetch","status":"pending","rawInput":{"url":"https://example.com"}}), Some(&bridge)).unwrap();
        turn.update(&json!({"sessionUpdate":"tool_call_update","toolCallId":"missing","status":"failed","content":[{"content":{"type":"text","text":"The tool is disabled"}}]}), Some(&bridge)).unwrap();
        let events: Vec<_> = events.try_iter().collect();
        assert!(
            events
                .iter()
                .any(|event| event["event"] == "call" && event["tool"] == "webfetch")
        );
        assert!(events.iter().any(|event| event["event"] == "result"
            && event["tool"] == "webfetch"
            && event["ok"] == false
            && event["text"] == "The tool is disabled"));
    }

    #[tokio::test]
    async fn native_permissions_use_the_common_gate_and_never_select_allow_always() {
        for (allowed, stale) in [(true, false), (false, false), (true, true)] {
            tokio::time::timeout(Duration::from_secs(5), async {
                let (mut cli, server) = transport();
                let (bridge, commands, events) = crate::worker::test_bridge();
                let peer = async {
                    let (reader, mut writer) = tokio::io::split(server);
                    let mut lines = BufReader::new(reader).lines();
                    let request: Value = serde_json::from_str(&lines.next_line().await.unwrap().unwrap()).unwrap();
                    reply(&mut writer, json!({"jsonrpc":"2.0","id":900,"method":"session/request_permission","params":{
                        "sessionId":if stale { "old" } else { "session" },
                        "toolCall":{"toolCallId":"edit","title":"edit","kind":"edit","rawInput":{"filepath":"lead.txt","diff":"+melody"}},
                        "options":[{"optionId":"always","kind":"allow_always"},{"optionId":"once","kind":"allow_once"},{"optionId":"reject","kind":"reject_once"}]}})).await;
                    let response: Value = serde_json::from_str(&lines.next_line().await.unwrap().unwrap()).unwrap();
                    assert_eq!(response["id"], 900);
                    assert_eq!(response["result"]["outcome"]["optionId"], if allowed && !stale {"once"} else {"reject"});
                    reply(&mut writer, json!({"jsonrpc":"2.0","id":request["id"],"result":{"stopReason":"end_turn"}})).await;
                };
                let owner = async {
                    if stale { return; }
                    loop {
                        match events.try_recv() {
                            Ok(event) if event["event"] == "permission" => {
                                assert_eq!(event["tool"], "cli_file_change");
                                assert_eq!(event["args"]["input"]["diff"], "+melody");
                                commands.send(json!({"event":"permission_result","id":event["id"],"ok":allowed}).to_string()).unwrap();
                                break;
                            }
                            Ok(_) | Err(std::sync::mpsc::TryRecvError::Empty) => tokio::task::yield_now().await,
                            Err(error) => panic!("{error}"),
                        }
                    }
                };
                let (answer, (), ()) = tokio::join!(cli.prompt(json!([]), Some(&bridge)), peer, owner);
                answer.unwrap();
                if stale { assert!(!events.try_iter().any(|event| event["event"] == "permission")); }
            }).await.unwrap();
        }
    }

    #[tokio::test]
    async fn reviewer_refuses_permissions_and_unsupported_client_requests() {
        let (mut cli, server) = transport();
        let peer = async {
            let (reader, mut writer) = tokio::io::split(server);
            let mut lines = BufReader::new(reader).lines();
            let request: Value =
                serde_json::from_str(&lines.next_line().await.unwrap().unwrap()).unwrap();
            reply(&mut writer, json!({"jsonrpc":"2.0","id":900,"method":"fs/write_text_file","params":{"sessionId":"session"}})).await;
            let response: Value =
                serde_json::from_str(&lines.next_line().await.unwrap().unwrap()).unwrap();
            assert_eq!(response["error"]["code"], -32601);
            reply(&mut writer, json!({"jsonrpc":"2.0","id":901,"method":"session/request_permission","params":{"sessionId":"session","toolCall":{"kind":"execute"},"options":[{"kind":"allow_always","optionId":"always"}]}})).await;
            let response: Value =
                serde_json::from_str(&lines.next_line().await.unwrap().unwrap()).unwrap();
            assert_eq!(response["result"]["outcome"]["outcome"], "cancelled");
            reply(
                &mut writer,
                json!({"jsonrpc":"2.0","id":request["id"],"result":{"stopReason":"max_tokens"}}),
            )
            .await;
        };
        let (answer, ()) = tokio::join!(cli.prompt(json!([]), None), peer);
        assert!(answer.unwrap_err().contains("max_tokens"));
        let mut turn = Turn::default();
        assert!(
            turn.update(&json!({"sessionUpdate":"tool_call"}), None)
                .unwrap_err()
                .contains("tool")
        );
    }

    #[tokio::test]
    async fn model_selection_uses_the_advertised_acp_interface() {
        for (session, method, key) in [
            (
                json!({"models":{"availableModels":[]}}),
                "session/set_model",
                "modelId",
            ),
            (
                json!({"configOptions":[{"id":"model","category":"model"}]}),
                "session/set_config_option",
                "value",
            ),
        ] {
            let (mut cli, server) = transport();
            let prefs = auris_session::AgentPreferences {
                model: "provider/model/high".into(),
                ..Default::default()
            };
            let peer = async {
                let (reader, mut writer) = tokio::io::split(server);
                let mut lines = BufReader::new(reader).lines();
                let request: Value =
                    serde_json::from_str(&lines.next_line().await.unwrap().unwrap()).unwrap();
                assert_eq!(request["method"], method);
                assert_eq!(request["params"][key], prefs.model);
                reply(
                    &mut writer,
                    json!({"jsonrpc":"2.0","id":request["id"],"result":{}}),
                )
                .await;
            };
            let (result, ()) = tokio::join!(cli.select_model(&prefs, &session), peer);
            result.unwrap();
        }
    }

    #[tokio::test]
    async fn stop_sends_cancellation_before_closing_the_pipe() {
        let (mut cli, server) = transport();
        let peer = async {
            let mut lines = BufReader::new(server).lines();
            let request: Value =
                serde_json::from_str(&lines.next_line().await.unwrap().unwrap()).unwrap();
            assert_eq!(request["method"], "session/cancel");
            assert_eq!(request["params"]["sessionId"], "session");
            assert!(lines.next_line().await.unwrap().is_none());
        };
        tokio::join!(cli.stop(), peer);
    }

    #[tokio::test]
    async fn acp_turn_edits_the_live_unsaved_song_and_undo_restores_it() {
        for allowed in [true, false] {
            tokio::time::timeout(Duration::from_secs(10), async {
            let (mut cli, server) = transport();
            let (bridge, commands, events) = crate::worker::test_bridge();
            let mcp = LiveMcp::start(ToolHost::new(bridge.clone())).await.unwrap();
            commands.send(json!({"say":"/compose add an instrument track"}).to_string()).unwrap();
            let peer = async {
                let (reader, mut writer) = tokio::io::split(server);
                let mut lines = BufReader::new(reader).lines();
                let prompt: Value = serde_json::from_str(&lines.next_line().await.unwrap().unwrap()).unwrap();
                assert_eq!(prompt["method"], "session/prompt");
                let text = prompt["params"]["prompt"][0]["text"].as_str().unwrap();
                assert!(text.contains("/compose"));
                assert!(!text.trim_start().starts_with('/'), "Auris input must not invoke OpenCode slash commands");
                let client = reqwest::Client::new();
                let request = |value: Value| client.post(&mcp.url).bearer_auth(&mcp.token).header("Accept", "application/json, text/event-stream").json(&value);
                let init = request(json!({"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":"2025-03-26","capabilities":{},"clientInfo":{"name":"acp-fixture","version":"1"}}})).send().await.unwrap();
                let session = init.headers().get("mcp-session-id").unwrap().to_str().unwrap().to_owned();
                request(json!({"jsonrpc":"2.0","method":"notifications/initialized"})).header("mcp-session-id", &session).send().await.unwrap().error_for_status().unwrap();
                let result = request(json!({"jsonrpc":"2.0","id":2,"method":"tools/call","params":{"name":"add_track","arguments":{"name":"OpenCode Lead","kind":"instrument"}}})).header("mcp-session-id", &session).send().await.unwrap().text().await.unwrap();
                assert_eq!(result.contains("\"isError\":true"), !allowed, "{result}");
                reply(&mut writer, notification(json!({"sessionUpdate":"agent_message_chunk","content":{"type":"text","text":"Added the track."}}))).await;
                reply(&mut writer, json!({"jsonrpc":"2.0","id":prompt["id"],"result":{"stopReason":"end_turn"}})).await;
            };
            let owner = async {
                let mut song = auris_session::Session::new(auris_session::SessionOptions::headless()).unwrap();
                let before = song.project().clone();
                let mut edits = 0;
                let mut permissions = 0;
                loop {
                    let event = match events.try_recv() {
                        Ok(event) => event,
                        Err(std::sync::mpsc::TryRecvError::Empty) => {tokio::task::yield_now().await; continue;}
                        Err(error) => panic!("{error}"),
                    };
                    match event["event"].as_str().unwrap_or_default() {
                        "permission" => {
                            permissions += 1;
                            commands.send(json!({"event":"permission_result","id":event["id"],"ok":allowed}).to_string()).unwrap();
                        }
                        "edit" => {
                            assert!(allowed);
                            edits += 1;
                            let text = song.agent_command(serde_json::from_value(event["command"].clone()).unwrap()).unwrap();
                            commands.send(json!({"event":"edit_result","ok":true,"text":text}).to_string()).unwrap();
                        }
                        "answer" => {assert_eq!(event["text"], "Added the track."); break;}
                        _ => {}
                    }
                }
                assert_eq!((permissions, edits), (1, usize::from(allowed)));
                assert_eq!(song.project().tracks.iter().any(|track| track.name == "OpenCode Lead"), allowed);
                assert!(song.path().is_none());
                if allowed {
                    assert!(song.is_dirty());
                    song.undo();
                }
                assert_eq!(song.project(), &before);
                drop(commands);
            };
            let (result, (), ()) = tokio::join!(conversation(&mut cli, &bridge, &mcp, None, false, None, "fixture"), peer, owner);
            result.unwrap();
        }).await.unwrap();
        }
    }

    #[tokio::test]
    async fn replacement_worker_replays_memory_once_and_checkpoints_display_text() {
        tokio::time::timeout(Duration::from_secs(5), async {
            let root = working_directory().unwrap();
            let path = root.path().join("memory.json");
            let mut saved = memory::Memory::default();
            saved.push("Remember the melody", "Old response");
            saved.save(&path).unwrap();
            let (bridge, commands, _events) = crate::worker::test_bridge();
            let mcp = LiveMcp::start(ToolHost::new(bridge.clone())).await.unwrap();
            let (mut cli, server) = transport();
            commands.send(json!({"say":"First request","display":"First display"}).to_string()).unwrap();
            commands.send(json!({"say":"Second request"}).to_string()).unwrap();
            let peer = async {
                let (reader, mut writer) = tokio::io::split(server);
                let mut lines = BufReader::new(reader).lines();
                for index in 0..2 {
                    let prompt: Value = serde_json::from_str(&lines.next_line().await.unwrap().unwrap()).unwrap();
                    let text = prompt["params"]["prompt"][0]["text"].as_str().unwrap();
                    assert_eq!(text.contains("Remember the melody"), index == 0);
                    let pending = memory::Memory::load(&path).unwrap();
                    assert_eq!(pending.turns.last().unwrap().user, if index == 0 { "First display" } else { "Second request" });
                    bridge.inspected_production_document(&mut json!({"revision":"fixture"})).unwrap();
                    assert_eq!(bridge.production_record(auris_session::production_record::Operation::Read).unwrap()["persistence"], "conversation");
                    reply(&mut writer, notification(json!({"sessionUpdate":"agent_message_chunk","content":{"type":"text","text":format!("Response {index}")}}))).await;
                    reply(&mut writer, json!({"jsonrpc":"2.0","id":prompt["id"],"result":{"stopReason":"end_turn"}})).await;
                }
                drop(commands);
            };
            let (result, ()) = tokio::join!(conversation(&mut cli, &bridge, &mcp, Some(path.clone()), false, None, "fixture"), peer);
            result.unwrap();
            let saved = memory::Memory::load(&path).unwrap();
            assert_eq!(saved.turns.len(), 3);
            assert_eq!(saved.turns[1].user, "First display");
            assert_eq!(saved.turns[2].answer, "Response 1");
        }).await.unwrap();
    }

    #[tokio::test]
    #[ignore = "requires an installed OpenCode CLI with a configured provider; no inference"]
    async fn installed_opencode_lists_models_and_opens_a_live_mcp_session() {
        let (bridge, _commands, _events) = crate::worker::test_bridge();
        let mcp = LiveMcp::start(ToolHost::new(bridge)).await.unwrap();
        let cwd = working_directory().unwrap();
        let prefs = auris_session::AgentPreferences::default();
        let (mut cli, session) = tokio::time::timeout(
            STARTUP_TIMEOUT,
            Cli::spawn(&prefs, cwd.path(), None, Some(&mcp), true),
        )
        .await
        .unwrap()
        .unwrap();
        models(&session).unwrap();
        cli.stop().await;
    }

    #[tokio::test]
    #[ignore = "requires an installed OpenCode CLI with a configured provider; no inference"]
    async fn installed_opencode_inherits_host_mcp_and_skills() {
        let (bridge, _commands, _events) = crate::worker::test_bridge();
        let mcp = LiveMcp::start(ToolHost::new(bridge)).await.unwrap();
        let cwd = working_directory().unwrap();
        let prefs = auris_session::AgentPreferences {
            inherit_cli_mcp: true,
            inherit_cli_skills: true,
            ..Default::default()
        };
        let (mut cli, session) = tokio::time::timeout(
            STARTUP_TIMEOUT,
            Cli::spawn(&prefs, cwd.path(), None, Some(&mcp), true),
        )
        .await
        .unwrap()
        .unwrap();
        eprintln!("OpenCode inherited session opened: id={}", cli.session);
        models(&session).unwrap();
        cli.stop().await;
    }

    #[test]
    fn host_mcp_and_skills_merge_into_opencode_configuration() {
        let temp = tempfile::tempdir().unwrap();
        let host_config = temp.path().join("opencode.json");
        std::fs::write(
            &host_config,
            json!({"mcp":{"servers":{
                "suno":{"type":"remote","url":"https://api.suno.com/mcp"},
                "auris-live":{"type":"local","command":["auris-mcp","--live"]}
            }}})
            .to_string(),
        )
        .unwrap();
        let servers = read_host_mcp_servers(Some(&host_config));
        assert_eq!(servers.len(), 1);
        assert!(servers.contains_key("suno"));

        let prefs = auris_session::AgentPreferences {
            inherit_cli_mcp: true,
            inherit_cli_skills: true,
            ..Default::default()
        };
        let v1 = configuration_with_mcp(&prefs, true, 1, &servers);
        assert_eq!(v1["permission"]["suno_*"], "ask");
        assert_eq!(v1["tools"]["suno_*"], true);
        assert_eq!(v1["permission"]["skill"], "allow");
        assert_eq!(v1["tools"]["skill"], true);

        let v2 = configuration_with_mcp(&prefs, true, 2, &servers);
        let perms = v2["permissions"].as_array().unwrap();
        assert!(
            perms
                .iter()
                .any(|p| p["action"] == "suno_*" && p["effect"] == "ask")
        );
        assert!(
            perms
                .iter()
                .any(|p| p["action"] == "skill" && p["effect"] == "allow")
        );
    }
}

#[cfg(test)]
mod evaluation;
