//! Production commands shared by both chat panels.
use super::PhaseCommand;
use auris_session::agent_policy::Mode;

/// The composition command that was typed without the brief it needs, if any.
pub(crate) fn missing_brief(text: &str) -> Option<&'static str> {
    PhaseCommand::parse(text)
        .filter(|(command, instruction)| command.needs_instruction() && instruction.is_empty())
        .map(|(command, _)| command.name())
}

/// A read-only turn keeps the user's rules but not their mode: plan mode refuses every change,
/// even under an allow rule or bypass, and leaves reads and network questions as they were.
pub(crate) fn turn_policy(
    chosen: &auris_session::agent_policy::Policy,
    read_only: bool,
) -> auris_session::agent_policy::Policy {
    let mut policy = chosen.clone();
    if read_only {
        policy.mode = Mode::Plan;
    }
    policy
}

/// Expand only the model-facing text, before adding window context.
pub(crate) fn assignment(text: &str) -> (String, bool) {
    let command = PhaseCommand::parse(text);
    let said = command.map_or_else(
        || text.to_owned(),
        |(command, instruction)| command.assignment(instruction),
    );
    let read_only = command.is_some_and(|(command, _)| command.read_only());
    (said, read_only)
}

#[cfg(test)]
mod tests {
    use super::*;
    use auris_session::agent_policy::{Decision, Operation, Policy};

    #[test]
    fn review_blocks_edits_for_one_turn_even_in_bypass() {
        let chosen = Policy {
            mode: Mode::Bypass,
            ..Policy::default()
        };
        let (text, review) = assignment("/review drums");
        assert!(text.contains("drums"));
        assert_ne!(text, "/review drums");
        let edit = Operation::parse(
            "edit_project",
            &serde_json::json!({"command":{"action":"set_loop","start_bar":1,"bars":4}}),
        )
        .unwrap();
        assert!(matches!(
            turn_policy(&chosen, review).decide(&edit),
            Decision::Deny(_)
        ));
        let (text, ordinary) = assignment("try /review");
        assert_eq!(text, "try /review");
        assert_eq!(turn_policy(&chosen, ordinary).mode, Mode::Bypass);
        assert_eq!(missing_brief("/compose "), Some("/compose"));
        assert_eq!(missing_brief("/mix"), None);
    }
}
