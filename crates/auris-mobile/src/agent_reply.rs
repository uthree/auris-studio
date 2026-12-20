//! A partial answer lives in the transcript so queue snapshots retain its identity.
use auris_session::conversations::{
    ConversationContent as Content, ConversationMessage as Message,
};

/// Keep worker diagnostics intact for replay and let the shared UI translate the fallback.
pub(crate) fn failure_reason(message: Option<&str>) -> &str {
    message
        .filter(|text| !text.trim().is_empty())
        .unwrap_or("The agent disconnected")
}

#[derive(Default)]
pub(crate) struct Reply {
    pub(crate) current: Option<u64>,
    visible: bool,
}

impl Reply {
    pub(crate) fn append(
        &mut self,
        messages: &mut Vec<Message>,
        model: &str,
        text: &str,
        reasoning: bool,
    ) {
        if text.is_empty() {
            return;
        }
        self.visible |= !reasoning;
        let index = messages
            .iter()
            .rposition(|m| !matches!(m.content, Content::Choices { .. }));
        if let Some(i) = index
            && Some(messages[i].id) == self.current
        {
            match &mut messages[i].content {
                Content::Reasoning { text: existing } if reasoning => {
                    return existing.push_str(text);
                }
                Content::Assistant { text: existing } if !reasoning => {
                    return existing.push_str(text);
                }
                _ => {}
            }
        }
        let id = messages
            .iter()
            .map(|m| m.id)
            .max()
            .unwrap_or(0)
            .saturating_add(1);
        let text = text.to_owned();
        let content = if reasoning {
            Content::Reasoning { text }
        } else {
            Content::Assistant { text }
        };
        // Leave unanswered choice cards after the question that explains them.
        messages.insert(
            index.map_or(0, |i| i + 1),
            Message {
                id,
                model: model.to_owned(),
                content,
            },
        );
        self.current = Some(id);
    }

    pub(crate) fn needs_answer(&self, text: &str) -> bool {
        !self.visible && !text.trim().is_empty()
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn blank_failures_use_the_same_diagnostic_as_a_closed_channel() {
        for message in [None, Some(""), Some(" \n\t")] {
            let diagnostic = super::failure_reason(message);
            assert!(matches!(
                auris_i18n::messages::agent_interruption(diagnostic),
                Some(auris_i18n::Key::AgentWorkerDisconnected)
            ));
        }
        let detail = "  Invalid input\noperation.entry.key is required  ";
        assert_eq!(super::failure_reason(Some(detail)), detail);
    }

    use super::*;
    #[test]
    fn stream_keeps_partial_text_across_snapshots_and_separates_tool_rows() {
        let mut rows = vec![];
        let mut reply = Reply::default();
        reply.append(&mut rows, "m", "intro", true);
        assert!(reply.needs_answer("fallback"));
        reply.append(&mut rows, "m", "曲", false);
        let mut rows = rows.clone();
        reply.append(&mut rows, "m", "を確認", false);
        rows.push(Message {
            id: 3,
            model: String::new(),
            content: Content::Tool {
                name: "inspect_project".into(),
                args: "{}".into(),
                ok: true,
                line: "ok".into(),
                detail: String::new(),
            },
        });
        reply.append(&mut rows, "m", "完了", false);
        assert_eq!(rows.len(), 4);
        assert!(matches!(&rows[1].content,Content::Assistant{text} if text=="曲を確認"));
        assert_eq!(reply.current, Some(4));
        assert!(!reply.needs_answer("完了"));
        let mut next = Reply::default();
        next.append(&mut rows, "m", "", false);
        assert!(next.needs_answer("next"));
        next.append(&mut rows, "m", "next", false);
        assert_eq!(rows.len(), 5);
    }
}
