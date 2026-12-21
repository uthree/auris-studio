//! `auris mcp setup` — register or repair `auris-live` (`auris-mcp --live`) across installed
//! external coding agents (Codex, Claude Desktop, Antigravity, OpenCode, and T3 Code).

use std::io::Write;

use auris_session::external_mcp::{
    McpSetupOutcome, McpSetupStatus, McpSetupTarget, setup_external_mcp,
};

use crate::{pad, printed};

const USAGE: &str = "\
auris mcp setup — register or repair `auris-live` (`auris-mcp --live`) in external coding agents

USAGE
    auris mcp setup [options]

OPTIONS
    --check                   Inspect current registrations without modifying files
    --all                     Register for all supported agents even if not installed yet
    --target <names>          Comma-separated or repeated targets:
                              codex, claude, antigravity, opencode, t3
    --mcp-bin <path>          Explicit path to `auris-mcp` binary
    --json                    Print machine-readable JSON
    -h, --help                Show this message";

#[derive(Debug, Default, PartialEq, Eq)]
struct SetupOptions {
    check: bool,
    all: bool,
    json: bool,
    show_help: bool,
    mcp_bin: Option<String>,
    targets: Vec<McpSetupTarget>,
}

fn parse_setup_args(args: &[String]) -> Result<SetupOptions, String> {
    let mut opts = SetupOptions::default();
    let mut index = 0;
    while index < args.len() {
        match args[index].as_str() {
            "-h" | "--help" => {
                opts.show_help = true;
                return Ok(opts);
            }
            "--check" => opts.check = true,
            "--all" => opts.all = true,
            "--json" => opts.json = true,
            "--mcp-bin" => {
                let value = args
                    .get(index + 1)
                    .ok_or_else(|| "--mcp-bin requires a path".to_string())?;
                opts.mcp_bin = Some(value.clone());
                index += 1;
            }
            "--target" => {
                let valid = McpSetupTarget::ALL
                    .iter()
                    .map(|target| target.slug())
                    .collect::<Vec<_>>()
                    .join(", ");
                let value = args
                    .get(index + 1)
                    .ok_or_else(|| format!("--target requires one or more names ({valid})"))?;
                for raw in value.split(',') {
                    let trimmed = raw.trim();
                    if trimmed.is_empty() {
                        continue;
                    }
                    let parsed = McpSetupTarget::parse(trimmed).ok_or_else(|| {
                        format!("unknown MCP target '{trimmed}' (expected one of: {valid})")
                    })?;
                    if !opts.targets.contains(&parsed) {
                        opts.targets.push(parsed);
                    }
                }
                index += 1;
            }
            other => {
                return Err(format!(
                    "unknown option '{other}' for `auris mcp setup` (try `auris mcp setup --help`)"
                ));
            }
        }
        index += 1;
    }
    Ok(opts)
}

/// Entry point for `auris mcp …`.
pub(crate) fn run(args: &[String]) -> Result<(), String> {
    let Some(sub) = args.get(1).map(String::as_str) else {
        return printed(writeln!(std::io::stdout(), "{USAGE}"));
    };
    match sub {
        "-h" | "--help" | "help" => printed(writeln!(std::io::stdout(), "{USAGE}")),
        "setup" => run_setup(&args[2..]),
        other => Err(format!(
            "unknown subcommand `auris mcp {other}` (expected `setup`)"
        )),
    }
}

fn run_setup(args: &[String]) -> Result<(), String> {
    let opts = parse_setup_args(args)?;
    if opts.show_help {
        return printed(writeln!(std::io::stdout(), "{USAGE}"));
    }

    let explicit_targets = !opts.targets.is_empty();
    let targets: Vec<McpSetupTarget> = if explicit_targets {
        opts.targets.clone()
    } else {
        McpSetupTarget::ALL.to_vec()
    };
    // Explicit `--target` requests should configure the named app even if its directory has not
    // been created yet; bare `auris mcp setup` only touches installed apps unless `--all` is set.
    let include_uninstalled = opts.all || explicit_targets;

    let (mcp_bin, outcomes) = setup_external_mcp(
        &targets,
        include_uninstalled,
        opts.check,
        opts.mcp_bin.as_deref(),
    );

    if opts.json {
        let payload = serde_json::json!({
            "mcp_bin": mcp_bin,
            "check": opts.check,
            "targets": outcomes,
        });
        let text = serde_json::to_string_pretty(&payload).map_err(|error| error.to_string())?;
        printed(writeln!(std::io::stdout(), "{text}"))?;
    } else {
        printed(write_human_report(
            &mut std::io::stdout(),
            &mcp_bin,
            opts.check,
            &outcomes,
        ))?;
    }

    let any_failed = outcomes
        .iter()
        .any(|item| matches!(item.outcome, McpSetupStatus::Failed { .. }));
    if any_failed {
        Err("one or more MCP configurations could not be updated".into())
    } else {
        Ok(())
    }
}

fn write_human_report(
    out: &mut impl Write,
    mcp_bin: &str,
    check_only: bool,
    outcomes: &[McpSetupOutcome],
) -> std::io::Result<()> {
    writeln!(out, "auris-live binary: {mcp_bin} --live")?;
    writeln!(out)?;
    for item in outcomes {
        let label = pad(item.target.display_name(), 28);
        let status = match &item.outcome {
            McpSetupStatus::Registered => "registered",
            McpSetupStatus::Updated => "updated",
            McpSetupStatus::AlreadyConfigured => "ok",
            McpSetupStatus::SkippedNotInstalled => "not installed",
            McpSetupStatus::Missing => "missing",
            McpSetupStatus::NeedsUpdate { .. } => "needs update",
            McpSetupStatus::Failed { .. } => "error",
        };
        let path_text = item
            .config_path
            .as_deref()
            .map(|path| path.display().to_string())
            .unwrap_or_else(|| "(unknown path)".into());
        writeln!(out, "  {label}  {:<14}  {path_text}", status)?;
        match &item.outcome {
            McpSetupStatus::NeedsUpdate { existing_command } => {
                writeln!(out, "      current command: {existing_command}")?;
            }
            McpSetupStatus::Failed { error } => {
                writeln!(out, "      {error}")?;
            }
            _ => {}
        }
    }
    let changed = outcomes.iter().any(|item| {
        matches!(
            item.outcome,
            McpSetupStatus::Registered | McpSetupStatus::Updated
        )
    });
    if !check_only && changed {
        writeln!(out)?;
        writeln!(
            out,
            "Restart any already-open desktop apps (Claude Desktop, Antigravity, Codex, T3 Code) so they reload the updated MCP configuration."
        )?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_setup_args_handles_targets_flags_and_errors() {
        let args: Vec<String> = [
            "--check",
            "--json",
            "--target",
            "codex,claude",
            "--target",
            "t3",
            "--mcp-bin",
            "/bin/auris-mcp",
        ]
        .into_iter()
        .map(String::from)
        .collect();
        let opts = parse_setup_args(&args).unwrap();
        assert!(opts.check);
        assert!(opts.json);
        assert!(!opts.all);
        assert_eq!(opts.mcp_bin.as_deref(), Some("/bin/auris-mcp"));
        assert_eq!(
            opts.targets,
            vec![
                McpSetupTarget::Codex,
                McpSetupTarget::ClaudeDesktop,
                McpSetupTarget::T3Code
            ]
        );

        let bad: Vec<String> = ["--target", "nope"].into_iter().map(String::from).collect();
        assert!(parse_setup_args(&bad).is_err());
    }
}
