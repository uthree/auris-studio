//! A waiting brief stays bound to its conversation and approved model destination.
use super::*;
use crate::gpui_roll::palette;
use auris_agent::workshop::QueuedBrief;
use std::collections::VecDeque;

#[derive(Default)]
pub(super) struct Queue {
    items: VecDeque<QueuedBrief>,
    pub(super) paused: bool,
    receipt: Option<mpsc::Receiver<bool>>,
    target: Option<Destination>,
    revision: u64,
}

impl State {
    pub(super) fn check_draft_songs(
        &self,
        doc: &Document,
        extra: Option<&PathBuf>,
    ) -> Result<(), String> {
        crate::attachment_feedback::song_capacity(
            doc.inputs.len(),
            self.queues
                .get(&doc.thread_id)
                .into_iter()
                .flat_map(|q| q.items.iter())
                .flat_map(|brief| &brief.attachments),
            doc.draft_attachments.iter().chain(extra),
            ui_language(),
        )
    }

    pub(super) fn should_queue(&self) -> bool {
        self.snapshot.as_ref().is_some_and(|s| {
            s.planning
                || !s.progress.is_empty()
                || self
                    .queues
                    .get(&s.document.thread_id)
                    .is_some_and(|q| !q.items.is_empty())
        })
    }

    pub(super) fn submit_label(&self) -> &'static str {
        t(if self.should_queue() {
            Key::AgentQueue
        } else {
            Key::WorkshopSend
        })
    }
}

#[derive(Clone, Copy)]
enum Action {
    Pause,
    First(usize),
    Edit(usize),
    Remove(usize),
    DetachFile(usize, usize),
}

impl PianoRoll {
    pub(super) fn queue_workshop_text(&mut self, thread: &str, text: &str) -> Result<(), String> {
        let (prefs, attachments) = self.workshop_submission(thread)?;
        let target = Destination::from(&prefs);
        let state = &mut self.workshop;
        if state
            .queues
            .get(thread)
            .and_then(|q| q.target.as_ref())
            .is_some_and(|old| old != &target)
        {
            return Err(t(Key::MobileDestinationChanged).into());
        }
        state.send(Ok(Command::ThreadDraft(
            thread.into(),
            String::new(),
            vec![],
        )));
        if let Some(error) = &state.error {
            return Err(error.clone());
        }
        let queue = state.queues.entry(thread.into()).or_default();
        queue.target = Some(target);
        queue.items.push_back(QueuedBrief {
            text: text.into(),
            attachments,
        });
        queue.revision += 1;
        Ok(())
    }

    pub(super) fn poll_workshop_queue(&mut self, cx: &mut Context<Self>) {
        let state = &mut self.workshop;
        if state.queues.is_empty() {
            return;
        }
        let Some(s) = &state.snapshot else { return };
        state.queues.retain(|thread, q| {
            if let Some(receipt) = &q.receipt {
                match receipt.try_recv() {
                    Err(mpsc::TryRecvError::Empty) => return true,
                    Ok(true) => {
                        q.items.pop_front();
                    }
                    _ => q.paused = true,
                }
                q.receipt = None;
                q.revision += 1;
                cx.notify();
            }
            !q.items.is_empty() && s.threads.iter().any(|info| &info.id == thread)
        });
        if !state.open
            || state.transfer.is_some()
            || state.pending()
            || state.show_connection
            || state.choosing_model
        {
            return;
        }
        let Some((thread, q)) = state.queues.iter().find(|(thread, q)| {
            !q.paused
                && q.receipt.is_none()
                && !s.working.contains(*thread)
                && s.threads
                    .iter()
                    .any(|info| &info.id == *thread && !info.archived)
        }) else {
            return;
        };
        let thread = thread.clone();
        let active = thread == s.document.thread_id;
        let Some(brief) = q.items.front().cloned() else {
            return;
        };
        let target = q.target.clone();
        let checked = self
            .check_workshop_files(&thread, &brief.attachments)
            .and_then(|(prefs, _)| {
                let dest = Destination::from(&prefs);
                if Some(&dest) != target.as_ref()
                    || (!active && !self.workshop.history.authorized(&thread, &dest))
                {
                    return Err(t(Key::MobileDestinationChanged).into());
                }
                Ok(prefs)
            });
        let state = &mut self.workshop;
        let Some(q) = state.queues.get_mut(&thread) else {
            return;
        };
        match checked {
            Err(error) => {
                q.paused = true;
                if active {
                    state.error = Some(error);
                }
            }
            Ok(prefs) => {
                let (tx, rx) = mpsc::channel();
                q.receipt = Some(rx);
                let command = Command::QueuedTo(thread, brief, Box::new(prefs), tx);
                if active {
                    self.request_model(Ok(command));
                } else {
                    state.send_generation(self.agent.workshop_route(command));
                }
            }
        }
        cx.notify();
    }

    fn workshop_queue_action(
        &mut self,
        thread: &str,
        revision: u64,
        action: Action,
        cx: &mut Context<Self>,
    ) {
        let state = &self.workshop;
        if !state.open || state.pending() || state.transfer.is_some() {
            return;
        }
        let Some(s) = &state.snapshot else { return };
        if s.document.thread_id != thread {
            return;
        }
        let Some(q) = state.queues.get(thread) else {
            return;
        };
        if q.receipt.is_some() || q.revision != revision {
            return;
        }
        if let Action::First(index) = action {
            let Some(item) = q.items.get(index) else {
                return;
            };
            if let Err(error) = self.check_workshop_files(thread, &item.attachments) {
                self.workshop.error = Some(error);
                cx.notify();
                return;
            }
        }
        let busy = s.planning || !s.progress.is_empty();
        let draft_empty = s.document.draft.is_empty() && s.document.draft_attachments.is_empty();
        let state = &mut self.workshop;
        let Some(q) = state.queues.get_mut(thread) else {
            return;
        };
        q.revision += 1;
        match action {
            Action::Pause if !q.paused => q.paused = true,
            Action::Pause | Action::First(_) => {
                let Ok(prefs) = self.agent.workshop_preferences() else {
                    return;
                };
                q.target = Some(Destination::from(&prefs));
                q.paused = false;
                if let Action::First(index) = action
                    && QueuedBrief::prioritize(&mut q.items, index)
                    && busy
                {
                    state.send(Ok(Command::Stop(None)));
                }
            }
            Action::DetachFile(index, slot) => {
                if let Some(item) = q.items.get_mut(index) {
                    crate::queued_selection::detach(&item.text, &mut item.attachments, slot);
                }
            }
            Action::Remove(index) => {
                q.items.remove(index);
            }
            Action::Edit(index) => {
                if !draft_empty {
                    return;
                }
                let Some(item) = q.items.get(index).cloned() else {
                    return;
                };
                state.send(Ok(Command::ThreadDraft(
                    thread.into(),
                    item.text,
                    item.attachments,
                )));
                if state.error.is_none()
                    && let Some(q) = state.queues.get_mut(thread)
                {
                    q.items.remove(index);
                }
            }
        }
        cx.notify();
    }

    pub(super) fn workshop_queue_view(
        &self,
        height: crate::gpui::Pixels,
        cx: &Context<Self>,
    ) -> Option<Stateful<Div>> {
        let state = &self.workshop;
        let doc = &state.snapshot.as_ref()?.document;
        let q = state.queues.get(&doc.thread_id)?;
        if q.items.is_empty() {
            return None;
        }
        let revision = q.revision;
        let action = |id: &'static str, index: usize, key: Key, action: Action| {
            let thread = doc.thread_id.clone();
            button((id, index), t(key)).on_click(cx.listener(move |view, _, _, cx| {
                view.workshop_queue_action(&thread, revision, action, cx)
            }))
        };
        let enabled = !state.pending() && q.receipt.is_none();
        let heading = t(if q.paused {
            Key::AgentQueuePaused
        } else {
            Key::AgentQueued
        })
        .replace("{count}", &q.items.len().to_string());
        Some(
            div()
                .id("workshop-queue")
                .flex()
                .flex_col()
                .max_h(height)
                .flex_shrink_0()
                .overflow_y_scroll()
                .gap(px(5.))
                .child(
                    div()
                        .flex()
                        .flex_wrap()
                        .items_center()
                        .gap(px(6.))
                        .flex_shrink_0()
                        .child(heading)
                        .children(enabled.then(|| {
                            action(
                                "workshop-pause",
                                0,
                                if q.paused {
                                    Key::AgentQueueResume
                                } else {
                                    Key::AgentQueuePause
                                },
                                Action::Pause,
                            )
                        })),
                )
                .children(q.items.iter().enumerate().map(|(i, item)| {
                    div()
                        .flex()
                        .flex_col()
                        .gap(px(4.))
                        .p(px(6.))
                        .rounded(px(10.))
                        .bg(rgb(palette().raised))
                        .flex_shrink_0()
                        .child(item.text.clone())
                        .children((!item.attachments.is_empty()).then(|| {
                            t(Key::AgentQueuedAttachments)
                                .replace("{count}", &item.attachments.len().to_string())
                        }))
                        .children(self.agent.attachment_audio_hint(&item.attachments))
                        .children(item.attachments.iter().enumerate().map(|(slot, path)| {
                            let thread = doc.thread_id.clone();
                            crate::gpui_agent::queued_file_row(
                                i,
                                slot,
                                path,
                                None,
                                enabled
                                    && crate::queued_selection::can_detach(
                                        &item.text,
                                        item.attachments.len(),
                                    ),
                                cx,
                                move |view, cx| {
                                    view.workshop_queue_action(
                                        &thread,
                                        revision,
                                        Action::DetachFile(i, slot),
                                        cx,
                                    )
                                },
                            )
                        }))
                        .children(enabled.then(|| {
                            div()
                                .flex()
                                .flex_wrap()
                                .gap(px(4.))
                                .child(action(
                                    "workshop-first",
                                    i,
                                    Key::AgentSendNow,
                                    Action::First(i),
                                ))
                                .children(
                                    (doc.draft.is_empty() && doc.draft_attachments.is_empty())
                                        .then(|| {
                                            action(
                                                "workshop-edit",
                                                i,
                                                Key::AgentQueueEditShort,
                                                Action::Edit(i),
                                            )
                                        }),
                                )
                                .child(action(
                                    "workshop-remove",
                                    i,
                                    Key::AgentQueueRemove,
                                    Action::Remove(i),
                                ))
                        }))
                })),
        )
    }
}
