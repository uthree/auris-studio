//! Agent modes supported by the Android permission dialog.
use auris_session::agent_policy::{Decision, Mode, Operation, Policy};

const REFERENCES: &[&str] = &[
    "read_report",
    "search_documentation",
    "tool_help",
    "discover_tools",
    "capabilities",
];

pub(crate) fn reference(name: &str) -> bool {
    REFERENCES.contains(&name)
}

pub(crate) const TOOLS: &[&str] = &[
    "inspect_project",
    "production_record",
    "lint_project",
    "modulation_spectrum",
    "inspect_audio",
    "listen",
    "apply_lint_fixes",
    "ignore_lint",
    "read_notes",
    "edit_notes",
    "add_track",
    "rename_track",
    "remove_track",
    "search_instruments",
    "instrument_diagnostics",
    "set_instrument",
    "add_clip",
    "generate_phrase",
    "accompaniment",
    "melody_shape",
    "arrangement_shape",
    "edit_recipe",
    "set_drum_assignment",
    "inspect_instrument",
    "set_instrument_params",
    "inspect_performance",
    "set_performance",
    "performance_presets",
    "set_loop",
    "mixer_graph",
    "normalize_mix",
    "automation",
    "inspect_singer",
    "list_voices",
    "set_singer_voice",
    "sing",
    "analyze_lyrics",
    "diagnose_song",
    "repair_lyrics",
    "lyric_accent",
    "lyric_rhythm",
    "write_lyrics",
    "edit_lyrics",
    "edit_vocal_notes",
    "edit_timeline",
    "edit_clip",
    "edit_clip_curve",
    "edit_glissando",
    "suggest_harmony",
    "edit_harmony",
    "edit_comments",
    "layer",
    "design_sfx",
    "suggest_issue_report",
    "offer_choices",
];

pub(crate) fn available(name: &str, relay: bool, dictionary: bool) -> bool {
    (TOOLS.contains(&name) || reference(name))
        && (name != "listen" || relay)
        && (name != "lyric_accent" || dictionary)
}

/// Keep Android's per-operation prompts unless an explicit grant or bypass applies.
/// Denials, including read-only restrictions, always take precedence.
pub(crate) fn decision(policy: &Policy, operation: &Operation, confirm: bool) -> Decision {
    let mut operation = operation.clone();
    operation.confirm |= confirm;
    policy.decide(&operation)
}

pub(crate) fn instruction(mode: Mode) -> &'static str {
    match mode {
        Mode::Edit => "Request approval before changing the song.",
        Mode::Plan => {
            "Inspect the song and propose a plan. Do not request edits until the user switches to Edit mode."
        }
        Mode::Bypass => {
            "Only perform operations within the user's request. The host does not ask for confirmation."
        }
        Mode::AutoReview => {
            "An independent reviewer checks proposed operations. Respect its decisions."
        }
        Mode::ReadOnly => {
            "Read-only mode. Inspect and explain the song without requesting changes."
        }
    }
}

/// A production operation changes conversation metadata only. Its subsequent
/// document inspection gets a separate permission and exact command permit.
pub(crate) fn production_permission(args: &serde_json::Value) -> Option<Operation> {
    let fields = args.as_object()?;
    if fields.len() != 1 {
        return None;
    }
    serde_json::from_value::<auris_session::production_record::Operation>(
        fields.get("operation")?.clone(),
    )
    .ok()?;
    Operation::parse("production_record", args).ok()
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn android_references_obey_policy_and_the_actual_catalog() {
        use auris_toolbox::{live_agent, runtime};
        let mut catalog = live_agent::definitions();
        catalog.retain(|tool| available(&tool.name, false, false));
        let call =
            |name: &str, args| runtime::call_live_reference_in(name, args, &catalog).unwrap();
        for &name in REFERENCES {
            assert!(catalog.iter().any(|d| d.name == name));
            let operation = Operation::parse(name, &json!({})).unwrap();
            assert!(!operation.mutating);
            let mut policy = Policy {
                mode: Mode::ReadOnly,
                ..Default::default()
            };
            assert_eq!(decision(&policy, &operation, false), Decision::Allow);
            policy.set_rule(name, Some(false)).unwrap();
            assert!(matches!(
                decision(&policy, &operation, false),
                Decision::Deny(_)
            ));
        }
        let result = call("capabilities", json!({})).unwrap();
        let view: serde_json::Value = serde_json::from_str(&result).unwrap();
        let names = view["tools"].as_array().unwrap();
        for name in ["listen", "lyric_accent", "script_tools", "search_internet"] {
            assert!(!names.contains(&json!(name)));
            assert!(call("tool_help", json!({"name":name})).is_err());
        }
        assert!(available("listen", true, false));
        assert!(available("lyric_accent", false, true));
        assert!(
            call("tool_help", json!({"name":"sing"}))
                .unwrap()
                .contains("track")
        );
        assert!(
            call("discover_tools", json!({"query":"inspect_singer"}))
                .unwrap()
                .contains("inspect_singer")
        );
        assert!(
            call("search_documentation", json!({"query":"VOICEVOX"}))
                .unwrap()
                .contains("VOICEVOX")
        );
        let report =
            auris_toolbox::present_domain_report(&json!({"lyrics":vec!["verse";2000]}).to_string())
                .unwrap();
        let report: serde_json::Value = serde_json::from_str(&report).unwrap();
        let page = call(
            "read_report",
            json!({"report_id":report["report_id"],"path":"/lyrics","offset":32}),
        )
        .unwrap();
        let page: serde_json::Value = serde_json::from_str(&page).unwrap();
        assert_eq!(page["data"][0], "verse");
        assert_eq!(page["next_offset"], 48);
    }

    #[test]
    fn production_permissions_distinguish_notes_from_inspection() {
        let read = production_permission(&json!({"operation":{"kind":"read"}})).unwrap();
        let remove =
            production_permission(&json!({"operation":{"kind":"remove","key":"verse"}})).unwrap();
        assert!(!read.mutating && remove.mutating);
        assert!(
            production_permission(
                &json!({"operation":{"kind":"read"},"command":{"action":"sing"}})
            )
            .is_none()
        );
        assert!(production_permission(&json!({"operation":{"kind":"enter_phase"}})).is_none());
        let mut policy = Policy::default();
        assert_eq!(decision(&policy, &remove, true), Decision::Ask);
        for mode in [Mode::ReadOnly, Mode::Plan] {
            policy.mode = mode;
            assert_eq!(decision(&policy, &read, false), Decision::Allow);
            assert!(matches!(
                decision(&policy, &remove, true),
                Decision::Deny(_)
            ));
        }
    }

    #[test]
    fn restricted_modes_allow_voice_inspection_but_deny_render_and_selection() {
        let parse =
            |command| Operation::parse("edit_project", &json!({"command":command})).unwrap();
        let list = parse(json!({"action":"list_voices"}));
        let choose =
            parse(json!({"action":"set_singer_voice","track":1,"voice":"example.voicevox.json"}));
        let sing = parse(json!({"action":"sing","track":1}));
        let mut policy = Policy::default();
        assert_eq!(decision(&policy, &sing, true), Decision::Ask);
        policy.mode = Mode::AutoReview;
        assert_eq!(decision(&policy, &sing, true), Decision::Review);
        policy.set_rule(&list.name, Some(true)).unwrap();
        policy.set_rule(&sing.name, Some(true)).unwrap();
        assert_eq!(decision(&policy, &sing, true), Decision::Allow);
        for mode in [Mode::ReadOnly, Mode::Plan] {
            policy.mode = mode;
            assert_eq!(decision(&policy, &list, true), Decision::Allow);
            assert!(matches!(
                decision(&policy, &choose, true),
                Decision::Deny(_)
            ));
            assert!(matches!(decision(&policy, &sing, true), Decision::Deny(_)));
        }
        policy.mode = Mode::Bypass;
        policy.set_rule("edit_project.*", Some(false)).unwrap();
        assert!(matches!(decision(&policy, &list, false), Decision::Deny(_)));
        assert!(matches!(decision(&policy, &sing, true), Decision::Deny(_)));
        policy.set_rule("edit_project.*", None).unwrap();
        assert_eq!(decision(&policy, &sing, true), Decision::Allow);
        assert!(instruction(Mode::AutoReview).contains("reviewer"));
        assert_ne!(instruction(Mode::Plan), instruction(Mode::ReadOnly));
    }
}
