//! Agent modes supported by the Android permission dialog.
use auris_session::agent_policy::{Decision, Mode, Operation, Policy};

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
