//! Agent modes supported by the Android permission dialog.
use auris_session::agent_policy::{Decision, Mode, Operation, Policy};

pub(crate) fn policy(mode: Mode) -> Policy {
    Policy {
        mode,
        ..Default::default()
    }
}

/// The host can deny an operation before asking. Its normal approval still follows.
pub(crate) fn denial(mode: Mode, operation: &Operation) -> Option<String> {
    match policy(mode).decide(operation) {
        Decision::Deny(reason) => Some(reason),
        _ => None,
    }
}

pub(crate) fn instruction(mode: Mode) -> &'static str {
    match policy(mode).mode {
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

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn restricted_modes_allow_voice_inspection_but_deny_render_and_selection() {
        let parse =
            |command| Operation::parse("edit_project", &json!({"command":command})).unwrap();
        let list = parse(json!({"action":"list_voices"}));
        let choose =
            parse(json!({"action":"set_singer_voice","track":1,"voice":"example.voicevox.json"}));
        let sing = parse(json!({"action":"sing","track":1}));
        for mode in [Mode::ReadOnly, Mode::Plan] {
            assert!(denial(mode, &list).is_none());
            assert!(denial(mode, &choose).is_some());
            assert!(denial(mode, &sing).is_some());
        }
        assert!(denial(Mode::Edit, &sing).is_none());
        assert_eq!(policy(Mode::Bypass).decide(&sing), Decision::Allow);
        assert!(instruction(Mode::AutoReview).contains("reviewer"));
        assert_ne!(instruction(Mode::Plan), instruction(Mode::ReadOnly));
    }
}
