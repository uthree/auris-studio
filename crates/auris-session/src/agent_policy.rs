//! Permission decisions for live agents, including embedded MCP. Standalone saved-file MCP
//! does not consult this policy.

use serde::{Deserialize, Deserializer, Serialize};

/// User-selected behavior for agent operations.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Mode {
    /// Read freely; deny document changes and ask before network access unless allow-listed.
    ReadOnly,
    /// Allow ordinary document edits; ask before removal, replacement or network access.
    #[default]
    Edit,
    /// Review operations needing confirmation with an independent model before asking the user.
    AutoReview,
    /// Investigate and propose a plan; document mutations are denied.
    Plan,
    /// Skip human confirmation and automatic review, while still enforcing deny rules.
    Bypass,
}

impl Mode {
    /// Stable name for commands and model context.
    pub fn name(self) -> &'static str {
        match self {
            Self::ReadOnly => "read_only",
            Self::Edit => "edit",
            Self::AutoReview => "auto_review",
            Self::Plan => "plan",
            Self::Bypass => "bypass",
        }
    }

    /// Cycle ordinary modes. Auto-review and bypass require an explicit selection.
    pub fn next(self) -> Self {
        match self {
            Self::ReadOnly => Self::Edit,
            Self::Edit => Self::Plan,
            Self::Plan | Self::AutoReview | Self::Bypass => Self::ReadOnly,
        }
    }
}

/// Saved permission rules. Exact operation names, `edit_project.*`, or `*` are accepted.
/// Deserialization resets retired grants and carries retired denials to their successors.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Policy {
    /// The selected permission mode.
    pub mode: Mode,
    /// Operations that may run without confirmation, except mutations in read-only and plan mode.
    #[serde(deserialize_with = "deserialize_allow_rules")]
    pub allow: Vec<String>,
    /// Operations that are denied in every mode, including bypass.
    #[serde(deserialize_with = "deserialize_deny_rules")]
    pub deny: Vec<String>,
}

// Saved preferences outlive tool catalogs. Consolidation can broaden an operation, so an old
// grant cannot approve its successor; a denial must still cover the corresponding operations.
const RETIRED_OPERATIONS: &[(&str, &[&str])] = &[
    ("edit_project.add_note", &["edit_project.edit_notes"]),
    ("edit_project.add_notes", &["edit_project.edit_notes"]),
    ("edit_project.remove_notes", &["edit_project.edit_notes"]),
    ("edit_project.replace_notes", &["edit_project.edit_notes"]),
    ("edit_project.set_tempo", &["edit_project.edit_timeline"]),
    (
        "edit_project.set_level",
        &["edit_project.mixer_graph.set_strip"],
    ),
    (
        "edit_project.set_track_state",
        &["edit_project.mixer_graph.set_strip"],
    ),
    (
        "edit_project.read_mixer_graph",
        &["edit_project.mixer_graph.read"],
    ),
    (
        "edit_project.connect_mixer",
        &[
            "edit_project.mixer_graph.connect",
            "edit_project.mixer_graph.set_outputs",
            "edit_project.mixer_graph.add_output",
            "edit_project.mixer_graph.set_sidechain",
        ],
    ),
    (
        "edit_project.disconnect_mixer",
        &[
            "edit_project.mixer_graph.disconnect",
            "edit_project.mixer_graph.set_outputs",
            "edit_project.mixer_graph.set_sidechain",
        ],
    ),
    (
        "edit_project.add_mixer_effect",
        &["edit_project.mixer_graph.add_effect"],
    ),
    (
        "edit_project.remove_mixer_effect",
        &["edit_project.mixer_graph.remove_effect"],
    ),
    (
        "edit_project.move_mixer_effect",
        &["edit_project.mixer_graph.move_effect"],
    ),
    (
        "edit_project.enable_mixer_effect",
        &["edit_project.mixer_graph.enable_effect"],
    ),
    (
        "edit_project.set_mixer_output",
        &["edit_project.mixer_graph.set_output"],
    ),
    (
        "edit_project.mixer_effect_parameters",
        &["edit_project.mixer_graph.parameters"],
    ),
    (
        "edit_project.set_mixer_effect_parameter",
        &["edit_project.mixer_graph.set_parameter"],
    ),
    (
        "edit_project.set_mixer_track",
        &["edit_project.mixer_graph.set_strip"],
    ),
    (
        "edit_project.create_piano_cover",
        &["edit_project.import_transcription"],
    ),
    ("transcribe_audio", &[]),
    ("list_instruments", &["search_instruments"]),
    ("similar_instruments", &["search_instruments"]),
    // A send is an output with a level and a tap of its own now, so a denial of one is a denial
    // of the other.
    (
        "edit_project.mixer_graph.add_send",
        &["edit_project.mixer_graph.add_output"],
    ),
    (
        "edit_project.mixer_graph.set_send",
        &["edit_project.mixer_graph.set_output"],
    ),
    // Gone with nothing in their place: the whole-song composer and its two reference doors, and
    // the stored title only an agent could rename.
    ("edit_project.compose", &[]),
    ("list_presets", &[]),
    ("spec_reference", &[]),
    ("edit_project.rename_project", &[]),
    // Experiments that never left their opt-in: candidate rounds, the phrase variation they
    // compared, and the arrangement harness.
    ("edit_project.candidates", &[]),
    ("edit_project.phrase_variation", &[]),
    ("edit_project.arrangement", &[]),
];

fn retired_successors(operation: &str) -> Option<&'static [&'static str]> {
    RETIRED_OPERATIONS
        .iter()
        .find_map(|(retired, successors)| (*retired == operation).then_some(*successors))
}

fn deserialize_allow_rules<'de, D: Deserializer<'de>>(
    deserializer: D,
) -> Result<Vec<String>, D::Error> {
    let mut rules = Vec::<String>::deserialize(deserializer)?;
    rules.retain(|rule| retired_successors(rule).is_none());
    Ok(rules)
}

fn deserialize_deny_rules<'de, D: Deserializer<'de>>(
    deserializer: D,
) -> Result<Vec<String>, D::Error> {
    let mut rules = Vec::<String>::new();
    for rule in Vec::<String>::deserialize(deserializer)? {
        let unchanged = [rule.as_str()];
        for successor in retired_successors(&rule).unwrap_or(&unchanged) {
            if !rules.iter().any(|name| name == successor) {
                rules.push((*successor).to_owned());
            }
        }
    }
    Ok(rules)
}

/// The permission decision before an operation runs.
#[derive(Debug, PartialEq, Eq)]
pub enum Decision {
    /// Execute without a confirmation.
    Allow,
    /// Wait for an explicit user answer.
    Ask,
    /// Ask an independent reviewer; uncertainty falls back to user confirmation.
    Review,
    /// Refuse and explain the constraint to the model.
    Deny(String),
}

/// The classified, validated operation behind a tool call.
#[derive(Clone, Debug)]
pub struct Operation {
    /// Exact rule name, such as `edit_project.remove_track`.
    pub name: String,
    /// Whether it changes the document.
    pub mutating: bool,
    /// Whether it removes existing content, replaces the arrangement, or uses the network.
    pub confirm: bool,
}

/// Every operation exposed by the live agent, for rule editing and validation.
pub const OPERATIONS: &[&str] = &[
    "production_record",
    "edit_project.suggest_harmony",
    "edit_project.accompaniment",
    "edit_project.analyze_lyrics",
    "edit_project.diagnose_song",
    "edit_project.repair_lyrics",
    "edit_project.source_material",
    "edit_project.report_status",
    "edit_project.melody_shape",
    "edit_project.lyric_accent",
    "edit_project.lyric_rhythm",
    "edit_project.arrangement_shape",
    "edit_project.edit_harmony",
    "edit_project.list_voices",
    "edit_project.measure_voice_range",
    "edit_project.search_voices",
    "edit_project.inspect_singer",
    "edit_project.set_singer_voice",
    "edit_project.write_lyrics",
    "edit_project.edit_lyrics",
    "edit_project.edit_comments",
    "edit_project.sing",
    "read_report",
    "edit_project.import_transcription",
    "export_audio_attachment",
    "edit_project.mixer_graph.read",
    "edit_project.mixer_graph.set_outputs",
    "edit_project.mixer_graph.add_output",
    "edit_project.mixer_graph.set_sidechain",
    "edit_project.mixer_graph.connect",
    "edit_project.mixer_graph.disconnect",
    "edit_project.mixer_graph.add_effect",
    "edit_project.mixer_graph.remove_effect",
    "edit_project.mixer_graph.move_effect",
    "edit_project.mixer_graph.enable_effect",
    "edit_project.mixer_graph.set_output",
    "edit_project.mixer_graph.parameters",
    "edit_project.mixer_graph.set_parameter",
    "edit_project.mixer_graph.set_parameters",
    "edit_project.mixer_graph.set_strip",
    "edit_project.mixer_graph.batch",
    "edit_project.inspect",
    "edit_project.inspect_audio",
    "edit_project.mix_balance",
    "edit_project.modulation_spectrum",
    "edit_project.lint_project",
    "edit_project.apply_lint_fixes",
    "edit_project.ignore_lint",
    "edit_project.listen",
    "edit_project.checkpoints",
    "edit_project.import_audio",
    "edit_project.load_sample",
    "edit_project.edit_sample_map",
    "edit_project.audio_assets",
    "edit_project.sound_design",
    "edit_project.import_midi",
    "edit_project.render",
    "edit_project.execution_trace",
    "edit_project.preview",
    "edit_project.export_midi",
    "edit_project.export_timeline",
    "edit_project.verify_render",
    "edit_project.workspace",
    "edit_project.read_notes",
    "edit_project.history",
    "edit_project.edit_notes",
    "edit_project.automation",
    "edit_project.edit_recipe",
    "edit_project.set_drum_assignment",
    "edit_project.edit_vocal_notes",
    "edit_project.edit_clip",
    "edit_project.edit_clip_curve",
    "edit_project.edit_dynamics",
    "edit_project.edit_glissando",
    "edit_project.edit_timeline",
    "edit_project.add_track",
    "edit_project.rename_track",
    "edit_project.remove_track",
    "edit_project.layer",
    "edit_project.set_instrument",
    "edit_project.inspect_instrument",
    "edit_project.set_instrument_params",
    "edit_project.plugin_state",
    "edit_project.design_sfx",
    "edit_project.normalize_mix",
    "edit_project.compose_cue",
    "edit_project.add_clip",
    "edit_project.generate_phrase",
    "edit_project.setup_tracks",
    "edit_project.set_harmony",
    "edit_project.generate_phrases",
    "edit_project.edit_clips",
    "edit_project.write_lyrics_batch",
    "edit_project.search_drums",
    "edit_project.search_instruments_batch",
    "edit_project.inspect_performance",
    "edit_project.suggest_issue_report",
    "edit_project.offer_choices",
    "edit_project.set_performance",
    "edit_project.set_loop",
    "search_instruments",
    "instrument_diagnostics",
    "list_progressions",
    "search_documentation",
    "tool_help",
    "discover_tools",
    "capabilities",
    "search_internet",
    "read_web_page",
    "cli_command",
    "script_tools",
    "cli_file_change",
    "cli_file_read",
    "external_mcp",
];

impl Operation {
    /// Validate the command before assigning permissions; unknown tools fail closed.
    pub fn parse(tool: &str, args: &serde_json::Value) -> Result<Self, String> {
        if tool == "edit_project" {
            let object = args.as_object().ok_or("Expected tool arguments")?;
            let command = object.get("command").ok_or("missing field `command`")?;
            if object.len() != 1 {
                return Err("Expected only the command field".into());
            }
            let parsed: crate::live_agent::Command =
                serde_json::from_value(command.clone()).map_err(|e| e.to_string())?;
            let action = command["action"].as_str().ok_or("Missing action")?;
            if let crate::live_agent::Command::MixerGraph { operation } = &parsed {
                return Ok(Self {
                    name: format!("edit_project.mixer_graph.{}", operation.operation_name()),
                    mutating: !operation.is_read_only(),
                    confirm: operation.requires_confirmation(),
                });
            }
            let mutating = parsed.is_mutating();
            let confirm = matches!(
                &parsed,
                crate::live_agent::Command::ExecutionTrace {
                    operation: crate::execution_trace::TraceOperation::Start
                }
            ) || matches!(&parsed, crate::live_agent::Command::AudioAssets { operation } if operation.requires_confirmation())
                || matches!(&parsed, crate::live_agent::Command::Checkpoints { operation, .. } if operation.is_mutating())
                || matches!(&parsed, crate::live_agent::Command::History { .. } if mutating)
                || matches!(&parsed, crate::live_agent::Command::EditClip { operation, .. } if operation.requires_confirmation())
                || matches!(&parsed, crate::live_agent::Command::EditClips { operations } if operations.iter().any(|item| item.operation.requires_confirmation()))
                || matches!(&parsed, crate::live_agent::Command::EditComments { operation } if operation.requires_confirmation())
                || matches!(&parsed, crate::live_agent::Command::EditNotes { edits, .. } if edits.iter().any(crate::live_agent::note_editing::NoteEdit::requires_confirmation))
                // A local file is asked about because it could be anything on the machine; a
                // project-workspace path cannot, so reading and writing there is free.
                || (matches!(
                    parsed,
                    crate::live_agent::Command::ImportAudio { .. }
                        | crate::live_agent::Command::LoadSample { .. }
                        | crate::live_agent::Command::ImportMidi { .. }
                        | crate::live_agent::Command::Render { .. }
                        | crate::live_agent::Command::ExportMidi { .. }
                        | crate::live_agent::Command::ExportTimeline { .. }
                        | crate::live_agent::Command::VerifyRender { .. }
                ) && !parsed.uses_only_workspace())
                || (matches!(
                    &parsed,
                    crate::live_agent::Command::SearchInstruments { request, .. } if request.audio.is_some()
                ) && !parsed.uses_only_workspace())
                || (matches!(
                    &parsed,
                    crate::live_agent::Command::SearchInstrumentsBatch { requests, .. }
                        if requests.iter().any(|request| request.audio.is_some())
                ) && !parsed.uses_only_workspace())
                // Silencing a check is the user's call: the agent proposes it, the user confirms.
                || matches!(
                    parsed,
                    crate::live_agent::Command::IgnoreLint { .. }
                        | crate::live_agent::Command::RemoveTrack { .. }
                );
            Ok(Self {
                name: if matches!(action, "search_instruments" | "instrument_diagnostics") {
                    action.into()
                } else {
                    format!("edit_project.{action}")
                },
                mutating,
                confirm,
            })
        } else if !tool.contains('.') && OPERATIONS.contains(&tool) {
            Ok(Self {
                name: tool.into(),
                mutating: matches!(tool, "cli_command" | "cli_file_change" | "external_mcp")
                    || (tool == "script_tools"
                        && matches!(args["operation"]["kind"].as_str(), Some("register" | "run")))
                    || (tool == "production_record" && args["operation"]["kind"] != "read"),
                // A native read is free only inside the folder the CLI works in. The worker
                // decides that from the path the CLI asked for, and says so here; anything
                // else — another project, a home directory's keys — asks like a network call.
                confirm: matches!(
                    tool,
                    "search_internet"
                        | "read_web_page"
                        | "cli_command"
                        | "cli_file_change"
                        | "external_mcp"
                ) || (tool == "cli_file_read" && args["within_project"] != true),
            })
        } else {
            Err(format!("Tool '{tool}' is not available to the live agent"))
        }
    }
}

impl Policy {
    /// Enforce deny rules first, then the mode, allow rules, and ordinary defaults.
    pub fn decide(&self, operation: &Operation) -> Decision {
        if let Some(unknown) = self.allow.iter().chain(&self.deny).find(|rule| {
            !OPERATIONS.contains(&rule.as_str())
                && !["*", "edit_project.*"].contains(&rule.as_str())
        }) {
            return Decision::Deny(format!(
                "Unknown permission operation '{unknown}'; update the permission rules before using agent tools"
            ));
        }
        let matches = |rules: &[String]| {
            rules.iter().any(|rule| {
                rule == "*"
                    || rule == &operation.name
                    || (rule == "edit_project.*" && operation.name.starts_with("edit_project."))
            })
        };
        if matches(&self.deny) {
            return Decision::Deny(format!(
                "{} is prohibited by the user's deny list. Do not retry it.",
                operation.name
            ));
        }
        if self.mode == Mode::ReadOnly && operation.mutating {
            return Decision::Deny("Read-only mode does not permit changes or command approvals. Switch to Edit mode before requesting this operation.".into());
        }
        if self.mode == Mode::Plan && operation.mutating {
            return Decision::Deny("Plan mode does not permit changes or command approvals. Inspect and present a plan; the user must switch modes before execution.".into());
        }
        if self.mode == Mode::Bypass
            || matches(&self.allow)
            || (!operation.mutating && !operation.confirm)
            || (matches!(self.mode, Mode::Edit | Mode::AutoReview)
                && operation.mutating
                && !operation.confirm)
        {
            Decision::Allow
        } else if self.mode == Mode::AutoReview {
            Decision::Review
        } else {
            Decision::Ask
        }
    }

    /// Set one exact operation to default, allowed or denied. Removes the opposite exact rule.
    pub fn set_rule(&mut self, operation: &str, allow: Option<bool>) -> Result<(), String> {
        if !OPERATIONS.contains(&operation)
            && !["*", "edit_project.*"].contains(&operation)
            && !(allow.is_none()
                && self
                    .allow
                    .iter()
                    .chain(&self.deny)
                    .any(|name| name == operation))
        {
            return Err("Unknown operation name".into());
        }
        self.allow.retain(|name| name != operation);
        self.deny.retain(|name| name != operation);
        match allow {
            Some(true) => self.allow.push(operation.into()),
            Some(false) => self.deny.push(operation.into()),
            None => {}
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn harmony_suggestions_are_available_in_read_only_and_plan_modes() {
        use super::*;
        let operation = Operation::parse(
            "edit_project",
            &serde_json::json!({"command":{
                "action":"suggest_harmony","request":{"melody_clips":[1],"start_bar":1,"bars":4}
            }}),
        )
        .unwrap();
        assert!(!operation.mutating);
        for mode in [Mode::ReadOnly, Mode::Plan, Mode::Edit] {
            assert_eq!(
                Policy {
                    mode,
                    ..Default::default()
                }
                .decide(&operation),
                Decision::Allow
            );
        }
    }

    #[test]
    fn accompaniment_is_one_edit_operation_in_every_live_policy_mode() {
        use super::*;
        let operation = Operation::parse(
            "edit_project",
            &serde_json::json!({"command":{
                "action":"accompaniment","expected_revision":"revision","protected_clips":[1],"foreground_clips":[1],
                "operation":{"kind":"regenerate","clips":[2]}
            }}),
        )
        .unwrap();
        assert!(operation.mutating);
        for mode in [Mode::ReadOnly, Mode::Plan] {
            assert!(matches!(
                Policy {
                    mode,
                    ..Default::default()
                }
                .decide(&operation),
                Decision::Deny(_)
            ));
        }
        assert_eq!(
            Policy {
                mode: Mode::Edit,
                ..Default::default()
            }
            .decide(&operation),
            Decision::Allow
        );
    }
    #[test]
    fn live_history_read_is_inspection_and_reversal_requires_edit_permission() {
        use super::*;
        let parse = |operation| {
            Operation::parse(
                "edit_project",
                &serde_json::json!({"command":{"action":"history","operation":operation}}),
            )
            .unwrap()
        };
        let read = parse(serde_json::json!({"kind":"read"}));
        let undo = parse(serde_json::json!({"kind":"undo","group":1,"expected_revision":2}));
        let policy = Policy {
            mode: Mode::ReadOnly,
            ..Default::default()
        };
        assert_eq!(policy.decide(&read), Decision::Allow);
        assert!(matches!(policy.decide(&undo), Decision::Deny(_)));
        assert!(undo.confirm);
    }
    use super::*;

    #[test]
    fn all_retired_rules_migrate_without_widening_grants_or_losing_denials() {
        for (retired, successors) in RETIRED_OPERATIONS {
            assert!(!OPERATIONS.contains(retired));
            let mut deny = vec![*retired];
            deny.extend(successors.iter().take(1).copied());
            let policy: Policy = serde_json::from_value(serde_json::json!({
                "mode":"bypass",
                "allow":[retired, "edit_project.listen"],
                "deny":deny
            }))
            .unwrap();
            assert_eq!(policy.allow, ["edit_project.listen"], "{retired}");
            assert_eq!(policy.deny, *successors, "{retired}");
            for successor in *successors {
                assert!(OPERATIONS.contains(successor), "{retired}: {successor}");
                let operation = Operation {
                    name: (*successor).into(),
                    mutating: true,
                    confirm: true,
                };
                assert!(matches!(policy.decide(&operation), Decision::Deny(_)));
            }
            let saved = serde_json::to_string(&policy).unwrap();
            assert_eq!(serde_json::from_str::<Policy>(&saved).unwrap(), policy);
        }
    }

    /// Every operation name a build has ever offered, whether or not it still does.
    ///
    /// A saved rule outlives the catalog it was written against, and a rule naming an operation
    /// nobody knows denies every tool call. So a name is written here the day it joins
    /// `OPERATIONS` and never taken out: the test below then fails for whoever removes an
    /// operation without retiring it. Versions 0.8.0 to 0.21.0 are all here.
    const EVER_OFFERED: &[&str] = &[
        "capabilities",
        "cli_command",
        "cli_file_change",
        "cli_file_read",
        "external_mcp",
        "discover_tools",
        "script_tools",
        "edit_project.accompaniment",
        "edit_project.add_clip",
        "edit_project.add_note",
        "edit_project.add_notes",
        "edit_project.add_track",
        "edit_project.analyze_lyrics",
        "edit_project.apply_lint_fixes",
        "edit_project.arrangement",
        "edit_project.arrangement_shape",
        "edit_project.audio_assets",
        "edit_project.automation",
        "edit_project.candidates",
        "edit_project.checkpoints",
        "edit_project.compose",
        "edit_project.compose_cue",
        "edit_project.design_sfx",
        "edit_project.diagnose_song",
        "edit_project.edit_clip",
        "edit_project.edit_clip_curve",
        "edit_project.edit_comments",
        "edit_project.edit_dynamics",
        "edit_project.edit_glissando",
        "edit_project.edit_harmony",
        "edit_project.edit_lyrics",
        "edit_project.edit_notes",
        "edit_project.edit_recipe",
        "edit_project.edit_sample_map",
        "edit_project.edit_timeline",
        "edit_project.edit_vocal_notes",
        "edit_project.execution_trace",
        "edit_project.export_midi",
        "edit_project.export_timeline",
        "edit_project.generate_phrase",
        "edit_project.history",
        "edit_project.ignore_lint",
        "edit_project.import_audio",
        "edit_project.import_midi",
        "edit_project.import_transcription",
        "edit_project.inspect",
        "edit_project.inspect_audio",
        "edit_project.inspect_instrument",
        "edit_project.inspect_performance",
        "edit_project.inspect_singer",
        "edit_project.layer",
        "edit_project.lint_project",
        "edit_project.list_voices",
        "edit_project.listen",
        "edit_project.load_sample",
        "edit_project.lyric_accent",
        "edit_project.lyric_rhythm",
        "edit_project.measure_voice_range",
        "edit_project.melody_shape",
        "edit_project.mix_balance",
        "edit_project.mixer_graph.add_effect",
        "edit_project.mixer_graph.add_output",
        "edit_project.mixer_graph.add_send",
        "edit_project.mixer_graph.batch",
        "edit_project.mixer_graph.connect",
        "edit_project.mixer_graph.disconnect",
        "edit_project.mixer_graph.enable_effect",
        "edit_project.mixer_graph.move_effect",
        "edit_project.mixer_graph.parameters",
        "edit_project.mixer_graph.read",
        "edit_project.mixer_graph.remove_effect",
        "edit_project.mixer_graph.set_output",
        "edit_project.mixer_graph.set_outputs",
        "edit_project.mixer_graph.set_parameter",
        "edit_project.mixer_graph.set_parameters",
        "edit_project.mixer_graph.set_send",
        "edit_project.mixer_graph.set_sidechain",
        "edit_project.mixer_graph.set_strip",
        "edit_project.modulation_spectrum",
        "edit_project.normalize_mix",
        "edit_project.offer_choices",
        "edit_project.phrase_variation",
        "edit_project.plugin_state",
        "edit_project.preview",
        "edit_project.read_notes",
        "edit_project.remove_notes",
        "edit_project.remove_track",
        "edit_project.rename_project",
        "edit_project.rename_track",
        "edit_project.render",
        "edit_project.repair_lyrics",
        "edit_project.replace_notes",
        "edit_project.report_status",
        "edit_project.set_drum_assignment",
        "edit_project.set_instrument",
        "edit_project.set_instrument_params",
        "edit_project.set_level",
        "edit_project.set_loop",
        "edit_project.set_performance",
        "edit_project.set_singer_voice",
        "edit_project.set_tempo",
        "edit_project.set_track_state",
        "edit_project.sing",
        "edit_project.sound_design",
        "edit_project.source_material",
        "edit_project.suggest_harmony",
        "edit_project.suggest_issue_report",
        "edit_project.verify_render",
        "edit_project.workspace",
        "edit_project.write_lyrics",
        "edit_project.write_lyrics_batch",
        "edit_project.setup_tracks",
        "edit_project.set_harmony",
        "edit_project.generate_phrases",
        "edit_project.edit_clips",
        "edit_project.search_voices",
        "edit_project.search_drums",
        "edit_project.search_instruments_batch",
        "export_audio_attachment",
        "instrument_diagnostics",
        "list_instruments",
        "list_presets",
        "list_progressions",
        "production_record",
        "read_report",
        "read_web_page",
        "search_documentation",
        "search_instruments",
        "search_internet",
        "similar_instruments",
        "spec_reference",
        "tool_help",
        "transcribe_audio",
    ];

    #[test]
    fn every_operation_ever_offered_is_still_known_or_retired() {
        use super::*;
        for name in OPERATIONS {
            assert!(
                EVER_OFFERED.contains(name),
                "{name} is new: add it to EVER_OFFERED, so that removing it later is noticed"
            );
        }
        for name in EVER_OFFERED {
            assert!(
                OPERATIONS.contains(name) || retired_successors(name).is_some(),
                "{name} was removed without an entry in RETIRED_OPERATIONS; a saved rule naming                  it would deny every agent tool"
            );
        }
    }

    #[test]
    fn a_rule_saved_for_an_operation_since_removed_does_not_stop_the_agent() {
        use super::*;
        let read = Operation {
            name: "edit_project.read_notes".into(),
            mutating: false,
            confirm: false,
        };
        for name in EVER_OFFERED
            .iter()
            .filter(|name| !OPERATIONS.contains(name))
        {
            for field in ["allow", "deny"] {
                let mut saved = serde_json::json!({"mode":"edit"});
                saved[field] = serde_json::json!([name]);
                let policy: Policy = serde_json::from_value(saved).unwrap();
                assert_eq!(policy.decide(&read), Decision::Allow, "{field} {name}");
            }
        }
        // A send's denial follows it to the output it became; the composer's has nowhere to go.
        let policy: Policy = serde_json::from_value(serde_json::json!({"deny":[
            "edit_project.mixer_graph.add_send",
            "edit_project.mixer_graph.set_send",
            "edit_project.compose"
        ]}))
        .unwrap();
        assert_eq!(
            policy.deny,
            [
                "edit_project.mixer_graph.add_output",
                "edit_project.mixer_graph.set_output"
            ]
        );
    }

    #[test]
    fn saved_unknown_rules_still_fail_closed_after_migration() {
        for field in ["allow", "deny"] {
            let mut saved = serde_json::json!({"mode":"bypass"});
            saved[field] =
                serde_json::json!(["edit_project.remove_notes", "edit_project.future_command"]);
            let policy: Policy = serde_json::from_value(saved).unwrap();
            let operation = Operation::parse(
                "edit_project",
                &serde_json::json!({"command":{"action":"inspect"}}),
            )
            .unwrap();
            assert!(matches!(policy.decide(&operation), Decision::Deny(reason)
                if reason.contains("edit_project.future_command")));
        }
        assert!(serde_json::from_value::<Policy>(serde_json::json!({"allow":null})).is_err());
        assert!(serde_json::from_value::<Policy>(serde_json::json!({"deny":[42]})).is_err());
    }

    #[test]
    fn saved_remove_notes_allow_rule_does_not_block_project_inspection() {
        let settings: crate::Settings = serde_json::from_value(serde_json::json!({
            "agent":{"policy":{"mode":"bypass","allow":[
                "edit_project.listen", "edit_project.remove_notes"
            ]}}
        }))
        .unwrap();
        let operation = Operation::parse(
            "edit_project",
            &serde_json::json!({"command":{"action":"inspect"}}),
        )
        .unwrap();
        assert_eq!(settings.agent.policy.decide(&operation), Decision::Allow);
        assert_eq!(settings.agent.policy.mode, Mode::Bypass);
        assert_eq!(settings.agent.policy.allow, ["edit_project.listen"]);
        let saved = serde_json::to_string(&settings).unwrap();
        assert_eq!(
            serde_json::from_str::<crate::Settings>(&saved).unwrap(),
            settings
        );
    }

    #[test]
    fn retired_note_allow_does_not_authorize_the_broader_edit_notes_command() {
        let policy: Policy = serde_json::from_value(serde_json::json!({
            "allow":["edit_project.remove_notes"]
        }))
        .unwrap();
        let operation = Operation::parse(
            "edit_project",
            &serde_json::json!({"command":{"action":"edit_notes","expected_revision":"test","edits":[
                {"kind":"replace","clip":1,"notes":[]}
            ]}}),
        )
        .unwrap();
        assert_eq!(policy.decide(&operation), Decision::Ask);
    }

    #[test]
    fn retired_note_deny_still_protects_notes_without_blocking_inspection() {
        let policy: Policy = serde_json::from_value(serde_json::json!({
            "mode":"bypass", "deny":["edit_project.remove_notes"]
        }))
        .unwrap();
        let inspect = Operation::parse(
            "edit_project",
            &serde_json::json!({"command":{"action":"inspect"}}),
        )
        .unwrap();
        let removal = Operation::parse(
            "edit_project",
            &serde_json::json!({"command":{"action":"edit_notes","expected_revision":"test","edits":[
                {"kind":"patch","clip":1,"remove":[0]}
            ]}}),
        )
        .unwrap();
        assert_eq!(policy.decide(&inspect), Decision::Allow);
        assert_eq!(policy.deny, ["edit_project.edit_notes"]);
        assert!(matches!(policy.decide(&removal), Decision::Deny(_)));
    }

    #[test]
    fn unknown_rules_fail_closed_until_explicitly_deleted() {
        let mut policy = Policy {
            allow: vec!["edit_project.add_notes".into()],
            ..Default::default()
        };
        let operation = Operation::parse(
            "search_documentation",
            &serde_json::json!({"query":"notes"}),
        )
        .unwrap();
        assert!(matches!(policy.decide(&operation), Decision::Deny(_)));
        assert!(
            policy
                .set_rule("edit_project.add_notes", Some(true))
                .is_err()
        );
        policy.set_rule("edit_project.add_notes", None).unwrap();
        assert_eq!(policy.decide(&operation), Decision::Allow);
        assert!(policy.set_rule("invented", None).is_err());
    }

    #[test]
    fn listening_is_a_free_read_that_deny_rules_still_stop() {
        // The audio goes to the model already in the conversation, so no new party is involved.
        let operation = Operation::parse(
            "edit_project",
            &serde_json::json!({"command":{
                "action":"listen","start_bar":1,"bars":4,"compare_to":null
            }}),
        )
        .unwrap();
        assert!(!operation.mutating);
        assert!(!operation.confirm);
        let mut policy = Policy::default();
        assert_eq!(policy.decide(&operation), Decision::Allow);
        policy.set_rule("edit_project.listen", Some(false)).unwrap();
        policy.mode = Mode::Bypass;
        assert!(matches!(policy.decide(&operation), Decision::Deny(_)));
        policy.set_rule("edit_project.listen", Some(true)).unwrap();
        policy.mode = Mode::ReadOnly;
        assert_eq!(policy.decide(&operation), Decision::Allow);
    }

    #[test]
    fn harmony_and_vocals_respect_edit_read_only_plan_and_deny_rules() {
        for command in [
            serde_json::json!({"action":"edit_harmony","start_bar":1,"bars":4,"chords":"| I | V |"}),
            serde_json::json!({"action":"generate_phrase","track":1,"part":"lead","start_bar":1,"bars":4}),
            serde_json::json!({"action":"set_performance","clip":1,"settings":{"swing_percent":62}}),
            serde_json::json!({"action":"set_singer_voice","track":1,"voice":"/voice/test.voicevox.json"}),
            serde_json::json!({"action":"write_lyrics","clip":2,"text":"さくら"}),
            serde_json::json!({"action":"repair_lyrics","target":{"clip":2,"notes":[0]},"expected_revision":"r1","candidates":[{"text":"あ"}],"apply":true}),
            serde_json::json!({"action":"sing","track":1}),
        ] {
            let operation =
                Operation::parse("edit_project", &serde_json::json!({"command":command})).unwrap();
            assert!(operation.mutating);
            assert_eq!(Policy::default().decide(&operation), Decision::Allow);
            for mode in [Mode::ReadOnly, Mode::Plan] {
                assert!(matches!(
                    Policy {
                        mode,
                        ..Default::default()
                    }
                    .decide(&operation),
                    Decision::Deny(_)
                ));
            }
            let policy = Policy {
                mode: Mode::Bypass,
                deny: vec![operation.name.clone()],
                ..Default::default()
            };
            assert!(matches!(policy.decide(&operation), Decision::Deny(_)));
            assert!(OPERATIONS.contains(&operation.name.as_str()));
        }
        for command in [
            serde_json::json!({"action":"list_voices"}),
            serde_json::json!({"action":"measure_voice_range","voice":"/v/a.voicevox.json"}),
            serde_json::json!({"action":"search_voices","targets":{"depth":1.0}}),
            serde_json::json!({"action":"inspect_performance","clip":1}),
            serde_json::json!({"action":"inspect_singer","track":1}),
        ] {
            let operation =
                Operation::parse("edit_project", &serde_json::json!({"command":command})).unwrap();
            assert!(!operation.mutating);
            assert_eq!(
                Policy {
                    mode: Mode::ReadOnly,
                    ..Default::default()
                }
                .decide(&operation),
                Decision::Allow
            );
        }
    }

    #[test]
    fn native_approvals_require_consent_and_auto_review_never_overrides_denials() {
        for tool in ["cli_command", "cli_file_change"] {
            let operation =
                Operation::parse(tool, &serde_json::json!({"backend":"codex"})).unwrap();
            let mut policy = Policy::default();
            assert_eq!(policy.decide(&operation), Decision::Ask);
            policy.mode = Mode::AutoReview;
            assert_eq!(policy.decide(&operation), Decision::Review);
            policy.set_rule(tool, Some(false)).unwrap();
            assert!(matches!(policy.decide(&operation), Decision::Deny(_)));
            policy.set_rule(tool, Some(true)).unwrap();
            for mode in [Mode::ReadOnly, Mode::Plan] {
                policy.mode = mode;
                assert!(matches!(policy.decide(&operation), Decision::Deny(_)));
            }
            policy.mode = Mode::AutoReview;
            assert_eq!(policy.decide(&operation), Decision::Allow);
            assert_eq!(
                serde_json::to_string(&policy.mode).unwrap(),
                "\"auto_review\""
            );
        }
        let policy = Policy {
            mode: Mode::AutoReview,
            ..Policy::default()
        };
        assert_eq!(policy.decide(&edit()), Decision::Allow);
        assert_eq!(
            policy.decide(&Operation::parse("search_internet", &serde_json::json!({})).unwrap()),
            Decision::Review
        );
    }

    #[test]
    fn graph_reads_edits_and_removals_use_the_live_permission_boundary() {
        for (operation, read_only, removal) in [
            (serde_json::json!({"action":"read"}), true, false),
            (
                serde_json::json!({"action":"parameters","node":"effect:3"}),
                true,
                false,
            ),
            (
                serde_json::json!({"action":"connect","source":"track:1","target":"track:2"}),
                false,
                false,
            ),
            (
                serde_json::json!({"action":"disconnect","source":"track:1","target":"track:2"}),
                false,
                true,
            ),
            (
                serde_json::json!({"action":"remove_effect","node":"effect:3"}),
                false,
                true,
            ),
        ] {
            let parsed = Operation::parse(
                "edit_project",
                &serde_json::json!({"command":{"action":"mixer_graph","operation":operation}}),
            )
            .unwrap();
            assert!(OPERATIONS.contains(&parsed.name.as_str()));
            assert_eq!(parsed.mutating, !read_only);
            assert_eq!(parsed.confirm, removal);
            for mode in [Mode::ReadOnly, Mode::Plan] {
                let policy = Policy {
                    mode,
                    allow: vec!["edit_project.*".into()],
                    deny: vec![],
                };
                assert_eq!(matches!(policy.decide(&parsed), Decision::Allow), read_only);
            }
            assert_eq!(
                Policy::default().decide(&parsed),
                if removal {
                    Decision::Ask
                } else {
                    Decision::Allow
                }
            );
        }
    }
    fn edit() -> Operation {
        Operation::parse("edit_project", &serde_json::json!({"command":{"action":"add_track","name":"Lead","kind":"instrument"}})).unwrap()
    }

    #[test]
    fn modes_and_rules_have_explicit_precedence() {
        let mut policy = Policy::default();
        assert_eq!(policy.decide(&edit()), Decision::Allow);
        policy.mode = Mode::ReadOnly;
        assert!(matches!(policy.decide(&edit()), Decision::Deny(_)));
        policy.set_rule("edit_project.*", Some(true)).unwrap();
        assert!(matches!(policy.decide(&edit()), Decision::Deny(_)));
        policy.mode = Mode::Plan;
        assert!(matches!(policy.decide(&edit()), Decision::Deny(_)));
        policy.mode = Mode::Bypass;
        policy
            .set_rule("edit_project.add_track", Some(false))
            .unwrap();
        assert!(matches!(policy.decide(&edit()), Decision::Deny(_)));
    }

    #[test]
    fn read_only_denies_allow_listed_document_changes() {
        let mut policy = Policy {
            mode: Mode::ReadOnly,
            ..Policy::default()
        };
        policy.set_rule("edit_project.*", Some(true)).unwrap();

        assert!(matches!(policy.decide(&edit()), Decision::Deny(_)));
    }

    #[test]
    fn read_only_keeps_network_confirmation_and_exact_allow_rules() {
        let operation = Operation::parse(
            "search_internet",
            &serde_json::json!({"query":"music theory"}),
        )
        .unwrap();
        let mut policy = Policy {
            mode: Mode::ReadOnly,
            ..Policy::default()
        };
        assert_eq!(policy.decide(&operation), Decision::Ask);

        policy.set_rule("search_internet", Some(true)).unwrap();

        assert_eq!(policy.decide(&operation), Decision::Allow);
    }

    #[test]
    fn removal_and_network_require_confirmation_in_edit_mode() {
        for (tool, args) in [
            (
                "edit_project",
                serde_json::json!({"command":{"action":"remove_track","track":1}}),
            ),
            ("search_internet", serde_json::json!({"query":"music"})),
            (
                "read_web_page",
                serde_json::json!({"url":"https://example.com/"}),
            ),
        ] {
            assert_eq!(
                Policy::default().decide(&Operation::parse(tool, &args).unwrap()),
                Decision::Ask
            );
        }
        assert!(Operation::parse("render", &serde_json::json!({})).is_err());
        assert!(Operation::parse("edit_project.remove_track", &serde_json::json!({})).is_err());
    }

    #[test]
    fn workspace_files_need_no_prompt_but_other_local_files_still_ask() {
        let parse = |command: serde_json::Value| {
            Operation::parse("edit_project", &serde_json::json!({ "command": command })).unwrap()
        };
        let render = |path: &str| {
            parse(serde_json::json!({"action":"render","destination":{"kind":"mix","path":path}}))
        };
        let sample = |path: &str| {
            parse(serde_json::json!({"action":"load_sample","track":1,"samples":[{"path":path}]}))
        };
        let edit = Policy::default();
        assert_eq!(edit.decide(&render("renders/mix.wav")), Decision::Allow);
        assert_eq!(edit.decide(&sample("samples/kick.wav")), Decision::Allow);
        assert_eq!(edit.decide(&render("/tmp/mix.wav")), Decision::Ask);
        assert_eq!(edit.decide(&sample("/tmp/kick.wav")), Decision::Ask);
        // An escape is not a workspace path, so it is asked about and then refused on resolution.
        assert_eq!(edit.decide(&render("../mix.wav")), Decision::Ask);
        let stems = parse(
            serde_json::json!({"action":"render","destination":{"kind":"stems","folder":"stems/v1"}}),
        );
        assert_eq!(edit.decide(&stems), Decision::Allow);
        let listing = parse(serde_json::json!({"action":"workspace"}));
        assert_eq!(listing.name, "edit_project.workspace");
        assert!(!listing.mutating && !listing.confirm);
        // Loading a sample still changes the document, which read-only mode refuses.
        let read_only = Policy {
            mode: Mode::ReadOnly,
            ..Policy::default()
        };
        assert!(matches!(
            read_only.decide(&sample("samples/kick.wav")),
            Decision::Deny(_)
        ));
        assert_eq!(
            read_only.decide(&render("renders/mix.wav")),
            Decision::Allow
        );
    }

    #[test]
    fn native_reads_are_free_only_inside_the_working_folder() {
        let inside = Operation::parse(
            "cli_file_read",
            &serde_json::json!({"backend":"claude","within_project":true}),
        )
        .unwrap();
        let outside = Operation::parse(
            "cli_file_read",
            &serde_json::json!({"backend":"claude","within_project":false}),
        )
        .unwrap();
        let unsaid = Operation::parse("cli_file_read", &serde_json::json!({})).unwrap();
        for mode in [Mode::ReadOnly, Mode::Edit, Mode::Plan] {
            let policy = Policy {
                mode,
                ..Policy::default()
            };
            assert_eq!(policy.decide(&inside), Decision::Allow, "{mode:?}");
            assert_eq!(policy.decide(&outside), Decision::Ask, "{mode:?}");
            assert_eq!(policy.decide(&unsaid), Decision::Ask, "{mode:?}");
        }
        let review = Policy {
            mode: Mode::AutoReview,
            ..Policy::default()
        };
        assert_eq!(review.decide(&outside), Decision::Review);
    }

    #[test]
    fn instrument_diagnostics_has_an_exact_user_editable_rule() {
        let operation = Operation::parse(
            "edit_project",
            &serde_json::json!({"command":{"action":"instrument_diagnostics","offset":0,"limit":20}}),
        )
        .unwrap();
        assert_eq!(operation.name, "instrument_diagnostics");
        assert!(!operation.mutating);

        let mut policy = Policy::default();
        policy
            .set_rule("instrument_diagnostics", Some(false))
            .unwrap();
        assert!(matches!(policy.decide(&operation), Decision::Deny(_)));
    }

    #[test]
    fn search_instruments_audio_requires_confirmation_only_outside_workspace() {
        let parse = |command| {
            Operation::parse("edit_project", &serde_json::json!({"command": command})).unwrap()
        };
        let search = |audio: Option<&str>| {
            let mut request = serde_json::json!({"limit": 5});
            if let Some(path) = audio {
                request["audio"] = serde_json::json!(path);
            }
            parse(serde_json::json!({"action": "search_instruments", "request": request}))
        };
        let edit = Policy {
            mode: Mode::Edit,
            ..Policy::default()
        };
        assert_eq!(edit.decide(&search(None)), Decision::Allow);
        assert_eq!(
            edit.decide(&search(Some("samples/flute.wav"))),
            Decision::Allow
        );
        assert_eq!(edit.decide(&search(Some("/tmp/flute.wav"))), Decision::Ask);
        assert_eq!(edit.decide(&search(Some("../flute.wav"))), Decision::Ask);

        let batch_inside = parse(serde_json::json!({
            "action": "search_instruments_batch",
            "requests": [
                {"name": "piano"},
                {"audio": "samples/flute.wav"}
            ]
        }));
        let batch_outside = parse(serde_json::json!({
            "action": "search_instruments_batch",
            "requests": [
                {"audio": "samples/flute.wav"},
                {"audio": "/tmp/outside.wav"}
            ]
        }));
        assert_eq!(edit.decide(&batch_inside), Decision::Allow);
        assert_eq!(edit.decide(&batch_outside), Decision::Ask);
    }
}
