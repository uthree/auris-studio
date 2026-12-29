//! Shared tool presentation and Markdown for conversation messages.
use auris_i18n::Key;
use auris_session::conversations::ConversationContent as Content;

use auris_session::conversations::ConversationInfo;

/// The same title is shown and searched on both platforms.
pub(super) fn conversation_title(
    info: &ConversationInfo,
    language: auris_i18n::Language,
) -> String {
    if info.title.is_empty() {
        Key::AgentUntitledConversation.get(language).into()
    } else {
        info.title.clone()
    }
}

/// Normalize the query once for the full conversation list.
pub(super) struct ConversationFilter {
    query: String,
    archived: bool,
    lang: auris_i18n::Language,
}
impl ConversationFilter {
    pub(super) fn new(text: &str, archived: bool, lang: auris_i18n::Language) -> Self {
        Self {
            query: text.trim().to_lowercase(),
            archived,
            lang,
        }
    }
    pub(super) fn matches(&self, info: &ConversationInfo) -> bool {
        self.includes(&info.title, info.archived)
    }
    fn includes(&self, title: &str, archived: bool) -> bool {
        if archived != self.archived {
            return false;
        }
        let title = if title.is_empty() {
            Key::AgentUntitledConversation.get(self.lang)
        } else {
            title
        };
        self.query.is_empty() || title.to_lowercase().contains(&self.query)
    }
}

#[cfg(target_os = "android")]
use crate::gpui;
use gpui::{AnyElement, Div, Hsla, div, prelude::*};

/// Present an empty chat without adding a message to the conversation.
pub(super) fn conversation_intro(
    title: gpui::SharedString,
    description: gpui::SharedString,
    container: Div,
    heading: Div,
    body: Div,
) -> Div {
    container
        .flex()
        .flex_col()
        .child(heading.child(title))
        .child(body.child(description))
}

pub(super) const ACTIVE_MENU_ID: &str = "agent-active-conversation-menu";
pub(super) const ACTIVE_MENU_LABEL: &str = "⋯";

pub(super) fn active_conversation_row() -> Div {
    div().flex().items_center().gap_1().min_w_0()
}

/// A running turn takes precedence over the saved preview.
pub(super) fn conversation_subtitle(
    preview: &str,
    active: bool,
    busy: bool,
    pending: bool,
    lang: auris_i18n::Language,
) -> String {
    if active {
        return if pending {
            Key::AgentAwaitingApproval
        } else if busy {
            Key::AgentWorking
        } else {
            Key::AgentCurrentConversation
        }
        .get(lang)
        .into();
    }
    if preview.trim().is_empty() {
        return " ".into();
    }
    preview.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// Keep the timestamp visible even when the title or last message is very long.
pub(super) fn conversation_row(
    title: String,
    time: String,
    subtitle: String,
    indicator: Option<AnyElement>,
    text: Hsla,
    muted: Hsla,
) -> Div {
    div()
        .flex()
        .flex_col()
        .flex_1()
        .min_w_0()
        .gap_1()
        .child(
            div()
                .flex()
                .items_center()
                .gap_2()
                .min_w_0()
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .text_sm()
                        .font_weight(gpui::FontWeight::MEDIUM)
                        .text_color(text)
                        .truncate()
                        .child(title),
                )
                .child(
                    div()
                        .flex_shrink_0()
                        .text_xs()
                        .text_color(muted)
                        .child(time),
                ),
        )
        .child(
            div()
                .flex()
                .items_center()
                .gap_1()
                .min_w_0()
                .children(indicator)
                .child(
                    div()
                        .min_w_0()
                        .text_xs()
                        .text_color(muted)
                        .truncate()
                        .child(subtitle),
                ),
        )
}

/// Identify each half of the audio comparison in either agent panel.
pub(super) fn audition_label(label: &str) -> Option<Key> {
    match label {
        "before" => Some(Key::AgentHeardBefore),
        "after" => Some(Key::AgentHeardAfter),
        _ => None,
    }
}

/// A tool cancellation is terminal without pretending the tool itself failed.
pub(super) fn tool_mark(ok: bool, line: &str, detail: &str) -> &'static str {
    if is_failure(ok, line, detail) {
        "✗"
    } else if line.is_empty() {
        "…"
    } else if line == "stopped" {
        "■"
    } else {
        "✓"
    }
}

/// Show which project command ran without replacing the stored wire tool name.
pub(super) fn tool_title(name: &str, args: &str) -> String {
    if name == "production_record"
        && let Ok(value) = serde_json::from_str::<serde_json::Value>(args)
        && let Some(kind @ ("read" | "put" | "remove" | "set_roles" | "enter_phase")) =
            value["operation"]["kind"].as_str()
    {
        return format!("{name}.{kind}");
    }
    if name == "edit_project"
        && let Ok(value) = serde_json::from_str::<serde_json::Value>(args)
        && let Some(action) = value["action"]
            .as_str()
            .or_else(|| value["command"]["action"].as_str())
        && (1..=64).contains(&action.len())
        && action
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'_')
    {
        return format!("{name}.{action}");
    }
    name.to_owned()
}

/// The expanded card keeps the original input and response separate.
pub(super) fn tool_details(
    args: &str,
    detail: &str,
    ok: bool,
    line: &str,
    language: auris_i18n::Language,
) -> Option<String> {
    let mut sections = Vec::new();
    let failed = is_failure(ok, line, detail);
    let result = if failed && detail.trim().is_empty() {
        line
    } else {
        detail
    };
    let result = if failed {
        auris_i18n::messages::agent_interruption(result).map_or(result, |key| key.get(language))
    } else {
        result
    };
    for (key, text) in tool_fields(args, result, failed) {
        if !text.is_empty() {
            sections.push(format!("{}\n{text}", key.get(language)));
        }
    }
    (!sections.is_empty()).then(|| sections.join("\n\n"))
}

fn tool_fields<'a>(args: &'a str, result: &'a str, failed: bool) -> [(Key, &'a str); 2] {
    let mut fields = [
        (Key::AgentToolArguments, args),
        (Key::AgentToolResult, result),
    ];
    if failed {
        fields.reverse();
    }
    fields
}

fn is_failure(ok: bool, line: &str, detail: &str) -> bool {
    !ok && line != "stopped" && !(line.is_empty() && detail.is_empty())
}

/// The narrow layout can show a failure without expanding a potentially large payload.
#[cfg(any(target_os = "android", test))]
pub(super) fn failure_preview(
    ok: bool,
    line: &str,
    detail: &str,
    language: auris_i18n::Language,
) -> Option<String> {
    if !is_failure(ok, line, detail) {
        return None;
    }
    let text = if detail.trim().is_empty() {
        line
    } else {
        detail.trim()
    };
    let text = auris_i18n::messages::agent_interruption(text).map_or(text, |key| key.get(language));
    let mut chars = text.chars();
    let mut preview: String = chars.by_ref().take(480).collect();
    if chars.next().is_some() {
        preview.push('…');
    }
    Some(preview)
}

/// One entry of a transcript, headed by who or what said it.
pub(super) fn entry_text(entry: &Content, language: auris_i18n::Language) -> String {
    let t = |key: Key| key.get(language);
    let headed = |key: Key, body: &str| format!("**{}:**\n{body}", t(key));
    match entry {
        Content::User { text, attachments } => {
            let mut out = headed(Key::AgentTranscriptYou, text);
            if !attachments.is_empty() {
                out.push_str(&format!("\n\n{}:", t(Key::AgentAttachedFiles)));
                for path in attachments {
                    out.push_str(&format!("\n- {}", path.display()));
                }
            }
            out
        }
        Content::Assistant { text } => headed(Key::AgentTranscriptAgent, text),
        Content::Reasoning { text } => headed(Key::AgentReasoningLog, text),
        Content::Status { text } => text.clone(),
        Content::Context { text: detail } => headed(Key::AgentRestoredContext, detail),
        Content::Tool {
            name,
            args,
            ok,
            line,
            detail,
            ..
        } => {
            let mut out = format!(
                "**{}:** {} {name}  {line}",
                t(Key::AgentTranscriptTool),
                tool_mark(*ok, line, detail)
            );
            for (key, body) in tool_fields(args, detail, is_failure(*ok, line, detail)) {
                if !body.is_empty() {
                    out.push_str(&format!("\n\n{}:\n{}", t(key), fenced(body)));
                }
            }
            out
        }
        Content::Error { text } => format!("**{}:** {}", t(Key::AgentTranscriptError), text),
        Content::Choices { card, picked, .. } => {
            let mut out = headed(Key::AgentTranscriptAgent, &card.question);
            for (index, option) in card.options.iter().enumerate() {
                let mark = if picked.contains(&index) {
                    "[x]"
                } else {
                    "[ ]"
                };
                out.push_str(&format!("\n- {mark} {}", option.label));
                if let Some(detail) = &option.detail {
                    out.push_str(&format!(" — {detail}"));
                }
            }
            out
        }
    }
}

/// `body` in a fenced code block whose fence no backtick run inside it can close.
fn fenced(body: &str) -> String {
    let mut longest = 0;
    let mut run = 0;
    for c in body.chars() {
        run = if c == '`' { run + 1 } else { 0 };
        longest = longest.max(run);
    }
    let fence = "`".repeat(longest.max(2) + 1);
    format!("{fence}\n{}\n{fence}", body.trim_end_matches('\n'))
}

/// Copy the original Markdown for authored messages, or the complete expanded log entry.
pub(super) enum MessageCopy<'a> {
    Markdown(&'a str),
    Log(&'a Content),
}

impl<'a> MessageCopy<'a> {
    pub(super) fn new(content: &'a Content) -> Self {
        match content {
            Content::User { text, .. } | Content::Assistant { text } => Self::Markdown(text),
            _ => Self::Log(content),
        }
    }

    pub(super) fn label(&self) -> Key {
        match self {
            Self::Markdown(_) => Key::AgentCopyMarkdown,
            Self::Log(_) => Key::AgentCopyText,
        }
    }

    pub(super) fn text(&self, language: auris_i18n::Language) -> String {
        match self {
            Self::Markdown(text) => (*text).to_owned(),
            Self::Log(content) => entry_text(content, language),
        }
    }
}

/// Append one displayed message at a time without retaining a second complete copy.
pub(super) fn markdown(entries: impl Iterator<Item = String>) -> String {
    let mut text = String::new();
    for (index, entry) in entries.enumerate() {
        if index != 0 {
            text.push_str("\n\n");
        }
        text.push_str(&entry);
    }
    text
}

/// Only displayed messages belong on the clipboard, never the composer or its queue.
#[cfg(any(target_os = "android", test))]
pub(super) fn saved_markdown(
    transcript: &auris_session::conversations::ConversationTranscript,
    language: auris_i18n::Language,
) -> String {
    markdown(
        transcript
            .messages
            .iter()
            .map(|m| entry_text(&m.content, language)),
    )
}

/// Readable selection omits folded details and never takes the draft or queued turns.
#[cfg(any(target_os = "android", test))]
pub(super) fn selection_text(
    transcript: &auris_session::conversations::ConversationTranscript,
    expanded: &[u64],
    language: auris_i18n::Language,
    answer: impl Fn(&str) -> String,
) -> String {
    let t = |key: Key| key.get(language);
    markdown(transcript.messages.iter().map(|message| {
        let open = expanded.contains(&message.id);
        match &message.content {
            Content::User { text, attachments } => {
                let mut out = format!("{}\n{text}", t(Key::AgentTranscriptYou));
                for file in attachments {
                    let path = file.to_string_lossy();
                    let name = path.rsplit(['/', '\\']).next().unwrap_or_default();
                    out.push_str(&format!("\n{name}"));
                }
                out
            }
            Content::Assistant { text } => {
                format!("{}\n{}", t(Key::AgentTranscriptAgent), answer(text))
            }
            Content::Reasoning { text } | Content::Context { text } => {
                let label = if matches!(message.content, Content::Reasoning { .. }) {
                    t(Key::AgentPhaseThinking)
                } else {
                    t(Key::AgentRestoredContext)
                };
                if open {
                    format!("{label}\n{text}")
                } else {
                    label.into()
                }
            }
            Content::Tool {
                name,
                args,
                line,
                detail,
                ok,
            } => {
                if let Some(reason) = failure_preview(*ok, line, detail, language) {
                    let body = if open {
                        tool_details(args, detail, *ok, line, language).unwrap_or(reason)
                    } else {
                        reason
                    };
                    return format!("{}\n{name}\n{body}", t(Key::AgentTranscriptError));
                }
                let mut out = format!("{}\n{name} · {line}", t(Key::AgentTranscriptTool));
                if open {
                    out.push_str(&format!("\n{args}\n{detail}"));
                }
                out
            }
            Content::Status { text } => text.clone(),
            Content::Error { text } => format!("{}\n{text}", t(Key::AgentTranscriptError)),
            content @ Content::Choices { .. } => {
                let formatted = entry_text(content, language);
                formatted
                    .split_once('\n')
                    .map_or(formatted.clone(), |(_, choices)| choices.to_owned())
            }
        }
    }))
}

#[cfg(test)]
mod tests {
    use super::*;
    use auris_session::conversations::{ConversationMessage, ConversationTranscript};

    #[test]
    fn conversation_activity_is_scoped_to_the_active_row() {
        let lang = auris_i18n::Language::Japanese;
        let subtitle = |active, busy, pending| {
            conversation_subtitle("hello\n  music", active, busy, pending, lang)
        };
        assert_eq!(subtitle(false, true, true), "hello music");
        assert_eq!(
            subtitle(true, true, true),
            Key::AgentAwaitingApproval.get(lang)
        );
        assert_eq!(subtitle(true, true, false), Key::AgentWorking.get(lang));
        assert_eq!(
            subtitle(true, false, false),
            Key::AgentCurrentConversation.get(lang)
        );
    }

    #[test]
    fn search_matches_the_displayed_title_in_the_selected_history_tab() {
        let lang = auris_i18n::Language::Japanese;
        let filter = ConversationFilter::new("  Demo 曲 ", false, lang);
        assert!(filter.includes("New DEMO 曲", false));
        assert!(!filter.includes("New DEMO 曲", true));
        assert!(!filter.includes("New DEMO", false));
        let untitled =
            ConversationFilter::new(Key::AgentUntitledConversation.get(lang), true, lang);
        assert!(untitled.includes("", true));
        assert!(ConversationFilter::new("   ", true, lang).includes("歌", true));
    }

    #[test]
    fn tool_cards_distinguish_arguments_from_failure_reasons() {
        let lang = auris_i18n::Language::English;
        for args in [
            r#"{"action":"import_audio"}"#,
            r#"{"command":{"action":"import_audio"}}"#,
        ] {
            assert_eq!(
                tool_title("edit_project", args),
                "edit_project.import_audio"
            );
        }
        assert_eq!(tool_title("edit_project", "invalid"), "edit_project");
        assert_eq!(tool_title("production_record", "{}"), "production_record");
        assert_eq!(
            tool_title("production_record", r#"{"operation":{"kind":"put"}}"#),
            "production_record.put"
        );
        assert_eq!(
            tool_title("production_record", r#"{"operation":{"kind":"private"}}"#),
            "production_record"
        );
        let raw = "Agent operation interrupted by recording.";
        let shown = tool_details(raw, raw, false, raw, lang).unwrap();
        assert!(shown.contains(Key::AgentRecordingInterrupted.get(lang)));
        assert_eq!(shown.matches(raw).count(), 1);
        let success = tool_details("", raw, true, "done", lang).unwrap();
        assert!(success.ends_with(raw));
        let reason = "Invalid input\noperation.entry.key is required";
        for (line, detail) in [("failed", reason), (reason, " ")] {
            let failure = tool_details("large payload", detail, false, line, lang).unwrap();
            assert!(failure.find(reason).unwrap() < failure.find("large payload").unwrap());
        }
        let full = tool_details("{}", reason, true, "done", lang).unwrap();
        assert_eq!(
            full,
            format!(
                "{}\n{{}}\n\n{}\n{reason}",
                Key::AgentToolArguments.get(lang),
                Key::AgentToolResult.get(lang)
            )
        );
        assert_eq!(
            failure_preview(false, "Invalid input", reason, lang).as_deref(),
            Some(reason)
        );
        assert!(failure_preview(true, "done", reason, lang).is_none());
        assert!(failure_preview(false, "stopped", reason, lang).is_none());
        assert!(tool_details("", "", true, "", lang).is_none());
        let long = "音".repeat(500);
        assert_eq!(
            failure_preview(false, "failed", &long, lang).unwrap(),
            format!("{}…", "音".repeat(480))
        );
        assert!(
            tool_details("", &long, false, "failed", lang)
                .unwrap()
                .ends_with(&long)
        );
    }

    #[test]
    fn copied_tools_put_failures_first_without_truncating_either_field() {
        let args = "引数".repeat(600);
        let detail = "operation.entry.key is required".repeat(30);
        for (ok, line, result_first) in [
            (false, "failed", true),
            (true, "done", false),
            (false, "stopped", false),
        ] {
            let tool = Content::Tool {
                name: "production_record".into(),
                args: args.clone(),
                ok,
                line: line.into(),
                detail: detail.clone(),
            };
            let copy = entry_text(&tool, auris_i18n::Language::Japanese);
            assert_eq!(
                copy.find(&detail).unwrap() < copy.find(&args).unwrap(),
                result_first
            );
        }
    }

    #[test]
    fn selecting_a_failed_tool_uses_only_the_visible_reason_until_expanded() {
        let language = auris_i18n::Language::Japanese;
        let detail = format!("{}hidden tail", "音".repeat(480));
        let transcript = ConversationTranscript {
            messages: vec![ConversationMessage {
                id: 7,
                model: String::new(),
                content: Content::Tool {
                    name: "production_record".into(),
                    args: "private payload".into(),
                    ok: false,
                    line: String::new(),
                    detail: detail.clone(),
                },
            }],
            ..Default::default()
        };
        let select = |ids: &[u64]| selection_text(&transcript, ids, language, str::to_owned);
        let folded = select(&[]);
        assert!(folded.ends_with(&format!("{}…", "音".repeat(480))));
        assert!(!folded.contains("private payload") && !folded.contains("hidden tail"));
        let open = select(&[7]);
        assert!(open.find(&detail).unwrap() < open.find("private payload").unwrap());
        assert!(saved_markdown(&transcript, language).contains("✗ production_record"));
        assert_eq!(
            failure_preview(false, "failed", "The agent disconnected", language).unwrap(),
            Key::AgentWorkerDisconnected.get(language)
        );
    }

    #[test]
    fn selection_keeps_literal_questions_and_omits_folded_tool_data() {
        let row = |id, content| ConversationMessage {
            id,
            model: String::new(),
            content,
        };
        let transcript = ConversationTranscript {
            draft: "unsent".into(),
            messages: vec![
                row(
                    1,
                    Content::User {
                        text: "**Q**".into(),
                        attachments: vec!["private/test.wav".into()],
                    },
                ),
                row(
                    2,
                    Content::Assistant {
                        text: "**A**".into(),
                    },
                ),
                row(
                    4,
                    Content::Reasoning {
                        text: "hidden thoughts".into(),
                    },
                ),
                row(
                    3,
                    Content::Tool {
                        name: "inspect".into(),
                        args: "args".into(),
                        ok: true,
                        line: "done".into(),
                        detail: "secret".into(),
                    },
                ),
            ],
            ..Default::default()
        };
        let selection = |expanded: &[u64]| {
            selection_text(&transcript, expanded, auris_i18n::Language::English, |s| {
                s.replace("**", "")
            })
        };
        let text = selection(&[]);
        assert!(text.contains("**Q**\ntest.wav\n\nAgent\nA"));
        for hidden in ["private", "unsent", "args", "secret"] {
            assert!(!text.contains(hidden));
        }
        assert!(selection(&[3]).ends_with("args\nsecret"));
        assert!(!selection(&[3]).contains("hidden thoughts"));
        let both = selection(&[4, 3]);
        assert!(both.contains("hidden thoughts") && both.contains("args\nsecret"));
    }

    #[test]
    fn single_message_preserves_markdown_and_expands_folded_tool_results() {
        let language = auris_i18n::Language::English;
        let body = " **C** → G  \n";
        for content in [
            Content::User {
                text: body.into(),
                attachments: vec!["reference.wav".into()],
            },
            Content::Assistant { text: body.into() },
        ] {
            let action = MessageCopy::new(&content);
            assert_eq!(action.label(), Key::AgentCopyMarkdown);
            assert_eq!(action.text(language), body);
        }
        let tool = Content::Tool {
            name: "inspect".into(),
            args: "parameters".into(),
            ok: true,
            line: "done".into(),
            detail: "full result".into(),
        };
        let action = MessageCopy::new(&tool);
        assert_eq!(action.label(), Key::AgentCopyText);
        let text = action.text(language);
        assert!(text.contains("parameters") && text.contains("full result"));
    }

    #[test]
    fn saved_conversation_copies_messages_without_composer_state() {
        let transcript = ConversationTranscript {
            draft: "private draft".into(),
            attachments: vec!["unsent.wav".into()],
            messages: vec![
                ConversationMessage {
                    id: 1,
                    model: String::new(),
                    content: Content::User {
                        text: "Chords?".into(),
                        attachments: vec![],
                    },
                },
                ConversationMessage {
                    id: 2,
                    model: String::new(),
                    content: Content::Assistant {
                        text: "C → G".into(),
                    },
                },
            ],
            ..Default::default()
        };
        assert_eq!(
            saved_markdown(&transcript, auris_i18n::Language::English),
            "**You:**\nChords?\n\n**Agent:**\nC → G"
        );
    }
}
