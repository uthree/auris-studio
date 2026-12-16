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
    usage_excerpt(&crate::logbook::book().entries(), private_paths)
}

fn usage_excerpt(entries: &[crate::logbook::Entry], private_paths: &[String]) -> String {
    // A long stream of completion telemetry can bury a failed call. Put up to
    // ten recent tool warnings first, then fill the same review budget with
    // the newest remaining entries. Never repeat a promoted line.
    let mut priority = Vec::new();
    let mut recent = Vec::new();
    for entry in entries.iter().rev() {
        if priority.len() < 10
            && entry.level == log::Level::Warn
            && matches!(
                entry.target.as_str(),
                "auris_agent::host" | "auris_agent::worker" | "auris_session::production_record"
            )
            && (entry.message.starts_with("Tool input rejected: ")
                || entry.message.starts_with("Agent tool failed: "))
        {
            priority.push(entry);
        } else if recent.len() < 100 {
            recent.push(entry);
        }
    }
    let logs = priority
        .into_iter()
        .chain(recent)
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
    fn issue_logs_retain_tool_warnings_through_streaming_without_duplication() {
        use log::Level;
        let book = crate::logbook::Logbook::new();
        for i in 0..12 {
            book.push(
                Level::Warn,
                "auris_agent::worker",
                format!("Agent tool failed: test-{i} /private/song"),
            );
        }
        book.push(
            Level::Warn,
            "auris_agent::host",
            "Tool input rejected: missing field".into(),
        );
        for i in 0..130 {
            book.push(Level::Info, "rig", format!("stream-{i}"));
        }
        book.push(
            Level::Warn,
            "auris_session::production_record",
            "Tool input rejected: operation.entry.basis must not be blank".into(),
        );
        let text = super::usage_excerpt(&book.entries(), &["/private".into()]);
        assert_eq!(text.lines().count(), 100);
        assert!(
            text.lines()
                .next()
                .unwrap()
                .contains("operation.entry.basis")
        );
        assert_eq!(text.matches("operation.entry.basis").count(), 1);
        assert!(text.lines().nth(1).unwrap().contains("missing field"));
        assert_eq!(text.matches("Agent tool failed:").count(), 8);
        assert!(text.lines().nth(10).unwrap().ends_with("stream-129"));
        assert!(!text.contains("/private"));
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
