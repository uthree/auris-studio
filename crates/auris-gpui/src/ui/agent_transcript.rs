//! Shared Markdown for clipboard copies of conversation messages.
use auris_i18n::Key;
use auris_session::conversations::ConversationContent as Content;

/// A tool cancellation is terminal without pretending the tool itself failed.
pub(super) fn tool_mark(ok: bool, line: &str) -> &'static str {
    if line.is_empty() {
        "…"
    } else if line == "stopped" {
        "■"
    } else if ok {
        "✓"
    } else {
        "✗"
    }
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
                tool_mark(*ok, line)
            );
            for (key, body) in [
                (Key::AgentToolArguments, args),
                (Key::AgentToolResult, detail),
            ] {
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

#[cfg(test)]
mod tests {
    use super::*;
    use auris_session::conversations::{ConversationMessage, ConversationTranscript};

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
