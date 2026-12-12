//! Touch layout for the desktop Workshop worker.
use super::{
    PianoRoll, button,
    workshop_ui::{CandidateAction, stage_key, thread_title},
};
use crate::gpui::{Context, Div, Stateful, Task, div, prelude::*, px, rgb};
use auris_agent::workshop::{Command, Snapshot, Workshop};
use auris_i18n::{Key, Language};
use std::time::Duration;

fn t(key: Key) -> &'static str {
    key.get(Language::English)
}

#[derive(Default)]
pub(super) struct State {
    pub(super) open: bool,
    worker: Option<Workshop>,
    snapshot: Option<Snapshot>,
    watcher: Option<Task<()>>,
    error: Option<String>,
    listening: Option<auris_session::OutputPreviewStatus>,
    preparing: Option<Task<()>>,
}

impl State {
    fn send(&mut self, result: Result<Command, String>) {
        self.error = result
            .and_then(|cmd| {
                if self.worker.as_ref().is_some_and(|worker| worker.send(cmd)) {
                    Ok(())
                } else {
                    Err(t(Key::WorkshopThreadUnavailable).into())
                }
            })
            .err();
    }
    fn pending(&self) -> bool {
        self.snapshot
            .as_ref()
            .is_none_or(|s| self.worker.as_ref().is_none_or(|w| s.handled < w.sent()))
    }
}

pub(crate) fn workshop_button(cx: &Context<PianoRoll>) -> Stateful<Div> {
    button("open-workshop", t(Key::WorkshopTitle)).on_click(cx.listener(|view, _, _, cx| {
        view.close_agent_file_preview();
        let state = &mut view.workshop;
        state.open = true;
        if state.worker.is_none() {
            match view
                .agent
                .workshop_store()
                .and_then(|store| Workshop::start(store, Default::default()))
            {
                Ok(worker) => {
                    state.worker = Some(worker);
                    state.error = None;
                }
                Err(e) => state.error = Some(e),
            }
        }
        if state.worker.is_some() && state.watcher.is_none() {
            let executor = cx.background_executor().clone();
            state.watcher = Some(cx.spawn(async move |view, cx| {
                loop {
                    executor.timer(Duration::from_millis(125)).await;
                    if view
                        .update(cx, |view, cx| {
                            let state = &mut view.workshop;
                            if state
                                .listening
                                .as_ref()
                                .is_some_and(|status| !status.is_playing())
                            {
                                state.listening = None;
                                cx.notify();
                            }
                            if let Some(snapshot) = state.worker.as_ref().and_then(Workshop::poll) {
                                state.snapshot = Some(snapshot);
                                if state.open {
                                    cx.notify();
                                }
                            }
                        })
                        .is_err()
                    {
                        break;
                    }
                }
            }));
        }
        cx.notify();
    }))
}

impl PianoRoll {
    fn stop_workshop_audio(&mut self) {
        self.workshop.preparing = None;
        if self.workshop.listening.take().is_some()
            && let Ok(editor) = &mut self.editor
        {
            editor.mixer_session().stop_output_preview();
        }
    }
    pub(super) fn close_workshop(&mut self) {
        self.stop_workshop_audio();
        self.workshop.open = false;
        // Keep draining snapshots while a composition runs behind another panel.
    }
    pub(super) fn render_workshop(&self, cx: &Context<Self>) -> Div {
        let state = &self.workshop;
        let row = || div().flex().flex_wrap().gap(px(6.)).flex_shrink_0();
        let mut header = row()
            .child(
                button("exit-workshop", "Back").on_click(cx.listener(|view, _, _, cx| {
                    view.close_workshop();
                    cx.notify();
                })),
            )
            .child(t(Key::WorkshopTitle));
        let frame = div().flex().flex_col().flex_1().min_h_0().gap(px(6.));
        if let Some(error) = &state.error {
            header = header.child(div().w_full().child(error.clone()));
        }
        let Some(s) = &state.snapshot else {
            return frame.child(header);
        };
        if let Some(error) = &s.error {
            header = header.child(div().w_full().child(error.clone()));
        }
        let doc = &s.document;
        let pending = state.pending();
        if !pending {
            header = header.child(button("workshop-new", t(Key::WorkshopNewThread)).on_click(
                cx.listener(|v, _, _, cx| {
                    v.stop_workshop_audio();
                    v.workshop.send(Ok(Command::NewThread));
                    cx.notify();
                }),
            ));
            if s.planning {
                header = header.child(button("workshop-stop", t(Key::WorkshopCancel)).on_click(
                    cx.listener(|v, _, _, cx| {
                        v.workshop.send(Ok(Command::Stop(None)));
                        cx.notify();
                    }),
                ));
            } else {
                let thread = doc.thread_id.clone();
                header = header.child(button("workshop-send", t(Key::WorkshopSend)).on_click(
                    cx.listener(move |v, _, _, cx| {
                        let thread = thread.clone();
                        let draft = v
                            .workshop
                            .snapshot
                            .as_ref()
                            .map(|s| s.document.draft.clone())
                            .unwrap_or_default();
                        v.request_text_with_mode(
                            t(Key::WorkshopSend),
                            &draft,
                            true,
                            move |v, text, cx| {
                                if !v.workshop.open
                                    || text.trim().is_empty()
                                    || v.workshop.pending()
                                    || v.workshop
                                        .snapshot
                                        .as_ref()
                                        .is_none_or(|s| s.document.thread_id != thread)
                                {
                                    return;
                                }
                                v.workshop.send(v.agent.workshop_preferences().map(|p| {
                                    Command::SendTo(thread, text.into(), Box::new(p), vec![])
                                }));
                                cx.notify();
                            },
                            cx,
                        );
                    }),
                ));
            }
        }
        if state.listening.is_some() || state.preparing.is_some() {
            header = header.child(button("stop-workshop-audio", t(Key::AgentStop)).on_click(
                cx.listener(|v, _, _, cx| {
                    v.stop_workshop_audio();
                    cx.notify();
                }),
            ));
        }
        let mut body = div()
            .id("workshop-scroll")
            .flex()
            .flex_col()
            .flex_1()
            .min_h_0()
            .overflow_y_scroll()
            .gap(px(7.))
            .child(t(Key::WorkshopThreads));
        for (i, thread) in s.threads.iter().enumerate() {
            let id = thread.id.clone();
            let title = thread_title(thread, t(Key::WorkshopUntitledThread));
            let active = id == doc.thread_id;
            let mut item = button(("workshop-thread", i), title);
            if active {
                item = item.bg(rgb(0x23645f));
            } else if !pending {
                item = item.on_click(cx.listener(move |v, _, _, cx| {
                    v.stop_workshop_audio();
                    v.workshop.send(Ok(Command::OpenThread(id.clone())));
                    cx.notify();
                }));
            }
            let mut line = row().child(item);
            if thread.archived {
                line = line.child(t(Key::WorkshopArchivedThreads));
            }
            if s.working.contains(&thread.id) {
                line = line.child(t(Key::WorkshopThreadWorking));
            }
            body = body.child(line);
        }
        for message in &doc.messages {
            body = body.child(
                div()
                    .flex_shrink_0()
                    .p(px(6.))
                    .bg(rgb(if message.user { 0x243e45 } else { 0x29354a }))
                    .child(message.text.clone()),
            );
        }
        for (round, candidate) in doc
            .rounds
            .iter()
            .enumerate()
            .rev()
            .flat_map(|(index, r)| r.candidates.iter().map(move |c| (index, c)))
        {
            let id = candidate.id;
            let action = CandidateAction::new(s, candidate);
            let mut card = div()
                .flex()
                .flex_col()
                .gap(px(5.))
                .flex_shrink_0()
                .p(px(7.))
                .bg(rgb(0x29354a))
                .child(format!(
                    "{} · {}",
                    doc.candidate_label(id).unwrap_or_default(),
                    candidate.direction.title
                ))
                .child(candidate.direction.description.clone());
            let running = s.progress.contains_key(&id);
            if let Some(stage) = s.progress.get(&id) {
                card = card.child(
                    s.status_line(id)
                        .unwrap_or_else(|| t(stage_key(stage)))
                        .to_owned(),
                );
            } else if let Some(error) = &candidate.error {
                card = card.child(error.clone());
            }
            let mut buttons = row();
            if candidate.ready && !pending && !s.candidates.contains_key(&id) {
                buttons = buttons.child(
                    button(("load-workshop", id as usize), "Load audio").on_click(cx.listener(
                        move |v, _, _, cx| {
                            v.workshop.send(Ok(Command::View(round)));
                            cx.notify();
                        },
                    )),
                );
            }
            if let Some(err) = s.preview_errors.get(&id) {
                card = card.child(err.clone());
            }
            if !pending && action.enabled {
                buttons = buttons.child(
                    button(("workshop-action", id as usize), t(action.key())).on_click(
                        cx.listener(move |v, _, _, cx| {
                            let prefs = if running {
                                Ok(Default::default())
                            } else {
                                v.agent.workshop_preferences()
                            };
                            v.workshop.send(prefs.map(|p| action.command(p)));
                            cx.notify();
                        }),
                    ),
                );
            }
            if let Some(audio) = s
                .candidates
                .get(&id)
                .map(|c| c.audio.clone())
                .or_else(|| s.previews.get(&id).map(|p| p.audio.clone()))
            {
                buttons = buttons.child(
                    button(("workshop-play", id as usize), t(Key::HistoryListen)).on_click(
                        cx.listener(move |v, _, _, cx| {
                            v.stop_workshop_audio();
                            let Ok(editor) = &v.editor else { return };
                            let rate = editor.session().sample_rate();
                            let audio = audio.clone();
                            v.workshop.error = None;
                            // Closing the panel or switching threads cancels delivery of a late conversion.
                            v.workshop.preparing = Some(cx.spawn(async move |view, cx| {
                                let prepared = cx
                                    .background_executor()
                                    .spawn(async move {
                                        auris_session::prepare_output_preview(&audio, rate)
                                            .map_err(|e| e.to_string())
                                    })
                                    .await;
                                let _ = view.update(cx, |v, cx| {
                                    if let Some(job) = v.workshop.preparing.take() {
                                        job.detach();
                                    }
                                    if let Ok(editor) = &mut v.editor {
                                        match prepared.and_then(|buffer| {
                                            editor
                                                .audition_reference(buffer, Default::default())
                                                .map_err(|e| e.to_string())
                                        }) {
                                            Ok(status) => v.workshop.listening = Some(status),
                                            Err(e) => v.workshop.error = Some(e),
                                        }
                                    }
                                    cx.notify();
                                });
                            }));
                            cx.notify();
                        }),
                    ),
                );
            }
            if candidate.ready
                && !pending
                && !running
                && let Some(song) = s.candidates.get(&id).cloned()
            {
                buttons = buttons.child(
                    button(("workshop-use", id as usize), "Adopt · replaces score").on_click(
                        cx.listener(move |v, _, _, cx| {
                            v.stop_workshop_audio();
                            let result = v.agent.can_leave_project().and_then(|_| {
                                let editor = v
                                    .editor
                                    .as_mut()
                                    .map_err(|_| "Open a project first".to_string())?;
                                editor.adopt_workshop(&song).map_err(|e| e.to_string())
                            });
                            match result {
                                Ok(()) => {
                                    v.reset_score_views();
                                    v.close_workshop();
                                    v.show_panel(super::Panel::Roll, cx);
                                }
                                Err(e) => v.workshop.error = Some(e),
                            }
                            cx.notify();
                        }),
                    ),
                );
            }
            body = body.child(card.child(buttons));
        }
        frame.child(header).child(body)
    }
}
