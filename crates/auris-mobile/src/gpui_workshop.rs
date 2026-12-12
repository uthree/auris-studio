//! Touch layout for the desktop Workshop worker.
use super::workshop_ui::CandidateProject;
use super::{
    PianoRoll, button,
    workshop_ui::{
        CandidateAction, impressions_key, rating_row, stage_key, thread_title, visible_threads,
    },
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
    saved: Option<String>,
    saving: bool,
    opening: Option<Task<()>>,
    archived: bool,
    menu: Option<String>,
    deleting: Option<String>,
    worker: Option<Workshop>,
    snapshot: Option<Snapshot>,
    watcher: Option<Task<()>>,
    error: Option<String>,
    listening: Option<auris_session::OutputPreviewStatus>,
    preparing: Option<Task<()>>,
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
        self.saving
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
        self.workshop.menu = None;
        self.workshop.deleting = None;
        self.workshop.opening = None;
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
        if let Some(name) = &state.saved {
            header = header.child(div().w_full().child(format!("Saved · {name}")));
        }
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
            if s.planning || !s.progress.is_empty() {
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
            if doc.selected == Some(id) {
                card = card.child(t(Key::WorkshopSelected));
            }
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
            if candidate.ready && !pending && !running && s.candidates.contains_key(&id) {
                let message = super::workshop_ui::selection_message(
                    doc,
                    candidate,
                    t(Key::WorkshopSelectionRequest),
                );
                buttons = buttons.child(
                    button(("workshop-continue", id as usize), t(Key::WorkshopContinue)).on_click(
                        cx.listener(move |v, _, _, cx| {
                            v.workshop.send(v.agent.workshop_preferences().map(|prefs| {
                                Command::Select(id, Box::new(prefs), message.clone())
                            }));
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
        frame.child(header).child(body)
    }
}
