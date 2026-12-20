//! Touch controls for the conversation's unsent messages.

use crate::gpui::{Context, Div, SharedString, div, prelude::*, px, rgb};
use crate::gpui_roll::palette;
use crate::gpui_roll::ui_language;
use auris_i18n::Key;

use super::attachments::{Target, file_name};
use super::{Input, Operation, PianoRoll, button};

#[derive(Clone)]
struct QueueTarget {
    conversation: String,
    revision: u64,
    index: usize,
}

impl QueueTarget {
    fn matches(&self, view: &PianoRoll) -> bool {
        view.agent.can_compose()
            && view.agent.history.active.as_ref().is_some_and(|active| {
                active.info.id == self.conversation
                    && active.transcript.revision == self.revision
                    && self.index < active.transcript.queued.len()
            })
    }
}

impl PianoRoll {
    pub(super) fn render_agent_queue(
        &self,
        queue_height: crate::gpui::Pixels,
        cx: &Context<Self>,
    ) -> Option<Div> {
        let active = self.agent.history.active.as_ref()?;
        let messages = &active.transcript.queued;
        if messages.is_empty() {
            return None;
        }
        let paused = self.agent.queue_paused;
        let key = if paused {
            Key::AgentQueuePaused
        } else {
            Key::AgentQueued
        };
        let heading = key
            .get(ui_language())
            .replace("{count}", &messages.len().to_string());
        let enabled = self.agent.can_compose();
        let pause = if paused {
            Key::AgentQueueResume
        } else {
            Key::AgentQueuePause
        };
        let rows = messages.iter().enumerate().map(|(index, message)| {
            let target = QueueTarget {
                conversation: active.info.id.clone(),
                revision: active.transcript.revision,
                index,
            };
            let selection = crate::queued_selection::Context::read(message).window;
            let mut actions = div().flex().flex_wrap().gap(px(4.));
            if enabled
                && self
                    .agent
                    .validate_attachments(&message.attachments)
                    .is_ok()
                && message
                    .attachments
                    .iter()
                    .all(|path| self.agent.history.attachment_authorized(path))
            {
                let send = target.clone();
                actions = actions.child(
                    button(
                        ("agent-queued-send-now", index),
                        Key::AgentSendNow.get(ui_language()),
                    )
                    .on_click(cx.listener(move |view, _, _, cx| {
                        if send.matches(view) {
                            view.agent_queue_operation(Operation::PrioritizeQueued(send.index), cx);
                        }
                    })),
                );
            }
            if enabled {
                let attach = target.clone();
                let label = if selection.is_some() {
                    Key::AgentReplaceSelection
                } else {
                    Key::AgentAttachSelection
                };
                actions = actions.child(
                    button(("agent-queued-selection", index), label.get(ui_language())).on_click(
                        cx.listener(move |view, _, _, cx| {
                            if attach.matches(view)
                                && let Some(snapshot) = view.capture_agent_selection()
                            {
                                view.agent_queue_operation(
                                    Operation::SetQueuedSelection {
                                        index: attach.index,
                                        selection: Some(snapshot),
                                    },
                                    cx,
                                );
                            }
                        }),
                    ),
                );
                if selection.is_some() {
                    let detach = target.clone();
                    actions = actions.child(
                        button(
                            ("agent-queued-detach", index),
                            Key::AgentRemoveSelection.get(ui_language()),
                        )
                        .on_click(cx.listener(move |view, _, _, cx| {
                            if detach.matches(view) {
                                view.agent_queue_operation(
                                    Operation::SetQueuedSelection {
                                        index: detach.index,
                                        selection: None,
                                    },
                                    cx,
                                );
                            }
                        })),
                    );
                }
                let edit = target.clone();
                actions = actions
                    .child(
                        button(
                            ("agent-queued-edit", index),
                            Key::AgentQueueEditShort.get(ui_language()),
                        )
                        .on_click(cx.listener(move |view, _, _, cx| {
                            if edit.matches(view) {
                                view.agent_input(Input::EditQueued(edit.index), cx);
                            }
                        })),
                    )
                    .child(
                        button(
                            ("agent-queued-remove", index),
                            Key::MenuDelete.get(ui_language()),
                        )
                        .on_click(cx.listener(move |view, _, _, cx| {
                            if target.matches(view) {
                                view.agent_queue_operation(
                                    Operation::RemoveQueued(target.index),
                                    cx,
                                );
                            }
                        })),
                    );
            }
            let references = message.attachments.iter().enumerate().map(|(slot, path)| {
                let name = file_name(path);
                let can_reattach =
                    enabled && (paused || !self.agent.history.attachment_authorized(path));
                let target = QueueTarget {
                    conversation: active.info.id.clone(),
                    revision: active.transcript.revision,
                    index,
                };
                let remove = target.clone();
                let reattach = can_reattach.then(|| {
                    button(
                        (
                            "agent-queued-reattach",
                            index * auris_agent::ATTACHMENT_COUNT_LIMIT + slot,
                        ),
                        Key::AgentReattachReference
                            .get(ui_language())
                            .replace("{name}", &name),
                    )
                    .block()
                    .whitespace_normal()
                    .h_auto()
                    .min_h(px(36.))
                    .py(px(4.))
                    .on_click(cx.listener(move |view, _, _, cx| {
                        if target.matches(view) {
                            view.pick_agent_attachment(
                                Target::Queued {
                                    index: target.index,
                                    slot,
                                },
                                cx,
                            );
                        }
                    }))
                    .into_any_element()
                });
                super::queued_file_row(
                    index,
                    slot,
                    path,
                    reattach,
                    enabled
                        && crate::queued_selection::can_detach(
                            &message.text,
                            message.attachments.len(),
                        ),
                    cx,
                    move |view, cx| {
                        if remove.matches(view) {
                            view.agent_queue_operation(
                                Operation::DetachFile {
                                    index: remove.index,
                                    slot,
                                },
                                cx,
                            );
                        }
                    },
                )
            });
            let attachments = message.attachments.len();
            let preview = message.text.lines().next().unwrap_or_default();
            div()
                .flex()
                .flex_col()
                .flex_shrink_0()
                .gap(px(4.))
                .p(px(6.))
                .bg(rgb(palette().surface))
                .child(div().text_ellipsis().child(SharedString::from(preview)))
                .children(selection.as_ref().map(super::selection_label))
                .children((attachments > 0).then(|| {
                    Key::AgentQueuedAttachments
                        .get(ui_language())
                        .replace("{count}", &attachments.to_string())
                }))
                .children(self.agent.attachment_audio_hint(&message.attachments))
                .children(references)
                .children(enabled.then_some(actions))
        });
        Some(
            div()
                .flex()
                .flex_col()
                .flex_shrink_0()
                .gap(px(4.))
                .child(
                    div()
                        .flex()
                        .flex_wrap()
                        .items_center()
                        .gap(px(8.))
                        .child(heading)
                        .children(enabled.then(|| {
                            button("agent-queue-pause", pause.get(ui_language())).on_click(
                                cx.listener(|view, _, _, cx| {
                                    if view.agent.can_compose() {
                                        view.agent.queue_paused = !view.agent.queue_paused;
                                        view.agent.status = None;
                                        view.watch_agent_if_needed(cx);
                                        cx.notify();
                                    }
                                }),
                            )
                        })),
                )
                .child(
                    div()
                        .id("agent-queue-list")
                        .flex()
                        .flex_col()
                        .max_h(queue_height)
                        .overflow_y_scroll()
                        .gap(px(4.))
                        .children(rows),
                ),
        )
    }
}
