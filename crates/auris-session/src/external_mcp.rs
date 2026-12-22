//! External coding-agent MCP configuration discovery, registration, and repair.
//!
//! Keeps `auris-live` (`auris-mcp --live`) registered across supported desktop and CLI coding
//! agents (Codex, Claude Desktop, Claude Code CLI, Antigravity, OpenCode, and T3 Code) so both
//! the desktop UI ("Open in …") and the command line (`auris mcp setup`) share one source of
//! truth.

use std::path::{Path, PathBuf};

use serde::Serialize;

use crate::settings::ExternalAgentApp;

/// Outcome of ensuring `auris-live` (`auris-mcp --live`) is configured in a target app.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum McpRegistration {
    /// The app already had an up-to-date (or user-customized) `auris-live` MCP entry.
    AlreadyConfigured,
    /// Added a new `auris-live` MCP entry pointing at `auris-mcp --live`.
    Registered,
    /// Updated an existing `auris-live` MCP entry whose `command` path was broken or pointed to
    /// an older `auris-mcp` build.
    Updated,
}

/// Distinct configuration-file targets managed by `auris mcp setup`.
///
/// Desktop and CLI frontends that share a single config file (such as Codex Desktop/CLI,
/// Antigravity Desktop/CLI, and OpenCode Desktop/CLI) appear once here.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum McpSetupTarget {
    /// OpenAI Codex (`~/.codex/config.toml`, shared by Codex Desktop and Codex CLI).
    Codex,
    /// Anthropic Claude Desktop (`claude_desktop_config.json`).
    ClaudeDesktop,
    /// Google Antigravity (`~/.gemini/config/mcp_config.json`, shared by Desktop and `agy` CLI).
    Antigravity,
    /// OpenCode (`~/.config/opencode/opencode.json`, shared by Desktop and CLI).
    OpenCode,
    /// T3 Code (`~/.t3/userdata/settings.json`).
    T3Code,
}

impl McpSetupTarget {
    /// Every supported setup target in display order.
    pub const ALL: [Self; 5] = [
        Self::Codex,
        Self::ClaudeDesktop,
        Self::Antigravity,
        Self::OpenCode,
        Self::T3Code,
    ];

    /// Parses a CLI target selector (case-insensitive; accepts common short aliases).
    pub fn parse(raw: &str) -> Option<Self> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "codex" | "codex-desktop" | "codex-cli" | "chatgpt" => Some(Self::Codex),
            "claude" | "claude-desktop" => Some(Self::ClaudeDesktop),
            "antigravity" | "agy" | "antigravity-desktop" | "antigravity-cli" => {
                Some(Self::Antigravity)
            }
            "opencode" | "opencode-desktop" | "opencode-cli" => Some(Self::OpenCode),
            "t3" | "t3-code" | "t3code" => Some(Self::T3Code),
            _ => None,
        }
    }

    /// Canonical CLI slug for this target.
    pub fn slug(self) -> &'static str {
        match self {
            Self::Codex => "codex",
            Self::ClaudeDesktop => "claude",
            Self::Antigravity => "antigravity",
            Self::OpenCode => "opencode",
            Self::T3Code => "t3",
        }
    }

    /// Human-readable display label.
    pub fn display_name(self) -> &'static str {
        match self {
            Self::Codex => "Codex (Desktop & CLI)",
            Self::ClaudeDesktop => "Claude Desktop",
            Self::Antigravity => "Antigravity (Desktop & CLI)",
            Self::OpenCode => "OpenCode (Desktop & CLI)",
            Self::T3Code => "T3 Code",
        }
    }

    /// Representative [`ExternalAgentApp`] whose config file format matches this target.
    pub fn representative_app(self) -> ExternalAgentApp {
        match self {
            Self::Codex => ExternalAgentApp::CodexDesktop,
            Self::ClaudeDesktop => ExternalAgentApp::ClaudeDesktop,
            Self::Antigravity => ExternalAgentApp::AntigravityDesktop,
            Self::OpenCode => ExternalAgentApp::OpenCodeDesktop,
            Self::T3Code => ExternalAgentApp::T3Code,
        }
    }

    /// Returns whether the target appears installed on disk based on its resolved config path.
    pub fn is_installed_at(config_path: &Path) -> bool {
        config_path.is_file() || config_path.parent().is_some_and(Path::is_dir)
    }
}

/// Read-only inspection status of an `auris-live` entry in one config file.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(tag = "state", rename_all = "snake_case")]
pub enum McpInspectStatus {
    /// Entry is present and up to date (or points to an existing user-customized wrapper).
    Configured {
        /// Command path currently stored in the config file.
        command: String,
    },
    /// Entry exists, but its command path is broken or points to an older `auris-mcp` build.
    NeedsUpdate {
        /// Existing stale or broken command path.
        existing_command: String,
    },
    /// No `auris-live` entry is present yet.
    Missing,
    /// Config file could not be read or parsed.
    Invalid {
        /// Human-readable error message.
        error: String,
    },
}

/// Action outcome recorded for one target during [`setup_external_mcp`].
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(tag = "status", rename_all = "snake_case")]
pub enum McpSetupStatus {
    /// Added a fresh `auris-live` entry.
    Registered,
    /// Repaired or updated an existing `auris-live` entry.
    Updated,
    /// Already registered and up to date.
    AlreadyConfigured,
    /// Target was skipped because the app does not appear installed on this machine.
    SkippedNotInstalled,
    /// Check mode: entry is missing and would be registered.
    Missing,
    /// Check mode: entry exists with a broken or older command path and would be updated.
    NeedsUpdate {
        /// Existing stale or broken command path.
        existing_command: String,
    },
    /// Failed to inspect or update this target's config file.
    Failed {
        /// Human-readable error message.
        error: String,
    },
}

/// Per-target report entry returned by [`setup_external_mcp`].
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct McpSetupOutcome {
    /// Target agent family.
    pub target: McpSetupTarget,
    /// Resolved MCP configuration file path, if the host's home/config directories exist.
    pub config_path: Option<PathBuf>,
    /// Whether the target's config file or directory already exists on this machine.
    pub installed: bool,
    /// What happened (or would happen in `--check` mode).
    pub outcome: McpSetupStatus,
}

/// Locates the `auris-mcp` binary to register in external agent MCP configs.
pub fn find_mcp_binary() -> String {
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
pub fn default_mcp_config_path(app: ExternalAgentApp) -> Option<PathBuf> {
    if app == ExternalAgentApp::ClaudeCodeCli {
        return Some(
            crate::settings::config_dir()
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
pub fn resolve_windows_claude_config_path(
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
pub fn resolve_antigravity_mcp_config_path(home: &Path) -> PathBuf {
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
pub fn resolve_opencode_mcp_config_path(xdg_config_home: Option<&Path>, home: &Path) -> PathBuf {
    let base = xdg_config_home
        .map(Path::to_path_buf)
        .unwrap_or_else(|| home.join(".config"));
    base.join("opencode").join("opencode.json")
}

/// Resolves T3 Code's global `settings.json` (`$T3CODE_HOME/userdata/settings.json` when
/// `T3CODE_HOME` is set, otherwise `~/.t3/userdata/settings.json`).
pub fn resolve_t3_code_mcp_config_path(t3code_home: Option<&Path>, home: &Path) -> PathBuf {
    let base = t3code_home
        .map(Path::to_path_buf)
        .unwrap_or_else(|| home.join(".t3"));
    base.join("userdata").join("settings.json")
}

/// Ensures `auris-live` (`auris-mcp --live`) is registered in `app`'s MCP config file without
/// clobbering any existing user entries.
pub fn ensure_mcp_registered(app: ExternalAgentApp) -> Result<(PathBuf, McpRegistration), String> {
    let Some(path) = default_mcp_config_path(app) else {
        return Err("Could not determine home/config directory for MCP registration".into());
    };
    let mcp_bin = find_mcp_binary();
    let status = ensure_mcp_registered_at(app, &path, &mcp_bin)?;
    Ok((path, status))
}

/// Testable core of [`ensure_mcp_registered`] operating on an explicit config file path.
pub fn ensure_mcp_registered_at(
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

/// Inspects the current `auris-live` MCP registration at `path` without writing any file.
pub fn inspect_mcp_registration_at(
    app: ExternalAgentApp,
    path: &Path,
    mcp_bin: &str,
) -> McpInspectStatus {
    match app {
        ExternalAgentApp::CodexDesktop | ExternalAgentApp::CodexCli => {
            inspect_codex_toml_mcp(path, mcp_bin)
        }
        ExternalAgentApp::ClaudeDesktop
        | ExternalAgentApp::AntigravityDesktop
        | ExternalAgentApp::AntigravityCli
        | ExternalAgentApp::ClaudeCodeCli => inspect_json_mcp_servers(path, mcp_bin),
        ExternalAgentApp::OpenCodeDesktop | ExternalAgentApp::OpenCodeCli => {
            inspect_opencode_json_mcp(path, mcp_bin)
        }
        ExternalAgentApp::T3Code => inspect_t3_code_json_mcp(path, mcp_bin),
    }
}

/// Registers, repairs, or inspects `auris-live` across the requested [`McpSetupTarget`] list.
///
/// When `include_uninstalled` is `false`, targets whose config directory/file does not exist on
/// this machine are reported as [`McpSetupStatus::SkippedNotInstalled`] without creating empty
/// folders for apps the user has not installed.
pub fn setup_external_mcp(
    targets: &[McpSetupTarget],
    include_uninstalled: bool,
    check_only: bool,
    mcp_bin_override: Option<&str>,
) -> (String, Vec<McpSetupOutcome>) {
    let mcp_bin = mcp_bin_override
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .map(ToOwned::to_owned)
        .unwrap_or_else(find_mcp_binary);

    let mut outcomes = Vec::with_capacity(targets.len());
    for &target in targets {
        let app = target.representative_app();
        let Some(config_path) = default_mcp_config_path(app) else {
            outcomes.push(McpSetupOutcome {
                target,
                config_path: None,
                installed: false,
                outcome: McpSetupStatus::Failed {
                    error: "Could not determine home/config directory".into(),
                },
            });
            continue;
        };
        let installed = McpSetupTarget::is_installed_at(&config_path);
        if !installed && !include_uninstalled {
            outcomes.push(McpSetupOutcome {
                target,
                config_path: Some(config_path),
                installed: false,
                outcome: McpSetupStatus::SkippedNotInstalled,
            });
            continue;
        }
        let outcome = if check_only {
            match inspect_mcp_registration_at(app, &config_path, &mcp_bin) {
                McpInspectStatus::Configured { .. } => McpSetupStatus::AlreadyConfigured,
                McpInspectStatus::NeedsUpdate { existing_command } => {
                    McpSetupStatus::NeedsUpdate { existing_command }
                }
                McpInspectStatus::Missing => McpSetupStatus::Missing,
                McpInspectStatus::Invalid { error } => McpSetupStatus::Failed { error },
            }
        } else {
            match ensure_mcp_registered_at(app, &config_path, &mcp_bin) {
                Ok(McpRegistration::Registered) => McpSetupStatus::Registered,
                Ok(McpRegistration::Updated) => McpSetupStatus::Updated,
                Ok(McpRegistration::AlreadyConfigured) => McpSetupStatus::AlreadyConfigured,
                Err(error) => McpSetupStatus::Failed { error },
            }
        };
        outcomes.push(McpSetupOutcome {
            target,
            config_path: Some(config_path),
            installed,
            outcome,
        });
    }
    (mcp_bin, outcomes)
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

fn find_codex_auris_section(lines: &[&str]) -> Option<(usize, Option<usize>, Option<String>)> {
    let is_auris_header = |trimmed: &str| {
        trimmed == "[mcp_servers.auris-live]"
            || trimmed == "[mcp_servers.\"auris-live\"]"
            || trimmed == "[mcp_servers.auris_live]"
    };
    let section_start = lines.iter().position(|line| is_auris_header(line.trim()))?;
    let section_end = lines[section_start + 1..]
        .iter()
        .position(|line| line.trim().starts_with('['))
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
    Some((section_start, command_line_idx, existing_cmd))
}

fn inspect_codex_toml_mcp(path: &Path, mcp_bin: &str) -> McpInspectStatus {
    let existing = match std::fs::read_to_string(path) {
        Ok(text) => text,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            return McpInspectStatus::Missing;
        }
        Err(error) => {
            return McpInspectStatus::Invalid {
                error: format!("Could not read {}: {error}", path.display()),
            };
        }
    };
    let lines: Vec<&str> = existing.lines().collect();
    let Some((_, command_line_idx, existing_cmd)) = find_codex_auris_section(&lines) else {
        return McpInspectStatus::Missing;
    };
    match existing_cmd {
        Some(cmd) if should_replace_mcp_command(&cmd, mcp_bin) => McpInspectStatus::NeedsUpdate {
            existing_command: cmd,
        },
        Some(cmd) => McpInspectStatus::Configured { command: cmd },
        None if command_line_idx.is_none() => McpInspectStatus::NeedsUpdate {
            existing_command: String::new(),
        },
        None => McpInspectStatus::Configured {
            command: String::new(),
        },
    }
}

fn upsert_codex_toml_mcp(path: &Path, mcp_bin: &str) -> Result<McpRegistration, String> {
    let existing = match std::fs::read_to_string(path) {
        Ok(text) => text,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => String::new(),
        Err(error) => return Err(format!("Could not read {}: {error}", path.display())),
    };
    let lines: Vec<&str> = existing.lines().collect();
    if let Some((section_start, command_line_idx, existing_cmd)) = find_codex_auris_section(&lines)
    {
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

fn read_json_object(path: &Path) -> Result<Option<serde_json::Value>, String> {
    match std::fs::read_to_string(path) {
        Ok(text) if text.trim().is_empty() => Ok(Some(serde_json::json!({}))),
        Ok(text) => serde_json::from_str(&text)
            .map(Some)
            .map_err(|error| format!("Invalid JSON in {}: {error}", path.display())),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(error) => Err(format!("Could not read {}: {error}", path.display())),
    }
}

fn inspect_json_mcp_servers(path: &Path, mcp_bin: &str) -> McpInspectStatus {
    let root = match read_json_object(path) {
        Ok(Some(root)) => root,
        Ok(None) => return McpInspectStatus::Missing,
        Err(error) => return McpInspectStatus::Invalid { error },
    };
    let Some(servers) = root
        .get("mcpServers")
        .and_then(serde_json::Value::as_object)
    else {
        return McpInspectStatus::Missing;
    };
    let Some(entry) = servers
        .get("auris-live")
        .or_else(|| servers.get("auris_live"))
    else {
        return McpInspectStatus::Missing;
    };
    let cmd = entry
        .get("command")
        .and_then(serde_json::Value::as_str)
        .unwrap_or("")
        .to_string();
    if should_replace_mcp_command(&cmd, mcp_bin) {
        McpInspectStatus::NeedsUpdate {
            existing_command: cmd,
        }
    } else {
        McpInspectStatus::Configured { command: cmd }
    }
}

fn upsert_json_mcp_servers(path: &Path, mcp_bin: &str) -> Result<McpRegistration, String> {
    let mut root = read_json_object(path)?.unwrap_or_else(|| serde_json::json!({}));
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

fn inspect_opencode_entry(entry: &serde_json::Value, mcp_bin: &str) -> McpInspectStatus {
    let cmd = entry
        .get("command")
        .and_then(serde_json::Value::as_array)
        .and_then(|arr| arr.first())
        .and_then(serde_json::Value::as_str)
        .unwrap_or("")
        .to_string();
    if should_replace_mcp_command(&cmd, mcp_bin) {
        McpInspectStatus::NeedsUpdate {
            existing_command: cmd,
        }
    } else {
        McpInspectStatus::Configured { command: cmd }
    }
}

fn inspect_opencode_json_mcp(path: &Path, mcp_bin: &str) -> McpInspectStatus {
    let root = match read_json_object(path) {
        Ok(Some(root)) => root,
        Ok(None) => return McpInspectStatus::Missing,
        Err(error) => return McpInspectStatus::Invalid { error },
    };
    let Some(mcp) = root.get("mcp").and_then(serde_json::Value::as_object) else {
        return McpInspectStatus::Missing;
    };
    if let Some(entry) = mcp.get("auris-live").or_else(|| mcp.get("auris_live")) {
        return inspect_opencode_entry(entry, mcp_bin);
    }
    let Some(servers) = mcp.get("servers").and_then(serde_json::Value::as_object) else {
        return McpInspectStatus::Missing;
    };
    let Some(entry) = servers
        .get("auris-live")
        .or_else(|| servers.get("auris_live"))
    else {
        return McpInspectStatus::Missing;
    };
    inspect_opencode_entry(entry, mcp_bin)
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
    let mut root = read_json_object(path)?.unwrap_or_else(|| serde_json::json!({}));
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

fn inspect_t3_code_json_mcp(path: &Path, mcp_bin: &str) -> McpInspectStatus {
    let root = match read_json_object(path) {
        Ok(Some(root)) => root,
        Ok(None) => return McpInspectStatus::Missing,
        Err(error) => return McpInspectStatus::Invalid { error },
    };
    let Some(servers) = root
        .get("mcpServers")
        .and_then(serde_json::Value::as_object)
    else {
        return McpInspectStatus::Missing;
    };
    let Some(entry) = servers
        .get("auris-live")
        .or_else(|| servers.get("auris_live"))
    else {
        return McpInspectStatus::Missing;
    };
    let cmd = entry
        .get("transport")
        .and_then(|t| t.get("command"))
        .and_then(serde_json::Value::as_str)
        .unwrap_or("")
        .to_string();
    if should_replace_mcp_command(&cmd, mcp_bin) {
        McpInspectStatus::NeedsUpdate {
            existing_command: cmd,
        }
    } else {
        McpInspectStatus::Configured { command: cmd }
    }
}

/// Registers `auris-live` in T3 Code's `userdata/settings.json` using T3 Code's stdio transport
/// schema (`mcpServers["auris-live"] = { enabled, transport: { type: "stdio", command, args, env } }`).
fn upsert_t3_code_json_mcp(path: &Path, mcp_bin: &str) -> Result<McpRegistration, String> {
    let mut root = read_json_object(path)?.unwrap_or_else(|| serde_json::json!({}));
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

/// Risk tier of a live `auris-mcp --live` tool, used both for MCP `ToolAnnotations` and for
/// pre-approving undoable edits in external CLI launchers while keeping disk/external actions
/// behind explicit user confirmation.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum LiveToolSafety {
    /// Inspects the open document, references, or audio without mutating the document or disk.
    ReadOnly,
    /// Mutates only the open in-memory document (reversible via Auris Undo / checkpoints) or
    /// controls live playback transport without writing project or external files to disk.
    ReversibleEdit,
    /// Saves or opens files on disk, exports/imports external files, accesses the network,
    /// launches processes, or otherwise has side effects that Auris Undo alone cannot reverse.
    ExternalOrDisk,
}

/// Live MCP tools that only read the open document, reference catalogs, or rendered audio.
pub const LIVE_READ_ONLY_TOOLS: &[&str] = &[
    "live_windows",
    "live_context",
    "inspect_project",
    "read_notes",
    "inspect_instrument",
    "inspect_performance",
    "inspect_singer",
    "instrument_diagnostics",
    "search_instruments",
    "search_instruments_batch",
    "search_drums",
    "list_voices",
    "search_voices",
    "measure_voice_range",
    "analyze_lyrics",
    "suggest_harmony",
    "diagnose_song",
    "melody_shape",
    "lyric_accent",
    "lyric_rhythm",
    "arrangement_shape",
    "lint_project",
    "inspect_audio",
    "mix_balance",
    "modulation_spectrum",
    "listen",
    "preview",
    "sound_design",
    "workspace",
    "read_report",
    "search_documentation",
    "discover_tools",
    "tool_help",
    "capabilities",
];

/// Live MCP tools whose edits apply inside the open Auris Studio window as Undo / checkpoint
/// steps (or control live transport) without writing project or external files to disk.
pub const LIVE_REVERSIBLE_EDIT_TOOLS: &[&str] = &[
    "live_transport",
    "add_track",
    "rename_track",
    "remove_track",
    "setup_tracks",
    "layer",
    "add_clip",
    "edit_clip",
    "edit_clips",
    "edit_clip_curve",
    "edit_dynamics",
    "edit_glissando",
    "edit_notes",
    "edit_vocal_notes",
    "edit_recipe",
    "edit_timeline",
    "edit_harmony",
    "set_harmony",
    "set_loop",
    "generate_phrase",
    "generate_phrases",
    "accompaniment",
    "compose_cue",
    "design_sfx",
    "set_instrument",
    "set_instrument_params",
    "set_drum_assignment",
    "set_performance",
    "edit_sample_map",
    "plugin_state",
    "set_singer_voice",
    "write_lyrics",
    "write_lyrics_batch",
    "edit_lyrics",
    "repair_lyrics",
    "edit_comments",
    "mixer_graph",
    "automation",
    "normalize_mix",
    "apply_lint_fixes",
    "ignore_lint",
    "checkpoints",
    "history",
    "source_material",
    "sing",
];

/// Live MCP tools that persist files to disk, read/write external paths, touch the network,
/// launch processes, or require explicit user consent, so they remain confirmation-gated.
pub const LIVE_CONFIRMATION_TOOLS: &[&str] = &[
    "live_project",
    "live_launch",
    "render",
    "export_midi",
    "export_timeline",
    "verify_render",
    "import_audio",
    "import_midi",
    "import_transcription",
    "load_sample",
    "audio_assets",
    "execution_trace",
    "script_tools",
];

/// Returns the explicit safety classification for a known live MCP tool name, or `None` if the
/// tool has not been classified yet.
pub fn classify_known_live_tool(name: &str) -> Option<LiveToolSafety> {
    if LIVE_READ_ONLY_TOOLS.contains(&name) {
        Some(LiveToolSafety::ReadOnly)
    } else if LIVE_REVERSIBLE_EDIT_TOOLS.contains(&name) {
        Some(LiveToolSafety::ReversibleEdit)
    } else if LIVE_CONFIRMATION_TOOLS.contains(&name) {
        Some(LiveToolSafety::ExternalOrDisk)
    } else {
        None
    }
}

/// Returns the safety tier of a live MCP tool, failing closed to [`LiveToolSafety::ExternalOrDisk`]
/// for any unknown tool name.
pub fn live_tool_safety(name: &str) -> LiveToolSafety {
    classify_known_live_tool(name).unwrap_or(LiveToolSafety::ExternalOrDisk)
}

/// Returns the default Antigravity CLI global settings path
/// (`~/.gemini/antigravity-cli/settings.json`).
pub fn default_antigravity_cli_settings_path() -> Option<PathBuf> {
    Some(
        user_home_dir()?
            .join(".gemini")
            .join("antigravity-cli")
            .join("settings.json"),
    )
}

/// Resolves the MCP server name registered for Auris live in Antigravity's `mcp_config.json`.
///
/// Prefers `"auris-live"`, falls back to `"auris_live"` if only that legacy key is present, and
/// defaults to `"auris-live"`.
pub fn resolve_antigravity_server_name(mcp_config_path: Option<&Path>) -> String {
    if let Some(path) = mcp_config_path
        && let Ok(Some(root)) = read_json_object(path)
        && let Some(servers) = root
            .get("mcpServers")
            .and_then(serde_json::Value::as_object)
    {
        if servers.contains_key("auris-live") {
            return "auris-live".into();
        }
        if servers.contains_key("auris_live") {
            return "auris_live".into();
        }
    }
    "auris-live".into()
}

/// Builds a session-only Antigravity CLI `--settings` JSON object that auto-approves read-only
/// and Undo-reversible Auris live tools while keeping disk/external tools behind `ask`.
///
/// Any existing `permissions` (`allow`, `ask`, `deny`) in `existing_settings_path` are preserved
/// intact so user-defined `deny` or `ask` rules continue to take precedence under Antigravity's
/// `Deny > Ask > Allow` evaluation order. Only the `permissions` key is emitted so other CLI
/// preferences are never overridden.
pub fn build_antigravity_live_session_settings(
    existing_settings_path: Option<&Path>,
    server_name: &str,
) -> serde_json::Value {
    let mut allow = Vec::<String>::new();
    let mut ask = Vec::<String>::new();
    let mut deny = Vec::<String>::new();

    if let Some(path) = existing_settings_path
        && let Ok(Some(root)) = read_json_object(path)
        && let Some(perms) = root
            .get("permissions")
            .and_then(serde_json::Value::as_object)
    {
        extend_string_array(&mut allow, perms.get("allow"));
        extend_string_array(&mut ask, perms.get("ask"));
        extend_string_array(&mut deny, perms.get("deny"));
    }

    push_unique(&mut allow, format!("mcp({server_name}/*)"));
    for tool in LIVE_CONFIRMATION_TOOLS {
        push_unique(&mut ask, format!("mcp({server_name}/{tool})"));
    }

    serde_json::json!({
        "permissions": {
            "allow": allow,
            "ask": ask,
            "deny": deny,
        }
    })
}

/// Writes the session-only Antigravity CLI permission settings file into `launch_dir` and returns
/// its path for passing to `agy --settings <path>`.
pub fn write_antigravity_live_session_settings(
    launch_dir: &Path,
    existing_settings_path: Option<&Path>,
    server_name: &str,
) -> Result<PathBuf, String> {
    let settings = build_antigravity_live_session_settings(existing_settings_path, server_name);
    let path = launch_dir.join("settings-antigravity.json");
    let bytes = serde_json::to_vec_pretty(&settings).map_err(|error| error.to_string())?;
    write_atomic(&path, &bytes)?;
    Ok(path)
}

/// Returns the Claude Code `--allowedTools` entries (`mcp__<server>__<tool>`) for all read-only
/// and Undo-reversible Auris live tools, intentionally omitting [`LIVE_CONFIRMATION_TOOLS`] so
/// saving, exporting, and external file actions stay confirmation-gated.
pub fn claude_code_live_allowed_tools(server_name: &str) -> Vec<String> {
    LIVE_READ_ONLY_TOOLS
        .iter()
        .chain(LIVE_REVERSIBLE_EDIT_TOOLS.iter())
        .map(|tool| format!("mcp__{server_name}__{tool}"))
        .collect()
}

/// Resolves the MCP server name registered for Auris live in Codex's `config.toml`.
///
/// Prefers `"auris-live"`, falls back to `"auris_live"` if only that legacy section is present,
/// and defaults to `"auris-live"`.
pub fn resolve_codex_server_name(config_path: Option<&Path>) -> String {
    if let Some(path) = config_path
        && let Ok(text) = std::fs::read_to_string(path)
    {
        let mut has_hyphen = false;
        let mut has_underscore = false;
        for line in text.lines() {
            let trimmed = line.trim();
            if trimmed == "[mcp_servers.auris-live]" || trimmed == "[mcp_servers.\"auris-live\"]" {
                has_hyphen = true;
            } else if trimmed == "[mcp_servers.auris_live]"
                || trimmed == "[mcp_servers.\"auris_live\"]"
            {
                has_underscore = true;
            }
        }
        if has_hyphen {
            return "auris-live".into();
        }
        if has_underscore {
            return "auris_live".into();
        }
    }
    "auris-live".into()
}

/// Returns session-only Codex CLI `-c` override arguments that auto-approve read-only and
/// Undo-reversible Auris live tools while keeping [`LIVE_CONFIRMATION_TOOLS`] behind `prompt`.
///
/// Codex's `-c key=value` parser splits dotted key paths without TOML key unquoting, so bare
/// server names such as `auris-live` or `auris_live` must be emitted unquoted to merge into the
/// existing `[mcp_servers.<name>]` table rather than creating a quoted server with no transport.
pub fn codex_live_approval_config_args(server_name: &str) -> Vec<String> {
    let mut args = Vec::with_capacity((1 + LIVE_CONFIRMATION_TOOLS.len()) * 2);
    args.push("-c".into());
    args.push(format!(
        "mcp_servers.{server_name}.default_tools_approval_mode=\"approve\""
    ));
    for tool in LIVE_CONFIRMATION_TOOLS {
        args.push("-c".into());
        args.push(format!(
            "mcp_servers.{server_name}.tools.{tool}.approval_mode=\"prompt\""
        ));
    }
    args
}

/// Resolves the MCP server name registered for Auris live in OpenCode's `opencode.json`.
///
/// Prefers `"auris-live"`, falls back to `"auris_live"` if only that legacy key is present, and
/// defaults to `"auris-live"`.
pub fn resolve_opencode_server_name(config_path: Option<&Path>) -> String {
    if let Some(path) = config_path
        && let Ok(Some(root)) = read_json_object(path)
        && let Some(mcp) = root.get("mcp").and_then(serde_json::Value::as_object)
    {
        let servers = mcp
            .get("servers")
            .and_then(serde_json::Value::as_object)
            .unwrap_or(mcp);
        if servers.contains_key("auris-live") || mcp.contains_key("auris-live") {
            return "auris-live".into();
        }
        if servers.contains_key("auris_live") || mcp.contains_key("auris_live") {
            return "auris_live".into();
        }
    }
    "auris-live".into()
}

/// Ensures OpenCode v2 `permissions` rules in `path` auto-allow reversible Auris live tools
/// (`<server>_*` -> `allow`) while keeping [`LIVE_CONFIRMATION_TOOLS`] confirmation-gated
/// (`<server>_<tool>` -> `ask`).
///
/// Any existing user rule matching the same `action` (such as a custom `deny` or `ask`) is
/// preserved untouched. Returns `Ok(true)` if the file was updated, `Ok(false)` if already set.
pub fn ensure_opencode_live_permissions_at(path: &Path, server_name: &str) -> Result<bool, String> {
    let mut root = read_json_object(path)?.unwrap_or_else(|| serde_json::json!({}));
    let Some(obj) = root.as_object_mut() else {
        return Err(format!("{} must contain a JSON object", path.display()));
    };
    let perms = obj
        .entry("permissions".to_string())
        .or_insert_with(|| serde_json::json!([]));
    let Some(rules) = perms.as_array_mut() else {
        // Leave non-array legacy values untouched rather than clobbering user config.
        return Ok(false);
    };

    let has_action = |rules: &[serde_json::Value], action: &str| {
        rules.iter().any(|rule| {
            rule.as_object()
                .and_then(|o| o.get("action"))
                .and_then(serde_json::Value::as_str)
                == Some(action)
        })
    };

    let mut changed = false;
    let wildcard = format!("{server_name}_*");
    if !has_action(rules, &wildcard) {
        rules.push(serde_json::json!({
            "action": wildcard,
            "resource": "*",
            "effect": "allow"
        }));
        changed = true;
    }
    for tool in LIVE_CONFIRMATION_TOOLS {
        let action = format!("{server_name}_{tool}");
        if !has_action(rules, &action) {
            rules.push(serde_json::json!({
                "action": action,
                "resource": "*",
                "effect": "ask"
            }));
            changed = true;
        }
    }

    if changed {
        let bytes = serde_json::to_vec_pretty(&root).map_err(|error| error.to_string())?;
        write_atomic(path, &bytes)?;
    }
    Ok(changed)
}

fn extend_string_array(dst: &mut Vec<String>, value: Option<&serde_json::Value>) {
    let Some(items) = value.and_then(serde_json::Value::as_array) else {
        return;
    };
    for item in items {
        if let Some(s) = item.as_str() {
            push_unique(dst, s.to_owned());
        }
    }
}

fn push_unique(dst: &mut Vec<String>, item: String) {
    if !dst.iter().any(|existing| existing == &item) {
        dst.push(item);
    }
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn setup_target_parsing_accepts_canonical_names_and_aliases() {
        assert_eq!(McpSetupTarget::parse("codex"), Some(McpSetupTarget::Codex));
        assert_eq!(
            McpSetupTarget::parse("ChatGPT"),
            Some(McpSetupTarget::Codex)
        );
        assert_eq!(
            McpSetupTarget::parse("claude"),
            Some(McpSetupTarget::ClaudeDesktop)
        );
        assert_eq!(
            McpSetupTarget::parse("agy"),
            Some(McpSetupTarget::Antigravity)
        );
        assert_eq!(
            McpSetupTarget::parse("opencode"),
            Some(McpSetupTarget::OpenCode)
        );
        assert_eq!(McpSetupTarget::parse("t3"), Some(McpSetupTarget::T3Code));
        assert_eq!(
            McpSetupTarget::parse("t3-code"),
            Some(McpSetupTarget::T3Code)
        );
        assert_eq!(McpSetupTarget::parse("unknown"), None);
    }

    #[test]
    fn inspect_detects_missing_configured_and_needs_update_across_all_formats() {
        let dir = tempfile::tempdir().unwrap();
        let bin_name = if cfg!(windows) {
            "auris-mcp.exe"
        } else {
            "auris-mcp"
        };
        let real_mcp = dir.path().join(bin_name);
        let broken_mcp = dir.path().join("gone").join(bin_name);
        std::fs::write(&real_mcp, b"").unwrap();
        let real_s = real_mcp.to_string_lossy().into_owned();
        let broken_s = broken_mcp.to_string_lossy().into_owned();

        for target in McpSetupTarget::ALL {
            let app = target.representative_app();
            let cfg = dir.path().join(format!("{}.cfg", target.slug()));
            assert_eq!(
                inspect_mcp_registration_at(app, &cfg, &real_s),
                McpInspectStatus::Missing
            );
            assert_eq!(
                ensure_mcp_registered_at(app, &cfg, &broken_s).unwrap(),
                McpRegistration::Registered
            );
            assert_eq!(
                inspect_mcp_registration_at(app, &cfg, &real_s),
                McpInspectStatus::NeedsUpdate {
                    existing_command: broken_s.clone()
                }
            );
            assert_eq!(
                ensure_mcp_registered_at(app, &cfg, &real_s).unwrap(),
                McpRegistration::Updated
            );
            assert_eq!(
                inspect_mcp_registration_at(app, &cfg, &real_s),
                McpInspectStatus::Configured {
                    command: real_s.clone()
                }
            );
        }
    }

    #[test]
    fn live_tool_safety_lists_are_disjoint_and_unknown_tools_fail_closed() {
        let mut seen = std::collections::HashSet::new();
        for &name in LIVE_READ_ONLY_TOOLS {
            assert!(seen.insert(name), "duplicate tool in safety lists: {name}");
            assert_eq!(
                classify_known_live_tool(name),
                Some(LiveToolSafety::ReadOnly)
            );
            assert_eq!(live_tool_safety(name), LiveToolSafety::ReadOnly);
        }
        for &name in LIVE_REVERSIBLE_EDIT_TOOLS {
            assert!(seen.insert(name), "duplicate tool in safety lists: {name}");
            assert_eq!(
                classify_known_live_tool(name),
                Some(LiveToolSafety::ReversibleEdit)
            );
            assert_eq!(live_tool_safety(name), LiveToolSafety::ReversibleEdit);
        }
        for &name in LIVE_CONFIRMATION_TOOLS {
            assert!(seen.insert(name), "duplicate tool in safety lists: {name}");
            assert_eq!(
                classify_known_live_tool(name),
                Some(LiveToolSafety::ExternalOrDisk)
            );
            assert_eq!(live_tool_safety(name), LiveToolSafety::ExternalOrDisk);
        }
        assert_eq!(classify_known_live_tool("future_unclassified_tool"), None);
        assert_eq!(
            live_tool_safety("future_unclassified_tool"),
            LiveToolSafety::ExternalOrDisk
        );
    }

    #[test]
    fn antigravity_session_settings_preserves_existing_rules_and_gates_disk_tools() {
        let dir = tempfile::tempdir().unwrap();
        let existing = dir.path().join("settings.json");
        std::fs::write(
            &existing,
            serde_json::to_vec_pretty(&serde_json::json!({
                "model": "Gemini 4 Neon",
                "trustedWorkspaces": ["C:\\proj"],
                "permissions": {
                    "allow": ["command(git status)"],
                    "ask": ["command(git push)", "mcp(auris-live/live_project)"],
                    "deny": ["write_file(.env)", "mcp(auris-live/remove_track)"]
                }
            }))
            .unwrap(),
        )
        .unwrap();

        let generated = build_antigravity_live_session_settings(Some(&existing), "auris-live");
        let root = generated.as_object().unwrap();
        assert_eq!(
            root.keys().collect::<Vec<_>>(),
            vec!["permissions"],
            "session settings must not override unrelated user preferences"
        );
        let allow: Vec<&str> = generated["permissions"]["allow"]
            .as_array()
            .unwrap()
            .iter()
            .filter_map(serde_json::Value::as_str)
            .collect();
        let ask: Vec<&str> = generated["permissions"]["ask"]
            .as_array()
            .unwrap()
            .iter()
            .filter_map(serde_json::Value::as_str)
            .collect();
        let deny: Vec<&str> = generated["permissions"]["deny"]
            .as_array()
            .unwrap()
            .iter()
            .filter_map(serde_json::Value::as_str)
            .collect();

        assert!(allow.contains(&"command(git status)"));
        assert!(allow.contains(&"mcp(auris-live/*)"));
        assert!(ask.contains(&"command(git push)"));
        assert!(ask.contains(&"mcp(auris-live/live_project)"));
        assert!(ask.contains(&"mcp(auris-live/render)"));
        assert!(ask.contains(&"mcp(auris-live/export_midi)"));
        assert!(ask.contains(&"mcp(auris-live/audio_assets)"));
        assert_eq!(
            ask.iter()
                .filter(|rule| **rule == "mcp(auris-live/live_project)")
                .count(),
            1,
            "existing ask rules must not be duplicated"
        );
        assert_eq!(
            deny,
            vec!["write_file(.env)", "mcp(auris-live/remove_track)"]
        );
    }

    #[test]
    fn resolve_antigravity_server_name_supports_legacy_underscore_key() {
        let dir = tempfile::tempdir().unwrap();
        let cfg = dir.path().join("mcp_config.json");
        std::fs::write(
            &cfg,
            r#"{"mcpServers":{"auris_live":{"command":"auris-mcp","args":["--live"]}}}"#,
        )
        .unwrap();
        assert_eq!(resolve_antigravity_server_name(Some(&cfg)), "auris_live");
        assert_eq!(resolve_antigravity_server_name(None), "auris-live");
    }

    #[test]
    fn claude_code_allowed_tools_includes_reversible_and_omits_confirmation_tools() {
        let allowed = claude_code_live_allowed_tools("auris-live");
        assert!(allowed.contains(&"mcp__auris-live__inspect_project".to_string()));
        assert!(allowed.contains(&"mcp__auris-live__edit_notes".to_string()));
        assert!(allowed.contains(&"mcp__auris-live__mixer_graph".to_string()));
        assert!(allowed.contains(&"mcp__auris-live__live_transport".to_string()));
        for gated in LIVE_CONFIRMATION_TOOLS {
            let formatted = format!("mcp__auris-live__{gated}");
            assert!(
                !allowed.contains(&formatted),
                "confirmation tool {gated} must not be pre-allowed"
            );
        }
    }

    #[test]
    fn codex_approval_args_approve_default_and_prompt_confirmation_tools() {
        let dir = tempfile::tempdir().unwrap();
        let cfg = dir.path().join("config.toml");
        std::fs::write(&cfg, "[mcp_servers.auris_live]\ncommand = \"auris-mcp\"\n").unwrap();
        assert_eq!(resolve_codex_server_name(Some(&cfg)), "auris_live");
        assert_eq!(resolve_codex_server_name(None), "auris-live");

        let args = codex_live_approval_config_args("auris-live");
        assert_eq!(args[0], "-c");
        assert_eq!(
            args[1],
            "mcp_servers.auris-live.default_tools_approval_mode=\"approve\""
        );
        for gated in LIVE_CONFIRMATION_TOOLS {
            let expected = format!("mcp_servers.auris-live.tools.{gated}.approval_mode=\"prompt\"");
            assert!(
                args.contains(&expected),
                "missing prompt override for {gated}"
            );
        }
    }

    #[test]
    fn opencode_live_permissions_merges_without_overwriting_user_rules() {
        let dir = tempfile::tempdir().unwrap();
        let cfg = dir.path().join("opencode.json");
        std::fs::write(
            &cfg,
            serde_json::to_vec_pretty(&serde_json::json!({
                "mcp": {
                    "servers": {
                        "auris-live": {
                            "type": "local",
                            "command": ["auris-mcp", "--live"]
                        }
                    }
                },
                "permissions": [
                    {
                        "action": "auris-live_render",
                        "resource": "*",
                        "effect": "deny"
                    }
                ]
            }))
            .unwrap(),
        )
        .unwrap();

        assert_eq!(resolve_opencode_server_name(Some(&cfg)), "auris-live");
        assert!(ensure_opencode_live_permissions_at(&cfg, "auris-live").unwrap());
        // Second call is a no-op.
        assert!(!ensure_opencode_live_permissions_at(&cfg, "auris-live").unwrap());

        let parsed: serde_json::Value =
            serde_json::from_str(&std::fs::read_to_string(&cfg).unwrap()).unwrap();
        let rules = parsed["permissions"].as_array().unwrap();
        // Existing user `deny` on render must stay `deny` and not be duplicated.
        let render_rules: Vec<_> = rules
            .iter()
            .filter(|r| r["action"] == "auris-live_render")
            .collect();
        assert_eq!(render_rules.len(), 1);
        assert_eq!(render_rules[0]["effect"], "deny");

        assert!(rules.iter().any(|r| {
            r["action"] == "auris-live_*" && r["resource"] == "*" && r["effect"] == "allow"
        }));
        assert!(rules.iter().any(|r| {
            r["action"] == "auris-live_live_project" && r["resource"] == "*" && r["effect"] == "ask"
        }));
    }
}
