//! Touch layout for the desktop Workshop worker.
use super::preview_player::PlayerState;
use super::workshop_ui::{CandidateField, CandidateProject, candidate_header};
use super::workshop_ui::{attachment_label, attachment_row};
use super::{
    PianoRoll, button,
    workshop_ui::{
        CandidateAction, CandidateBadge, candidate_badges, impressions_key, rating_row, stage_key,
        thread_title, visible_threads,
    },
};
use crate::gpui::{Context, Div, Stateful, Task, div, prelude::*, px, rgb};
use crate::gpui_agent::attachment_preview::audio_slider;
use crate::gpui_roll::ui_language;
use auris_agent::workshop::{Command, Snapshot, Workshop};
use auris_i18n::Key;
use auris_session::workshop::Document;
use std::{
    path::PathBuf,
    sync::{Arc, mpsc},
    time::Duration,
};

use crate::workshop_files::{Destination, HistoryAccess};

struct Transfer {
    thread: String,
    target: Destination,
    command: Command,
    revision: (usize, u64, Option<u64>),
}

struct Picking {
    thread: String,
    directory: Arc<tempfile::TempDir>,
    result: mpsc::Receiver<crate::gpui_document_picker::PickResult>,
}

#[derive(Default)]
struct References {
    picking: Option<Picking>,
    copying: Option<Task<()>>,
    approved: crate::workshop_files::Approvals,
}

fn t(key: Key) -> &'static str {
    key.get(ui_language())
}

#[derive(Default)]
pub(super) struct State {
    pub(super) open: bool,
    references: References,
    history: HistoryAccess,
    transfer: Option<Transfer>,
    saved: Option<String>,
    saving: bool,
    opening: Option<Task<()>>,
    copied: Option<(String, u64, CandidateField, Task<()>)>,
    expanded_tools: std::collections::BTreeSet<(String, u64)>,
    archived: bool,
    menu: Option<String>,
    deleting: Option<String>,
    worker: Option<Workshop>,
    snapshot: Option<Snapshot>,
    watcher: Option<Task<()>>,
    error: Option<String>,
    players: std::collections::BTreeMap<u64, PlayerState>,
    listening: Option<u64>,
    preparing: Option<(u64, Task<()>)>,
}

impl State {
    fn send(&mut self, result: Result<Command, String>) {
        self.menu = None;
        self.deleting = None;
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
        self.references.picking.is_some()
            || self.references.copying.is_some()
            || self.saving
            || self.opening.is_some()
            || self
                .snapshot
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
            let mut clock = std::time::Instant::now();
            state.watcher = Some(cx.spawn(async move |view, cx| {
                loop {
                    executor.timer(Duration::from_millis(125)).await;
                    if view
                        .update(cx, |view, cx| {
                            view.poll_workshop_picker(cx);
                            let state = &mut view.workshop;
                            if let Some(id) = state.listening
                                && let Some(player) = state.players.get_mut(&id)
                            {
                                if !player.active() {
                                    player.reset_audio();
                                    state.listening = None;
                                    cx.notify();
                                } else if player.playing() && state.open {
                                    cx.notify();
                                }
                            }
                            if let Some(snapshot) = state.worker.as_ref().and_then(Workshop::poll) {
                                if state.snapshot.as_ref().is_some_and(|previous| {
                                    previous.document.thread_id != snapshot.document.thread_id
                                }) {
                                    state.preparing = None;
                                    state.listening = None;
                                    state.players.clear();
                                }
                                state.snapshot = Some(snapshot);
                                if state.open {
                                    cx.notify();
                                }
                            } else if state.open
                                && clock.elapsed() >= Duration::from_secs(1)
                                && state
                                    .snapshot
                                    .as_ref()
                                    .is_some_and(|s| !s.running_since.is_empty())
                            {
                                clock = std::time::Instant::now();
                                cx.notify();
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
        if let Some(id) = self.workshop.listening.take()
            && let Some(player) = self.workshop.players.get_mut(&id)
        {
            player.reset_audio();
        }
    }

    fn toggle_workshop_audio(
        &mut self,
        id: u64,
        audio: Arc<auris_session::prelude::AudioBuffer>,
        cx: &mut Context<Self>,
    ) {
        if self
            .workshop
            .players
            .get(&id)
            .is_some_and(PlayerState::toggle_pause)
        {
            cx.notify();
            return;
        }
        if self.workshop.preparing.is_some() {
            return;
        }
        if let Some(previous) = self.workshop.listening.take()
            && let Some(player) = self.workshop.players.get_mut(&previous)
        {
            player.stop();
        }
        self.close_agent_file_preview();
        let Ok(editor) = &self.editor else { return };
        let rate = editor.session().sample_rate();
        let duration = audio.duration_seconds();
        self.workshop.error = None;
        let task = cx.spawn(async move |view, cx| {
            let prepared = cx
                .background_executor()
                .spawn(async move {
                    auris_session::prepare_output_preview(&audio, rate).map_err(|e| e.to_string())
                })
                .await;
            let _ = view.update(cx, |v, cx| {
                let Some((_, job)) = v.workshop.preparing.take() else {
                    return;
                };
                job.detach();
                if let Ok(editor) = &mut v.editor {
                    let player = v.workshop.players.entry(id).or_default();
                    match prepared.and_then(|buffer| {
                        editor
                            .audition_reference(buffer, player.options(duration))
                            .map_err(|e| e.to_string())
                    }) {
                        Ok(status) => {
                            player.start(status);
                            v.workshop.listening = Some(id);
                        }
                        Err(e) => v.workshop.error = Some(e),
                    }
                }
                cx.notify();
            });
        });
        self.workshop.preparing = Some((id, task));
        cx.notify();
    }

    fn workshop_player(
        &self,
        id: u64,
        audio: Arc<auris_session::prelude::AudioBuffer>,
        cx: &Context<Self>,
    ) -> Div {
        let empty = PlayerState::default();
        let player = self.workshop.players.get(&id).unwrap_or(&empty);
        let display = player.display(audio.duration_seconds(), None);
        let duration = display.duration;
        let key = if self
            .workshop
            .preparing
            .as_ref()
            .is_some_and(|(target, _)| *target == id)
        {
            Key::AttachmentPreviewLoading
        } else if player.playing() {
            Key::PreviewPause
        } else {
            Key::PreviewPlay
        };
        let mute = if display.muted {
            Key::PreviewUnmute
        } else {
            Key::PreviewMute
        };
        div()
            .flex()
            .flex_col()
            .gap(px(5.))
            .flex_shrink_0()
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .gap(px(6.))
                    .child(
                        button(("workshop-play", id as usize), t(key))
                            .block()
                            .flex_1()
                            .min_w_0()
                            .h_auto()
                            .min_h(px(44.))
                            .text_sm()
                            .py_2()
                            .when(self.workshop.preparing.is_some(), |b| b.opacity(0.55))
                            .on_click(cx.listener(move |v, _, _, cx| {
                                v.toggle_workshop_audio(id, audio.clone(), cx)
                            })),
                    )
                    .child(
                        button(("workshop-mute", id as usize), t(mute))
                            .block()
                            .flex_1()
                            .min_w_0()
                            .h_auto()
                            .min_h(px(44.))
                            .text_sm()
                            .py_2()
                            .on_click(cx.listener(move |v, _, _, cx| {
                                v.workshop.players.entry(id).or_default().toggle_mute();
                                cx.notify();
                            })),
                    ),
            )
            .child(audio_slider(
                ("workshop-seek", id as usize),
                display.fraction(),
                format!(
                    "{} · {} / {}",
                    t(Key::PreviewSeek),
                    display.elapsed,
                    display.total
                ),
                cx,
                move |v, fraction| {
                    v.workshop
                        .players
                        .entry(id)
                        .or_default()
                        .seek(f64::from(fraction) * duration)
                },
            ))
            .child(audio_slider(
                ("workshop-volume", id as usize),
                display.volume,
                format!("{} · {:.0}%", t(Key::PreviewVolume), 100. * display.volume),
                cx,
                move |v, volume| v.workshop.players.entry(id).or_default().set_volume(volume),
            ))
    }

    fn request_model(&mut self, result: Result<Command, String>) {
        if self.workshop.transfer.is_some() || self.workshop.pending() {
            return;
        }
        let command = match result {
            Ok(c) => c,
            Err(e) => {
                self.workshop.error = Some(e);
                return;
            }
        };
        let prefs = match &command {
            Command::SendTo(_, _, p, _)
            | Command::Select(_, p, _)
            | Command::Recover(_, p)
            | Command::Retry(_, p) => p,
            Command::Stop(_) => {
                self.workshop.send(Ok(command));
                return;
            }
            _ => return,
        };
        let Some(s) = &self.workshop.snapshot else {
            return;
        };
        let doc = &s.document;
        let target = Destination::from(prefs.as_ref());
        let confirm = self.workshop.history.confirm(doc, &target);
        self.workshop.error = None;
        self.workshop.transfer = Some(Transfer {
            thread: doc.thread_id.clone(),
            target,
            command,
            revision: (doc.messages.len(), doc.next_id, doc.selected),
        });
        if !confirm {
            self.resolve_transfer(true)
        }
    }

    fn resolve_transfer(&mut self, approve: bool) {
        let Some(request) = self.workshop.transfer.take() else {
            return;
        };
        let Some(s) = &self.workshop.snapshot else {
            return;
        };
        let doc = &s.document;
        if !self.workshop.open
            || self.workshop.pending()
            || doc.thread_id != request.thread
            || (doc.messages.len(), doc.next_id, doc.selected) != request.revision
        {
            self.workshop.error = Some(t(Key::WorkshopThreadUnavailable).into());
            return;
        }
        if !approve {
            if let Command::SendTo(thread, text, _, files) = request.command {
                self.workshop
                    .send(Ok(Command::ThreadDraft(thread, text, files)));
            }
            return;
        }
        if self
            .agent
            .workshop_preferences()
            .as_ref()
            .map(Destination::from)
            .ok()
            != Some(request.target.clone())
        {
            self.workshop.error = Some(
                auris_i18n::Key::MobileDestinationChanged
                    .get(ui_language())
                    .into(),
            );
            return;
        }
        self.workshop
            .send(self.agent.workshop_route(request.command));
        if self.workshop.error.is_none() {
            self.workshop
                .history
                .dispatched(request.thread, request.target)
        }
    }

    pub(super) fn close_workshop(&mut self) {
        self.resolve_transfer(false);
        self.stop_workshop_audio();
        self.workshop.menu = None;
        self.workshop.deleting = None;
        self.close_agent_file_preview();
        self.workshop.references = Default::default();
        self.workshop.opening = None;
        self.workshop.open = false;
        // Keep draining snapshots while a composition runs behind another panel.
    }
    pub(super) fn render_workshop(&self, cx: &Context<Self>) -> Div {
        let state = &self.workshop;
        let row = || div().flex().flex_wrap().gap(px(6.)).flex_shrink_0();
        let mut header = row()
            .child(
                button(
                    "exit-workshop",
                    auris_i18n::Key::WorkshopBack.get(ui_language()),
                )
                .on_click(cx.listener(|view, _, _, cx| {
                    view.close_workshop();
                    cx.notify();
                })),
            )
            .child(t(Key::WorkshopTitle));
        let frame = div().flex().flex_col().flex_1().min_h_0().gap(px(6.));
        if let Some(name) = &state.saved {
            header = header.child(div().w_full().child(format!("Saved · {name}")));
        }
        if let Some(error) = &state.error {
            header = header.child(div().w_full().child(error.clone()));
        }
        let Some(s) = &state.snapshot else {
            return frame.child(header);
        };
        if let Some(request) = &state.transfer {
            let target = &request.target;
            let count = s
                .document
                .messages
                .iter()
                .rev()
                .find(|m| !m.attachments.is_empty())
                .map_or(0, |m| m.attachments.len());
            let body = div()
                .id("workshop-confirm")
                .flex()
                .flex_col()
                .flex_1()
                .min_h_0()
                .overflow_y_scroll()
                .gap(px(10.))
                .child(auris_i18n::Key::MobileShareHistory.get(ui_language()))
                .child(format!("{} / {}", target.provider, target.model))
                .child(target.url.clone())
                .child(auris_i18n::messages::mobile_share_details(
                    ui_language(),
                    count,
                ))
                .child(
                    row()
                        .child(
                            button("cancel-transfer", t(Key::Cancel)).on_click(cx.listener(
                                |v, _, _, cx| {
                                    v.resolve_transfer(false);
                                    cx.notify();
                                },
                            )),
                        )
                        .child(button("allow-transfer", t(Key::WorkshopSend)).on_click(
                            cx.listener(|v, _, _, cx| {
                                v.resolve_transfer(true);
                                cx.notify();
                            }),
                        )),
                );
            return frame.child(header).child(body);
        }
        if let Some(error) = &s.error {
            header = header.child(div().w_full().child(error.clone()));
        }
        let doc = &s.document;
        let pending = state.pending();
        if !pending {
            header = header.child(button("workshop-new", t(Key::WorkshopNewThread)).on_click(
                cx.listener(|v, _, _, cx| {
                    v.stop_workshop_audio();
                    v.close_agent_file_preview();
                    v.workshop.send(Ok(Command::NewThread));
                    cx.notify();
                }),
            ));
            if s.planning || !s.progress.is_empty() {
                header = header.child(button("workshop-stop", t(Key::WorkshopCancel)).on_click(
                    cx.listener(|v, _, _, cx| {
                        v.workshop.send(Ok(Command::Stop(None)));
                        cx.notify();
                    }),
                ));
            } else {
                header = header.child(button("workshop-attach", t(Key::AttachFiles)).on_click(
                    cx.listener(|view, _, _, cx| {
                        view.workshop.error = view.pick_workshop_reference().err();
                        cx.notify();
                    }),
                ));
                let thread = doc.thread_id.clone();
                header = header.child(button("workshop-send", t(Key::WorkshopSend)).on_click(
                    cx.listener(move |v, _, _, cx| {
                        let thread = thread.clone();
                        if let Err(err) = v.workshop_submission(&thread) {
                            v.workshop.error = Some(err);
                            cx.notify();
                            return;
                        }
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
                                let command =
                                    v.workshop_submission(&thread).map(|(prefs, files)| {
                                        Command::SendTo(thread, text.into(), Box::new(prefs), files)
                                    });
                                v.request_model(command);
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
                    v.close_agent_file_preview();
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
            .children(self.workshop_files(doc, pending || s.planning || !s.progress.is_empty(), cx))
            .child(t(Key::WorkshopThreads));
        if s.threads.iter().any(|thread| thread.archived) {
            body = body.child(
                row().child(
                    button("toggle-workshop-archive", t(Key::WorkshopArchivedThreads))
                        .when(state.archived, |b| b.bg(rgb(0x23645f)))
                        .on_click(cx.listener(|v, _, _, cx| {
                            v.workshop.archived = !v.workshop.archived;
                            v.workshop.menu = None;
                            v.workshop.deleting = None;
                            cx.notify();
                        })),
                ),
            );
        }
        for (i, thread) in
            visible_threads(&s.threads, Some(&doc.thread_id), state.archived).enumerate()
        {
            let id = thread.id.clone();
            let title = thread_title(thread, t(Key::WorkshopUntitledThread));
            let active = id == doc.thread_id;
            let mut item = button(("workshop-thread", i), title);
            if active {
                item = item.bg(rgb(0x23645f));
            } else if !pending {
                item = item.on_click(cx.listener(move |v, _, _, cx| {
                    v.stop_workshop_audio();
                    v.close_agent_file_preview();
                    v.workshop.send(Ok(Command::OpenThread(id.clone())));
                    cx.notify();
                }));
            }
            let mut line = row().child(item);
            if !pending {
                let key = thread.id.clone();
                line = line.child(button(("workshop-menu", i), "…").on_click(cx.listener(
                    move |v, _, _, cx| {
                        v.workshop.menu =
                            (v.workshop.menu.as_ref() != Some(&key)).then(|| key.clone());
                        v.workshop.deleting = None;
                        cx.notify();
                    },
                )));
            }
            if thread.archived {
                line = line.child(t(Key::WorkshopArchivedThreads));
            }
            if s.working.contains(&thread.id) {
                line = line.child(t(Key::WorkshopThreadWorking));
            }
            body = body.child(line);
            if !pending && state.menu.as_ref() == Some(&thread.id) {
                let key = thread.id.clone();
                if state.deleting.as_ref() == Some(&key) {
                    body = body.child(div().flex_shrink_0().child(
                        t(Key::WorkshopDeleteThreadTitle).replace(
                            "{name}",
                            &thread_title(thread, t(Key::WorkshopUntitledThread)),
                        ),
                    ));
                    body = body.child(
                        row()
                            .child(button("cancel-workshop-delete", t(Key::Cancel)).on_click(
                                cx.listener(|v, _, _, cx| {
                                    v.workshop.deleting = None;
                                    cx.notify();
                                }),
                            ))
                            .child(
                                button("confirm-workshop-delete", t(Key::WorkshopDeleteThread))
                                    .on_click(cx.listener(move |v, _, _, cx| {
                                        if v.workshop.deleting.as_ref() == Some(&key)
                                            && !v.workshop.pending()
                                        {
                                            v.stop_workshop_audio();
                                            v.close_agent_file_preview();
                                            v.workshop.send(Ok(Command::DeleteThread(key.clone())));
                                            cx.notify();
                                        }
                                    })),
                            ),
                    );
                } else {
                    let name = thread.title.clone();
                    let rename_id = key.clone();
                    let archive_id = key.clone();
                    let archived = thread.archived;
                    body = body.child(
                        row()
                            .child(
                                button("rename-workshop-thread", t(Key::WorkshopRenameThread))
                                    .on_click(cx.listener(move |v, _, _, cx| {
                                        let id = rename_id.clone();
                                        v.request_text(
                                            t(Key::WorkshopRenameThread),
                                            &name,
                                            move |v, text, cx| {
                                                if v.workshop.open
                                                    && v.workshop.menu.as_ref() == Some(&id)
                                                    && !v.workshop.pending()
                                                {
                                                    v.workshop.send(Ok(Command::RenameThread(
                                                        id,
                                                        text.trim().into(),
                                                    )));
                                                    cx.notify();
                                                }
                                            },
                                            cx,
                                        );
                                    })),
                            )
                            .child(
                                button(
                                    "archive-workshop-thread",
                                    t(if archived {
                                        Key::WorkshopRestoreThread
                                    } else {
                                        Key::WorkshopArchiveThread
                                    }),
                                )
                                .on_click(cx.listener(
                                    move |v, _, _, cx| {
                                        if active {
                                            v.stop_workshop_audio();
                                            v.close_agent_file_preview();
                                        }
                                        v.workshop.send(Ok(Command::ArchiveThread(
                                            archive_id.clone(),
                                            !archived,
                                        )));
                                        cx.notify();
                                    },
                                )),
                            )
                            .child(
                                button("delete-workshop-thread", t(Key::WorkshopDeleteThread))
                                    .on_click(cx.listener(move |v, _, _, cx| {
                                        v.workshop.deleting = Some(key.clone());
                                        cx.notify();
                                    })),
                            ),
                    );
                }
            }
        }
        for (index, message) in doc.messages.iter().enumerate() {
            body = body.child(
                div()
                    .flex_shrink_0()
                    .p(px(6.))
                    .bg(rgb(if message.user { 0x243e45 } else { 0x29354a }))
                    .child(message.text.clone()),
            );
            for (slot, file) in message.attachments.iter().enumerate() {
                let thread = doc.thread_id.clone();
                let file = file.clone();
                body = body.child(
                    button(
                        crate::gpui::ElementId::Name(
                            format!("workshop-file-{index}-{slot}").into(),
                        ),
                        attachment_label(&file, false, ""),
                    )
                    .flex_shrink_0()
                    .on_click(cx.listener(move |view, _, _, cx| {
                        view.stop_workshop_audio();
                        view.workshop.error = view
                            .open_workshop_reference(&thread, file.clone(), cx)
                            .err();
                        cx.notify();
                    })),
                );
            }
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
                .bg(rgb(0x29354a));
            let draft = !s.candidates.contains_key(&id) && s.previews.contains_key(&id);
            let badges = candidate_badges(s, candidate, draft, px(5.), |badge| {
                let accent = matches!(badge, CandidateBadge::Selected | CandidateBadge::Generating);
                let label = match badge {
                    CandidateBadge::Selected => t(Key::WorkshopSelected).into(),
                    CandidateBadge::Draft => t(Key::WorkshopDraftPreview).into(),
                    CandidateBadge::Generating => t(Key::WorkshopGenerating).into(),
                    CandidateBadge::Time(time) => {
                        t(Key::WorkshopProductionTime).replace("{time}", &time)
                    }
                    CandidateBadge::Tokens {
                        count,
                        input,
                        output,
                    } => format!(
                        "{} · {}",
                        t(Key::WorkshopTokens).replace("{tokens}", &count),
                        t(Key::WorkshopTokensTip)
                            .replace("{input}", &input)
                            .replace("{output}", &output)
                    ),
                };
                div()
                    .max_w_full()
                    .text_sm()
                    .rounded(px(4.))
                    .px(px(6.))
                    .py(px(3.))
                    .bg(rgb(if accent { 0x26635f } else { 0x354760 }))
                    .child(label)
            });
            card = card.children(candidate_header(
                s,
                candidate,
                badges,
                px(5.),
                rgb(0xb7c7dd).into(),
                |field, row| {
                    let (copy_id, key, text) = field.content(candidate);
                    let thread = doc.thread_id.clone();
                    let copied = state
                        .copied
                        .as_ref()
                        .is_some_and(|(source, song, part, _)| {
                            source == &thread && *song == id && *part == field
                        });
                    let value = text.to_owned();
                    let content = div()
                        .flex_1()
                        .min_w_0()
                        .when(field == CandidateField::Concept, |d| {
                            d.text_sm().text_color(rgb(0xb7c7dd))
                        })
                        .child(value.clone());
                    row.flex_shrink_0().child(content).child(
                        button(
                            (copy_id, id as usize),
                            t(if copied { Key::CopiedToClipboard } else { key }),
                        )
                        .block()
                        .text_sm()
                        .min_h(px(44.))
                        .h_auto()
                        .py_2()
                        .w(px(112.))
                        .flex_shrink_0()
                        .on_click(cx.listener(move |view, _, _, cx| {
                            match crate::gpui_android::copy_private_text(&value) {
                                Ok(()) => {
                                    let timer = cx.spawn(async move |view, cx| {
                                        cx.background_executor()
                                            .timer(Duration::from_millis(1600))
                                            .await;
                                        let _ = view.update(cx, |view, cx| {
                                            if let Some((_, _, _, task)) =
                                                view.workshop.copied.take()
                                            {
                                                task.detach();
                                            }
                                            cx.notify();
                                        });
                                    });
                                    view.workshop.copied = Some((thread.clone(), id, field, timer));
                                }
                                Err(error) => view.workshop.error = Some(error),
                            }
                            cx.notify();
                        })),
                    )
                },
            ));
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
            if !candidate.tools.is_empty() {
                use super::workshop_ui::{tool_counts, tool_details, tool_summary};
                let key = (doc.thread_id.clone(), id);
                let opened = state.expanded_tools.contains(&key);
                let (total, label) = tool_summary(candidate, t);
                let marker = if opened { "▾" } else { "▸" };
                card = card.child(
                    div()
                        .id(("song-tools-toggle", id as usize))
                        .flex_none()
                        .bg(rgb(0x354760))
                        .rounded(px(5.))
                        .p(px(9.))
                        .when(total.failed > 0, |d| d.text_color(rgb(0xffafa2)))
                        .child(format!("{marker} {label}"))
                        .on_click(cx.listener(move |v, _, _, cx| {
                            let expanded = &mut v.workshop.expanded_tools;
                            if !expanded.remove(&key) {
                                expanded.insert(key.clone());
                            }
                            cx.notify();
                        })),
                );
                if opened {
                    let template = t(Key::WorkshopToolCounts);
                    card = card.child(
                        tool_details(
                            candidate,
                            px(5.),
                            tool_counts(template, &total),
                            |name, usage| {
                                div().flex().flex_col().child(name.to_owned()).child(
                                    div()
                                        .text_color(rgb(0xb7c7dd))
                                        .child(tool_counts(template, usage)),
                                )
                            },
                        )
                        .text_sm()
                        .flex_none(),
                    );
                }
            }
            let (count, exhausted) = super::workshop_ui::recovery_summary(
                candidate,
                running,
                t(Key::WorkshopRecoveryCount),
            );
            if let Some(count) = count {
                card = card.child(div().text_sm().text_color(rgb(0xb7c7dd)).child(count));
            }
            if exhausted {
                card = card.child(div().text_sm().child(t(Key::WorkshopRecoveryLimit)));
            }
            if let Some(audio) = s
                .candidates
                .get(&id)
                .map(|c| c.audio.clone())
                .or_else(|| s.previews.get(&id).map(|p| p.audio.clone()))
            {
                card = card.child(self.workshop_player(id, audio, cx));
            }
            if let Some(song) = s.candidates.get(&id) {
                let lyrics = song.lyrics();
                if !lyrics.is_empty() {
                    card = card
                        .child(
                            div()
                                .text_sm()
                                .text_color(rgb(0xb7c7dd))
                                .child(t(Key::WorkshopCandidateLyrics)),
                        )
                        .child(lyrics);
                }
            }
            if candidate.ready && !running {
                let feedback = candidate.feedback.as_ref();
                let thread = doc.thread_id.clone();
                card = card.child(rating_row(
                    feedback,
                    t(Key::WorkshopFeedbackRating),
                    px(3.),
                    |value, filled| {
                        let thread = thread.clone();
                        let comment = feedback.map_or_else(String::new, |f| f.comment.clone());
                        button(
                            crate::gpui::ElementId::Name(format!("song-star-{id}-{value}").into()),
                            if filled { "★" } else { "☆" },
                        )
                        .px(px(0.))
                        .w(px(38.))
                        .justify_center()
                        .when(!pending, |b| {
                            b.on_click(cx.listener(move |v, _, _, cx| {
                                v.workshop.send(Ok(Command::Feedback(
                                    thread.clone(),
                                    id,
                                    auris_session::workshop::Feedback {
                                        rating: value,
                                        comment: comment.clone(),
                                    },
                                )));
                                cx.notify();
                            }))
                        })
                    },
                ));
                if let Some(feedback) = feedback {
                    if !feedback.comment.is_empty() {
                        card = card.child(feedback.comment.clone());
                    }
                    if !pending {
                        let rating = feedback.rating;
                        let comment = feedback.comment.clone();
                        let title = t(Key::WorkshopFeedbackTitle)
                            .replace("{label}", &doc.candidate_label(id).unwrap_or_default())
                            .replace("{song}", &candidate.direction.title);
                        card = card.child(
                            row().child(
                                button(
                                    ("song-impressions", id as usize),
                                    t(impressions_key(feedback)),
                                )
                                .on_click(cx.listener(
                                    move |v, _, _, cx| {
                                        let thread = thread.clone();
                                        v.request_text_with_mode(
                                            &title,
                                            &comment,
                                            true,
                                            move |v, text, cx| {
                                                if !v.workshop.open
                                                    || v.workshop.pending()
                                                    || v.workshop.snapshot.as_ref().is_none_or(
                                                        |s| s.document.thread_id != thread,
                                                    )
                                                {
                                                    return;
                                                }
                                                let feedback = auris_session::workshop::Feedback {
                                                    rating,
                                                    comment: text.into(),
                                                };
                                                v.workshop.send(feedback.validate().map(|_| {
                                                    Command::Feedback(thread, id, feedback)
                                                }));
                                                cx.notify();
                                            },
                                            cx,
                                        );
                                    },
                                )),
                            ),
                        );
                    }
                }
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
                            v.request_model(prefs.map(|p| action.command(p)));
                            cx.notify();
                        }),
                    ),
                );
            }
            if candidate.ready && !pending && !running && s.candidates.contains_key(&id) {
                let message = super::workshop_ui::selection_message(
                    doc,
                    candidate,
                    t(Key::WorkshopSelectionRequest),
                );
                buttons = buttons.child(
                    button(("workshop-continue", id as usize), t(Key::WorkshopContinue)).on_click(
                        cx.listener(move |v, _, _, cx| {
                            v.request_model(
                                v.agent
                                    .workshop_preferences()
                                    .map(|p| Command::Select(id, Box::new(p), message.clone())),
                            );
                            cx.notify();
                        }),
                    ),
                );
            }
            if let Some(source) = CandidateProject::for_entry(s, candidate, pending) {
                let thread = doc.thread_id.clone();
                {
                    let source = source.clone();
                    let thread = thread.clone();
                    let initial = candidate.direction.title.clone();
                    buttons = buttons.child(
                        button(("workshop-save", id as usize), t(Key::WorkshopSave)).on_click(
                            cx.listener(move |v, _, _, cx| {
                                let source = source.clone();
                                let thread = thread.clone();
                                v.request_text(
                                    t(Key::WorkshopSave),
                                    &initial,
                                    move |v, name, cx| {
                                        if !v.workshop.open
                                            || v.workshop.pending()
                                            || v.workshop.snapshot.as_ref().is_none_or(|snapshot| {
                                                !source.is_current(snapshot, &thread, id)
                                            })
                                        {
                                            return;
                                        }
                                        v.workshop.saved = None;
                                        let job = v.project_library().and_then(|lib| {
                                            lib.reserve_workshop_copy(name, move |path| {
                                                source.save_as(path)?;
                                                Ok(())
                                            })
                                        });
                                        let job = match job {
                                            Ok(job) => job,
                                            Err(err) => {
                                                v.workshop.error = Some(err.to_string());
                                                cx.notify();
                                                return;
                                            }
                                        };
                                        v.workshop.saving = true;
                                        v.workshop.error = None;
                                        let name = name.to_owned();
                                        cx.spawn(async move |view, cx| {
                                            let result = cx
                                                .background_executor()
                                                .spawn(async move {
                                                    job().map_err(|err| err.to_string())
                                                })
                                                .await;
                                            let _ = view.update(cx, |v, cx| {
                                                v.workshop.saving = false;
                                                match result {
                                                    Ok(()) => v.workshop.saved = Some(name),
                                                    Err(err) => v.workshop.error = Some(err),
                                                }
                                                cx.notify();
                                            });
                                        })
                                        .detach();
                                        cx.notify();
                                    },
                                    cx,
                                );
                            }),
                        ),
                    );
                }
                buttons = buttons.child(
                    button(("workshop-use", id as usize), "Adopt · replaces score").on_click(
                        cx.listener(move |v, _, _, cx| {
                            if v.workshop.pending(){return;}
                            v.stop_workshop_audio();
                            v.close_agent_file_preview();
                            let Ok(editor)=&v.editor else{return;};
                            let document=editor.document().to_owned();
                            let revision=editor.session().revision();
                            let thread=thread.clone();
                            let source=source.clone();
                            v.workshop.opening=Some(cx.spawn(async move|view,cx|{
                                let load=source.clone();
                                let draft=cx.background_executor().spawn(async move{load.draft().map_err(|err|err.to_string())}).await;
                                let _=view.update(cx,|v,cx|{
                                    if let Some(job)=v.workshop.opening.take(){job.detach();}
                                    let result=v.agent.can_leave_project().and_then(|_|{
                                        let editor=v.editor.as_mut().map_err(|_|"Open a project first".to_string())?;
                                        if !v.workshop.open || editor.document()!=document || editor.session().revision()!=revision || v.workshop.snapshot.as_ref().is_none_or(|snapshot|!source.is_current(snapshot,&thread,id)){
                                            return Err("The project or candidate changed while loading. Try again.".into());
                                        }
                                        editor.adopt_workshop(draft?).map_err(|e|e.to_string())
                                    });
                                    match result{
                                        Ok(())=>{v.reset_score_views();v.close_workshop();v.show_panel(super::Panel::Roll,cx);}
                                        Err(e)=>v.workshop.error=Some(e)
                                    }
                                    cx.notify();
                                });
                            }));
                            cx.notify();
                        }),
                    ),
                );
            }
            body = body.child(card.child(buttons));
        }
        frame
            .child(header)
            .child(body)
            .children(self.render_agent_file_preview(cx))
    }
}

impl PianoRoll {
    fn pick_workshop_reference(&mut self) -> Result<(), String> {
        if self.workshop.pending() {
            return Ok(());
        }
        let doc = &self
            .workshop
            .snapshot
            .as_ref()
            .ok_or(t(Key::WorkshopThreadUnavailable))?
            .document;
        if doc.draft_attachments.len() >= auris_agent::ATTACHMENT_COUNT_LIMIT {
            return Err(t(Key::AgentAttachmentLimit).into());
        }
        let (directory, result) = crate::gpui_agent::pick_reference()?;
        self.workshop.references.picking = Some(Picking {
            thread: doc.thread_id.clone(),
            directory,
            result,
        });
        Ok(())
    }

    fn poll_workshop_picker(&mut self, cx: &mut Context<Self>) {
        let Some(picker) = &self.workshop.references.picking else {
            return;
        };
        let result = match picker.result.try_recv() {
            Ok(result) => result,
            Err(mpsc::TryRecvError::Empty) => return,
            Err(mpsc::TryRecvError::Disconnected) => Err("File picker closed".into()),
        };
        let Picking {
            thread, directory, ..
        } = self.workshop.references.picking.take().unwrap();
        cx.notify();
        let path = match result {
            Ok(Some(path)) => path,
            Ok(None) => return,
            Err(e) => {
                self.workshop.error = Some(e);
                return;
            }
        };
        let store = match self
            .agent
            .workshop_store()
            .and_then(|store| store.thread(&thread))
        {
            Ok(store) => store,
            Err(e) => {
                self.workshop.error = Some(e);
                return;
            }
        };
        self.workshop.references.copying = Some(cx.spawn(async move |view, cx| {
            let capture = cx
                .background_executor()
                .spawn(async move {
                    let _keep = directory;
                    store.capture_attachments(&[path])
                })
                .await;
            let _ = view.update(cx, |view, cx| {
                let state = &mut view.workshop;
                if let Some(task) = state.references.copying.take() {
                    task.detach();
                }
                cx.notify();
                let Some(doc) = state
                    .snapshot
                    .as_ref()
                    .map(|s| &s.document)
                    .filter(|doc| doc.thread_id == thread)
                else {
                    return;
                };
                let path = match capture {
                    Ok(mut files) => files.remove(0),
                    Err(err) => {
                        state.error = Some(err);
                        return;
                    }
                };
                let mut paths = doc.draft_attachments.clone();
                state.references.approved.allow(&thread, &path);
                if !paths.contains(&path) {
                    paths.push(path);
                }
                state.send(Ok(Command::ThreadDraft(thread, doc.draft.clone(), paths)));
            });
        }));
    }

    fn workshop_submission(
        &self,
        thread: &str,
    ) -> Result<(auris_session::AgentPreferences, Vec<PathBuf>), String> {
        let prefs = self.agent.workshop_preferences()?;
        let doc = &self
            .workshop
            .snapshot
            .as_ref()
            .ok_or(t(Key::WorkshopThreadUnavailable))?
            .document;
        let files = &doc.draft_attachments;
        if !files.is_empty() {
            let store = self.agent.workshop_store()?.thread(thread)?;
            self.workshop
                .references
                .approved
                .check(&store, thread, files)
                .map_err(|file| attachment_label(file, true, t(Key::AgentReattachReference)))?;
        }
        Ok((prefs, files.clone()))
    }

    fn workshop_files(&self, doc: &Document, busy: bool, cx: &Context<Self>) -> Option<Div> {
        if doc.draft_attachments.is_empty() {
            return None;
        }
        let mut panel = div()
            .flex()
            .flex_col()
            .flex_shrink_0()
            .gap(px(4.))
            .child(t(Key::AgentAttachmentSendHint));
        for (index, path) in doc.draft_attachments.iter().enumerate() {
            let thread = doc.thread_id.clone();
            let file = path.clone();
            let reattach = !self.workshop.references.approved.includes(&thread, &file);
            let label = attachment_label(path, reattach, t(Key::AgentReattachReference));
            let reference = button(("workshop-reference", index), "")
                .flex_1()
                .min_w_0()
                .child(div().flex_1().min_w_0().text_ellipsis().child(label))
                .when(!busy, |b| {
                    b.on_click(cx.listener(move |view, _, _, cx| {
                        view.stop_workshop_audio();
                        if reattach {
                            view.workshop.references.approved.allow(&thread, &file);
                        }
                        view.workshop.error = view
                            .open_workshop_reference(&thread, file.clone(), cx)
                            .err();
                        cx.notify();
                    }))
                });
            let remove =
                button(("workshop-reference-remove", index), t(Key::MenuRemove)).when(!busy, |b| {
                    b.on_click(cx.listener(move |view, _, _, cx| {
                        view.close_agent_file_preview();
                        let state = &mut view.workshop;
                        let Some(doc) = state.snapshot.as_ref().map(|s| &s.document) else {
                            return;
                        };
                        let mut paths = doc.draft_attachments.clone();
                        if index >= paths.len() {
                            return;
                        }
                        let file = paths.remove(index);
                        state.references.approved.forget(&doc.thread_id, &file);
                        state.send(Ok(Command::ThreadDraft(
                            doc.thread_id.clone(),
                            doc.draft.clone(),
                            paths,
                        )));
                        cx.notify();
                    }))
                });
            panel = panel.child(attachment_row(reference, remove));
        }
        Some(panel)
    }
}
