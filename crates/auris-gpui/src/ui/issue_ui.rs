//! Issue draft fields and disclosure rules shared by the desktop and touch editors.
use auris_session::issue_report::{Draft, bounded, redact};

pub(super) fn fields(draft: &mut Draft, title: &str, description: &str) {
    draft.title = bounded(title, 160).replace(['\r', '\n'], " ");
    draft.description = bounded(description, 12_000);
}

pub(super) fn ready(draft: &Draft) -> bool {
    !draft.title.trim().is_empty() && !draft.description.trim().is_empty()
}

/// Consume consent once and reject even a single change since preview.
pub(super) fn approved_body(draft: &Draft, confirmation: &mut Option<String>) -> Option<String> {
    confirmation
        .take()
        .filter(|body| ready(draft) && *body == draft.markdown())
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

use auris_i18n::Key;
use auris_session::issue_report::ContextKind;
pub(super) fn category_key(kind: ContextKind) -> Key {
    match kind {
        ContextKind::UsageLogs => Key::IssueLogs,
        ContextKind::CompositionPrompts => Key::IssuePrompts,
        ContextKind::MusicPreferences => Key::IssuePreferences,
        ContextKind::CrashReport => Key::IssueCrashReport,
    }
}

pub(super) fn usage_logs(private_paths: &[String]) -> String {
    let logs = crate::logbook::book()
        .entries()
        .iter()
        .rev()
        .take(100)
        .map(|e| {
            format!(
                "{}s {} {}: {}",
                e.seconds,
                e.level,
                e.target,
                bounded(&e.message, 1000)
            )
        })
        .collect::<Vec<_>>()
        .join("\n");
    redact(&logs, private_paths)
}

pub(super) fn load_context(
    kind: ContextKind,
    prompts: String,
    paths: &[String],
    store: impl FnOnce() -> Result<auris_session::workshop::Store, String>,
) -> Result<String, String> {
    match kind {
        ContextKind::MusicPreferences => auris_session::issue_report::preference_preview(),
        ContextKind::CompositionPrompts => (|| {
            let mut result = prompts;
            let document = store()?.active_thread()?.load()?;
            for message in document.messages.iter().filter(|m| m.user).rev().take(12) {
                result.push_str("\n\nSong request:\n");
                result.push_str(&bounded(&message.text, 1500));
            }
            Ok(result)
        })(),
        ContextKind::UsageLogs => return Ok(usage_logs(paths)),
        ContextKind::CrashReport => Ok(String::new()),
    }
    .map(|text| redact(&text, paths))
}
#[cfg(test)]
mod tests {
    #[test]
    fn issue_ai_consent_is_single_use_and_bound_to_the_exact_draft() {
        let mut draft = super::Draft::new("Bug".into(), "Steps".into(), "Android".into());
        let mut confirmation = Some(draft.markdown());
        draft.approve_context(super::ContextKind::UsageLogs, "log".into());
        assert!(super::approved_body(&draft, &mut confirmation).is_none());
        assert!(confirmation.is_none());
        confirmation = Some(draft.markdown());
        assert_eq!(
            super::approved_body(&draft, &mut confirmation),
            Some(draft.markdown())
        );
        assert!(super::approved_body(&draft, &mut confirmation).is_none());
    }

    #[test]
    fn issue_logs_limit_and_redact_recent_entries() {
        let _guard = crate::logbook::exclusive_book();
        for i in 0..105 {
            crate::logbook::book().push(
                log::Level::Info,
                "app",
                format!("entry-{i} /private/song"),
            );
        }
        let logs = super::usage_logs(&["/private".to_owned()]);
        assert_eq!(logs.lines().count(), 100);
        assert!(logs.lines().next().unwrap().contains("entry-104 "));
        assert!(!logs.contains("entry-4 "));
        assert!(!logs.contains("/private"));
    }

    #[test]
    fn issue_prompts_include_only_recent_user_requests_and_hide_paths() {
        use auris_session::workshop::{Message, Store};
        let root = tempfile::tempdir().unwrap();
        let store = Store::new(root.path().to_owned());
        let mut document = store.load().unwrap();
        for i in 0..15 {
            document.messages.push(Message {
                user: i != 13,
                text: format!("request-{i} /private/song"),
                attachments: vec![],
                references: vec![],
                choices: None,
            });
        }
        store.save(&document).unwrap();
        let text = super::load_context(
            super::ContextKind::CompositionPrompts,
            "chat /private/song".into(),
            &["/private".to_owned()],
            || Ok(store),
        )
        .unwrap();
        assert!(text.starts_with("chat "));
        assert_eq!(text.matches("request-").count(), 12);
        assert!(text.contains("request-14 "));
        assert!(!text.contains("request-13 "));
        assert!(!text.contains("request-1 "));
        assert!(!text.contains("/private"));
    }

    #[test]
    fn issue_destination_has_no_draft_or_query_parameters() {
        assert_eq!(
            super::NEW_ISSUE,
            "https://github.com/uthree/auris-studio/issues/new"
        );
    }
}
