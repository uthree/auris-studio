//! External coding-agent MCP configuration discovery, registration, and repair.
//!
//! Keeps `auris-live` (`auris-mcp --live`) registered across supported desktop and CLI coding
//! agents (Codex, Claude Desktop, Claude Code CLI, Antigravity, OpenCode, and T3 Code) so both
//! the desktop UI ("Open in …") and the command line (`auris mcp setup`) share one source of
//! truth. Generic config-file mechanics live in [`atelier_bridge::mcp_setup`]; this module supplies
//! Auris Studio's server spec and live tool safety classifications.

use std::path::{Path, PathBuf};

pub use atelier_bridge::mcp_setup::{
    McpInspectStatus, McpRegistration, McpServerSpec, McpSetupOutcome, McpSetupStatus,
    McpSetupTarget, ToolSafety as LiveToolSafety, ToolSafetyCatalog,
    default_antigravity_cli_settings_path, resolve_antigravity_mcp_config_path,
    resolve_opencode_mcp_config_path, resolve_t3_code_mcp_config_path,
    resolve_windows_claude_config_path,
};

use crate::settings::ExternalAgentApp;

/// Primary MCP server key registered for Auris Studio's live desktop bridge.
pub const AURIS_LIVE_SERVER_NAME: &str = "auris-live";

/// Legacy MCP server key recognized during inspection and repair.
pub const AURIS_LIVE_LEGACY_SERVER_NAME: &str = "auris_live";

/// Executable file stem of the Auris MCP server binary.
pub const AURIS_MCP_BINARY_STEM: &str = "auris-mcp";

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

/// Auris Studio's live MCP tool safety catalog for [`atelier_bridge`].
pub const LIVE_TOOL_SAFETY_CATALOG: ToolSafetyCatalog<'static> = ToolSafetyCatalog {
    read_only: LIVE_READ_ONLY_TOOLS,
    reversible: LIVE_REVERSIBLE_EDIT_TOOLS,
    confirmation: LIVE_CONFIRMATION_TOOLS,
};

/// Builds the [`McpServerSpec`] describing Auris Studio's `auris-live` MCP server.
pub fn auris_mcp_server_spec(mcp_bin: impl Into<String>) -> McpServerSpec {
    McpServerSpec::new(
        AURIS_LIVE_SERVER_NAME,
        mcp_bin,
        vec!["--live".into()],
        AURIS_MCP_BINARY_STEM,
    )
    .with_legacy_name(AURIS_LIVE_LEGACY_SERVER_NAME)
}

/// Default Auris-managed `--mcp-config` path used when launching Claude Code CLI.
fn claude_cli_mcp_config_path() -> PathBuf {
    crate::settings::config_dir()
        .join("live-workspace")
        .join("claude-mcp.json")
}

/// Locates the `auris-mcp` binary to register in external agent MCP configs.
pub fn find_mcp_binary() -> String {
    atelier_bridge::mcp_setup::find_mcp_binary(AURIS_MCP_BINARY_STEM)
}

/// Default MCP configuration file path for each supported external agent.
///
/// `ClaudeCodeCli` uses a dedicated Auris-managed MCP config file passed via `--mcp-config`
/// instead of editing the user's global Claude Code configuration.
pub fn default_mcp_config_path(app: ExternalAgentApp) -> Option<PathBuf> {
    let claude_path = claude_cli_mcp_config_path();
    atelier_bridge::mcp_setup::default_mcp_config_path(app.into(), Some(&claude_path))
}

/// Ensures `auris-live` (`auris-mcp --live`) is registered in `app`'s MCP config file without
/// clobbering any existing user entries.
pub fn ensure_mcp_registered(app: ExternalAgentApp) -> Result<(PathBuf, McpRegistration), String> {
    let spec = auris_mcp_server_spec(find_mcp_binary());
    let claude_path = claude_cli_mcp_config_path();
    atelier_bridge::mcp_setup::ensure_mcp_registered(app.into(), &spec, Some(&claude_path))
}

/// Testable core of [`ensure_mcp_registered`] operating on an explicit config file path.
pub fn ensure_mcp_registered_at(
    app: ExternalAgentApp,
    path: &Path,
    mcp_bin: &str,
) -> Result<McpRegistration, String> {
    let spec = auris_mcp_server_spec(mcp_bin);
    atelier_bridge::mcp_setup::ensure_mcp_registered_at(app.into(), path, &spec)
}

/// Inspects the current `auris-live` MCP registration at `path` without writing any file.
pub fn inspect_mcp_registration_at(
    app: ExternalAgentApp,
    path: &Path,
    mcp_bin: &str,
) -> McpInspectStatus {
    let spec = auris_mcp_server_spec(mcp_bin);
    atelier_bridge::mcp_setup::inspect_mcp_registration_at(app.into(), path, &spec)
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
    let spec = auris_mcp_server_spec(&mcp_bin);
    let outcomes = atelier_bridge::mcp_setup::setup_external_mcp(
        targets,
        &spec,
        include_uninstalled,
        check_only,
    );
    (mcp_bin, outcomes)
}

/// Returns the explicit safety classification for a known live MCP tool name, or `None` if the
/// tool has not been classified yet.
pub fn classify_known_live_tool(name: &str) -> Option<LiveToolSafety> {
    LIVE_TOOL_SAFETY_CATALOG.classify_known(name)
}

/// Returns the safety tier of a live MCP tool, failing closed to [`LiveToolSafety::ExternalOrDisk`]
/// for any unknown tool name.
pub fn live_tool_safety(name: &str) -> LiveToolSafety {
    LIVE_TOOL_SAFETY_CATALOG.safety(name)
}

/// Resolves the MCP server name registered for Auris live in Antigravity's `mcp_config.json`.
///
/// Prefers `"auris-live"`, falls back to `"auris_live"` if only that legacy key is present, and
/// defaults to `"auris-live"`.
pub fn resolve_antigravity_server_name(mcp_config_path: Option<&Path>) -> String {
    let spec = auris_mcp_server_spec(AURIS_MCP_BINARY_STEM);
    atelier_bridge::mcp_setup::resolve_antigravity_server_name(mcp_config_path, &spec)
}

/// Builds a session-only Antigravity CLI `--settings` JSON object that auto-approves read-only
/// and Undo-reversible Auris live tools while keeping disk/external tools behind `ask`.
pub fn build_antigravity_live_session_settings(
    existing_settings_path: Option<&Path>,
    server_name: &str,
) -> serde_json::Value {
    atelier_bridge::mcp_setup::build_antigravity_session_settings(
        existing_settings_path,
        server_name,
        LIVE_CONFIRMATION_TOOLS,
    )
}

/// Writes the session-only Antigravity CLI permission settings file into `launch_dir` and returns
/// its path for passing to `agy --settings <path>`.
pub fn write_antigravity_live_session_settings(
    launch_dir: &Path,
    existing_settings_path: Option<&Path>,
    server_name: &str,
) -> Result<PathBuf, String> {
    atelier_bridge::mcp_setup::write_antigravity_session_settings(
        launch_dir,
        existing_settings_path,
        server_name,
        LIVE_CONFIRMATION_TOOLS,
    )
}

/// Returns the Claude Code `--allowedTools` entries (`mcp__<server>__<tool>`) for all read-only
/// and Undo-reversible Auris live tools, intentionally omitting [`LIVE_CONFIRMATION_TOOLS`] so
/// saving, exporting, and external file actions stay confirmation-gated.
pub fn claude_code_live_allowed_tools(server_name: &str) -> Vec<String> {
    atelier_bridge::mcp_setup::claude_code_allowed_tools(server_name, &LIVE_TOOL_SAFETY_CATALOG)
}

/// Resolves the MCP server name registered for Auris live in Codex's `config.toml`.
///
/// Prefers `"auris-live"`, falls back to `"auris_live"` if only that legacy section is present,
/// and defaults to `"auris-live"`.
pub fn resolve_codex_server_name(config_path: Option<&Path>) -> String {
    let spec = auris_mcp_server_spec(AURIS_MCP_BINARY_STEM);
    atelier_bridge::mcp_setup::resolve_codex_server_name(config_path, &spec)
}

/// Returns session-only Codex CLI `-c` override arguments that auto-approve read-only and
/// Undo-reversible Auris live tools while keeping [`LIVE_CONFIRMATION_TOOLS`] behind `prompt`.
pub fn codex_live_approval_config_args(server_name: &str) -> Vec<String> {
    atelier_bridge::mcp_setup::codex_approval_config_args(server_name, LIVE_CONFIRMATION_TOOLS)
}

/// Resolves the MCP server name registered for Auris live in OpenCode's `opencode.json`.
///
/// Prefers `"auris-live"`, falls back to `"auris_live"` if only that legacy key is present, and
/// defaults to `"auris-live"`.
pub fn resolve_opencode_server_name(config_path: Option<&Path>) -> String {
    let spec = auris_mcp_server_spec(AURIS_MCP_BINARY_STEM);
    atelier_bridge::mcp_setup::resolve_opencode_server_name(config_path, &spec)
}

/// Ensures OpenCode v2 `permissions` rules in `path` auto-allow reversible Auris live tools
/// (`<server>_*` -> `allow`) while keeping [`LIVE_CONFIRMATION_TOOLS`] confirmation-gated
/// (`<server>_<tool>` -> `ask`).
pub fn ensure_opencode_live_permissions_at(path: &Path, server_name: &str) -> Result<bool, String> {
    atelier_bridge::mcp_setup::ensure_opencode_permissions_at(
        path,
        server_name,
        LIVE_CONFIRMATION_TOOLS,
    )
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
            let app: ExternalAgentApp = target.representative_app().into();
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
