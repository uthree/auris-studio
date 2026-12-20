//! Launch an external coding agent — either a desktop GUI app (Codex Desktop, Claude Desktop,
//! Antigravity Desktop, OpenCode Desktop, T3 Code) or a CLI in a fresh terminal window (Codex
//! CLI, Claude Code, Antigravity CLI, OpenCode CLI) — bound to the currently open Auris Studio
//! project tab over `auris-mcp --live`.

use std::path::{Path, PathBuf};

use auris_i18n::{Key, Language};
use auris_session::external_mcp::{
    McpRegistration, claude_code_live_allowed_tools, codex_live_approval_config_args,
    default_antigravity_cli_settings_path, ensure_mcp_registered,
    ensure_opencode_live_permissions_at, resolve_antigravity_server_name,
    resolve_codex_server_name, resolve_opencode_server_name,
    write_antigravity_live_session_settings,
};
#[cfg(test)]
use auris_session::external_mcp::{
    ensure_mcp_registered_at, resolve_antigravity_mcp_config_path,
    resolve_opencode_mcp_config_path, resolve_t3_code_mcp_config_path,
    resolve_windows_claude_config_path,
};
use auris_session::{ExternalAgentApp, ReasoningEffort};
use gpui::{ClipboardItem, Context};

use crate::app::AurisApp;

/// Configured executable path overrides from `Settings → Agent`.
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct ConfiguredCliPaths<'a> {
    pub(crate) codex: &'a str,
    pub(crate) claude: &'a str,
    pub(crate) antigravity: &'a str,
    pub(crate) opencode: &'a str,
    pub(crate) t3: &'a str,
}

/// Snapshot of the open Auris Studio tab handed off to an external coding agent.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct ExternalAgentContext {
    /// Live bridge tab ID (`tab-<entity_id>`) used as the `window` argument in MCP calls.
    pub(crate) window_id: String,
    /// Human-readable project/tab title.
    pub(crate) title: String,
    /// Saved `.auris` file path on disk, if the project has been saved.
    pub(crate) project_path: Option<PathBuf>,
    /// Workspace directory to open in the external agent (the project folder when saved, or a
    /// persistent `live-workspace` folder under Auris's config dir when unsaved).
    pub(crate) workspace_dir: PathBuf,
    /// User's current UI language so the starter prompt matches their language.
    pub(crate) language: Language,
    /// Currently selected track name, if any.
    pub(crate) selected_track_name: Option<String>,
    /// Current playhead position in 1-based song bars.
    pub(crate) playhead_bar: f64,
    /// Total tracks in the open project.
    pub(crate) track_count: usize,
}

/// Pure, testable launch plan produced for one external coding agent (GUI or CLI).
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum LaunchPlan {
    /// Open a custom URI scheme (`codex://...`, `claude://...`, `antigravity://...`, or
    /// `opencode://...`).
    OpenUrl {
        /// Deep-link URL to hand to the OS.
        url: String,
        /// Handoff prompt copied to clipboard as a backup.
        clipboard_prompt: String,
    },
    /// Open a project and start a new thread in T3 Code via its bundled `t3` CLI
    /// (`t3 project add` → `t3 app` → `t3 thread start --generate-title <dir> -`).
    LaunchT3Code {
        /// Path to the `t3` CLI launcher (`t3.cmd` / `t3.exe` / `t3`).
        program: PathBuf,
        /// Workspace directory to register and open as a T3 Code project.
        workspace_dir: PathBuf,
        /// Clean project title used when registering a new T3 Code project.
        project_title: String,
        /// Handoff prompt fed via stdin to `t3 thread start` and copied to clipboard as backup.
        clipboard_prompt: String,
    },
    /// Open a fresh OS terminal window in `workspace_dir` and start an interactive CLI session
    /// with the handoff prompt pre-supplied.
    SpawnTerminal {
        /// Stable filename slug (`codex`, `claude`, `antigravity`).
        slug: &'static str,
        /// CLI executable path.
        program: PathBuf,
        /// Arguments placed before the initial interactive prompt argument.
        args_before_prompt: Vec<String>,
        /// Working directory for the terminal session.
        workspace_dir: PathBuf,
        /// Handoff prompt passed to the CLI and copied to clipboard as backup.
        clipboard_prompt: String,
    },
}

/// Builds the starter handoff prompt telling the external agent which open Auris Studio tab to
/// inspect and edit via `auris-live`.
pub(crate) fn handoff_prompt(ctx: &ExternalAgentContext) -> String {
    let location = ctx
        .project_path
        .as_ref()
        .map(|path| path.display().to_string());
    match ctx.language {
        Language::Japanese => {
            let mut lines = vec![format!(
                "Auris Studio で開いているプロジェクト「{}」（タブ ID: {}）を auris-live MCP（auris-mcp --live）経由で一緒に編集してください。",
                ctx.title, ctx.window_id
            )];
            if let Some(path) = location {
                lines.push(format!("プロジェクトパス: {path}"));
            } else {
                lines.push("状態: 未保存プロジェクト".into());
            }
            let mut detail = format!(
                "トラック数: {} / 再生位置: {:.2} 小節目",
                ctx.track_count, ctx.playhead_bar
            );
            if let Some(track) = &ctx.selected_track_name {
                detail.push_str(&format!(" / 選択中トラック: {track}"));
            }
            lines.push(detail);
            lines.push(format!(
                "まず live_context と inspect_project に window: \"{}\" を渡して現在の状態を確認してください。",
                ctx.window_id
            ));
            lines.join("\n")
        }
        Language::English => {
            let mut lines = vec![format!(
                "Collaborate with me on the currently open Auris Studio project \"{}\" (tab ID: {}) using the auris-live MCP server (`auris-mcp --live`).",
                ctx.title, ctx.window_id
            )];
            if let Some(path) = location {
                lines.push(format!("Project path: {path}"));
            } else {
                lines.push("Status: unsaved project".into());
            }
            let mut detail = format!(
                "Tracks: {} | Playhead: bar {:.2}",
                ctx.track_count, ctx.playhead_bar
            );
            if let Some(track) = &ctx.selected_track_name {
                detail.push_str(&format!(" | Selected track: {track}"));
            }
            lines.push(detail);
            lines.push(format!(
                "Start by calling live_context and inspect_project with window: \"{}\" to inspect the current arrangement.",
                ctx.window_id
            ));
            lines.join("\n")
        }
    }
}

/// Effort choices exposed for each embedded/external CLI coding agent.
///
/// OpenCode has no standalone `--effort` flag (effort is baked into `provider/model#variant`),
/// so it returns an empty slice and keeps the CLI's configured default.
pub(crate) fn cli_effort_choices(app: ExternalAgentApp) -> &'static [ReasoningEffort] {
    match app {
        ExternalAgentApp::AntigravityCli => &[
            ReasoningEffort::Default,
            ReasoningEffort::None,
            ReasoningEffort::Low,
            ReasoningEffort::Medium,
            ReasoningEffort::High,
            ReasoningEffort::Xhigh,
            ReasoningEffort::Max,
        ],
        ExternalAgentApp::ClaudeCodeCli => &[
            ReasoningEffort::Default,
            ReasoningEffort::Low,
            ReasoningEffort::Medium,
            ReasoningEffort::High,
            ReasoningEffort::Xhigh,
            ReasoningEffort::Max,
        ],
        ExternalAgentApp::CodexCli => &[
            ReasoningEffort::Default,
            ReasoningEffort::None,
            ReasoningEffort::Minimal,
            ReasoningEffort::Low,
            ReasoningEffort::Medium,
            ReasoningEffort::High,
            ReasoningEffort::Xhigh,
        ],
        _ => &[],
    }
}

/// Maps a saved `ReasoningEffort` to the nearest level supported by `app`.
pub(crate) fn effective_cli_effort(
    app: ExternalAgentApp,
    effort: ReasoningEffort,
) -> ReasoningEffort {
    match app {
        ExternalAgentApp::AntigravityCli => match effort {
            ReasoningEffort::Minimal => ReasoningEffort::Low,
            other => other,
        },
        ExternalAgentApp::ClaudeCodeCli => match effort {
            ReasoningEffort::None | ReasoningEffort::Minimal => ReasoningEffort::Low,
            other => other,
        },
        ExternalAgentApp::CodexCli => match effort {
            ReasoningEffort::Max => ReasoningEffort::Xhigh,
            other => other,
        },
        _ => ReasoningEffort::Default,
    }
}

/// Returns the CLI flags that request `effort` for `app`, or empty when `Default` / unsupported.
pub(crate) fn cli_effort_args(app: ExternalAgentApp, effort: ReasoningEffort) -> Vec<String> {
    let effective = effective_cli_effort(app, effort);
    if effective == ReasoningEffort::Default {
        return Vec::new();
    }
    let level = effective.as_str();
    match app {
        ExternalAgentApp::AntigravityCli | ExternalAgentApp::ClaudeCodeCli => {
            vec!["--effort".into(), level.into()]
        }
        ExternalAgentApp::CodexCli => {
            vec!["-c".into(), format!("model_reasoning_effort=\"{level}\"")]
        }
        _ => Vec::new(),
    }
}

/// Builds the launch plan for `app` targeting `ctx`.
pub(crate) fn build_launch_plan(
    app: ExternalAgentApp,
    ctx: &ExternalAgentContext,
    paths: ConfiguredCliPaths<'_>,
    claude_mcp_config: Option<&Path>,
    antigravity_settings: Option<&Path>,
    codex_server_name: Option<&str>,
    effort: ReasoningEffort,
) -> Result<LaunchPlan, String> {
    let prompt = handoff_prompt(ctx);
    match app {
        ExternalAgentApp::CodexDesktop => {
            let url = format!("codex://new?prompt={}", encode_query_component(&prompt));
            Ok(LaunchPlan::OpenUrl {
                url,
                clipboard_prompt: prompt,
            })
        }
        ExternalAgentApp::ClaudeDesktop => {
            let url = if ctx.project_path.is_some() {
                format!(
                    "claude://code/new?q={}&folder={}",
                    encode_query_component(&prompt),
                    encode_query_component(&ctx.workspace_dir.to_string_lossy())
                )
            } else {
                format!(
                    "claude://claude.ai/new?q={}",
                    encode_query_component(&prompt)
                )
            };
            Ok(LaunchPlan::OpenUrl {
                url,
                clipboard_prompt: prompt,
            })
        }
        ExternalAgentApp::AntigravityDesktop => {
            let url = format!(
                "antigravity://open?prompt={}",
                encode_query_component(&prompt)
            );
            Ok(LaunchPlan::OpenUrl {
                url,
                clipboard_prompt: prompt,
            })
        }
        ExternalAgentApp::OpenCodeDesktop => {
            let url = format!(
                "opencode://open-project?directory={}",
                encode_query_component(&ctx.workspace_dir.to_string_lossy())
            );
            Ok(LaunchPlan::OpenUrl {
                url,
                clipboard_prompt: prompt,
            })
        }
        ExternalAgentApp::T3Code => {
            let program = find_t3_cli(paths.t3)?;
            let project_title = sanitize_t3_project_title(&ctx.title);
            Ok(LaunchPlan::LaunchT3Code {
                program,
                workspace_dir: ctx.workspace_dir.clone(),
                project_title,
                clipboard_prompt: prompt,
            })
        }
        ExternalAgentApp::CodexCli => {
            let program = find_codex_launcher(paths.codex)?;
            let server_name = codex_server_name.unwrap_or("auris-live");
            let mut args_before_prompt = codex_live_approval_config_args(server_name);
            args_before_prompt.extend(cli_effort_args(app, effort));
            Ok(LaunchPlan::SpawnTerminal {
                slug: "codex",
                program,
                args_before_prompt,
                workspace_dir: ctx.workspace_dir.clone(),
                clipboard_prompt: prompt,
            })
        }
        ExternalAgentApp::ClaudeCodeCli => {
            let program = find_claude_cli(paths.claude)?;
            let mut args_before_prompt = Vec::new();
            if let Some(mcp_cfg) = claude_mcp_config {
                args_before_prompt.push("--mcp-config".into());
                args_before_prompt.push(mcp_cfg.to_string_lossy().into_owned());
            }
            args_before_prompt.extend(cli_effort_args(app, effort));
            let allowed = claude_code_live_allowed_tools("auris-live");
            if !allowed.is_empty() {
                args_before_prompt.push("--allowedTools".into());
                args_before_prompt.push(allowed.join(","));
                // `--allowedTools` is variadic in Claude Code; terminate option parsing with `--`
                // so the trailing starter prompt is never consumed as another tool name.
                args_before_prompt.push("--".into());
            }
            Ok(LaunchPlan::SpawnTerminal {
                slug: "claude",
                program,
                args_before_prompt,
                workspace_dir: ctx.workspace_dir.clone(),
                clipboard_prompt: prompt,
            })
        }
        ExternalAgentApp::AntigravityCli => {
            let program = find_antigravity_cli(paths.antigravity)?;
            let mut args_before_prompt = Vec::new();
            if let Some(settings_path) = antigravity_settings {
                args_before_prompt.push("--settings".into());
                args_before_prompt.push(settings_path.to_string_lossy().into_owned());
            }
            args_before_prompt.extend(cli_effort_args(app, effort));
            args_before_prompt.push("-i".into());
            Ok(LaunchPlan::SpawnTerminal {
                slug: "antigravity",
                program,
                args_before_prompt,
                workspace_dir: ctx.workspace_dir.clone(),
                clipboard_prompt: prompt,
            })
        }
        ExternalAgentApp::OpenCodeCli => {
            let program = find_opencode_cli(paths.opencode)?;
            Ok(LaunchPlan::SpawnTerminal {
                slug: "opencode",
                program,
                args_before_prompt: vec!["--prompt".into()],
                workspace_dir: ctx.workspace_dir.clone(),
                clipboard_prompt: prompt,
            })
        }
    }
}

/// Non-interactive CLI launch specification for one autonomous AI Workshop candidate subagent.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct WorkshopSubagentPlan {
    /// Executable path for the chosen CLI agent.
    pub(crate) program: PathBuf,
    /// Full argument list including the trailing prompt (passed directly to `PtySession`).
    pub(crate) args: Vec<String>,
}

/// Per-CLI MCP and reasoning options shared when constructing a CLI subagent invocation.
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct CliLaunchOptions<'a> {
    /// Path to Claude Code's MCP config file, when launching Claude Code.
    pub(crate) claude_mcp_config: Option<&'a Path>,
    /// Path to Antigravity's session-scoped live settings file, when launching Antigravity.
    pub(crate) antigravity_settings: Option<&'a Path>,
    /// Codex MCP server name (`auris-live`), when launching Codex.
    pub(crate) codex_server_name: Option<&'a str>,
    /// Requested composer reasoning effort (`Default` keeps the CLI's own default).
    pub(crate) effort: ReasoningEffort,
}

/// Builds a non-interactive, single-task CLI invocation for an autonomous AI Workshop candidate
/// subagent pinned to `target_id` (`workshop-c<id>`).
///
/// Unlike [`build_launch_plan`] (which launches interactive TUI sessions for human chat), every
/// supported CLI here runs in its documented non-interactive mode so that:
/// - Interactive workspace/folder trust dialogs never stall parallel candidates.
/// - Reversible `auris-live` MCP tools stay auto-approved while irreversible tools stay gated.
/// - Each candidate receives its isolated `AURIS_LIVE_DEFAULT_WINDOW` routing (including Codex's
///   explicit MCP `env` override and Antigravity's `--no-server` isolation).
/// - Each process exits cleanly on completion so the workshop automatically saves and renders the
///   finished candidate.
pub(crate) fn build_workshop_subagent_plan(
    app: ExternalAgentApp,
    paths: ConfiguredCliPaths<'_>,
    options: CliLaunchOptions<'_>,
    target_id: &str,
    prompt: String,
) -> Result<WorkshopSubagentPlan, String> {
    let program = match app {
        ExternalAgentApp::AntigravityCli => find_antigravity_cli(paths.antigravity)?,
        ExternalAgentApp::ClaudeCodeCli => find_claude_cli(paths.claude)?,
        ExternalAgentApp::CodexCli => find_codex_launcher(paths.codex)?,
        ExternalAgentApp::OpenCodeCli => find_opencode_cli(paths.opencode)?,
        other => return Err(format!("{} is not a CLI agent", other.display_name())),
    };
    let args = build_workshop_subagent_args(
        app,
        options.claude_mcp_config,
        options.antigravity_settings,
        options.codex_server_name,
        options.effort,
        target_id,
        prompt,
    )?;
    Ok(WorkshopSubagentPlan { program, args })
}

/// Pure argument builder for [`build_workshop_subagent_plan`] (separated for deterministic testing).
pub(crate) fn build_workshop_subagent_args(
    app: ExternalAgentApp,
    claude_mcp_config: Option<&Path>,
    antigravity_settings: Option<&Path>,
    codex_server_name: Option<&str>,
    effort: ReasoningEffort,
    target_id: &str,
    prompt: String,
) -> Result<Vec<String>, String> {
    match app {
        ExternalAgentApp::AntigravityCli => {
            let mut args = vec!["--no-server".to_string()];
            if let Some(settings_path) = antigravity_settings {
                args.push("--settings".into());
                args.push(settings_path.to_string_lossy().into_owned());
            }
            args.extend(cli_effort_args(app, effort));
            args.push("-p".into());
            args.push(prompt);
            Ok(args)
        }
        ExternalAgentApp::ClaudeCodeCli => {
            let mut args = vec!["-p".to_string(), "--no-session-persistence".to_string()];
            if let Some(mcp_cfg) = claude_mcp_config {
                args.push("--mcp-config".into());
                args.push(mcp_cfg.to_string_lossy().into_owned());
            }
            args.extend(cli_effort_args(app, effort));
            let allowed = claude_code_live_allowed_tools("auris-live");
            if !allowed.is_empty() {
                args.push("--allowedTools".into());
                args.push(allowed.join(","));
                // `--allowedTools` is variadic in Claude Code; terminate option parsing with `--`.
                args.push("--".into());
            }
            args.push(prompt);
            Ok(args)
        }
        ExternalAgentApp::CodexCli => {
            let server_name = codex_server_name.unwrap_or("auris-live");
            let quoted_target = target_id.replace('\\', "\\\\").replace('"', "\\\"");
            let mut args = vec![
                "exec".to_string(),
                "--skip-git-repo-check".to_string(),
                "--ephemeral".to_string(),
                "--color".to_string(),
                "always".to_string(),
                "-c".to_string(),
                format!(
                    "mcp_servers.{server_name}.env.AURIS_LIVE_DEFAULT_WINDOW=\"{quoted_target}\""
                ),
            ];
            args.extend(codex_live_approval_config_args(server_name));
            args.extend(cli_effort_args(app, effort));
            args.push(prompt);
            Ok(args)
        }
        ExternalAgentApp::OpenCodeCli => {
            Ok(vec!["run".to_string(), "--archived".to_string(), prompt])
        }
        other => Err(format!("{} is not a CLI agent", other.display_name())),
    }
}

/// Renders a PowerShell launcher script that reads the UTF-8 handoff prompt file and launches
/// `program` interactively inside `workspace_dir`.
pub(crate) fn render_powershell_script(
    workspace_dir: &Path,
    prompt_file: &Path,
    program: &Path,
    args_before_prompt: &[String],
) -> String {
    let ps_quote = |s: &str| format!("'{}'", s.replace('\'', "''"));
    let mut call_args = String::new();
    for arg in args_before_prompt {
        call_args.push(' ');
        call_args.push_str(&ps_quote(arg));
    }
    format!(
        "[Console]::InputEncoding = [System.Text.UTF8Encoding]::new($false)\r\n\
         [Console]::OutputEncoding = [System.Text.UTF8Encoding]::new($false)\r\n\
         Set-Location -LiteralPath {}\r\n\
         $prompt = [System.IO.File]::ReadAllText({}, [System.Text.UTF8Encoding]::new($false))\r\n\
         & {}{} $prompt\r\n",
        ps_quote(&workspace_dir.to_string_lossy()),
        ps_quote(&prompt_file.to_string_lossy()),
        ps_quote(&program.to_string_lossy()),
        call_args,
    )
}

/// Renders a POSIX shell launcher script (`.command` on macOS, `.sh` on Linux) that reads the
/// UTF-8 handoff prompt file and replaces the shell with `program` inside `workspace_dir`.
pub(crate) fn render_posix_script(
    workspace_dir: &Path,
    prompt_file: &Path,
    program: &Path,
    args_before_prompt: &[String],
) -> String {
    let sh_quote = |s: &str| format!("'{}'", s.replace('\'', "'\\''"));
    let mut call_args = String::new();
    for arg in args_before_prompt {
        call_args.push(' ');
        call_args.push_str(&sh_quote(arg));
    }
    format!(
        "#!/bin/sh\n\
         cd {} || exit 1\n\
         prompt=\"$(cat {})\"\n\
         exec {}{} \"$prompt\"\n",
        sh_quote(&workspace_dir.to_string_lossy()),
        sh_quote(&prompt_file.to_string_lossy()),
        sh_quote(&program.to_string_lossy()),
        call_args,
    )
}

/// Writes the UTF-8 handoff prompt file and platform launcher script under `launch_dir`, returning
/// the path to the generated script.
pub(crate) fn prepare_cli_launcher_files(
    launch_dir: &Path,
    slug: &str,
    workspace_dir: &Path,
    program: &Path,
    args_before_prompt: &[String],
    prompt: &str,
) -> Result<PathBuf, String> {
    std::fs::create_dir_all(launch_dir)
        .map_err(|error| format!("Could not create {}: {error}", launch_dir.display()))?;
    let prompt_file = launch_dir.join(format!("prompt-{slug}.txt"));
    write_atomic(&prompt_file, prompt.as_bytes())?;

    if cfg!(windows) {
        let script_path = launch_dir.join(format!("launch-{slug}.ps1"));
        let script =
            render_powershell_script(workspace_dir, &prompt_file, program, args_before_prompt);
        // UTF-8 with BOM ensures Windows PowerShell 5.1 parses non-ASCII paths cleanly.
        let mut bytes = vec![0xEF, 0xBB, 0xBF];
        bytes.extend_from_slice(script.as_bytes());
        write_atomic(&script_path, &bytes)?;
        Ok(script_path)
    } else {
        let ext = if cfg!(target_os = "macos") {
            "command"
        } else {
            "sh"
        };
        let script_path = launch_dir.join(format!("launch-{slug}.{ext}"));
        let script = render_posix_script(workspace_dir, &prompt_file, program, args_before_prompt);
        write_atomic(&script_path, script.as_bytes())?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let _ = std::fs::set_permissions(&script_path, std::fs::Permissions::from_mode(0o700));
        }
        Ok(script_path)
    }
}

fn spawn_terminal_script(workspace_dir: &Path, script_path: &Path) -> Result<(), String> {
    if cfg!(windows) {
        let shell = find_on_path("pwsh.exe")
            .or_else(|| find_on_path("powershell.exe"))
            .unwrap_or_else(|| PathBuf::from("powershell.exe"));
        if let Some(wt) = find_on_path("wt.exe") {
            let mut cmd = std::process::Command::new(&wt);
            cmd.arg("-d")
                .arg(workspace_dir)
                .arg(&shell)
                .arg("-NoExit")
                .arg("-ExecutionPolicy")
                .arg("Bypass")
                .arg("-File")
                .arg(script_path)
                .env_remove("ELECTRON_RUN_AS_NODE")
                .stdin(std::process::Stdio::null())
                .stdout(std::process::Stdio::null())
                .stderr(std::process::Stdio::null());
            return cmd
                .spawn()
                .map(|_| ())
                .map_err(|error| format!("{} ({error})", wt.display()));
        }
        let mut cmd = std::process::Command::new(&shell);
        cmd.arg("-NoExit")
            .arg("-ExecutionPolicy")
            .arg("Bypass")
            .arg("-File")
            .arg(script_path)
            .env_remove("ELECTRON_RUN_AS_NODE")
            .current_dir(workspace_dir);
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            const CREATE_NEW_CONSOLE: u32 = 0x0000_0010;
            cmd.creation_flags(CREATE_NEW_CONSOLE);
        }
        return cmd
            .spawn()
            .map(|_| ())
            .map_err(|error| format!("{} ({error})", shell.display()));
    }

    if cfg!(target_os = "macos") {
        return std::process::Command::new("open")
            .arg("-a")
            .arg("Terminal")
            .arg(script_path)
            .stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .spawn()
            .map(|_| ())
            .map_err(|error| format!("open -a Terminal ({error})"));
    }

    for (term, flag) in [
        ("x-terminal-emulator", "-e"),
        ("gnome-terminal", "--"),
        ("konsole", "-e"),
        ("alacritty", "-e"),
        ("kitty", "--"),
        ("xterm", "-e"),
    ] {
        if let Some(bin) = find_on_path(term) {
            return std::process::Command::new(&bin)
                .arg(flag)
                .arg(script_path)
                .current_dir(workspace_dir)
                .stdin(std::process::Stdio::null())
                .stdout(std::process::Stdio::null())
                .stderr(std::process::Stdio::null())
                .spawn()
                .map(|_| ())
                .map_err(|error| format!("{} ({error})", bin.display()));
        }
    }
    Err("Could not find a terminal emulator to launch the external CLI".into())
}

fn find_on_path(bin_name: &str) -> Option<PathBuf> {
    let paths = std::env::var_os("PATH")?;
    for dir in std::env::split_paths(&paths) {
        let candidate = dir.join(bin_name);
        if candidate.is_file() {
            return Some(candidate);
        }
    }
    None
}

pub(crate) fn find_codex_launcher(configured: &str) -> Result<PathBuf, String> {
    let configured = configured.trim();
    if !configured.is_empty() {
        let path = PathBuf::from(configured);
        if path.is_file() {
            return Ok(path);
        }
        return Err(format!(
            "Configured Codex path '{}' does not exist",
            path.display()
        ));
    }
    let bin_name = if cfg!(windows) { "codex.exe" } else { "codex" };
    if let Some(found) = find_on_path(bin_name) {
        return Ok(found);
    }
    if cfg!(windows)
        && let Some(local) = std::env::var_os("LOCALAPPDATA")
    {
        let candidate = PathBuf::from(local)
            .join("Programs")
            .join("OpenAI")
            .join("Codex")
            .join("bin")
            .join("codex.exe");
        if candidate.is_file() {
            return Ok(candidate);
        }
    }
    if cfg!(target_os = "macos") {
        for candidate in [
            PathBuf::from("/opt/homebrew/bin/codex"),
            PathBuf::from("/usr/local/bin/codex"),
        ] {
            if candidate.is_file() {
                return Ok(candidate);
            }
        }
    }
    Err(
        "Could not find `codex` CLI. Install Codex or set the Codex path in Settings → Agent."
            .into(),
    )
}

pub(crate) fn find_claude_cli(configured: &str) -> Result<PathBuf, String> {
    let configured = configured.trim();
    if !configured.is_empty() {
        let path = PathBuf::from(configured);
        if path.is_file() {
            return Ok(path);
        }
        return Err(format!(
            "Configured Claude Code path '{}' does not exist",
            path.display()
        ));
    }
    let bin_name = if cfg!(windows) {
        "claude.exe"
    } else {
        "claude"
    };
    if let Some(found) = find_on_path(bin_name) {
        return Ok(found);
    }
    if let Some(home) = user_home_dir() {
        let candidate = home.join(".local").join("bin").join(bin_name);
        if candidate.is_file() {
            return Ok(candidate);
        }
    }
    if cfg!(target_os = "macos") {
        for candidate in [
            PathBuf::from("/opt/homebrew/bin/claude"),
            PathBuf::from("/usr/local/bin/claude"),
        ] {
            if candidate.is_file() {
                return Ok(candidate);
            }
        }
    }
    Err("Could not find `claude` CLI. Install Claude Code or set the Claude path in Settings → Agent.".into())
}

pub(crate) fn find_antigravity_cli(configured: &str) -> Result<PathBuf, String> {
    let configured = configured.trim();
    if !configured.is_empty() {
        let path = PathBuf::from(configured);
        if path.is_file() {
            return Ok(path);
        }
        return Err(format!(
            "Configured Antigravity CLI path '{}' does not exist",
            path.display()
        ));
    }
    let bin_name = if cfg!(windows) { "agy.exe" } else { "agy" };
    if let Some(found) = find_on_path(bin_name) {
        return Ok(found);
    }
    if cfg!(windows)
        && let Some(local) = std::env::var_os("LOCALAPPDATA")
    {
        let candidate = PathBuf::from(local).join("agy").join("bin").join("agy.exe");
        if candidate.is_file() {
            return Ok(candidate);
        }
    }
    if let Some(home) = user_home_dir() {
        let candidate = home.join(".local").join("bin").join(bin_name);
        if candidate.is_file() {
            return Ok(candidate);
        }
    }
    if cfg!(target_os = "macos") {
        for candidate in [
            PathBuf::from("/opt/homebrew/bin/agy"),
            PathBuf::from("/usr/local/bin/agy"),
        ] {
            if candidate.is_file() {
                return Ok(candidate);
            }
        }
    }
    Err("Could not find `agy` CLI. Install Antigravity CLI or set the Antigravity path in Settings → Agent.".into())
}

pub(crate) fn find_opencode_cli(configured: &str) -> Result<PathBuf, String> {
    let configured = configured.trim();
    if !configured.is_empty() {
        let path = PathBuf::from(configured);
        if path.is_file() {
            return Ok(path);
        }
        return Err(format!(
            "Configured OpenCode CLI path '{}' does not exist",
            path.display()
        ));
    }
    let bin_name = if cfg!(windows) {
        "opencode.exe"
    } else {
        "opencode"
    };
    if let Some(found) = find_on_path(bin_name) {
        return Ok(found);
    }
    if cfg!(windows)
        && let Some(local) = std::env::var_os("LOCALAPPDATA")
    {
        let desktop_cli = PathBuf::from(local)
            .join("Programs")
            .join("ai.opencode.desktop")
            .join("opencode-cli.exe");
        if desktop_cli.is_file() {
            return Ok(desktop_cli);
        }
    }
    if let Some(home) = user_home_dir() {
        for candidate in [
            home.join(".opencode").join("bin").join(bin_name),
            home.join(".local").join("bin").join(bin_name),
        ] {
            if candidate.is_file() {
                return Ok(candidate);
            }
        }
    }
    if cfg!(target_os = "macos") {
        for candidate in [
            PathBuf::from("/opt/homebrew/bin/opencode"),
            PathBuf::from("/usr/local/bin/opencode"),
        ] {
            if candidate.is_file() {
                return Ok(candidate);
            }
        }
    }
    Err("Could not find `opencode` CLI. Install OpenCode or set the OpenCode path in Settings → Agent.".into())
}

fn find_t3_cli(configured: &str) -> Result<PathBuf, String> {
    let configured = configured.trim();
    if !configured.is_empty() {
        let path = PathBuf::from(configured);
        if path.is_file() {
            return Ok(path);
        }
        return Err(format!(
            "Configured T3 Code CLI path '{}' does not exist",
            path.display()
        ));
    }
    if let Some(env_cli) = std::env::var_os("T3CODE_CLI_PATH") {
        let candidate = PathBuf::from(env_cli);
        if candidate.is_file() {
            return Ok(candidate);
        }
    }
    let bin_names: &[&str] = if cfg!(windows) {
        &["t3.cmd", "t3.exe"]
    } else {
        &["t3"]
    };
    for bin_name in bin_names {
        if let Some(found) = find_on_path(bin_name) {
            return Ok(found);
        }
    }
    if let Some(t3_home) = std::env::var_os("T3CODE_HOME")
        .filter(|value| !value.is_empty())
        .map(PathBuf::from)
    {
        for bin_name in bin_names {
            let candidate = t3_home.join("bin").join(bin_name);
            if candidate.is_file() {
                return Ok(candidate);
            }
        }
    }
    if let Some(home) = user_home_dir() {
        for bin_name in bin_names {
            let candidate = home.join(".t3").join("bin").join(bin_name);
            if candidate.is_file() {
                return Ok(candidate);
            }
        }
    }
    Err(
        "Could not find `t3` CLI. Install T3 Code and open it once to install the `t3` command."
            .into(),
    )
}

/// Strips the `" — Auris Studio"` window suffix and shell-hostile characters from a window title
/// before passing it to `t3 project add --title`.
fn sanitize_t3_project_title(window_title: &str) -> String {
    let stripped = window_title
        .trim()
        .strip_suffix("— Auris Studio")
        .unwrap_or(window_title)
        .trim();
    stripped
        .chars()
        .filter(|c| !c.is_control() && !matches!(c, '"' | '&' | '|' | '<' | '>' | '^' | '%'))
        .collect::<String>()
        .trim()
        .to_string()
}

fn configure_hidden_command(cmd: &mut std::process::Command) {
    cmd.stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        cmd.creation_flags(CREATE_NO_WINDOW);
    }
}

/// Runs `t3 project add` → `t3 app` → `t3 thread start --generate-title <dir> -` on a background
/// thread so Auris Studio's UI never blocks while T3 Code boots or starts the thread.
fn spawn_t3_code_thread(
    program: PathBuf,
    workspace_dir: PathBuf,
    project_title: String,
    prompt: String,
) -> Result<(), String> {
    std::thread::Builder::new()
        .name("auris-t3-launch".into())
        .spawn(move || {
            use std::io::Write;

            // 1. Register the project directory if T3 Code does not know it yet (idempotent).
            let mut add = std::process::Command::new(&program);
            add.arg("project").arg("add");
            if !project_title.is_empty() {
                add.arg("--title").arg(&project_title);
            }
            add.arg(&workspace_dir);
            configure_hidden_command(&mut add);
            let _ = add.output();

            // 2. Open / focus the project in the T3 Code desktop app (starts T3 Code if closed).
            let mut app = std::process::Command::new(&program);
            app.arg("app").arg(&workspace_dir);
            configure_hidden_command(&mut app);
            if let Err(error) = app.output() {
                log::warn!("T3 Code `t3 app` failed: {error}");
            }

            // 3. Start a new thread with the UTF-8 handoff prompt delivered via stdin (`-`).
            // Retry briefly in case T3 Code's local server is still cold-starting.
            let mut last_error = String::new();
            for attempt in 0..8 {
                let mut start = std::process::Command::new(&program);
                start
                    .arg("thread")
                    .arg("start")
                    .arg("--generate-title")
                    .arg(&workspace_dir)
                    .arg("-");
                configure_hidden_command(&mut start);
                start.stdin(std::process::Stdio::piped());
                match start.spawn() {
                    Ok(mut child) => {
                        if let Some(mut stdin) = child.stdin.take() {
                            let _ = stdin.write_all(prompt.as_bytes());
                        }
                        match child.wait_with_output() {
                            Ok(output) if output.status.success() => return,
                            Ok(output) => {
                                last_error =
                                    String::from_utf8_lossy(&output.stderr).trim().to_string();
                            }
                            Err(error) => last_error = error.to_string(),
                        }
                    }
                    Err(error) => last_error = error.to_string(),
                }
                if attempt < 7 {
                    std::thread::sleep(std::time::Duration::from_millis(600));
                }
            }
            if !last_error.is_empty() {
                log::warn!("T3 Code `t3 thread start` failed: {last_error}");
            }
        })
        .map(|_| ())
        .map_err(|error| format!("Could not start T3 Code launcher thread ({error})"))
}

fn user_home_dir() -> Option<PathBuf> {
    if cfg!(windows) {
        std::env::var_os("USERPROFILE")
            .or_else(|| std::env::var_os("HOME"))
            .map(PathBuf::from)
    } else {
        std::env::var_os("HOME").map(PathBuf::from)
    }
}

#[cfg(test)]
fn toml_basic_string(raw: &str) -> String {
    raw.replace('\\', "\\\\").replace('"', "\\\"")
}

/// RFC 3986 percent-encoding (`%20` for spaces rather than `+`), compatible with both
/// `URLSearchParams` and `decodeURIComponent` deep-link handlers.
fn encode_query_component(input: &str) -> String {
    let mut out = String::with_capacity(input.len() * 2);
    for &byte in input.as_bytes() {
        let unreserved = byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_' | b'.' | b'~');
        if unreserved {
            out.push(byte as char);
        } else {
            out.push_str(&format!("%{byte:02X}"));
        }
    }
    out
}

fn write_atomic(path: &Path, bytes: &[u8]) -> Result<(), String> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)
            .map_err(|error| format!("Could not create {}: {error}", parent.display()))?;
    }
    let tmp = path.with_extension(format!("tmp.{}", std::process::id()));
    std::fs::write(&tmp, bytes)
        .map_err(|error| format!("Could not write {}: {error}", tmp.display()))?;
    match std::fs::rename(&tmp, path) {
        Ok(()) => Ok(()),
        Err(error) if path.exists() => {
            let _ = std::fs::remove_file(path);
            std::fs::rename(&tmp, path).map_err(|_| {
                let _ = std::fs::remove_file(&tmp);
                format!("Could not replace {}: {error}", path.display())
            })
        }
        Err(error) => {
            let _ = std::fs::remove_file(&tmp);
            Err(format!("Could not write {}: {error}", path.display()))
        }
    }
}

impl AurisApp {
    /// Captures the live-bridge context snapshot of this open tab for handing off to an external
    /// coding agent.
    pub(crate) fn external_agent_context(&self, cx: &Context<Self>) -> ExternalAgentContext {
        let project_path = self.session.path().map(Path::to_path_buf);
        let workspace_dir = project_path
            .as_deref()
            .and_then(Path::parent)
            .map(Path::to_path_buf)
            .unwrap_or_else(|| auris_session::config_dir().join("live-workspace"));
        let project = self.session.project();
        let playhead = self.playhead_ticks();
        let playhead_bar = crate::live_bridge::tick_to_bar(&project.signatures, playhead);
        let selected_track_name = self.selected_track.and_then(|id| {
            project
                .tracks
                .iter()
                .find(|track| track.id == id)
                .map(|track| track.name.clone())
        });
        ExternalAgentContext {
            window_id: crate::live_bridge::window_id_string(cx.entity_id()),
            title: self.window_title(),
            project_path,
            workspace_dir,
            language: self.language(),
            selected_track_name,
            playhead_bar,
            track_count: project.tracks.len(),
        }
    }

    /// Opens the requested external coding agent (GUI desktop app or CLI terminal window) in a
    /// new thread bound to this open Auris Studio tab over `auris-mcp --live`.
    pub(crate) fn open_in_external_agent(&mut self, app: ExternalAgentApp, cx: &mut Context<Self>) {
        let ctx = self.external_agent_context(cx);
        if let Err(error) = std::fs::create_dir_all(&ctx.workspace_dir) {
            log::warn!(
                "Could not prepare live workspace directory {}: {error}",
                ctx.workspace_dir.display()
            );
        }

        let (mcp_config_path, mcp_status) = match ensure_mcp_registered(app) {
            Ok((path, status)) => (Some(path), Some(status)),
            Err(error) => {
                log::warn!(
                    "Could not auto-register auris-live MCP for {}: {error}",
                    app.display_name()
                );
                (None, None)
            }
        };

        let launch_dir = auris_session::config_dir().join("live-workspace");
        let antigravity_settings = if app == ExternalAgentApp::AntigravityCli {
            let server_name = resolve_antigravity_server_name(mcp_config_path.as_deref());
            let existing = default_antigravity_cli_settings_path();
            match write_antigravity_live_session_settings(
                &launch_dir,
                existing.as_deref(),
                &server_name,
            ) {
                Ok(path) => Some(path),
                Err(error) => {
                    log::warn!("Could not write Antigravity CLI session settings: {error}");
                    None
                }
            }
        } else {
            None
        };

        if matches!(
            app,
            ExternalAgentApp::OpenCodeDesktop | ExternalAgentApp::OpenCodeCli
        ) && let Some(path) = mcp_config_path.as_deref()
        {
            let server_name = resolve_opencode_server_name(Some(path));
            if let Err(error) = ensure_opencode_live_permissions_at(path, &server_name) {
                log::warn!("Could not update OpenCode live permissions: {error}");
            }
        }

        let codex_server = (app == ExternalAgentApp::CodexCli)
            .then(|| resolve_codex_server_name(mcp_config_path.as_deref()));

        let paths = ConfiguredCliPaths {
            codex: &self.settings.agent.codex_path,
            claude: &self.settings.agent.claude_path,
            antigravity: &self.settings.agent.antigravity_path,
            opencode: &self.settings.agent.opencode_path,
            t3: "",
        };
        let claude_cfg = (app == ExternalAgentApp::ClaudeCodeCli)
            .then_some(mcp_config_path.as_deref())
            .flatten();
        let plan = match build_launch_plan(
            app,
            &ctx,
            paths,
            claude_cfg,
            antigravity_settings.as_deref(),
            codex_server.as_deref(),
            self.settings.agent.effort,
        ) {
            Ok(plan) => plan,
            Err(error) => {
                self.set_failed_status(
                    self.t(Key::ExternalAgentOpenFailed)
                        .replace("{app}", app.display_name())
                        .replace("{error}", &error),
                );
                cx.notify();
                return;
            }
        };

        let launch_result: Result<(), String> = match plan {
            LaunchPlan::OpenUrl {
                url,
                clipboard_prompt,
            } => {
                cx.write_to_clipboard(ClipboardItem::new_string(clipboard_prompt));
                cx.open_url(&url);
                Ok(())
            }
            LaunchPlan::LaunchT3Code {
                program,
                workspace_dir,
                project_title,
                clipboard_prompt,
            } => {
                cx.write_to_clipboard(ClipboardItem::new_string(clipboard_prompt.clone()));
                spawn_t3_code_thread(program, workspace_dir, project_title, clipboard_prompt)
            }
            LaunchPlan::SpawnTerminal {
                slug,
                program,
                args_before_prompt,
                workspace_dir,
                clipboard_prompt,
            } => {
                cx.write_to_clipboard(ClipboardItem::new_string(clipboard_prompt.clone()));
                prepare_cli_launcher_files(
                    &launch_dir,
                    slug,
                    &workspace_dir,
                    &program,
                    &args_before_prompt,
                    &clipboard_prompt,
                )
                .and_then(|script| spawn_terminal_script(&workspace_dir, &script))
            }
        };

        match launch_result {
            Ok(()) => {
                let key = if matches!(
                    mcp_status,
                    Some(McpRegistration::Registered | McpRegistration::Updated)
                ) {
                    Key::ExternalAgentOpenedMcpAdded
                } else {
                    Key::ExternalAgentOpened
                };
                self.set_status(self.t(key).replace("{app}", app.display_name()));
            }
            Err(error) => {
                self.set_failed_status(
                    self.t(Key::ExternalAgentOpenFailed)
                        .replace("{app}", app.display_name())
                        .replace("{error}", &error),
                );
            }
        }
        cx.notify();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_ctx(saved: bool, language: Language) -> ExternalAgentContext {
        ExternalAgentContext {
            window_id: "tab-42".into(),
            title: "Midnight Express".into(),
            project_path: saved.then(|| PathBuf::from("/songs/Midnight/Midnight.auris")),
            workspace_dir: PathBuf::from("/songs/Midnight"),
            language,
            selected_track_name: Some("Lead Synth".into()),
            playhead_bar: 5.0,
            track_count: 4,
        }
    }

    #[test]
    fn handoff_prompt_names_window_id_and_matches_language() {
        let ja = handoff_prompt(&sample_ctx(true, Language::Japanese));
        assert!(ja.contains("tab-42"));
        assert!(ja.contains("auris-live"));
        assert!(ja.contains("Midnight Express"));
        assert!(ja.contains("Lead Synth"));

        let en = handoff_prompt(&sample_ctx(false, Language::English));
        assert!(en.contains("tab-42"));
        assert!(en.contains("unsaved project"));
        assert!(en.contains("inspect_project"));
    }

    #[test]
    fn launch_plans_build_expected_deep_links_for_desktop_apps() {
        let saved = sample_ctx(true, Language::English);
        let empty = ConfiguredCliPaths::default();
        let codex = build_launch_plan(
            ExternalAgentApp::CodexDesktop,
            &saved,
            empty,
            None,
            None,
            None,
            ReasoningEffort::Default,
        )
        .unwrap();
        let LaunchPlan::OpenUrl { url, .. } = codex else {
            panic!("expected OpenUrl for Codex Desktop");
        };
        assert!(url.starts_with("codex://new?prompt="));
        assert!(url.contains("tab-42"));
        assert!(!url.contains('+'), "spaces should use %20, not +: {url}");

        let claude_saved = build_launch_plan(
            ExternalAgentApp::ClaudeDesktop,
            &saved,
            empty,
            None,
            None,
            None,
            ReasoningEffort::Default,
        )
        .unwrap();
        let LaunchPlan::OpenUrl { url, .. } = claude_saved else {
            panic!("expected OpenUrl for Claude Desktop");
        };
        assert!(url.starts_with("claude://code/new?q="));
        assert!(url.contains("&folder="));
        assert!(url.contains("tab-42"));

        let unsaved = sample_ctx(false, Language::English);
        let claude_unsaved = build_launch_plan(
            ExternalAgentApp::ClaudeDesktop,
            &unsaved,
            empty,
            None,
            None,
            None,
            ReasoningEffort::Default,
        )
        .unwrap();
        let LaunchPlan::OpenUrl { url, .. } = claude_unsaved else {
            panic!("expected OpenUrl for Claude Desktop");
        };
        assert!(url.starts_with("claude://claude.ai/new?q="));
        assert!(!url.contains("&folder="));

        let agy = build_launch_plan(
            ExternalAgentApp::AntigravityDesktop,
            &saved,
            empty,
            None,
            None,
            None,
            ReasoningEffort::Default,
        )
        .unwrap();
        let LaunchPlan::OpenUrl { url, .. } = agy else {
            panic!("expected OpenUrl for Antigravity Desktop");
        };
        assert!(url.starts_with("antigravity://open?prompt="));
        assert!(url.contains("tab-42"));
        assert!(!url.contains('+'), "spaces should use %20, not +: {url}");
        assert!(url.contains("%20"));

        let opencode = build_launch_plan(
            ExternalAgentApp::OpenCodeDesktop,
            &saved,
            empty,
            None,
            None,
            None,
            ReasoningEffort::Default,
        )
        .unwrap();
        let LaunchPlan::OpenUrl {
            url,
            clipboard_prompt,
        } = opencode
        else {
            panic!("expected OpenUrl for OpenCode Desktop");
        };
        assert!(url.starts_with("opencode://open-project?directory="));
        assert!(url.contains("%2Fsongs%2FMidnight"));
        assert!(clipboard_prompt.contains("tab-42"));
    }

    #[test]
    fn launch_plans_for_all_four_clis_use_configured_binaries() {
        let dir = tempfile::tempdir().unwrap();
        let fake_codex = dir.path().join("codex.exe");
        let fake_claude = dir.path().join("claude.exe");
        let fake_agy = dir.path().join("agy.exe");
        let fake_opencode = dir.path().join("opencode.exe");
        let fake_t3 = dir.path().join("t3.cmd");
        let claude_mcp = dir.path().join("claude-mcp.json");
        std::fs::write(&fake_codex, b"").unwrap();
        std::fs::write(&fake_claude, b"").unwrap();
        std::fs::write(&fake_agy, b"").unwrap();
        std::fs::write(&fake_opencode, b"").unwrap();
        std::fs::write(&fake_t3, b"").unwrap();

        let codex_s = fake_codex.to_string_lossy().into_owned();
        let claude_s = fake_claude.to_string_lossy().into_owned();
        let agy_s = fake_agy.to_string_lossy().into_owned();
        let opencode_s = fake_opencode.to_string_lossy().into_owned();
        let t3_s = fake_t3.to_string_lossy().into_owned();
        let paths = ConfiguredCliPaths {
            codex: &codex_s,
            claude: &claude_s,
            antigravity: &agy_s,
            opencode: &opencode_s,
            t3: &t3_s,
        };
        let ctx = sample_ctx(true, Language::Japanese);

        // Codex CLI
        let codex_cli = build_launch_plan(
            ExternalAgentApp::CodexCli,
            &ctx,
            paths,
            None,
            None,
            Some("auris-live"),
            ReasoningEffort::High,
        )
        .unwrap();
        let LaunchPlan::SpawnTerminal {
            slug,
            program,
            args_before_prompt,
            ..
        } = codex_cli
        else {
            panic!("expected SpawnTerminal for Codex CLI");
        };
        assert_eq!(slug, "codex");
        assert_eq!(program, fake_codex);
        assert_eq!(args_before_prompt[0], "-c");
        assert_eq!(
            args_before_prompt[1],
            "mcp_servers.auris-live.default_tools_approval_mode=\"approve\""
        );
        assert!(args_before_prompt.contains(
            &"mcp_servers.auris-live.tools.live_project.approval_mode=\"prompt\"".to_string()
        ));
        assert!(
            args_before_prompt
                .windows(2)
                .any(|w| w == ["-c", "model_reasoning_effort=\"high\""])
        );

        // Claude Code CLI
        let claude_cli = build_launch_plan(
            ExternalAgentApp::ClaudeCodeCli,
            &ctx,
            paths,
            Some(&claude_mcp),
            None,
            None,
            ReasoningEffort::Xhigh,
        )
        .unwrap();
        let LaunchPlan::SpawnTerminal {
            slug,
            program,
            args_before_prompt,
            ..
        } = claude_cli
        else {
            panic!("expected SpawnTerminal for Claude Code CLI");
        };
        assert_eq!(slug, "claude");
        assert_eq!(program, fake_claude);
        assert_eq!(args_before_prompt[0], "--mcp-config");
        assert_eq!(args_before_prompt[1], claude_mcp.to_string_lossy().as_ref());
        assert_eq!(args_before_prompt[2], "--effort");
        assert_eq!(args_before_prompt[3], "xhigh");
        assert_eq!(args_before_prompt[4], "--allowedTools");
        assert!(args_before_prompt[5].contains("mcp__auris-live__edit_notes"));
        assert!(!args_before_prompt[5].contains("mcp__auris-live__live_project"));
        assert!(!args_before_prompt[5].contains("mcp__auris-live__render"));
        assert_eq!(args_before_prompt[6], "--");

        // Antigravity CLI
        let agy_settings = dir.path().join("settings-antigravity.json");
        let agy_cli = build_launch_plan(
            ExternalAgentApp::AntigravityCli,
            &ctx,
            paths,
            None,
            Some(&agy_settings),
            None,
            ReasoningEffort::Max,
        )
        .unwrap();
        let LaunchPlan::SpawnTerminal {
            slug,
            program,
            args_before_prompt,
            ..
        } = agy_cli
        else {
            panic!("expected SpawnTerminal for Antigravity CLI");
        };
        assert_eq!(slug, "antigravity");
        assert_eq!(program, fake_agy);
        assert_eq!(
            args_before_prompt,
            vec![
                "--settings",
                agy_settings.to_string_lossy().as_ref(),
                "--effort",
                "max",
                "-i"
            ]
        );

        // OpenCode CLI (ignores standalone effort; keeps CLI default)
        let opencode_cli = build_launch_plan(
            ExternalAgentApp::OpenCodeCli,
            &ctx,
            paths,
            None,
            None,
            None,
            ReasoningEffort::High,
        )
        .unwrap();
        let LaunchPlan::SpawnTerminal {
            slug,
            program,
            args_before_prompt,
            ..
        } = opencode_cli
        else {
            panic!("expected SpawnTerminal for OpenCode CLI");
        };
        assert_eq!(slug, "opencode");
        assert_eq!(program, fake_opencode);
        assert_eq!(args_before_prompt, vec!["--prompt"]);

        // T3 Code
        let mut t3_ctx = ctx.clone();
        t3_ctx.title = "Midnight Express — Auris Studio".into();
        let t3 = build_launch_plan(
            ExternalAgentApp::T3Code,
            &t3_ctx,
            paths,
            None,
            None,
            None,
            ReasoningEffort::Default,
        )
        .unwrap();
        let LaunchPlan::LaunchT3Code {
            program,
            workspace_dir,
            project_title,
            clipboard_prompt,
        } = t3
        else {
            panic!("expected LaunchT3Code for T3 Code");
        };
        assert_eq!(program, fake_t3);
        assert_eq!(workspace_dir, t3_ctx.workspace_dir);
        assert_eq!(project_title, "Midnight Express");
        assert!(clipboard_prompt.contains("tab-42"));
    }

    #[test]
    fn terminal_launcher_scripts_quote_paths_and_preserve_utf8_prompt() {
        let dir = tempfile::tempdir().unwrap();
        let ws = PathBuf::from(r"C:\Users\o'neil\My Song");
        let prompt_file = dir.path().join("prompt-claude.txt");
        let prog = PathBuf::from(r"C:\bin\claude.exe");
        let args = vec!["--mcp-config".into(), r"C:\cfg\claude-mcp.json".into()];

        let ps = render_powershell_script(&ws, &prompt_file, &prog, &args);
        assert!(ps.contains("Set-Location -LiteralPath 'C:\\Users\\o''neil\\My Song'"));
        assert!(ps.contains("--mcp-config"));
        assert!(ps.contains("$prompt"));

        let sh = render_posix_script(
            Path::new("/tmp/o'neil/My Song"),
            &prompt_file,
            Path::new("/usr/local/bin/agy"),
            &["-i".into()],
        );
        assert!(sh.starts_with("#!/bin/sh\n"));
        assert!(sh.contains("cd '/tmp/o'\\''neil/My Song'"));
        assert!(sh.contains("exec '/usr/local/bin/agy' '-i' \"$prompt\""));

        let prepared = prepare_cli_launcher_files(
            dir.path(),
            "codex",
            dir.path(),
            &prog,
            &args,
            "日本語プロンプト tab-42",
        )
        .unwrap();
        assert!(prepared.is_file());
        let saved_prompt = std::fs::read_to_string(dir.path().join("prompt-codex.txt")).unwrap();
        assert_eq!(saved_prompt, "日本語プロンプト tab-42");
    }

    #[test]
    fn mcp_registration_preserves_existing_codex_claude_and_antigravity_configs() {
        let dir = tempfile::tempdir().unwrap();

        // Codex TOML (shared by CodexDesktop and CodexCli).
        let codex_cfg = dir.path().join("config.toml");
        std::fs::write(&codex_cfg, "model = \"gpt-6.3-astra\"\n").unwrap();
        assert_eq!(
            ensure_mcp_registered_at(
                ExternalAgentApp::CodexCli,
                &codex_cfg,
                r"C:\bin\auris-mcp.exe"
            )
            .unwrap(),
            McpRegistration::Registered
        );
        let text = std::fs::read_to_string(&codex_cfg).unwrap();
        assert!(text.contains("model = \"gpt-6.3-astra\""));
        assert!(text.contains("[mcp_servers.auris-live]"));
        assert!(text.contains(r#"command = "C:\\bin\\auris-mcp.exe""#));
        assert!(text.contains(r#"args = ["--live"]"#));
        assert_eq!(
            ensure_mcp_registered_at(
                ExternalAgentApp::CodexDesktop,
                &codex_cfg,
                r"C:\bin\auris-mcp.exe"
            )
            .unwrap(),
            McpRegistration::AlreadyConfigured
        );

        // Claude Code CLI dedicated MCP config file.
        let claude_cli_cfg = dir.path().join("claude-mcp.json");
        assert_eq!(
            ensure_mcp_registered_at(
                ExternalAgentApp::ClaudeCodeCli,
                &claude_cli_cfg,
                "/usr/local/bin/auris-mcp"
            )
            .unwrap(),
            McpRegistration::Registered
        );
        assert_eq!(
            ensure_mcp_registered_at(
                ExternalAgentApp::ClaudeCodeCli,
                &claude_cli_cfg,
                "/usr/local/bin/auris-mcp"
            )
            .unwrap(),
            McpRegistration::AlreadyConfigured
        );

        // Claude Desktop / Antigravity JSON: preserves existing servers and upserts auris-live.
        for app in [
            ExternalAgentApp::ClaudeDesktop,
            ExternalAgentApp::AntigravityDesktop,
            ExternalAgentApp::AntigravityCli,
        ] {
            let json_cfg = dir.path().join(format!("{}.json", app.display_name()));
            std::fs::write(
                &json_cfg,
                r#"{"mcpServers":{"other":{"command":"other-mcp","args":[]}}}"#,
            )
            .unwrap();
            assert_eq!(
                ensure_mcp_registered_at(app, &json_cfg, "/usr/local/bin/auris-mcp").unwrap(),
                McpRegistration::Registered
            );
            let parsed: serde_json::Value =
                serde_json::from_str(&std::fs::read_to_string(&json_cfg).unwrap()).unwrap();
            assert_eq!(parsed["mcpServers"]["other"]["command"], "other-mcp");
            assert_eq!(
                parsed["mcpServers"]["auris-live"]["command"],
                "/usr/local/bin/auris-mcp"
            );
            assert_eq!(
                parsed["mcpServers"]["auris-live"]["args"],
                serde_json::json!(["--live"])
            );
            assert_eq!(
                ensure_mcp_registered_at(app, &json_cfg, "/usr/local/bin/auris-mcp").unwrap(),
                McpRegistration::AlreadyConfigured
            );
        }

        // OpenCode JSON (shared by OpenCodeDesktop and OpenCodeCli): v2 `mcp.servers` schema.
        let opencode_cfg = dir.path().join("opencode.json");
        std::fs::write(
            &opencode_cfg,
            r#"{"theme":"dark","mcp":{"servers":{"other":{"type":"local","command":["other-mcp"]}}}}"#,
        )
        .unwrap();
        assert_eq!(
            ensure_mcp_registered_at(
                ExternalAgentApp::OpenCodeDesktop,
                &opencode_cfg,
                r"C:\bin\auris-mcp.exe"
            )
            .unwrap(),
            McpRegistration::Registered
        );
        let parsed: serde_json::Value =
            serde_json::from_str(&std::fs::read_to_string(&opencode_cfg).unwrap()).unwrap();
        assert_eq!(parsed["theme"], "dark");
        assert_eq!(parsed["mcp"]["servers"]["other"]["type"], "local");
        assert_eq!(
            parsed["mcp"]["servers"]["auris-live"],
            serde_json::json!({
                "type": "local",
                "command": [r"C:\bin\auris-mcp.exe", "--live"]
            })
        );
        assert_eq!(
            ensure_mcp_registered_at(
                ExternalAgentApp::OpenCodeCli,
                &opencode_cfg,
                r"C:\bin\auris-mcp.exe"
            )
            .unwrap(),
            McpRegistration::AlreadyConfigured
        );

        // OpenCode legacy v1 entry directly under `mcp` is detected without duplicating.
        let opencode_v1 = dir.path().join("opencode-v1.json");
        std::fs::write(
            &opencode_v1,
            r#"{"mcp":{"auris-live":{"type":"local","command":["auris-mcp","--live"]}}}"#,
        )
        .unwrap();
        assert_eq!(
            ensure_mcp_registered_at(
                ExternalAgentApp::OpenCodeCli,
                &opencode_v1,
                "/usr/local/bin/auris-mcp"
            )
            .unwrap(),
            McpRegistration::AlreadyConfigured
        );
    }

    #[test]
    fn opencode_mcp_config_path_honors_xdg_config_home() {
        let home = Path::new("/users/alice");
        assert_eq!(
            resolve_opencode_mcp_config_path(None, home),
            home.join(".config").join("opencode").join("opencode.json")
        );
        let xdg = Path::new("/custom/config");
        assert_eq!(
            resolve_opencode_mcp_config_path(Some(xdg), home),
            xdg.join("opencode").join("opencode.json")
        );
    }

    #[test]
    fn t3_code_mcp_registration_and_path_resolution() {
        let home = Path::new("/users/alice");
        assert_eq!(
            resolve_t3_code_mcp_config_path(None, home),
            home.join(".t3").join("userdata").join("settings.json")
        );
        let custom = Path::new("/custom/t3");
        assert_eq!(
            resolve_t3_code_mcp_config_path(Some(custom), home),
            custom.join("userdata").join("settings.json")
        );

        let dir = tempfile::tempdir().unwrap();
        let cfg = dir.path().join("settings.json");
        std::fs::write(
            &cfg,
            r#"{"favorites":[],"mcpServers":{"miloa":{"enabled":true,"transport":{"type":"http","url":"https://mcp.miloa.io/","headers":[]}}}}"#,
        )
        .unwrap();
        assert_eq!(
            ensure_mcp_registered_at(ExternalAgentApp::T3Code, &cfg, r"C:\bin\auris-mcp.exe")
                .unwrap(),
            McpRegistration::Registered
        );
        let parsed: serde_json::Value =
            serde_json::from_str(&std::fs::read_to_string(&cfg).unwrap()).unwrap();
        assert!(parsed["favorites"].is_array());
        assert_eq!(parsed["mcpServers"]["miloa"]["transport"]["type"], "http");
        assert_eq!(
            parsed["mcpServers"]["auris-live"],
            serde_json::json!({
                "enabled": true,
                "transport": {
                    "type": "stdio",
                    "command": r"C:\bin\auris-mcp.exe",
                    "args": ["--live"],
                    "env": []
                }
            })
        );
        assert_eq!(
            ensure_mcp_registered_at(ExternalAgentApp::T3Code, &cfg, r"C:\bin\auris-mcp.exe")
                .unwrap(),
            McpRegistration::AlreadyConfigured
        );
    }

    #[test]
    fn mcp_registration_auto_repairs_broken_and_stale_auris_mcp_paths_but_keeps_custom_wrappers() {
        let dir = tempfile::tempdir().unwrap();
        let old_dir = dir.path().join("old-build");
        let new_dir = dir.path().join("new-build");
        std::fs::create_dir_all(&old_dir).unwrap();
        std::fs::create_dir_all(&new_dir).unwrap();

        let bin_name = if cfg!(windows) {
            "auris-mcp.exe"
        } else {
            "auris-mcp"
        };
        let old_mcp = old_dir.join(bin_name);
        let new_mcp = new_dir.join(bin_name);
        let custom_wrapper = dir.path().join("my-auris-wrapper.sh");
        let broken_mcp = dir.path().join("deleted-worktree").join(bin_name);
        std::fs::write(&old_mcp, b"").unwrap();
        std::fs::write(&new_mcp, b"").unwrap();
        std::fs::write(&custom_wrapper, b"").unwrap();

        let old_s = old_mcp.to_string_lossy().into_owned();
        let new_s = new_mcp.to_string_lossy().into_owned();
        let broken_s = broken_mcp.to_string_lossy().into_owned();
        let custom_s = custom_wrapper.to_string_lossy().into_owned();

        // 1. Codex TOML: repairs broken path and tracks newer auris-mcp build while preserving
        //    other sections, comments, and args.
        let codex_cfg = dir.path().join("codex.toml");
        std::fs::write(
            &codex_cfg,
            format!(
                "# keep comment\nmodel = \"gpt-6.3-astra\"\n\n[mcp_servers.auris-live]\ncommand = \"{}\"\nargs = [\"--live\"]\n\n[mcp_servers.other]\ncommand = \"other\"\n",
                toml_basic_string(&broken_s)
            ),
        )
        .unwrap();
        assert_eq!(
            ensure_mcp_registered_at(ExternalAgentApp::CodexDesktop, &codex_cfg, &old_s).unwrap(),
            McpRegistration::Updated
        );
        let text = std::fs::read_to_string(&codex_cfg).unwrap();
        assert!(text.contains("# keep comment"));
        assert!(text.contains(&format!("command = \"{}\"", toml_basic_string(&old_s))));
        assert!(text.contains("[mcp_servers.other]"));

        // Switching from old existing auris-mcp build to new existing auris-mcp build updates.
        assert_eq!(
            ensure_mcp_registered_at(ExternalAgentApp::CodexDesktop, &codex_cfg, &new_s).unwrap(),
            McpRegistration::Updated
        );
        assert_eq!(
            ensure_mcp_registered_at(ExternalAgentApp::CodexDesktop, &codex_cfg, &new_s).unwrap(),
            McpRegistration::AlreadyConfigured
        );

        // User-supplied existing custom wrapper is left untouched.
        std::fs::write(
            &codex_cfg,
            format!(
                "[mcp_servers.auris-live]\ncommand = \"{}\"\nargs = [\"--live\"]\n",
                toml_basic_string(&custom_s)
            ),
        )
        .unwrap();
        assert_eq!(
            ensure_mcp_registered_at(ExternalAgentApp::CodexDesktop, &codex_cfg, &new_s).unwrap(),
            McpRegistration::AlreadyConfigured
        );

        // 2. Claude Desktop / Antigravity JSON: repairs broken path and preserves custom `env`.
        let claude_cfg = dir.path().join("claude.json");
        std::fs::write(
            &claude_cfg,
            serde_json::to_string_pretty(&serde_json::json!({
                "preferences": { "theme": "dark" },
                "mcpServers": {
                    "auris-live": {
                        "command": broken_s,
                        "args": ["--live"],
                        "env": { "RUST_LOG": "info" }
                    }
                }
            }))
            .unwrap(),
        )
        .unwrap();
        assert_eq!(
            ensure_mcp_registered_at(ExternalAgentApp::ClaudeDesktop, &claude_cfg, &new_s).unwrap(),
            McpRegistration::Updated
        );
        let parsed: serde_json::Value =
            serde_json::from_str(&std::fs::read_to_string(&claude_cfg).unwrap()).unwrap();
        assert_eq!(parsed["preferences"]["theme"], "dark");
        assert_eq!(parsed["mcpServers"]["auris-live"]["command"], new_s);
        assert_eq!(
            parsed["mcpServers"]["auris-live"]["env"]["RUST_LOG"],
            "info"
        );

        // 3. OpenCode JSON (v2 and legacy v1): repairs command[0] while keeping args.
        let opencode_v2 = dir.path().join("opencode-v2.json");
        std::fs::write(
            &opencode_v2,
            serde_json::to_string_pretty(&serde_json::json!({
                "mcp": {
                    "servers": {
                        "auris-live": {
                            "type": "local",
                            "command": [old_s, "--live"]
                        }
                    }
                }
            }))
            .unwrap(),
        )
        .unwrap();
        assert_eq!(
            ensure_mcp_registered_at(ExternalAgentApp::OpenCodeDesktop, &opencode_v2, &new_s)
                .unwrap(),
            McpRegistration::Updated
        );
        let parsed: serde_json::Value =
            serde_json::from_str(&std::fs::read_to_string(&opencode_v2).unwrap()).unwrap();
        assert_eq!(
            parsed["mcp"]["servers"]["auris-live"]["command"],
            serde_json::json!([new_s, "--live"])
        );

        let opencode_v1 = dir.path().join("opencode-v1-stale.json");
        std::fs::write(
            &opencode_v1,
            serde_json::to_string_pretty(&serde_json::json!({
                "mcp": {
                    "auris-live": {
                        "type": "local",
                        "command": [broken_s, "--live"]
                    }
                }
            }))
            .unwrap(),
        )
        .unwrap();
        assert_eq!(
            ensure_mcp_registered_at(ExternalAgentApp::OpenCodeCli, &opencode_v1, &new_s).unwrap(),
            McpRegistration::Updated
        );
        let parsed: serde_json::Value =
            serde_json::from_str(&std::fs::read_to_string(&opencode_v1).unwrap()).unwrap();
        assert_eq!(
            parsed["mcp"]["auris-live"]["command"],
            serde_json::json!([new_s, "--live"])
        );

        // 4. T3 Code settings.json: repairs transport.command while keeping enabled/args/env.
        let t3_cfg = dir.path().join("t3-settings.json");
        std::fs::write(
            &t3_cfg,
            serde_json::to_string_pretty(&serde_json::json!({
                "mcpServers": {
                    "auris-live": {
                        "enabled": true,
                        "transport": {
                            "type": "stdio",
                            "command": broken_s,
                            "args": ["--live"],
                            "env": [{"key": "FOO", "value": "bar"}]
                        }
                    }
                }
            }))
            .unwrap(),
        )
        .unwrap();
        assert_eq!(
            ensure_mcp_registered_at(ExternalAgentApp::T3Code, &t3_cfg, &new_s).unwrap(),
            McpRegistration::Updated
        );
        let parsed: serde_json::Value =
            serde_json::from_str(&std::fs::read_to_string(&t3_cfg).unwrap()).unwrap();
        assert_eq!(
            parsed["mcpServers"]["auris-live"]["transport"]["command"],
            new_s
        );
        assert_eq!(
            parsed["mcpServers"]["auris-live"]["transport"]["env"][0]["key"],
            "FOO"
        );
    }

    #[test]
    fn windows_claude_config_path_prefers_msix_migrated_then_packages_then_roaming() {
        let dir = tempfile::tempdir().unwrap();
        let local = dir.path().join("Local");
        let roaming = dir.path().join("Roaming");
        std::fs::create_dir_all(&local).unwrap();
        std::fs::create_dir_all(&roaming).unwrap();

        // 1. Classic fallback when no MSIX directories exist.
        assert_eq!(
            resolve_windows_claude_config_path(Some(&local), Some(&roaming)),
            Some(roaming.join("Claude").join("claude_desktop_config.json"))
        );

        // 2. Unmigrated MSIX Packages layout.
        let pkg_claude = local
            .join("Packages")
            .join("Claude_pzs8sxrjxfjjc")
            .join("LocalCache")
            .join("Roaming")
            .join("Claude");
        std::fs::create_dir_all(&pkg_claude).unwrap();
        assert_eq!(
            resolve_windows_claude_config_path(Some(&local), Some(&roaming)),
            Some(pkg_claude.join("claude_desktop_config.json"))
        );

        // 3. When the MSIX package carries a `.user-data-left.*` marker and no Claude-Data exists
        // yet, skip the abandoned package directory and fall back cleanly.
        std::fs::write(pkg_claude.join(".user-data-left.claude_pzs8sxrjxfjjc"), b"").unwrap();
        assert_eq!(
            resolve_windows_claude_config_path(Some(&local), Some(&roaming)),
            Some(roaming.join("Claude").join("claude_desktop_config.json"))
        );

        // 4. Modern MSIX migrated `Claude-Data\claude_*` takes priority over everything else.
        let migrated = local.join("Claude-Data").join("claude_pzs8sxrjxfjjc");
        std::fs::create_dir_all(&migrated).unwrap();
        let migrated_cfg = migrated.join("claude_desktop_config.json");
        std::fs::write(&migrated_cfg, b"{}").unwrap();
        assert_eq!(
            resolve_windows_claude_config_path(Some(&local), Some(&roaming)),
            Some(migrated_cfg)
        );
    }

    #[test]
    fn antigravity_mcp_config_path_prefers_v2_config_dir() {
        let dir = tempfile::tempdir().unwrap();
        let home = dir.path();

        // Fresh install defaults to Antigravity 2.x `~/.gemini/config/mcp_config.json`.
        assert_eq!(
            resolve_antigravity_mcp_config_path(home),
            home.join(".gemini").join("config").join("mcp_config.json")
        );

        // Legacy 1.x path is used only when `~/.gemini/config` does not exist.
        let legacy = home
            .join(".gemini")
            .join("antigravity")
            .join("mcp_config.json");
        std::fs::create_dir_all(legacy.parent().unwrap()).unwrap();
        std::fs::write(&legacy, b"{}").unwrap();
        assert_eq!(resolve_antigravity_mcp_config_path(home), legacy);

        // Once `~/.gemini/config` exists, v2 always takes precedence over legacy.
        std::fs::create_dir_all(home.join(".gemini").join("config")).unwrap();
        assert_eq!(
            resolve_antigravity_mcp_config_path(home),
            home.join(".gemini").join("config").join("mcp_config.json")
        );
    }

    #[gpui::test]
    fn external_agent_context_matches_live_bridge_window_id(cx: &mut gpui::TestAppContext) {
        let (app, cx_win) = crate::harness::open(cx);
        let dir = tempfile::tempdir().unwrap();
        let endpoint_file = dir.path().join("live-bridge-ext.json");
        let _endpoint = cx_win
            .update(|_, cx| crate::live_bridge::install_at(endpoint_file.clone(), cx).unwrap());

        let ext_ctx = app.update(cx, |view, cx| view.external_agent_context(cx));
        let client = auris_agent::live_bridge::BridgeClient::with_endpoint_file(endpoint_file);
        let (tx, rx) = std::sync::mpsc::channel();
        let handle = std::thread::spawn(move || {
            let _ = tx.send(client.call(auris_agent::live_bridge::BridgeRequest::ListWindows));
        });
        let listed = loop {
            cx.update(crate::live_bridge::poll);
            if let Ok(result) = rx.try_recv() {
                break result.unwrap();
            }
            std::thread::sleep(std::time::Duration::from_millis(10));
        };
        handle.join().unwrap();
        let auris_agent::live_bridge::BridgePayload::Windows { windows } = listed else {
            panic!("expected Windows payload");
        };
        assert_eq!(windows.len(), 1);
        assert_eq!(ext_ctx.window_id, windows[0].window_id);
        assert_eq!(ext_ctx.track_count, windows[0].track_count);

        cx.update(crate::live_bridge::shutdown);
    }

    #[test]
    fn workshop_subagent_args_use_non_interactive_isolated_flags_for_all_four_clis() {
        let agy = build_workshop_subagent_args(
            ExternalAgentApp::AntigravityCli,
            None,
            Some(Path::new("/tmp/settings-antigravity.json")),
            None,
            ReasoningEffort::High,
            "workshop-c1",
            "Compose A".into(),
        )
        .unwrap();
        assert_eq!(
            agy,
            vec![
                "--no-server",
                "--settings",
                "/tmp/settings-antigravity.json",
                "--effort",
                "high",
                "-p",
                "Compose A",
            ]
        );

        let claude = build_workshop_subagent_args(
            ExternalAgentApp::ClaudeCodeCli,
            Some(Path::new("/tmp/claude.json")),
            None,
            None,
            ReasoningEffort::Medium,
            "workshop-c2",
            "Compose B".into(),
        )
        .unwrap();
        assert_eq!(claude[0], "-p");
        assert_eq!(claude[1], "--no-session-persistence");
        assert!(
            claude
                .windows(2)
                .any(|w| w == ["--mcp-config", "/tmp/claude.json"])
        );
        assert!(claude.windows(2).any(|w| w == ["--effort", "medium"]));
        assert!(claude.contains(&"--allowedTools".to_string()));
        assert_eq!(claude[claude.len() - 2], "--");
        assert_eq!(claude.last().unwrap(), "Compose B");

        let codex = build_workshop_subagent_args(
            ExternalAgentApp::CodexCli,
            None,
            None,
            Some("auris-live"),
            ReasoningEffort::Max,
            "workshop-c3",
            "Compose C".into(),
        )
        .unwrap();
        assert_eq!(
            &codex[..5],
            &[
                "exec",
                "--skip-git-repo-check",
                "--ephemeral",
                "--color",
                "always"
            ]
        );
        assert!(codex.contains(
            &"mcp_servers.auris-live.env.AURIS_LIVE_DEFAULT_WINDOW=\"workshop-c3\"".to_string()
        ));
        assert!(codex.contains(
            &"mcp_servers.auris-live.default_tools_approval_mode=\"approve\"".to_string()
        ));
        // Codex maps `Max` to its highest supported level `xhigh`.
        assert!(
            codex
                .windows(2)
                .any(|w| w == ["-c", "model_reasoning_effort=\"xhigh\""])
        );
        assert_eq!(codex.last().unwrap(), "Compose C");

        let opencode = build_workshop_subagent_args(
            ExternalAgentApp::OpenCodeCli,
            None,
            None,
            None,
            ReasoningEffort::High,
            "workshop-c4",
            "Compose D".into(),
        )
        .unwrap();
        assert_eq!(opencode, vec!["run", "--archived", "Compose D"]);

        // `Default` omits any effort override flag.
        let codex_default = build_workshop_subagent_args(
            ExternalAgentApp::CodexCli,
            None,
            None,
            Some("auris-live"),
            ReasoningEffort::Default,
            "workshop-c4b",
            "Compose D2".into(),
        )
        .unwrap();
        assert!(
            !codex_default
                .iter()
                .any(|a| a.starts_with("model_reasoning_effort="))
        );

        assert!(
            build_workshop_subagent_args(
                ExternalAgentApp::ClaudeDesktop,
                None,
                None,
                None,
                ReasoningEffort::Default,
                "workshop-c5",
                "Nope".into(),
            )
            .is_err()
        );
    }
}
