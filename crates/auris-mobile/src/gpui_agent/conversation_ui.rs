//! Conversation list and transcript presentation for the touch panel.

use auris_i18n::Key;
use auris_session::{
    choices::ChoiceCard,
    conversations::{ConversationContent, ConversationInfo, ConversationMessage},
};

use crate::gpui::{Context, Div, div, prelude::*, px, rgb};

use super::{Input, LANGUAGE, Operation, PianoRoll, Submission, button};

impl PianoRoll {
    pub(super) fn render_conversation_header(&self, cx: &Context<Self>) -> Div {
        let history = &self.agent.history;
        let ready =
            !self.agent.busy && !history.pending() && !history.dirty && self.agent.input.is_none();
        let title = history
            .active
            .as_ref()
            .map(|active| conversation_title(&active.info));
        div()
            .flex()
            .flex_col()
            .gap(px(6.))
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .gap(px(6.))
                    .children((ready && history.active.is_some()).then(|| {
                        button(
                            "agent-conversations",
                            if history.browser {
                                Key::AgentBackToConversation
                            } else {
                                Key::AgentConversations
                            }
                            .get(LANGUAGE),
                        )
                        .on_click(cx.listener(|view, _, _, cx| {
                            view.agent.history.browser = !view.agent.history.browser;
                            view.agent.history.confirm_delete = false;
                            if !view.agent.history.browser {
                                view.watch_agent_if_needed(cx);
                            }
                            cx.notify();
                        }))
                    }))
                    .children((ready && history.active.is_some()).then(|| {
                        button(
                            "agent-new-conversation",
                            Key::AgentNewConversation.get(LANGUAGE),
                        )
                        .on_click(cx.listener(|view, _, _, cx| {
                            view.agent.history.browser = false;
                            view.agent.history.confirm_delete = false;
                            view.agent_operation(Operation::New, cx);
                        }))
                    }))
                    .children((history.active.is_none() && !history.pending()).then(|| {
                        button(
                            "agent-retry-history",
                            Key::AgentConversationRetry.get(LANGUAGE),
                        )
                        .on_click(cx.listener(|view, _, _, cx| view.open_agent_history(cx)))
                    }))
                    .children(
                        history
                            .pending()
                            .then(|| Key::AgentConversationsLoading.get(LANGUAGE)),
                    ),
            )
            .children(title.map(|title| div().text_ellipsis().child(title)))
    }

    pub(super) fn render_conversation_browser(&self, cx: &Context<Self>) -> Div {
        let history = &self.agent.history;
        let search = history.search.to_lowercase();
        let rows = history
            .rows
            .iter()
            .filter(|row| {
                row.archived == history.archived
                    && conversation_title(row).to_lowercase().contains(&search)
            })
            .collect::<Vec<_>>();
        let actions = history.active.as_ref().map(|active| {
            let archive = !active.info.archived;
            let delete_title = Key::AgentDeleteConversationTitle
                .get(LANGUAGE)
                .replace("{name}", &conversation_title(&active.info));
            let actions = div()
                .flex()
                .flex_wrap()
                .gap(px(6.))
                .child(
                    button(
                        "agent-rename-conversation",
                        Key::AgentRenameConversation.get(LANGUAGE),
                    )
                    .on_click(cx.listener(|view, _, _, cx| view.agent_input(Input::Rename, cx))),
                )
                .child(
                    button(
                        "agent-archive-conversation",
                        if archive {
                            Key::AgentArchiveConversation
                        } else {
                            Key::AgentRestoreConversation
                        }
                        .get(LANGUAGE),
                    )
                    .on_click(cx.listener(move |view, _, _, cx| {
                        view.agent.history.archived = archive;
                        view.agent_operation(Operation::Archive(archive), cx);
                    })),
                )
                .child(
                    button(
                        "agent-delete-conversation",
                        Key::AgentDeleteConversation.get(LANGUAGE),
                    )
                    .on_click(cx.listener(|view, _, _, cx| {
                        view.agent.history.confirm_delete = true;
                        cx.notify();
                    })),
                );
            if history.confirm_delete {
                div()
                    .flex()
                    .flex_col()
                    .gap(px(6.))
                    .child(delete_title)
                    .child(Key::AgentDeleteConversationBody.get(LANGUAGE))
                    .child(
                        div()
                            .flex()
                            .gap(px(6.))
                            .child(
                                button("agent-confirm-delete", Key::MenuDelete.get(LANGUAGE))
                                    .on_click(cx.listener(|view, _, _, cx| {
                                        view.agent.history.confirm_delete = false;
                                        view.agent.history.archived = false;
                                        view.agent_operation(Operation::Delete, cx);
                                    })),
                            )
                            .child(
                                button("agent-cancel-delete", Key::Cancel.get(LANGUAGE)).on_click(
                                    cx.listener(|view, _, _, cx| {
                                        view.agent.history.confirm_delete = false;
                                        cx.notify();
                                    }),
                                ),
                            ),
                    )
            } else {
                actions
            }
        });
        div()
            .flex()
            .flex_col()
            .flex_1()
            .min_h_0()
            .gap(px(6.))
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .gap(px(6.))
                    .children([false, true].map(|archived| {
                        let key = if archived {
                            Key::AgentArchivedConversations
                        } else {
                            Key::AgentRecentConversations
                        };
                        button(
                            ("agent-history-tab", usize::from(archived)),
                            key.get(LANGUAGE),
                        )
                        .bg(rgb(if archived == history.archived {
                            0x26635f
                        } else {
                            0x292e39
                        }))
                        .on_click(cx.listener(move |view, _, _, cx| {
                            view.agent.history.archived = archived;
                            view.agent.history.confirm_delete = false;
                            cx.notify();
                        }))
                    }))
                    .child(
                        button(
                            "agent-search-history",
                            if history.search.is_empty() {
                                Key::AgentSearchConversations.get(LANGUAGE).to_owned()
                            } else {
                                history.search.clone()
                            },
                        )
                        .on_click(
                            cx.listener(|view, _, _, cx| view.agent_input(Input::Search, cx)),
                        ),
                    ),
            )
            .child(
                div()
                    .id("agent-conversation-list")
                    .overflow_y_scroll()
                    .flex_1()
                    .min_h_0()
                    .flex()
                    .flex_col()
                    .gap(px(4.))
                    .children(rows.is_empty().then(|| {
                        if search.is_empty() {
                            Key::AgentNoConversations
                        } else {
                            Key::AgentNoMatchingConversations
                        }
                        .get(LANGUAGE)
                    }))
                    .children(rows.into_iter().map(|row| {
                        let id = row.id.clone();
                        let active = history
                            .active
                            .as_ref()
                            .is_some_and(|current| current.info.id == row.id);
                        button(
                            crate::gpui::SharedString::from(format!("agent-conversation-{id}")),
                            conversation_title(row),
                        )
                        .flex_shrink_0()
                        .flex()
                        .flex_col()
                        .items_start()
                        .h_auto()
                        .min_h(px(44.))
                        .py(px(6.))
                        .bg(rgb(if active { 0x26635f } else { 0x292e39 }))
                        .children((!row.preview.is_empty()).then(|| {
                            div()
                                .w_full()
                                .text_ellipsis()
                                .text_size(px(12.))
                                .child(row.preview.clone())
                        }))
                        .on_click(cx.listener(move |view, _, _, cx| {
                            view.agent.history.browser = false;
                            view.agent.history.confirm_delete = false;
                            view.agent_operation(Operation::Open(id.clone()), cx);
                        }))
                    })),
            )
            .children((!history.pending()).then_some(actions).flatten())
            .children(self.agent.status.clone())
    }

    pub(super) fn render_agent_message(
        &self,
        message: &ConversationMessage,
        cx: &Context<Self>,
    ) -> Div {
        if let ConversationContent::Choices { card, picked, .. } = &message.content {
            return self.render_agent_choices(message.id, card, picked, cx);
        }
        let (key, text, detail) = match &message.content {
            ConversationContent::User { text, .. } => {
                (Some(Key::AgentTranscriptYou), text.clone(), None)
            }
            ConversationContent::Assistant { text } => {
                (Some(Key::AgentTranscriptAgent), text.clone(), None)
            }
            ConversationContent::Error { text } => {
                (Some(Key::AgentTranscriptError), text.clone(), None)
            }
            ConversationContent::Status { text } => (None, text.clone(), None),
            ConversationContent::Reasoning { text } => (
                None,
                Key::AgentPhaseThinking.get(LANGUAGE).into(),
                Some(text.clone()),
            ),
            ConversationContent::Context { text } => (
                None,
                Key::AgentRestoredContext.get(LANGUAGE).into(),
                Some(text.clone()),
            ),
            ConversationContent::Tool {
                name,
                args,
                line,
                detail,
                ..
            } => (
                Some(Key::AgentTranscriptTool),
                format!("{name} · {line}"),
                Some(format!("{args}\n{detail}")),
            ),
            ConversationContent::Choices { .. } => {
                unreachable!("choice cards use their own layout")
            }
        };
        let id = message.id;
        let entry = div()
            .flex()
            .flex_col()
            .flex_shrink_0()
            .gap(px(4.))
            .p(px(8.))
            .bg(rgb(0x292e39))
            .children(key.map(|key| key.get(LANGUAGE)));
        match detail {
            Some(detail) => entry
                .child(
                    button(("agent-message-details", id as usize), text).on_click(cx.listener(
                        move |view, _, _, cx| {
                            view.agent.expanded_message =
                                (view.agent.expanded_message != Some(id)).then_some(id);
                            cx.notify();
                        },
                    )),
                )
                .children((self.agent.expanded_message == Some(id)).then_some(detail)),
            None => entry.child(text),
        }
    }

    fn render_agent_choices(
        &self,
        id: u64,
        card: &ChoiceCard,
        picked: &[usize],
        cx: &Context<Self>,
    ) -> Div {
        let history = &self.agent.history;
        let conversation = history
            .active
            .as_ref()
            .map_or("", |active| &active.info.id)
            .to_owned();
        let open = history.choice_open(&conversation, id);
        let ready = open && self.agent.can_manage_queue();
        let mut view = div()
            .flex()
            .flex_col()
            .flex_shrink_0()
            .gap(px(6.))
            .p(px(8.))
            .bg(rgb(0x292e39))
            .child(
                div()
                    .font_weight(crate::gpui::FontWeight::SEMIBOLD)
                    .child(card.question.clone()),
            )
            .children(card.multiple.then(|| {
                div()
                    .text_size(px(12.))
                    .child(Key::ChoicesMultiple.get(LANGUAGE))
            }));
        for (index, option) in card.options.iter().enumerate() {
            let chosen = picked.contains(&index);
            let marker = match (card.multiple, chosen, open) {
                (_, true, _) => "✓",
                (true, false, _) => "□",
                (false, false, true) => "›",
                (false, false, false) => "·",
            };
            let row = div()
                .id(crate::gpui::SharedString::from(format!(
                    "agent-choice-{id}-option-{index}"
                )))
                .flex()
                .items_center()
                .gap(px(8.))
                .px(px(12.))
                .py(px(6.))
                .min_h(px(44.))
                .rounded(px(5.))
                .bg(rgb(if chosen {
                    0x26635f
                } else if ready {
                    0x354760
                } else {
                    0x292e39
                }))
                .child(div().flex_shrink_0().w(px(12.)).child(marker))
                .child(
                    div()
                        .min_w_0()
                        .flex_1()
                        .flex()
                        .flex_col()
                        .gap(px(3.))
                        .child(option.label.clone())
                        .children(
                            option
                                .detail
                                .clone()
                                .map(|detail| div().text_size(px(12.)).child(detail)),
                        ),
                );
            let conversation = conversation.clone();
            let multiple = card.multiple;
            view = view.child(if ready {
                row.on_click(cx.listener(move |view, _, _, cx| {
                    let action = if multiple {
                        Operation::ToggleChoice {
                            message: id,
                            option: index,
                        }
                    } else {
                        Operation::Enqueue(Submission::Choice {
                            message: id,
                            option: Some(index),
                        })
                    };
                    view.agent_choice_operation(&conversation, id, action, cx);
                }))
            } else {
                row
            });
        }
        if open && card.multiple {
            let enabled = ready && card.accepts(picked);
            let send = button(
                crate::gpui::SharedString::from(format!("agent-choice-{id}-send")),
                Key::ChoicesSend.get(LANGUAGE),
            )
            .bg(rgb(if enabled { 0x26635f } else { 0x354052 }));
            view = view.child(div().flex().justify_end().child(if enabled {
                send.on_click(cx.listener(move |view, _, _, cx| {
                    view.agent_choice_operation(
                        &conversation,
                        id,
                        Operation::Enqueue(Submission::Choice {
                            message: id,
                            option: None,
                        }),
                        cx,
                    );
                }))
            } else {
                send
            }));
        }
        view
    }
}
fn conversation_title(info: &ConversationInfo) -> String {
    if info.title.is_empty() {
        Key::AgentUntitledConversation.get(LANGUAGE).into()
    } else {
        info.title.clone()
    }
}
