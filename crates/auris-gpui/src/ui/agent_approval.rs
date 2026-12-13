//! Shared live operation warning for desktop and Android approval cards.
#[cfg(target_os = "android")]
use crate::gpui;
use auris_i18n::Key;
use auris_session::agent_policy::Operation;
use gpui::{Div, div, prelude::*};

/// What an operation awaiting approval would do, in words, when its kind says so with
/// certainty. `None` leaves the card to the operation's own name and arguments.
pub(crate) fn approval_summary(operation: &Operation, command: &serde_json::Value) -> Option<Key> {
    // Keep the warning separate from policy. The caller already determined
    // whether this operation requires a decision.
    let edit = &command["operation"];
    let kind = edit["kind"].as_str();
    let replaces = match operation.name.as_str() {
        "edit_project.edit_recipe" => matches!(kind, Some("patch" | "regenerate")),
        "edit_project.set_drum_assignment" => {
            command["remove"] == true || command["remap_clips"] == true
        }
        "edit_project.automation" => {
            kind == Some("clear") || (kind == Some("set") && edit["replace"] == true)
        }
        "edit_project.edit_clip_curve" => matches!(kind, Some("replace" | "clear")),
        "edit_project.edit_glissando" => matches!(kind, Some("remove" | "bake")),
        "edit_project.edit_timeline" => {
            matches!(kind, Some("remove_meter" | "remove_tempo" | "set_style"))
        }
        "edit_project.edit_clip" => kind == Some("join"),
        _ => false,
    };
    match operation.name.as_str() {
        "edit_project.edit_recipe" if replaces && edit["replace_hand_edits"] == true => {
            Some(Key::AgentApprovalHandEdits)
        }
        "edit_project.inspect" => Some(Key::AgentApprovalReadProject),
        "edit_project.read_notes" => Some(Key::AgentApprovalReadNotes),
        "edit_project.inspect_instrument" => Some(Key::AgentApprovalReadPatch),
        "edit_project.set_instrument" => Some(Key::AgentApprovalInstrumentChange),
        "cli_command" => Some(Key::AgentApprovalRunCommand),
        "cli_file_change" => Some(Key::AgentApprovalChangeFiles),
        "cli_file_read" => Some(Key::AgentApprovalReadOutside),
        "search_internet" => Some(Key::AgentApprovalInternet),
        "edit_project.ignore_lint" => Some(Key::AgentApprovalIgnoreLint),
        _ if operation.mutating && (operation.confirm || replaces) => {
            Some(Key::AgentApprovalReplaces)
        }
        _ if operation.mutating => Some(Key::AgentApprovalEdits),
        _ => None,
    }
}

pub(crate) fn approval_heading(
    operation: &Operation,
    command: &serde_json::Value,
    t: impl Fn(Key) -> &'static str,
) -> Div {
    div()
        .flex()
        .flex_col()
        .gap_1()
        .flex_shrink_0()
        .child(
            div()
                .text_sm()
                .font_weight(gpui::FontWeight::SEMIBOLD)
                .child(t(Key::AgentApprovalTitle)),
        )
        .when_some(approval_summary(operation, command), |this, summary| {
            this.child(
                div()
                    .id("agent-approval-summary")
                    .debug_selector(|| "agent-approval-summary".into())
                    .child(t(summary)),
            )
        })
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn inspection_cards_identify_the_requested_data() {
        for (command, key) in [
            (json!({"action":"inspect"}), Key::AgentApprovalReadProject),
            (
                json!({"action":"read_notes","clips":[{"clip":4}]}),
                Key::AgentApprovalReadNotes,
            ),
            (
                json!({"action":"inspect_instrument","track":2}),
                Key::AgentApprovalReadPatch,
            ),
            (
                json!({"action":"set_instrument","track":2,"sound_id":"auris.synth.sfx"}),
                Key::AgentApprovalInstrumentChange,
            ),
        ] {
            let op = Operation::parse("edit_project", &json!({"command":command})).unwrap();
            assert_eq!(approval_summary(&op, &command), Some(key));
        }
    }

    #[test]
    fn recipe_override_calls_out_hand_edits_on_both_platforms() {
        let command = json!({"action":"edit_recipe","clips":[4],"operation":{"kind":"regenerate","take":{"kind":"next"},"replace_hand_edits":true}});
        let op = Operation::parse("edit_project", &json!({"command":command})).unwrap();
        assert_eq!(
            approval_summary(&op, &command),
            Some(Key::AgentApprovalHandEdits)
        );
    }

    #[test]
    fn generated_music_warns_before_rewriting_existing_notes() {
        for command in [
            json!({"action":"edit_recipe","clips":[4],"operation":{"kind":"patch","settings":{"density":0.5}}}),
            json!({"action":"edit_recipe","clips":[4],"operation":{"kind":"regenerate","take":{"kind":"next"}}}),
            json!({"action":"set_drum_assignment","track":3,"role":"kick","note":35,"remap_clips":true}),
            json!({"action":"set_drum_assignment","track":3,"role":"kick","remove":true}),
        ] {
            let op = Operation::parse("edit_project", &json!({"command":command})).unwrap();
            assert_eq!(
                approval_summary(&op, &command),
                Some(Key::AgentApprovalReplaces)
            );
        }
    }

    #[test]
    fn automation_warning_distinguishes_a_merge_from_a_replacement() {
        for (edit, expected) in [
            (json!({"kind":"read"}), None),
            (
                json!({"kind":"set","points":[{"at_tick":0,"value":-6}]}),
                Some(Key::AgentApprovalEdits),
            ),
            (
                json!({"kind":"set","replace":true,"points":[{"at_tick":0,"value":-6}]}),
                Some(Key::AgentApprovalReplaces),
            ),
            (json!({"kind":"clear"}), Some(Key::AgentApprovalReplaces)),
        ] {
            let args = json!({"command":{"action":"automation","operation":edit,"target":{"kind":"master_gain"}}});
            let op = Operation::parse("edit_project", &args).unwrap();
            assert_eq!(approval_summary(&op, &args["command"]), expected);
        }
    }
}
