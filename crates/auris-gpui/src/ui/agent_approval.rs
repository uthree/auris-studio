//! Shared live operation warning for desktop and Android approval cards.
#[cfg(target_os = "android")]
use crate::gpui;
use auris_i18n::Key;
use auris_session::agent_policy::Operation;
use gpui::{Div, div, prelude::*};

/// What an operation awaiting approval would do, in words, when its kind says so with
/// certainty. `None` leaves the card to the operation's own name and arguments.
pub(crate) fn approval_summary(operation: &Operation) -> Option<Key> {
    match operation.name.as_str() {
        "cli_command" => Some(Key::AgentApprovalRunCommand),
        "cli_file_change" => Some(Key::AgentApprovalChangeFiles),
        "cli_file_read" => Some(Key::AgentApprovalReadOutside),
        "search_internet" => Some(Key::AgentApprovalInternet),
        "edit_project.ignore_lint" => Some(Key::AgentApprovalIgnoreLint),
        _ if operation.mutating && operation.confirm => Some(Key::AgentApprovalReplaces),
        _ if operation.mutating => Some(Key::AgentApprovalEdits),
        _ => None,
    }
}

pub(crate) fn approval_heading(operation: &Operation, t: impl Fn(Key) -> &'static str) -> Div {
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
        .when_some(approval_summary(operation), |this, summary| {
            this.child(
                div()
                    .id("agent-approval-summary")
                    .debug_selector(|| "agent-approval-summary".into())
                    .child(t(summary)),
            )
        })
}
