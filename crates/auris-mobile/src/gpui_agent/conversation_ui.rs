//! Conversation list and transcript presentation for the touch panel.

use crate::gpui_roll::palette;
use crate::gpui_roll::ui_language;
use auris_i18n::Key;
use auris_session::{
    choices::ChoiceCard,
    conversations::{ConversationContent, ConversationInfo, ConversationMessage},
};

use crate::gpui::{Context, Div, div, prelude::*, px, rgb};

use super::attachment_preview::Source;
use super::{Frame, control};

// Keep per-row action pairs separate from localized keys and model choices.
const HISTORY_ROW: usize = 1 << 26;
const HISTORY_ACTION: usize = 1 << 27;
use super::attachments::file_name;
use super::{Input, Operation, PianoRoll, Preview, Submission, button};

impl PianoRoll {
    pub(super) fn latest_agent_button(
        &self,
        conversation: &str,
        preview: bool,
        cx: &Context<Self>,
    ) -> Option<impl IntoElement + use<>> {
        let window = if preview {
            self.agent.preview_window
        } else {
            self.agent.transcript_window
        };
        let id = conversation.to_owned();
        window.reading_earlier().then(|| {
            button("agent-jump-latest", Key::AgentJumpLatest.get(ui_language()))
                .flex_shrink_0()
                .on_click(cx.listener(move |view, _, _, cx| {
                    if view.transcript_for_action(&id, preview).is_none() {
                        return;
                    }
                    if preview {
                        view.agent.preview_window.latest();
                        view.agent.preview_scroll.scroll_to_bottom();
                    } else {
                        view.agent.show_latest();
                    }
                    cx.notify();
                }))
        })
    }

    pub(super) fn copy_conversation_button(
        &self,
        conversation: &auris_session::conversations::Conversation,
        preview: bool,
        cx: &Context<Self>,
    ) -> Option<impl IntoElement + use<>> {
        if conversation.transcript.messages.is_empty() {
            return None;
        }
        let id = conversation.info.id.clone();
        let window = if preview {
            self.agent.preview_window
        } else {
            self.agent.transcript_window
        };
        let earlier = (window.start(conversation.transcript.messages.len()) > 0).then(|| {
            let target = id.clone();
            button(
                "agent-earlier-messages",
                Key::AgentEarlierMessages.get(ui_language()),
            )
            .h_auto()
            .min_h(px(44.))
            .on_click(cx.listener(move |view, _, _, cx| {
                let Some(current) = view.transcript_for_action(&target, preview) else {
                    return;
                };
                let count = current.transcript.messages.len();
                if preview {
                    view.agent.preview_window.earlier(count);
                    view.agent.preview_scroll.set_offset(Default::default());
                } else {
                    view.agent.transcript_window.earlier(count);
                    view.agent.scroll.set_offset(Default::default());
                }
                cx.notify();
            }))
        });
        Some(
            div()
                .flex()
                .flex_wrap()
                .flex_shrink_0()
                .gap(px(6.))
                .children(earlier)
                .child(self.transcript_copy_button(&id, preview, None, cx))
                .child(
                    button("agent-select-text", Key::AgentSelectText.get(ui_language()))
                        .text_size(crate::gpui::rems(13. / 16.))
                        .on_click(cx.listener(move |view, _, _, cx| {
                            let Some(current) = view.transcript_for_action(&id, preview) else {
                                return;
                            };
                            let expanded = if preview {
                                &view.agent.preview_expanded
                            } else {
                                &view.agent.expanded_message
                            };
                            let text = super::agent_transcript::selection_text(
                                &current.transcript,
                                expanded,
                                ui_language(),
                                crate::agent_markdown::plain,
                            );
                            if let Err(error) = crate::gpui_android::select_text(&text) {
                                view.agent.status = Some(error);
                                cx.notify();
                            }
                        })),
                ),
        )
    }

    fn transcript_for_action(
        &self,
        id: &str,
        preview: bool,
    ) -> Option<&auris_session::conversations::Conversation> {
        let history = &self.agent.history;
        let current = if preview {
            match &history.preview {
                Some(Preview::Ready(value)) => Some(value.as_ref()),
                _ => None,
            }
        } else {
            history.active.as_ref()
        };
        current.filter(|c| c.info.id == id)
    }

    fn transcript_copy_button(
        &self,
        conversation: &str,
        preview: bool,
        message: Option<&ConversationMessage>,
        cx: &Context<Self>,
    ) -> impl IntoElement + use<> {
        let id = conversation.to_owned();
        let label = message.map_or(Key::AgentCopyConversation, |m| {
            super::agent_transcript::MessageCopy::new(&m.content).label()
        });
        let message_id = message.map(|m| m.id);
        let button_id = message_id.map_or_else(
            || crate::gpui::ElementId::from("agent-copy-conversation"),
            |mid| crate::gpui::ElementId::from(("agent-copy-message", mid as usize)),
        );
        button(button_id, label.get(ui_language()))
            .flex_shrink_0()
            .text_size(crate::gpui::rems(13. / 16.))
            .on_click(cx.listener(move |view, _, _, cx| {
                let Some(current) = view.transcript_for_action(&id, preview) else {
                    return;
                };
                let language = ui_language();
                // Resolve streamed content at tap time and reject stale conversation IDs.
                let text = if let Some(mid) = message_id {
                    let Some(row) = current.transcript.messages.iter().find(|row| row.id == mid)
                    else {
                        return;
                    };
                    super::agent_transcript::MessageCopy::new(&row.content).text(language)
                } else {
                    super::agent_transcript::saved_markdown(&current.transcript, language)
                };
                view.agent.status = Some(match crate::gpui_android::copy_private_text(&text) {
                    Ok(()) => Key::CopiedToClipboard.get(language).into(),
                    Err(error) => error,
                });
                cx.notify();
            }))
    }

    pub(super) fn render_conversation_header(
        &self,
        access: Option<&Frame>,
        cx: &Context<Self>,
    ) -> Div {
        let history = &self.agent.history;
        let previewing = history.preview.is_some();
        let browsing = previewing || history.browser;
        let switching = self.agent.resume_conversation.is_some();
        let navigation = if browsing {
            Key::AgentBackToConversation
        } else {
            Key::AgentConversations
        }
        .get(ui_language());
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
                    .children((!switching && history.active.is_some()).then(|| {
                        control(
                            access,
                            button("agent-conversations", navigation),
                            HISTORY_ACTION,
                            navigation.to_owned(),
                            false,
                            cx,
                            |view, cx| {
                                view.close_agent_file_preview();
                                let history = &mut view.agent.history;
                                history.browser = !history.browser && history.preview.is_none();
                                history.preview = None;
                                view.agent.history.close_menu();
                                cx.notify();
                            },
                        )
                    }))
                    .children((previewing && !switching).then(|| {
                        control(
                            access,
                            button(
                                "agent-preview-list",
                                Key::AgentConversations.get(ui_language()),
                            ),
                            HISTORY_ACTION + 1,
                            Key::AgentConversations.get(ui_language()).to_owned(),
                            false,
                            cx,
                            |view, cx| {
                                view.close_agent_file_preview();
                                view.agent.history.preview = None;
                                view.agent.history.browser = true;
                                cx.notify();
                            },
                        )
                    }))
                    .children(
                        (!previewing
                            && self.agent.can_switch_conversation()
                            && history.active.is_some())
                        .then(|| {
                            control(
                                access,
                                button(
                                    "agent-new-conversation",
                                    Key::AgentNewConversation.get(ui_language()),
                                ),
                                HISTORY_ACTION + 2,
                                Key::AgentNewConversation.get(ui_language()).to_owned(),
                                false,
                                cx,
                                |view, cx| {
                                    view.agent.history.browser = false;
                                    view.agent.history.close_menu();
                                    view.agent_operation(Operation::New, cx);
                                },
                            )
                        }),
                    )
                    .children((history.active.is_none() && !history.pending()).then(|| {
                        control(
                            access,
                            button(
                                "agent-retry-history",
                                Key::AgentConversationRetry.get(ui_language()),
                            ),
                            HISTORY_ACTION + 3,
                            Key::AgentConversationRetry.get(ui_language()).to_owned(),
                            false,
                            cx,
                            |view, cx| view.open_agent_history(cx),
                        )
                    }))
                    .children(
                        history
                            .pending()
                            .then(|| Key::AgentConversationsLoading.get(ui_language())),
                    ),
            )
            .children(title.map(|title| {
                let title = if browsing {
                    format!(
                        "{} · {title}",
                        Key::AgentCurrentConversation.get(ui_language())
                    )
                } else {
                    title
                };
                super::agent_transcript::active_conversation_row()
                    .child(div().flex_1().min_w_0().truncate().child(title.clone()))
                    .children(
                        (!browsing && self.agent.can_switch_conversation()).then(|| {
                            control(
                                access,
                                button(
                                    super::agent_transcript::ACTIVE_MENU_ID,
                                    super::agent_transcript::ACTIVE_MENU_LABEL,
                                )
                                .min_w(px(44.))
                                .min_h(px(44.))
                                .flex_shrink_0(),
                                HISTORY_ACTION + 4,
                                format!(
                                    "{} · {}",
                                    Key::AgentConversationActions.get(ui_language()),
                                    title
                                ),
                                history.menu_id.is_some(),
                                cx,
                                |view, cx| {
                                    if !view.agent.can_switch_conversation() {
                                        return;
                                    }
                                    let history = &mut view.agent.history;
                                    let open = history.menu_id.is_none();
                                    history.close_menu();
                                    if open {
                                        history.menu_id =
                                            history.active.as_ref().map(|c| c.info.id.clone());
                                    }
                                    cx.notify();
                                },
                            )
                        }),
                    )
            }))
            .children((browsing && self.agent.busy).then(|| {
                if self.agent.pending.is_some() {
                    Key::AgentAwaitingApproval
                } else {
                    Key::AgentWorking
                }
                .get(ui_language())
            }))
    }

    pub(super) fn conversation_actions(
        &self,
        access: Option<&Frame>,
        cx: &Context<Self>,
    ) -> Option<Div> {
        let history = &self.agent.history;
        history.menu_target().map(|target| {
            let archive = !target.archived;
            let archive_label = if archive {
                Key::AgentArchiveConversation
            } else {
                Key::AgentRestoreConversation
            }
            .get(ui_language());
            let archive_id = target.id.clone();
            let delete_id = target.id.clone();
            let delete_title = Key::AgentDeleteConversationTitle
                .get(ui_language())
                .replace("{name}", &conversation_title(target));
            let actions = div()
                .flex()
                .flex_wrap()
                .gap(px(6.))
                .child(control(
                    access,
                    button(
                        "agent-rename-conversation",
                        Key::AgentRenameConversation.get(ui_language()),
                    ),
                    HISTORY_ACTION + 5,
                    Key::AgentRenameConversation.get(ui_language()).to_owned(),
                    false,
                    cx,
                    |view, cx| view.agent_input(Input::Rename, cx),
                ))
                .child(control(
                    access,
                    button("agent-archive-conversation", archive_label),
                    HISTORY_ACTION + 6,
                    archive_label.to_owned(),
                    false,
                    cx,
                    move |view, cx| {
                        view.agent.history.archived = archive;
                        view.agent.history.close_menu();
                        view.agent_operation(Operation::Archive(archive_id.clone(), archive), cx);
                    },
                ))
                .child(control(
                    access,
                    button(
                        "agent-delete-conversation",
                        Key::AgentDeleteConversation.get(ui_language()),
                    ),
                    HISTORY_ACTION + 7,
                    Key::AgentDeleteConversation.get(ui_language()).to_owned(),
                    false,
                    cx,
                    |view, cx| {
                        view.agent.history.confirm_delete = true;
                        cx.notify();
                    },
                ));
            if history.confirm_delete {
                div()
                    .flex()
                    .flex_col()
                    .gap(px(6.))
                    .child(delete_title.clone())
                    .child(Key::AgentDeleteConversationBody.get(ui_language()))
                    .child(
                        div()
                            .flex()
                            .gap(px(6.))
                            .child(control(
                                access,
                                button("agent-confirm-delete", Key::MenuDelete.get(ui_language())),
                                HISTORY_ACTION + 8,
                                format!(
                                    "{} · {}",
                                    delete_title,
                                    Key::AgentDeleteConversationBody.get(ui_language())
                                ),
                                false,
                                cx,
                                move |view, cx| {
                                    view.agent.history.close_menu();
                                    view.agent_operation(Operation::Delete(delete_id.clone()), cx);
                                },
                            ))
                            .child(control(
                                access,
                                button("agent-cancel-delete", Key::Cancel.get(ui_language())),
                                HISTORY_ACTION + 9,
                                Key::Cancel.get(ui_language()).to_owned(),
                                false,
                                cx,
                                |view, cx| {
                                    view.agent.history.close_menu();
                                    cx.notify();
                                },
                            )),
                    )
            } else {
                div()
                    .flex()
                    .flex_col()
                    .gap(px(4.))
                    .children(
                        history
                            .browser
                            .then(|| div().truncate().child(conversation_title(target))),
                    )
                    .child(actions)
            }
        })
    }

    pub(super) fn render_conversation_browser(
        &self,
        access: Option<&Frame>,
        cx: &Context<Self>,
    ) -> Div {
        let history = &self.agent.history;
        let actions = self.conversation_actions(access, cx);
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
                        control(
                            access,
                            button(
                                ("agent-history-tab", usize::from(archived)),
                                key.get(ui_language()),
                            )
                            .bg(rgb(if archived == history.archived {
                                palette().selected
                            } else {
                                palette().surface
                            })),
                            key as usize,
                            key.get(ui_language()).to_owned(),
                            archived == history.archived,
                            cx,
                            move |view, cx| {
                                view.agent.history.archived = archived;
                                view.agent.history.close_menu();
                                cx.notify();
                            },
                        )
                    })),
            )
            .child(super::search_field(
                access,
                "agent-search-history",
                Key::AgentSearchConversations,
                &history.search,
                Input::Search,
                cx,
            ))
            .child(self.conversation_results(access, cx))
            .children(
                self.agent
                    .can_switch_conversation()
                    .then_some(actions)
                    .flatten(),
            )
            .children(self.agent.status_text())
    }

    pub(super) fn conversation_results(&self, access: Option<&Frame>, cx: &Context<Self>) -> Div {
        let list_frame = access.map(Frame::list_frame);
        let access = list_frame.as_ref();
        let history = &self.agent.history;
        let search = super::agent_transcript::ConversationFilter::new(
            &history.search,
            history.archived,
            ui_language(),
        );
        let rows = history
            .rows
            .iter()
            .filter(|row| search.matches(row))
            .collect::<Vec<_>>();
        div()
            .flex()
            .flex_col()
            .flex_1()
            .min_h_0()
            .overflow_hidden()
            .child(
                div()
                    .id("agent-conversation-list")
                    .when_some(access, |list, frame| list.track_scroll(&frame.scroll))
                    .overflow_y_scroll()
                    .flex_1()
                    .min_h_0()
                    .flex()
                    .flex_col()
                    .gap(px(4.))
                    .children(rows.is_empty().then(|| {
                        if history.search.is_empty() {
                            Key::AgentNoConversations
                        } else {
                            Key::AgentNoMatchingConversations
                        }
                        .get(ui_language())
                    }))
                    .children(rows.into_iter().enumerate().map(|(index, row)| {
                        let id = row.id.clone();
                        let active = history
                            .active
                            .as_ref()
                            .is_some_and(|current| current.info.id == row.id);
                        let lang = ui_language();
                        let menu_id = id.clone();
                        let selected = history.menu_id.as_ref() == Some(&id);
                        let subtitle = super::agent_transcript::conversation_subtitle(
                            &row.preview,
                            active,
                            self.agent.busy,
                            self.agent.pending.is_some(),
                            lang,
                        );
                        let title = conversation_title(row);
                        let updated =
                            crate::gpui_roll::history_ui::relative_time(row.updated_at, lang);
                        let label = format!("{}. {title} · {updated}", index + 1);
                        let content = super::agent_transcript::conversation_row(
                            title,
                            updated,
                            subtitle,
                            None,
                            rgb(palette().text).into(),
                            rgb(if active {
                                palette().text
                            } else {
                                palette().muted
                            })
                            .into(),
                        );
                        div()
                            .flex()
                            .items_center()
                            .flex_shrink_0()
                            .min_w_0()
                            .gap(px(4.))
                            .child(control(
                                access,
                                div()
                                    .id(crate::gpui::SharedString::from(format!(
                                        "agent-conversation-{id}"
                                    )))
                                    .flex()
                                    .flex_1()
                                    .min_w_0()
                                    .overflow_hidden()
                                    .min_h(px(48.))
                                    .rounded(px(12.))
                                    .px(px(12.))
                                    .py(px(6.))
                                    .bg(rgb(if active {
                                        palette().selected
                                    } else {
                                        palette().surface
                                    }))
                                    .child(content),
                                HISTORY_ROW + index * 2,
                                label.clone(),
                                active,
                                cx,
                                move |view, cx| view.show_agent_conversation(id.clone(), cx),
                            ))
                            .children(self.agent.can_switch_conversation().then(|| {
                                control(
                                    access,
                                    button(
                                        crate::gpui::SharedString::from(format!(
                                            "agent-menu-{menu_id}"
                                        )),
                                        if selected { "×" } else { "⋯" },
                                    )
                                    .min_w(px(44.))
                                    .min_h(px(44.))
                                    .justify_center(),
                                    HISTORY_ROW + index * 2 + 1,
                                    format!(
                                        "{} · {}",
                                        Key::AgentConversationActions.get(lang),
                                        label
                                    ),
                                    selected,
                                    cx,
                                    move |view, cx| {
                                        view.agent.history.close_menu();
                                        if !selected {
                                            view.agent.history.menu_id = Some(menu_id.clone());
                                        }
                                        cx.notify();
                                    },
                                )
                            }))
                    })),
            )
    }

    pub(super) fn render_conversation_preview(
        &self,
        access: Option<&Frame>,
        preview: &Preview,
        cx: &Context<Self>,
    ) -> Div {
        let frame = div().flex().flex_col().flex_1().min_h_0().gap(px(6.));
        let conversation = match preview {
            Preview::Loading(_) => {
                return frame.child(Key::AgentConversationsLoading.get(ui_language()));
            }
            Preview::Failed(error) => return frame.child(error.clone()),
            Preview::Ready(conversation) => conversation,
        };
        let reading = access.map(|frame| frame.scrolling(&self.agent.preview_scroll));
        let messages = &conversation.transcript.messages;
        let start = self.agent.preview_window.start(messages.len());
        let transcript = div()
            .id("agent-conversation-preview")
            .track_scroll(&self.agent.preview_scroll)
            .overflow_y_scroll()
            .flex()
            .flex_col()
            .flex_1()
            .min_h_0()
            .gap(px(6.))
            .child(conversation_title(&conversation.info))
            .children(self.copy_conversation_button(conversation, true, cx))
            .children(messages[start..].iter().map(|message| {
                self.render_agent_message(
                    reading.as_ref(),
                    message,
                    &conversation.info.id,
                    true,
                    cx,
                )
            }));
        frame
            .child(transcript)
            .children(self.latest_agent_button(&conversation.info.id, true, cx))
            .children(self.agent.status_text())
            .children(
                (self.agent.resume_conversation.is_none()
                    && !self.agent.stop_requested
                    && (self.agent.busy || self.agent.can_switch_conversation()))
                .then(|| {
                    control(
                        access,
                        button(
                            "agent-conversation-resume",
                            Key::AgentStopAndResumeConversation.get(ui_language()),
                        )
                        .block()
                        .whitespace_normal()
                        .h_auto()
                        .min_h(px(44.))
                        .py(px(6.)),
                        HISTORY_ACTION + 10,
                        Key::AgentStopAndResumeConversation
                            .get(ui_language())
                            .to_owned(),
                        false,
                        cx,
                        |view, cx| view.resume_agent_preview(cx),
                    )
                }),
            )
    }

    pub(super) fn render_agent_message(
        &self,
        access: Option<&Frame>,
        message: &ConversationMessage,
        conversation: &str,
        preview: bool,
        cx: &Context<Self>,
    ) -> Div {
        let copy = self.transcript_copy_button(conversation, preview, Some(message), cx);
        if let ConversationContent::Choices { card, picked, .. } = &message.content {
            return self
                .render_agent_choices(access, message.id, card, picked, preview, cx)
                .child(copy);
        }
        if let ConversationContent::Tool {
            name,
            args,
            ok: true,
            ..
        } = &message.content
            && name == "edit_project"
            && (args.contains("modulation_spectrum") || args.contains("inspect_audio"))
            && let Ok(command) = serde_json::from_str::<serde_json::Value>(args)
            && let Some(action @ ("inspect_audio" | "modulation_spectrum")) =
                command["action"].as_str()
        {
            let inspection = action == "inspect_audio";
            let id = message.id;
            let conversation = conversation.to_owned();
            return div()
                .flex()
                .flex_col()
                .flex_shrink_0()
                .gap(px(4.))
                .p(px(8.))
                .bg(rgb(palette().surface))
                .child(
                    div()
                        .flex()
                        .items_center()
                        .justify_between()
                        .child(Key::AgentTranscriptTool.get(ui_language()))
                        .child(copy),
                )
                .child(
                    button(
                        ("agent-spectrum", id as usize),
                        if inspection {
                            Key::VisualizerSpectrogram
                        } else {
                            Key::ToolbarSpectrum
                        }
                        .get(ui_language()),
                    )
                    .on_click(cx.listener(move |view, _, _, cx| {
                        let Some(ConversationContent::Tool { detail, .. }) = view
                            .transcript_for_action(&conversation, preview)
                            .and_then(|c| c.transcript.messages.iter().find(|m| m.id == id))
                            .map(|m| &m.content)
                        else {
                            return;
                        };
                        let source = if inspection {
                            Source::Inspection(detail.clone())
                        } else {
                            Source::Spectrum(detail.clone())
                        };
                        view.open_agent_file_preview(source, cx);
                    })),
                );
        }
        let files = match &message.content {
            ConversationContent::User { attachments, .. } => attachments.as_slice(),
            _ => &[],
        };
        let id = message.id;
        let expanded = if preview {
            &self.agent.preview_expanded
        } else {
            &self.agent.expanded_message
        };
        let mut failure = None;
        let (key, text, detail) = match &message.content {
            ConversationContent::User { text, .. } => {
                (Some(Key::AgentTranscriptYou), text.clone(), None)
            }
            ConversationContent::Assistant { text } => {
                (Some(Key::AgentTranscriptAgent), text.clone(), None)
            }
            ConversationContent::Error { text } => (
                Some(Key::AgentTranscriptError),
                crate::agent_errors::agent_error_text(text, ui_language(), false),
                None,
            ),
            ConversationContent::Status { text }
                if text == Key::AgentConversationInterrupted.get(auris_i18n::Language::English) =>
            {
                (
                    None,
                    Key::AgentConversationInterrupted
                        .get(ui_language())
                        .to_owned(),
                    None,
                )
            }
            ConversationContent::Status { text } => (None, text.clone(), None),
            ConversationContent::Reasoning { text } => (
                None,
                Key::AgentPhaseThinking.get(ui_language()).into(),
                Some(text.clone()),
            ),
            ConversationContent::Context { text } => (
                None,
                Key::AgentRestoredContext.get(ui_language()).into(),
                Some(text.clone()),
            ),
            ConversationContent::Tool {
                name,
                args,
                line,
                detail,
                ok,
            } => {
                use super::agent_transcript::{
                    failure_preview, tool_details, tool_mark, tool_title,
                };
                let title = tool_title(name, args);
                failure = failure_preview(*ok, line, detail).map(|reason| {
                    auris_i18n::messages::agent_interruption(&reason)
                        .map_or(reason, |key| key.get(ui_language()).to_owned())
                });
                let key = if failure.is_some() {
                    Key::AgentTranscriptError
                } else {
                    Key::AgentTranscriptTool
                };
                let text = if failure.is_some() {
                    format!("× {title}")
                } else {
                    let row = if *ok && !line.is_empty() {
                        super::agent_approval::score_tool_row(&title, args, ui_language())
                    } else {
                        None
                    };
                    let (label, summary) = row
                        .as_ref()
                        .map(|(name, body)| (name, body))
                        .unwrap_or((&title, line));
                    format!("{} {label} · {summary}", tool_mark(*ok, line))
                };
                let body = if expanded.contains(&id) {
                    tool_details(args, detail, *ok, line, ui_language())
                        .unwrap_or_else(|| line.clone())
                } else {
                    String::new()
                };
                (Some(key), text, Some(body))
            }
            ConversationContent::Choices { .. } => {
                unreachable!("choice cards use their own layout")
            }
        };
        let role = key.map(|key| key.get(ui_language())).unwrap_or_default();
        let label = if role.is_empty() {
            text.clone()
        } else {
            format!("{role} · {text}")
        };
        let row = (id as usize & 0x7f_ffff) + 16;
        let entry = div()
            .flex()
            .flex_col()
            .flex_shrink_0()
            .gap(px(4.))
            .p(px(8.))
            .bg(rgb(palette().surface))
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap(px(4.))
                    .child(
                        div()
                            .min_w_0()
                            .text_ellipsis()
                            .children(key.map(|key| key.get(ui_language()))),
                    )
                    .child(copy),
            )
            .when_some(
                match &message.content {
                    ConversationContent::Error { text } => {
                        crate::agent_errors::chatgpt_report(text)
                    }
                    _ => None,
                },
                |entry, report| {
                    entry.child(
                        button(
                            ("agent-copy-diagnostic", id as usize),
                            Key::ChatGptCopyDiagnostic.get(ui_language()),
                        )
                        .min_h(px(44.))
                        .h_auto()
                        .block()
                        .on_click(cx.listener(move |view, _, _, cx| {
                            view.agent.status =
                                Some(match crate::gpui_android::copy_private_text(&report) {
                                    Ok(()) => Key::CopiedToClipboard.get(ui_language()).into(),
                                    Err(error) => error,
                                });
                            cx.notify();
                        })),
                    )
                },
            );
        let entry = if let ConversationContent::Tool {
            name,
            args,
            detail,
            ok: true,
            ..
        } = &message.content
            && name == "edit_project"
            && args.contains("preview")
            && let Ok(cmd) = serde_json::from_str::<serde_json::Value>(args)
            && cmd["action"] == "preview"
            && let Ok(editor) = &self.editor
            && let Some(file) = self
                .agent
                .history
                .store()
                .and_then(|store| {
                    let path = super::agent_analysis::RenderedPreview::from_archive(
                        store,
                        conversation,
                        detail,
                    )?;
                    Some(Source::Archive {
                        store: store.clone(),
                        conversation: conversation.to_owned(),
                        path,
                    })
                })
                .or_else(|| {
                    Some(Source::Rendered(
                        super::agent_analysis::RenderedPreview::from_report(
                            editor.session().project_folder()?,
                            detail,
                        )?,
                    ))
                }) {
            entry.child(
                button(
                    ("agent-rendered-preview", id as usize),
                    Key::HistoryListen.get(ui_language()),
                )
                .on_click(
                    cx.listener(move |view, _, _, cx| {
                        view.open_agent_file_preview(file.clone(), cx)
                    }),
                ),
            )
        } else {
            entry
        };
        let entry = entry.children(
            self.agent
                .auditions
                .clips(conversation, id)
                .iter()
                .enumerate()
                .map(|(index, clip)| {
                    let clip = std::sync::Arc::clone(clip);
                    let label = super::agent_transcript::audition_label(&clip.label)
                        .unwrap_or(Key::HistoryListen);
                    button(
                        (
                            if index == 0 {
                                "agent-audition"
                            } else {
                                "agent-audition-after"
                            },
                            id as usize,
                        ),
                        label.get(ui_language()),
                    )
                    .on_click(cx.listener(move |view, _, _, cx| {
                        view.open_agent_file_preview(
                            Source::Audition(std::sync::Arc::clone(&clip)),
                            cx,
                        );
                    }))
                }),
        );
        match detail {
            Some(detail) => entry
                .when_some(access, |entry, frame| {
                    let visible = if expanded.contains(&id) {
                        detail.as_str()
                    } else {
                        failure.as_deref().unwrap_or_default()
                    };
                    if visible.is_empty() {
                        entry
                    } else {
                        frame.readable(entry, row, visible.to_owned())
                    }
                })
                .child(control(
                    access,
                    button(("agent-message-details", id as usize), "")
                        .w_full()
                        .min_h(px(44.))
                        .child(div().flex_1().min_w_0().text_ellipsis().child(text)),
                    (1 << 24) + row,
                    label,
                    expanded.contains(&id),
                    cx,
                    move |view, cx| {
                        let expanded = if preview {
                            &mut view.agent.preview_expanded
                        } else {
                            &mut view.agent.expanded_message
                        };
                        if let Some(index) = expanded.iter().position(|&open| open == id) {
                            expanded.remove(index);
                        } else {
                            expanded.push(id);
                        }
                        cx.notify();
                    },
                ))
                .children(failure.filter(|_| !expanded.contains(&id)).map(|reason| {
                    div()
                        .min_w_0()
                        .text_color(rgb(palette().danger))
                        .child(reason)
                }))
                .children((expanded.contains(&id)).then_some(detail)),
            None => entry
                .when_some(access, |entry, frame| frame.readable(entry, row, label))
                .child(match &message.content {
                    ConversationContent::Assistant { .. } => {
                        crate::agent_messages::assistant_message(
                            ("agent-message", id as usize),
                            text,
                            self.agent.busy && !preview && self.agent.reply.current == Some(id),
                        )
                    }
                    ConversationContent::User { .. } => {
                        crate::agent_messages::user_message(("agent-message", id as usize), text)
                    }
                    _ => div().child(text).into_any_element(),
                })
                .children((!files.is_empty()).then(|| {
                    div()
                        .flex()
                        .flex_col()
                        .gap(px(2.))
                        .child(Key::AgentAttachedFiles.get(ui_language()))
                        .children(files.iter().enumerate().map(|(index, path)| {
                            let name = file_name(path);
                            let Some(store) = self.agent.history.store().cloned() else {
                                return div().text_ellipsis().child(name).into_any_element();
                            };
                            let conversation = conversation.to_owned();
                            let path = path.clone();
                            control(
                                access,
                                button(
                                    crate::gpui::SharedString::from(format!(
                                        "agent-open-file-{id}-{index}"
                                    )),
                                    "",
                                )
                                .child(
                                    div().flex_1().min_w_0().text_ellipsis().child(name.clone()),
                                ),
                                (5 << 28) + (1 << 26) + (id as usize & 0xffff) * 1024 + index,
                                name,
                                false,
                                cx,
                                move |view, cx| {
                                    view.open_agent_file_preview(
                                        Source::Archive {
                                            store: store.clone(),
                                            conversation: conversation.clone(),
                                            path: path.clone(),
                                        },
                                        cx,
                                    );
                                },
                            )
                            .into_any_element()
                        }))
                })),
        }
    }

    fn render_agent_choices(
        &self,
        access: Option<&Frame>,
        id: u64,
        card: &ChoiceCard,
        picked: &[usize],
        preview: bool,
        cx: &Context<Self>,
    ) -> Div {
        let history = &self.agent.history;
        let conversation = history
            .active
            .as_ref()
            .map_or("", |active| &active.info.id)
            .to_owned();
        let open = !preview && history.choice_open(&conversation, id);
        let ready = open && self.agent.can_manage_queue();
        let multiple = card.multiple;
        self.choice_rows(
            access,
            id as usize,
            format!("agent-choice-{id}"),
            card,
            picked,
            open,
            ready,
            cx,
            move |view, option, cx| {
                let action = match option {
                    Some(option) if multiple => Operation::ToggleChoice {
                        message: id,
                        option,
                    },
                    _ => Operation::Enqueue(Submission::Choice {
                        message: id,
                        option,
                    }),
                };
                view.agent_choice_operation(&conversation, id, action, cx);
            },
        )
    }

    #[allow(clippy::too_many_arguments)]
    pub(crate) fn choice_rows(
        &self,
        access: Option<&Frame>,
        message: usize,
        id: String,
        card: &ChoiceCard,
        picked: &[usize],
        open: bool,
        ready: bool,
        cx: &Context<Self>,
        choose: impl Fn(&mut Self, Option<usize>, &mut Context<Self>) + Clone + 'static,
    ) -> Div {
        // Each card has at most eight answers. Reserve separate slots for
        // the question and submit button, independent of the selection state.
        let slot = (message & 0x1f_ffff) * 16;
        let action = (5 << 28) + (1 << 27) + slot;
        let mut view = div()
            .flex()
            .flex_col()
            .flex_shrink_0()
            .gap(px(6.))
            .p(px(8.))
            .bg(rgb(palette().surface))
            .child(
                div()
                    .font_weight(crate::gpui::FontWeight::SEMIBOLD)
                    .child(card.question.clone())
                    .when_some(access, |heading, frame| {
                        let label = if card.multiple {
                            format!(
                                "{} · {}",
                                card.question,
                                Key::ChoicesMultiple.get(ui_language())
                            )
                        } else {
                            card.question.clone()
                        };
                        frame.readable(heading, (1 << 26) + slot, label)
                    }),
            )
            .children(card.multiple.then(|| {
                div()
                    .text_size(crate::gpui::rems(12. / 16.))
                    .child(Key::ChoicesMultiple.get(ui_language()))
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
                    "{id}-option-{index}"
                )))
                .flex()
                .items_center()
                .gap(px(8.))
                .px(px(12.))
                .py(px(6.))
                .min_h(px(44.))
                .rounded(px(5.))
                .bg(rgb(if chosen {
                    palette().selected
                } else if ready {
                    palette().raised
                } else {
                    palette().surface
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
                        .children(option.detail.clone().map(|detail| {
                            div().text_size(crate::gpui::rems(12. / 16.)).child(detail)
                        })),
                );
            let choose = choose.clone();
            let label = match &option.detail {
                Some(detail) => format!("{} · {detail}", option.label),
                None => option.label.clone(),
            };
            view = view.child(if ready {
                control(
                    access,
                    row,
                    action + index,
                    label,
                    chosen,
                    cx,
                    move |view, cx| choose(view, Some(index), cx),
                )
            } else {
                row.when_some(access, |row, frame| {
                    frame.read_only(row, slot + index + 1, label, chosen)
                })
            });
        }
        if open && card.multiple {
            let enabled = ready && card.accepts(picked);
            let send = button(
                crate::gpui::SharedString::from(format!("{id}-send")),
                Key::ChoicesSend.get(ui_language()),
            )
            .bg(rgb(if enabled {
                palette().selected
            } else {
                palette().border
            }));
            view = view.child(div().flex().justify_end().child(if enabled {
                control(
                    access,
                    send,
                    action + 8,
                    format!(
                        "{} · {}",
                        Key::ChoicesSend.get(ui_language()),
                        card.question
                    ),
                    false,
                    cx,
                    move |view, cx| choose(view, None, cx),
                )
            } else {
                send
            }));
        }
        view
    }
}
fn conversation_title(info: &ConversationInfo) -> String {
    super::agent_transcript::conversation_title(info, ui_language())
}
