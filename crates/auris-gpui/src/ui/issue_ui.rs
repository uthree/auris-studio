//! Issue draft fields and disclosure rules shared by the desktop and touch editors.
use auris_session::issue_report::{Draft, bounded, redact};

pub(super) fn fields(draft: &mut Draft, title: &str, description: &str) {
    draft.title = bounded(title, 160).replace(['\r', '\n'], " ");
    draft.description = bounded(description, 12_000);
}

pub(super) fn ready(draft: &Draft) -> bool {
    !draft.title.trim().is_empty() && !draft.description.trim().is_empty()
}

pub(super) fn crash_excerpt(text: &str, private_paths: &[String]) -> String {
    redact(&bounded(text, 60_000), private_paths)
}

/// Proposal text stays separate from editable fields until explicitly accepted.
pub(super) fn proposal(
    suggestion: &auris_session::issue_report::Suggestion,
    lang: auris_i18n::Language,
) -> super::Div {
    use super::*;
    div()
        .flex()
        .flex_col()
        .flex_shrink_0()
        .gap_2()
        .child(auris_i18n::Key::IssueProposalPrivacy.get(lang))
        .child(suggestion.title.clone())
        .child(suggestion.explanation.clone())
}

/// Keep the destination independent of draft text and private excerpts.
pub(super) const NEW_ISSUE: &str = "https://github.com/uthree/auris-studio/issues/new";

pub(super) fn handoff_help(lang: auris_i18n::Language) -> &'static str {
    auris_i18n::Key::IssueGithubHelp.get(lang)
}

#[cfg(test)]
mod tests {
    #[test]
    fn issue_destination_has_no_draft_or_query_parameters() {
        assert_eq!(
            super::NEW_ISSUE,
            "https://github.com/uthree/auris-studio/issues/new"
        );
    }
}
