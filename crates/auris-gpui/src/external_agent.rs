//! Launch an external coding agent — either a desktop GUI app (Codex Desktop, Claude Desktop,
//! Antigravity Desktop, OpenCode Desktop, T3 Code) or a CLI in a fresh terminal window (Codex
//! CLI, Claude Code, Antigravity CLI, OpenCode CLI) — bound to the currently open Auris Studio
//! project tab over `auris-mcp --live`.

use std::path::{Path, PathBuf};

use auris_i18n::{Key, Language};
use auris_session::ExternalAgentApp;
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

/// Outcome of ensuring `auris-live` (`auris-mcp --live`) is configured in the target app.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum McpRegistration {
    /// The app already had an up-to-date (or user-customized) `auris-live` MCP entry.
    AlreadyConfigured,
    /// Added a new `auris-live` MCP entry pointing at `auris-mcp --live`.
    Registered,
    /// Updated an existing `auris-live` MCP entry whose `command` path was broken or pointed to
    /// an older `auris-mcp` build.
    Updated,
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

/// Builds the launch plan for `app` targeting `ctx`.
pub(crate) fn build_launch_plan(
    app: ExternalAgentApp,
    ctx: &ExternalAgentContext,
    paths: ConfiguredCliPaths<'_>,
    claude_mcp_config: Option<&Path>,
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
            Ok(LaunchPlan::SpawnTerminal {
                slug: "codex",
                program,
                args_before_prompt: Vec::new(),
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
            Ok(LaunchPlan::SpawnTerminal {
                slug: "antigravity",
                program,
                args_before_prompt: vec!["-i".into()],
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

/// Locates the `auris-mcp` binary to register in external agent MCP configs.
pub(crate) fn find_mcp_binary() -> String {
    let bin_name = if cfg!(windows) {
        "auris-mcp.exe"
    } else {
        "auris-mcp"
    };
    if let Ok(exe) = std::env::current_exe()
        && let Some(dir) = exe.parent()
    {
        let sibling = dir.join(bin_name);
        if sibling.is_file() {
            return sibling.to_string_lossy().into_owned();
        }
    }
    if let Some(candidate) = find_on_path(bin_name) {
        return candidate.to_string_lossy().into_owned();
    }
    "auris-mcp".into()
}

/// Default MCP configuration file path for each supported external agent.
///
/// `ClaudeCodeCli` uses a dedicated Auris-managed MCP config file passed via `--mcp-config`
/// instead of editing the user's global Claude Code configuration.
pub(crate) fn default_mcp_config_path(app: ExternalAgentApp) -> Option<PathBuf> {
    if app == ExternalAgentApp::ClaudeCodeCli {
        return Some(
            auris_session::config_dir()
                .join("live-workspace")
                .join("claude-mcp.json"),
        );
    }
    let home = user_home_dir()?;
    match app {
        ExternalAgentApp::CodexDesktop | ExternalAgentApp::CodexCli => {
            Some(home.join(".codex").join("config.toml"))
        }
        ExternalAgentApp::ClaudeDesktop => {
            if cfg!(target_os = "macos") {
                Some(
                    home.join("Library")
                        .join("Application Support")
                        .join("Claude")
                        .join("claude_desktop_config.json"),
                )
            } else if cfg!(windows) {
                let local = std::env::var_os("LOCALAPPDATA").map(PathBuf::from);
                let roaming = std::env::var_os("APPDATA").map(PathBuf::from);
                resolve_windows_claude_config_path(local.as_deref(), roaming.as_deref())
            } else {
                Some(
                    home.join(".config")
                        .join("Claude")
                        .join("claude_desktop_config.json"),
                )
            }
        }
        ExternalAgentApp::AntigravityDesktop | ExternalAgentApp::AntigravityCli => {
            Some(resolve_antigravity_mcp_config_path(&home))
        }
        ExternalAgentApp::OpenCodeDesktop | ExternalAgentApp::OpenCodeCli => {
            let xdg = std::env::var_os("XDG_CONFIG_HOME")
                .filter(|value| !value.is_empty())
                .map(PathBuf::from);
            Some(resolve_opencode_mcp_config_path(xdg.as_deref(), &home))
        }
        ExternalAgentApp::T3Code => {
            let t3_home = std::env::var_os("T3CODE_HOME")
                .filter(|value| !value.is_empty())
                .map(PathBuf::from);
            Some(resolve_t3_code_mcp_config_path(t3_home.as_deref(), &home))
        }
        ExternalAgentApp::ClaudeCodeCli => unreachable!(),
    }
}

/// Resolves Windows Claude Desktop's `claude_desktop_config.json`, supporting:
/// 1. Modern MSIX migrated user data (`%LOCALAPPDATA%\Claude-Data\claude_*\claude_desktop_config.json`),
/// 2. Unmigrated MSIX package storage (`%LOCALAPPDATA%\Packages\Claude_*\LocalCache\Roaming\Claude\...`),
/// 3. Classic Squirrel/EXE installer storage (`%APPDATA%\Claude\claude_desktop_config.json`).
fn resolve_windows_claude_config_path(
    local_app_data: Option<&Path>,
    roaming_app_data: Option<&Path>,
) -> Option<PathBuf> {
    if let Some(local) = local_app_data {
        let claude_data = local.join("Claude-Data");
        if let Ok(entries) = std::fs::read_dir(&claude_data) {
            let mut subdirs: Vec<PathBuf> = entries
                .filter_map(Result::ok)
                .map(|entry| entry.path())
                .filter(|path| {
                    path.is_dir()
                        && path
                            .file_name()
                            .and_then(|name| name.to_str())
                            .is_some_and(|name| name.to_ascii_lowercase().starts_with("claude_"))
                })
                .collect();
            subdirs.sort();
            if let Some(existing) = subdirs
                .iter()
                .map(|dir| dir.join("claude_desktop_config.json"))
                .find(|cfg| cfg.is_file())
            {
                return Some(existing);
            }
            if let Some(first_dir) = subdirs.into_iter().next() {
                return Some(first_dir.join("claude_desktop_config.json"));
            }
        }

        let packages = local.join("Packages");
        if let Ok(entries) = std::fs::read_dir(&packages) {
            let mut pkg_dirs: Vec<PathBuf> = entries
                .filter_map(Result::ok)
                .map(|entry| entry.path())
                .filter(|path| {
                    path.is_dir()
                        && path
                            .file_name()
                            .and_then(|name| name.to_str())
                            .is_some_and(|name| name.to_ascii_lowercase().starts_with("claude_"))
                })
                .collect();
            pkg_dirs.sort();
            for pkg in pkg_dirs {
                let roaming_claude = pkg.join("LocalCache").join("Roaming").join("Claude");
                if !roaming_claude.is_dir() {
                    continue;
                }
                let migrated_away = std::fs::read_dir(&roaming_claude)
                    .ok()
                    .into_iter()
                    .flatten()
                    .filter_map(Result::ok)
                    .any(|entry| {
                        entry
                            .file_name()
                            .to_str()
                            .is_some_and(|name| name.starts_with(".user-data-left."))
                    });
                if !migrated_away {
                    return Some(roaming_claude.join("claude_desktop_config.json"));
                }
            }
        }
    }

    roaming_app_data.map(|dir| dir.join("Claude").join("claude_desktop_config.json"))
}

/// Resolves Antigravity's global `mcp_config.json`. Antigravity 2.x (Desktop App and `agy` CLI)
/// uses `~/.gemini/config/mcp_config.json`; only falls back to the legacy 1.x path when
/// `~/.gemini/config` does not exist and `~/.gemini/antigravity/mcp_config.json` already exists.
fn resolve_antigravity_mcp_config_path(home: &Path) -> PathBuf {
    let v2_dir = home.join(".gemini").join("config");
    let v2_path = v2_dir.join("mcp_config.json");
    if v2_dir.is_dir() || v2_path.is_file() {
        return v2_path;
    }
    let legacy = home
        .join(".gemini")
        .join("antigravity")
        .join("mcp_config.json");
    if legacy.is_file() {
        return legacy;
    }
    v2_path
}

/// Resolves OpenCode's global `opencode.json` (`$XDG_CONFIG_HOME/opencode/opencode.json` when
/// `XDG_CONFIG_HOME` is set, otherwise `~/.config/opencode/opencode.json` on every platform).
fn resolve_opencode_mcp_config_path(xdg_config_home: Option<&Path>, home: &Path) -> PathBuf {
    let base = xdg_config_home
        .map(Path::to_path_buf)
        .unwrap_or_else(|| home.join(".config"));
    base.join("opencode").join("opencode.json")
}

/// Resolves T3 Code's global `settings.json` (`$T3CODE_HOME/userdata/settings.json` when
/// `T3CODE_HOME` is set, otherwise `~/.t3/userdata/settings.json`).
fn resolve_t3_code_mcp_config_path(t3code_home: Option<&Path>, home: &Path) -> PathBuf {
    let base = t3code_home
        .map(Path::to_path_buf)
        .unwrap_or_else(|| home.join(".t3"));
    base.join("userdata").join("settings.json")
}

/// Ensures `auris-live` (`auris-mcp --live`) is registered in `app`'s MCP config file without
/// clobbering any existing user entries.
pub(crate) fn ensure_mcp_registered(
    app: ExternalAgentApp,
) -> Result<(PathBuf, McpRegistration), String> {
    let Some(path) = default_mcp_config_path(app) else {
        return Err("Could not determine home/config directory for MCP registration".into());
    };
    let mcp_bin = find_mcp_binary();
    let status = ensure_mcp_registered_at(app, &path, &mcp_bin)?;
    Ok((path, status))
}

/// Testable core of [`ensure_mcp_registered`] operating on an explicit config file path.
pub(crate) fn ensure_mcp_registered_at(
    app: ExternalAgentApp,
    path: &Path,
    mcp_bin: &str,
) -> Result<McpRegistration, String> {
    match app {
        ExternalAgentApp::CodexDesktop | ExternalAgentApp::CodexCli => {
            upsert_codex_toml_mcp(path, mcp_bin)
        }
        ExternalAgentApp::ClaudeDesktop
        | ExternalAgentApp::AntigravityDesktop
        | ExternalAgentApp::AntigravityCli => upsert_json_mcp_servers(path, mcp_bin),
        ExternalAgentApp::OpenCodeDesktop | ExternalAgentApp::OpenCodeCli => {
            upsert_opencode_json_mcp(path, mcp_bin)
        }
        ExternalAgentApp::T3Code => upsert_t3_code_json_mcp(path, mcp_bin),
        ExternalAgentApp::ClaudeCodeCli => write_claude_cli_mcp_file(path, mcp_bin),
    }
}

fn write_claude_cli_mcp_file(path: &Path, mcp_bin: &str) -> Result<McpRegistration, String> {
    let desired = serde_json::json!({
        "mcpServers": {
            "auris-live": {
                "command": mcp_bin,
                "args": ["--live"]
            }
        }
    });
    let already_same = std::fs::read_to_string(path)
        .ok()
        .and_then(|text| serde_json::from_str::<serde_json::Value>(&text).ok())
        .is_some_and(|existing| existing == desired);
    if already_same {
        return Ok(McpRegistration::AlreadyConfigured);
    }
    let bytes = serde_json::to_vec_pretty(&desired).map_err(|error| error.to_string())?;
    write_atomic(path, &bytes)?;
    Ok(McpRegistration::Registered)
}

/// Decides whether an existing `auris-live` MCP `command` should be repaired/updated to
/// `desired_bin`.
///
/// Updates when:
/// - `existing_cmd` is empty,
/// - `existing_cmd` looks like an explicit file path whose binary no longer exists (for example
///   a removed worktree or uninstalled version), or
/// - `existing_cmd` names `auris-mcp` (`auris-mcp` / `auris-mcp.exe`) and `desired_bin` is a
///   different existing binary (for example switching between a dev build and an installed build).
///
/// Leaves an existing custom wrapper binary untouched so intentional user overrides are preserved.
fn should_replace_mcp_command(existing_cmd: &str, desired_bin: &str) -> bool {
    let existing = existing_cmd.trim();
    let desired = desired_bin.trim();
    if desired.is_empty() || existing == desired {
        return false;
    }
    if existing.is_empty() {
        return true;
    }
    let is_explicit_path = existing.contains('/') || existing.contains('\\');
    if is_explicit_path && !Path::new(existing).is_file() {
        return true;
    }
    let file_name = existing.rsplit(['/', '\\']).next().unwrap_or(existing);
    let stem = file_name
        .strip_suffix(".exe")
        .or_else(|| file_name.strip_suffix(".EXE"))
        .unwrap_or(file_name);
    stem.eq_ignore_ascii_case("auris-mcp") && Path::new(desired).is_file()
}

/// Parses a single-line TOML string value (`"..."` basic string or `'...'` literal string) from
/// the right-hand side of a `key = value` line.
fn parse_toml_string_value(rhs: &str) -> Option<String> {
    let trimmed = rhs.trim();
    if let Some(rest) = trimmed.strip_prefix('\'') {
        let end = rest.find('\'')?;
        return Some(rest[..end].to_string());
    }
    let rest = trimmed.strip_prefix('"')?;
    let mut out = String::new();
    let mut chars = rest.chars();
    while let Some(ch) = chars.next() {
        match ch {
            '"' => return Some(out),
            '\\' => match chars.next()? {
                '\\' => out.push('\\'),
                '"' => out.push('"'),
                'n' => out.push('\n'),
                'r' => out.push('\r'),
                't' => out.push('\t'),
                other => {
                    out.push('\\');
                    out.push(other);
                }
            },
            other => out.push(other),
        }
    }
    None
}

fn upsert_codex_toml_mcp(path: &Path, mcp_bin: &str) -> Result<McpRegistration, String> {
    let existing = match std::fs::read_to_string(path) {
        Ok(text) => text,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => String::new(),
        Err(error) => return Err(format!("Could not read {}: {error}", path.display())),
    };
    let is_auris_header = |trimmed: &str| {
        trimmed == "[mcp_servers.auris-live]"
            || trimmed == "[mcp_servers.\"auris-live\"]"
            || trimmed == "[mcp_servers.auris_live]"
    };
    let lines: Vec<&str> = existing.lines().collect();
    if let Some(section_start) = lines.iter().position(|line| is_auris_header(line.trim())) {
        let section_end = lines[section_start + 1..]
            .iter()
            .position(|line| {
                let trimmed = line.trim();
                trimmed.starts_with('[') && !trimmed.starts_with("[[") || trimmed.starts_with("[[")
            })
            .map(|offset| section_start + 1 + offset)
            .unwrap_or(lines.len());

        let mut command_line_idx = None;
        let mut existing_cmd = None;
        for (idx, line) in lines
            .iter()
            .enumerate()
            .take(section_end)
            .skip(section_start + 1)
        {
            let trimmed = line.trim();
            if let Some((key, rhs)) = trimmed.split_once('=')
                && key.trim() == "command"
            {
                command_line_idx = Some(idx);
                existing_cmd = parse_toml_string_value(rhs);
                break;
            }
        }
        let needs_update = match existing_cmd.as_deref() {
            Some(cmd) => should_replace_mcp_command(cmd, mcp_bin),
            None => command_line_idx.is_none(),
        };
        if !needs_update {
            return Ok(McpRegistration::AlreadyConfigured);
        }

        let line_ending = if existing.contains("\r\n") {
            "\r\n"
        } else {
            "\n"
        };
        let escaped_cmd = toml_basic_string(mcp_bin);
        let replacement = format!("command = \"{escaped_cmd}\"");
        let mut rebuilt: Vec<String> = lines.iter().map(|line| (*line).to_string()).collect();
        if let Some(idx) = command_line_idx {
            let indent_len = lines[idx].len() - lines[idx].trim_start().len();
            let indent = &lines[idx][..indent_len];
            rebuilt[idx] = format!("{indent}{replacement}");
        } else {
            rebuilt.insert(section_start + 1, replacement);
        }
        let mut updated = rebuilt.join(line_ending);
        if existing.ends_with('\n') {
            updated.push_str(line_ending);
        }
        write_atomic(path, updated.as_bytes())?;
        return Ok(McpRegistration::Updated);
    }
    let escaped_cmd = toml_basic_string(mcp_bin);
    let mut updated = existing;
    if !updated.is_empty() && !updated.ends_with('\n') {
        updated.push('\n');
    }
    if !updated.is_empty() {
        updated.push('\n');
    }
    updated.push_str(&format!(
        "[mcp_servers.auris-live]\ncommand = \"{escaped_cmd}\"\nargs = [\"--live\"]\n"
    ));
    write_atomic(path, updated.as_bytes())?;
    Ok(McpRegistration::Registered)
}

fn upsert_json_mcp_servers(path: &Path, mcp_bin: &str) -> Result<McpRegistration, String> {
    let mut root: serde_json::Value = match std::fs::read_to_string(path) {
        Ok(text) if text.trim().is_empty() => serde_json::json!({}),
        Ok(text) => serde_json::from_str(&text)
            .map_err(|error| format!("Invalid JSON in {}: {error}", path.display()))?,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => serde_json::json!({}),
        Err(error) => return Err(format!("Could not read {}: {error}", path.display())),
    };
    let Some(obj) = root.as_object_mut() else {
        return Err(format!("{} must contain a JSON object", path.display()));
    };
    let servers = obj
        .entry("mcpServers".to_string())
        .or_insert_with(|| serde_json::json!({}));
    let Some(servers_obj) = servers.as_object_mut() else {
        return Err(format!(
            "mcpServers in {} must be a JSON object",
            path.display()
        ));
    };
    let existing_key = ["auris-live", "auris_live"]
        .into_iter()
        .find(|key| servers_obj.contains_key(*key));
    if let Some(key) = existing_key {
        let Some(entry_obj) = servers_obj
            .get_mut(key)
            .and_then(serde_json::Value::as_object_mut)
        else {
            return Ok(McpRegistration::AlreadyConfigured);
        };
        let existing_cmd = entry_obj
            .get("command")
            .and_then(serde_json::Value::as_str)
            .unwrap_or("");
        if !should_replace_mcp_command(existing_cmd, mcp_bin) {
            return Ok(McpRegistration::AlreadyConfigured);
        }
        entry_obj.insert("command".into(), serde_json::Value::String(mcp_bin.into()));
        let bytes = serde_json::to_vec_pretty(&root).map_err(|error| error.to_string())?;
        write_atomic(path, &bytes)?;
        return Ok(McpRegistration::Updated);
    }
    servers_obj.insert(
        "auris-live".into(),
        serde_json::json!({
            "command": mcp_bin,
            "args": ["--live"]
        }),
    );
    let bytes = serde_json::to_vec_pretty(&root).map_err(|error| error.to_string())?;
    write_atomic(path, &bytes)?;
    Ok(McpRegistration::Registered)
}

/// Repairs the executable element (`command[0]`) of an existing OpenCode MCP server entry if its
/// path is stale or broken. Returns `true` when modified.
fn maybe_repair_opencode_entry(entry: &mut serde_json::Value, mcp_bin: &str) -> bool {
    let Some(cmd_arr) = entry
        .as_object_mut()
        .and_then(|obj| obj.get_mut("command"))
        .and_then(serde_json::Value::as_array_mut)
    else {
        return false;
    };
    let existing_cmd = cmd_arr
        .first()
        .and_then(serde_json::Value::as_str)
        .unwrap_or("");
    if !should_replace_mcp_command(existing_cmd, mcp_bin) {
        return false;
    }
    if cmd_arr.is_empty() {
        cmd_arr.push(serde_json::Value::String(mcp_bin.into()));
        cmd_arr.push(serde_json::Value::String("--live".into()));
    } else {
        cmd_arr[0] = serde_json::Value::String(mcp_bin.into());
    }
    true
}

/// Registers `auris-live` in OpenCode's `opencode.json` using the OpenCode v2 schema
/// (`mcp.servers["auris-live"] = { "type": "local", "command": [<mcp_bin>, "--live"] }`) while
/// respecting and repairing legacy v1 entries directly under `mcp`.
fn upsert_opencode_json_mcp(path: &Path, mcp_bin: &str) -> Result<McpRegistration, String> {
    let mut root: serde_json::Value = match std::fs::read_to_string(path) {
        Ok(text) if text.trim().is_empty() => serde_json::json!({}),
        Ok(text) => serde_json::from_str(&text)
            .map_err(|error| format!("Invalid JSON in {}: {error}", path.display()))?,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => serde_json::json!({}),
        Err(error) => return Err(format!("Could not read {}: {error}", path.display())),
    };
    let Some(obj) = root.as_object_mut() else {
        return Err(format!("{} must contain a JSON object", path.display()));
    };
    let mcp = obj
        .entry("mcp".to_string())
        .or_insert_with(|| serde_json::json!({}));
    let Some(mcp_obj) = mcp.as_object_mut() else {
        return Err(format!("mcp in {} must be a JSON object", path.display()));
    };
    if let Some(key) = ["auris-live", "auris_live"]
        .into_iter()
        .find(|key| mcp_obj.contains_key(*key))
    {
        if let Some(entry) = mcp_obj.get_mut(key)
            && maybe_repair_opencode_entry(entry, mcp_bin)
        {
            let bytes = serde_json::to_vec_pretty(&root).map_err(|error| error.to_string())?;
            write_atomic(path, &bytes)?;
            return Ok(McpRegistration::Updated);
        }
        return Ok(McpRegistration::AlreadyConfigured);
    }
    let servers = mcp_obj
        .entry("servers".to_string())
        .or_insert_with(|| serde_json::json!({}));
    let Some(servers_obj) = servers.as_object_mut() else {
        return Err(format!(
            "mcp.servers in {} must be a JSON object",
            path.display()
        ));
    };
    if let Some(key) = ["auris-live", "auris_live"]
        .into_iter()
        .find(|key| servers_obj.contains_key(*key))
    {
        if let Some(entry) = servers_obj.get_mut(key)
            && maybe_repair_opencode_entry(entry, mcp_bin)
        {
            let bytes = serde_json::to_vec_pretty(&root).map_err(|error| error.to_string())?;
            write_atomic(path, &bytes)?;
            return Ok(McpRegistration::Updated);
        }
        return Ok(McpRegistration::AlreadyConfigured);
    }
    servers_obj.insert(
        "auris-live".into(),
        serde_json::json!({
            "type": "local",
            "command": [mcp_bin, "--live"]
        }),
    );
    let bytes = serde_json::to_vec_pretty(&root).map_err(|error| error.to_string())?;
    write_atomic(path, &bytes)?;
    Ok(McpRegistration::Registered)
}

/// Registers `auris-live` in T3 Code's `userdata/settings.json` using T3 Code's stdio transport
/// schema (`mcpServers["auris-live"] = { enabled, transport: { type: "stdio", command, args, env } }`).
fn upsert_t3_code_json_mcp(path: &Path, mcp_bin: &str) -> Result<McpRegistration, String> {
    let mut root: serde_json::Value = match std::fs::read_to_string(path) {
        Ok(text) if text.trim().is_empty() => serde_json::json!({}),
        Ok(text) => serde_json::from_str(&text)
            .map_err(|error| format!("Invalid JSON in {}: {error}", path.display()))?,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => serde_json::json!({}),
        Err(error) => return Err(format!("Could not read {}: {error}", path.display())),
    };
    let Some(obj) = root.as_object_mut() else {
        return Err(format!("{} must contain a JSON object", path.display()));
    };
    let servers = obj
        .entry("mcpServers".to_string())
        .or_insert_with(|| serde_json::json!({}));
    let Some(servers_obj) = servers.as_object_mut() else {
        return Err(format!(
            "mcpServers in {} must be a JSON object",
            path.display()
        ));
    };
    if let Some(key) = ["auris-live", "auris_live"]
        .into_iter()
        .find(|key| servers_obj.contains_key(*key))
    {
        let Some(transport) = servers_obj
            .get_mut(key)
            .and_then(serde_json::Value::as_object_mut)
            .and_then(|entry| entry.get_mut("transport"))
            .and_then(serde_json::Value::as_object_mut)
        else {
            return Ok(McpRegistration::AlreadyConfigured);
        };
        let existing_cmd = transport
            .get("command")
            .and_then(serde_json::Value::as_str)
            .unwrap_or("");
        if !should_replace_mcp_command(existing_cmd, mcp_bin) {
            return Ok(McpRegistration::AlreadyConfigured);
        }
        transport.insert("command".into(), serde_json::Value::String(mcp_bin.into()));
        let bytes = serde_json::to_vec_pretty(&root).map_err(|error| error.to_string())?;
        write_atomic(path, &bytes)?;
        return Ok(McpRegistration::Updated);
    }
    servers_obj.insert(
        "auris-live".into(),
        serde_json::json!({
            "enabled": true,
            "transport": {
                "type": "stdio",
                "command": mcp_bin,
                "args": ["--live"],
                "env": []
            }
        }),
    );
    let bytes = serde_json::to_vec_pretty(&root).map_err(|error| error.to_string())?;
    write_atomic(path, &bytes)?;
    Ok(McpRegistration::Registered)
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

fn find_codex_launcher(configured: &str) -> Result<PathBuf, String> {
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

fn find_claude_cli(configured: &str) -> Result<PathBuf, String> {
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

fn find_antigravity_cli(configured: &str) -> Result<PathBuf, String> {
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

fn find_opencode_cli(configured: &str) -> Result<PathBuf, String> {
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
        let plan = match build_launch_plan(app, &ctx, paths, claude_cfg) {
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
                let launch_dir = auris_session::config_dir().join("live-workspace");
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
        let codex = build_launch_plan(ExternalAgentApp::CodexDesktop, &saved, empty, None).unwrap();
        let LaunchPlan::OpenUrl { url, .. } = codex else {
            panic!("expected OpenUrl for Codex Desktop");
        };
        assert!(url.starts_with("codex://new?prompt="));
        assert!(url.contains("tab-42"));
        assert!(!url.contains('+'), "spaces should use %20, not +: {url}");

        let claude_saved =
            build_launch_plan(ExternalAgentApp::ClaudeDesktop, &saved, empty, None).unwrap();
        let LaunchPlan::OpenUrl { url, .. } = claude_saved else {
            panic!("expected OpenUrl for Claude Desktop");
        };
        assert!(url.starts_with("claude://code/new?q="));
        assert!(url.contains("&folder="));
        assert!(url.contains("tab-42"));

        let unsaved = sample_ctx(false, Language::English);
        let claude_unsaved =
            build_launch_plan(ExternalAgentApp::ClaudeDesktop, &unsaved, empty, None).unwrap();
        let LaunchPlan::OpenUrl { url, .. } = claude_unsaved else {
            panic!("expected OpenUrl for Claude Desktop");
        };
        assert!(url.starts_with("claude://claude.ai/new?q="));
        assert!(!url.contains("&folder="));

        let agy =
            build_launch_plan(ExternalAgentApp::AntigravityDesktop, &saved, empty, None).unwrap();
        let LaunchPlan::OpenUrl { url, .. } = agy else {
            panic!("expected OpenUrl for Antigravity Desktop");
        };
        assert!(url.starts_with("antigravity://open?prompt="));
        assert!(url.contains("tab-42"));
        assert!(!url.contains('+'), "spaces should use %20, not +: {url}");
        assert!(url.contains("%20"));

        let opencode =
            build_launch_plan(ExternalAgentApp::OpenCodeDesktop, &saved, empty, None).unwrap();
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
        let codex_cli = build_launch_plan(ExternalAgentApp::CodexCli, &ctx, paths, None).unwrap();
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
        assert!(args_before_prompt.is_empty());

        // Claude Code CLI
        let claude_cli = build_launch_plan(
            ExternalAgentApp::ClaudeCodeCli,
            &ctx,
            paths,
            Some(&claude_mcp),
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
        assert_eq!(
            args_before_prompt,
            vec!["--mcp-config", claude_mcp.to_string_lossy().as_ref()]
        );

        // Antigravity CLI
        let agy_cli =
            build_launch_plan(ExternalAgentApp::AntigravityCli, &ctx, paths, None).unwrap();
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
        assert_eq!(args_before_prompt, vec!["-i"]);

        // OpenCode CLI
        let opencode_cli =
            build_launch_plan(ExternalAgentApp::OpenCodeCli, &ctx, paths, None).unwrap();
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
        let t3 = build_launch_plan(ExternalAgentApp::T3Code, &t3_ctx, paths, None).unwrap();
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
}
