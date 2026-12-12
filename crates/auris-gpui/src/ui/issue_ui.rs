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
