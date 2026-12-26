//! Workshop tool status and clipboard text, independent of GPUI.
use auris_i18n::Key;
use auris_session::workshop::ToolUsage;

pub(super) fn tool_summary<'a, 'b>(
    tools: impl Iterator<Item = &'b ToolUsage>,
    t: impl Fn(Key) -> &'a str,
) -> (auris_session::workshop::ToolUsage, String) {
    let mut total = auris_session::workshop::ToolUsage::default();
    for usage in tools {
        total.total += usage.total;
        total.succeeded += usage.succeeded;
        total.failed += usage.failed;
        total.interrupted += usage.interrupted;
    }
    let mut label = t(Key::AgentToolGroup).replace("{count}", &total.total.to_string());
    for (count, key) in [
        (total.running(), Key::AgentToolGroupRunning),
        (total.failed, Key::AgentToolGroupFailed),
        (total.interrupted, Key::AgentToolGroupInterrupted),
    ] {
        if count > 0 {
            label.push_str(" · ");
            label.push_str(&t(key).replace("{count}", &count.to_string()));
        }
    }

    (total, label)
}

pub(crate) fn failure_label(language: auris_i18n::Language, reason: Option<&str>) -> String {
    let detail = match reason.map(str::trim) {
        None => Key::WorkshopCheckingFailure.get(language),
        Some("") => Key::WorkshopMissingFailure.get(language),
        Some(text) => {
            auris_i18n::messages::agent_interruption(text).map_or(text, |key| key.get(language))
        }
    };
    format!("{} · {detail}", Key::WorkshopLastFailure.get(language))
}

/// Copy only the displayed reason for this tool, never lookup placeholders or arguments.
pub(crate) fn failure_copy(
    language: auris_i18n::Language,
    name: &str,
    reason: Option<&str>,
) -> Option<String> {
    let reason = reason.filter(|s| !s.trim().is_empty())?;
    Some(format!("{name}\n{}", failure_label(language, Some(reason))))
}

#[cfg(test)]
mod tests {
    use super::*;
    use auris_i18n::Language;

    #[test]
    fn interruptions_are_separate_from_failed_and_running_calls() {
        let tools = [
            ToolUsage {
                total: 4,
                succeeded: 1,
                interrupted: 3,
                ..Default::default()
            },
            ToolUsage {
                total: 3,
                failed: 2,
                ..Default::default()
            },
        ];
        let (total, label) = tool_summary(tools.iter(), |key| key.get(Language::English));
        assert_eq!(total.running(), 1);
        assert_eq!(label, "Tools (7) · 1 running · 2 failed · 3 interrupted");
        let (_, label) = tool_summary(tools[..1].iter(), |key| key.get(Language::Japanese));
        assert_eq!(label, "ツール実行（4件） · 3件中断");
    }

    #[test]
    fn localize_tool_failures_without_rewriting_provider_details() {
        use auris_i18n::Language::{English, Japanese};
        let raw = "Stop recording before changing a singer.";
        assert!(
            failure_label(Japanese, Some(raw))
                .ends_with("録音を停止してから歌声を変更してください。")
        );
        assert!(failure_label(English, Some(raw)).ends_with(raw));
        let detail = "provider: Preview cancelled";
        assert!(failure_label(Japanese, Some(detail)).ends_with(detail));
        assert!(
            failure_label(Japanese, Some("Preview cancelled"))
                .ends_with("プレビューをキャンセルしました。")
        );
    }

    #[test]
    fn only_an_available_failure_can_be_copied() {
        let copy = |reason| failure_copy(Language::Japanese, "production_record", reason);
        assert!(copy(None).is_none());
        assert!(copy(Some("  ")).is_none());
        let detail = "Invalid input\noperation.entry.key is required";
        assert_eq!(
            copy(Some(detail)).unwrap(),
            format!("production_record\n直近の失敗理由 · {detail}")
        );
    }

    #[test]
    fn failure_labels_distinguish_lookup_missing_and_localized_reasons() {
        use auris_i18n::Language;
        for lang in [Language::English, Language::Japanese] {
            assert!(failure_label(lang, None).ends_with(Key::WorkshopCheckingFailure.get(lang)));
            assert!(
                failure_label(lang, Some("  ")).ends_with(Key::WorkshopMissingFailure.get(lang))
            );
            assert!(
                failure_label(lang, Some("The agent disconnected"))
                    .ends_with(Key::AgentWorkerDisconnected.get(lang))
            );
            let detail = "Invalid input\noperation.entry.key is required";
            assert!(failure_label(lang, Some(detail)).ends_with(detail));
        }
    }
}
