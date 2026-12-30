//! Touch layout for the desktop Workshop worker.
use super::pointer_input::{Pointer, pointer_input};
use super::preview_player::PlayerState;
use super::preview_timeline;
use super::workshop_ui::{CandidateField, CandidateProject, candidate_header};
use super::workshop_ui::{attachment_label, attachment_row};
use super::{
    PianoRoll, button,
    workshop_ui::{
        CandidateAction, CandidateBadge, candidate_activity, candidate_badges, impressions_key,
        rating_row, thread_title, visible_threads,
    },
};
use crate::gpui::{Context, Div, Stateful, Task, div, prelude::*, px, rgb};
use crate::gpui_agent::attachment_preview::audio_slider;
use crate::gpui_roll::access::{Frame, control};
use crate::gpui_roll::palette;
use crate::gpui_roll::ui_language;
use auris_agent::workshop::{Command, CompositionProgress, Snapshot, Workshop};
use auris_i18n::Key;
use auris_session::workshop::Document;
use std::{
    path::PathBuf,
    sync::{Arc, mpsc},
    time::Duration,
};

use crate::workshop_files::{Destination, HistoryAccess};

#[path = "gpui_workshop/queue.rs"]
mod queue;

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
    songs: Option<(String, Vec<crate::projects::ProjectEntry>)>,
    picking: Option<Picking>,
    copying: Option<Task<()>>,
    approved: crate::workshop_files::Approvals,
}

fn t(key: Key) -> &'static str {
    key.get(ui_language())
}

/// Use the same plain text for selection and accessibility.
fn workshop_transcript_line(message: &auris_session::workshop::Message) -> (&'static str, String) {
    if message.user {
        (t(Key::AgentTranscriptYou), message.text.clone())
    } else {
        (
            t(Key::AgentTranscriptAgent),
            crate::agent_markdown::plain(&message.text),
        )
    }
}

/// Only host stage names and counts belong in the system notification.
fn generation_status(progress: &CompositionProgress) -> String {
    let lang = ui_language();
    let mut status = Vec::new();
    match progress.planning {
        0 => {}
        1 => status.push(Key::WorkshopPlanning.get(lang).into()),
        n => status.push(
            Key::MobileWorkshopActiveDirectors
                .get(lang)
                .replace("{count}", &n.to_string()),
        ),
    }
    let candidates = progress.stages.values().sum::<usize>();
    if candidates > 1 {
        status.push(
            Key::MobileWorkshopActiveCandidates
                .get(lang)
                .replace("{count}", &candidates.to_string()),
        );
    }
    for (stage, count) in &progress.stages {
        let label = super::workshop_ui::stage_key(stage).get(lang);
        status.push(if *count > 1 && progress.stages.len() > 1 {
            format!("{count}× {label}")
        } else {
            label.into()
        });
    }
    if status.is_empty() {
        t(Key::MobileWorkshopGeneration).into()
    } else {
        status.join(" · ")
    }
}

/// Keep the displayed score and waveform paired with the exact buffer being prepared or played.
#[derive(Clone)]
struct Audition {
    id: u64,
    audio: Arc<auris_session::prelude::AudioBuffer>,
    timeline: Arc<auris_session::AuditionTimeline>,
}

impl Audition {
    fn latest(snapshot: &Snapshot, id: u64) -> Option<Self> {
        if let Some(song) = snapshot.candidates.get(&id) {
            return Some(Self {
                id,
                audio: song.audio.clone(),
                timeline: song.timeline.clone(),
            });
        }
        snapshot.previews.get(&id).map(|draft| Self {
            id,
            audio: draft.audio.clone(),
            timeline: draft.timeline.clone(),
        })
    }
}

#[derive(Default)]
pub(super) struct State {
    generation: crate::gpui_android::Generation<true>,
    generation_failures: u64,
    examples: super::workshop_ui::BriefExamples,
    suggestion: Option<(i64, auris_agent::input_suggestion::SuggestionJob)>,
    pub(super) open: bool,
    references: References,
    queues: std::collections::BTreeMap<String, queue::Queue>,
    history: HistoryAccess,
    transfer: Option<Transfer>,
    saved: Option<String>,
    saving: bool,
    opening: Option<Task<()>>,
    copied: Option<(String, u64, String, Task<()>)>,
    timing_help: Option<(String, u64)>,
    expanded_tools: std::collections::BTreeSet<(String, u64)>,
    archived: bool,
    show_memory: bool,
    correction: Option<Correction>,
    pub(super) show_connection: bool,
    choosing_model: bool,
    choice_picks: Option<(String, usize, Vec<usize>)>,
    composer: Option<(String, mpsc::Receiver<Option<String>>)>,
    help: Option<String>,
    updating_preferences: bool,
    confirm_forget: bool,
    menu: Option<String>,
    deleting: Option<String>,
    pending_model_delete: Option<String>,
    worker: Option<Workshop>,
    scroll: crate::gpui::ScrollHandle,
    snapshot: Option<Snapshot>,
    watcher: Option<Task<()>>,
    error: Option<String>,
    players: std::collections::BTreeMap<u64, PlayerState>,
    captured: Option<Audition>,
    listening: Option<u64>,
    preparing: Option<(u64, Task<()>)>,
}

#[derive(Clone)]
struct Correction {
    target: Target,
    text: String,
}

#[derive(Clone)]
enum Target {
    Digest(String),
    Choice(auris_session::workshop::Selection, usize),
}

impl Correction {
    fn save(self) -> Result<auris_session::workshop::Preferences, String> {
        use auris_session::workshop;
        match self.target {
            Target::Digest(original) => workshop::revise_preference_digest(&original, &self.text),
            Target::Choice(original, chosen) => {
                workshop::revise_preference(&original, Some((self.text, chosen)))
            }
        }
    }
}

impl State {
    fn sync_idle_audition(&mut self) {
        let Some(played) = self.captured.as_ref() else {
            return;
        };
        let id = played.id;
        let latest = self.snapshot.as_ref().and_then(|s| Audition::latest(s, id));
        if super::workshop_ui::should_refresh_audition(
            Some(&played.audio),
            latest.as_ref().map(|source| &source.audio),
            self.players.get(&id).is_some_and(PlayerState::playing),
            self.preparing.is_some(),
        ) {
            if let Some(player) = self.players.get_mut(&id) {
                player.stop();
            }
            self.listening = None;
            self.captured = None;
        }
    }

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
    pub(super) fn has_live_generation(&self) -> bool {
        self.generation.active()
            && self
                .snapshot
                .as_ref()
                .is_some_and(|s| !s.working.is_empty())
            && self.transfer.is_none()
            && !self.choosing_model
            && !self.pending()
    }

    pub(super) fn take_failure_tap(&mut self, token: i64) -> bool {
        let Some(snapshot) = &self.snapshot else {
            return false;
        };
        self.generation
            .take_failure(token, &snapshot.document.thread_id)
            && !self.pending()
            && !self.choosing_model
            && self.transfer.is_none()
    }

    fn send_generation(&mut self, result: Result<Command, String>) -> bool {
        self.send(result);
        if self.error.is_some() {
            self.generation.failed(
                1,
                self.error.as_deref(),
                self.snapshot
                    .as_ref()
                    .map(|s| s.document.thread_id.as_str()),
            );
            return false;
        }
        self.generation
            .update(Some(t(Key::MobileWorkshopGeneration).into()));
        true
    }

    fn pending(&self) -> bool {
        self.composer.is_some()
            || self.updating_preferences
            || self.references.picking.is_some()
            || self.references.copying.is_some()
            || self.saving
            || self.opening.is_some()
            || self
                .snapshot
                .as_ref()
                .is_none_or(|s| self.worker.as_ref().is_none_or(|w| s.handled < w.sent()))
    }
}

pub(crate) fn workshop_button(access: Option<&Frame>, cx: &Context<PianoRoll>) -> Stateful<Div> {
    control(
        access,
        button("open-workshop", t(Key::WorkshopTitle)),
        Key::WorkshopTitle as usize,
        t(Key::WorkshopTitle).to_owned(),
        false,
        cx,
        |view, cx| view.open_workshop(cx),
    )
}

impl PianoRoll {
    pub(super) fn open_workshop(&mut self, cx: &mut Context<Self>) {
        self.restore_chat_catalog(cx);
        self.close_agent_file_preview();
        let state = &mut self.workshop;
        state.open = true;
        self.agent.select_workshop_thread(Some(
            state
                .snapshot
                .as_ref()
                .map_or("", |s| s.document.thread_id.as_str()),
        ));
        if state.worker.is_none() {
            match self
                .agent
                .workshop_store()
                .and_then(|store| Workshop::start(store, self.agent.workshop_settings()))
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
            let mut composer_height = 0;
            state.watcher = Some(cx.spawn(async move |view, cx| {
                loop {
                    executor.timer(Duration::from_millis(125)).await;
                    if view
                        .update(cx, |view, cx| {
                            view.poll_workshop_picker(cx);
                            view.poll_workshop_composer(cx);
                            view.poll_brief_assist(cx);
                            let height = crate::gpui_text_input::composer_height();
                            if view.workshop.composer.is_some() && height != composer_height {
                                cx.notify();
                            }
                            composer_height = height;
                            let state = &mut view.workshop;
                            if let Some(id) = state.listening
                                && let Some(player) = state.players.get_mut(&id)
                            {
                                if !player.active() {
                                    player.reset_audio();
                                    state.listening = None;
                                    state.captured = None;
                                    cx.notify();
                                } else if player.playing() && state.open {
                                    cx.notify();
                                }
                            }
                            if let Some(snapshot) = state.worker.as_ref().and_then(Workshop::poll) {
                                if state.snapshot.as_ref().is_some_and(|previous| {
                                    previous.document.thread_id != snapshot.document.thread_id
                                }) {
                                    state.references.songs = None;
                                    state.help = None;
                                    state.preparing = None;
                                    state.listening = None;
                                    state.captured = None;
                                    state.players.clear();
                                    state.scroll = crate::gpui::ScrollHandle::new();
                                } else if state.open
                                    && state.help.is_none()
                                    && state.snapshot.as_ref().is_some_and(|old| {
                                        old.document.messages.len()
                                            < snapshot.document.messages.len()
                                            || old.document.rounds.len()
                                                < snapshot.document.rounds.len()
                                    })
                                    && super::workshop_ui::follows_transcript(&state.scroll)
                                {
                                    // Draft updates and progress ticks must not move the transcript.
                                    state.scroll.scroll_to_bottom();
                                }
                                let failures = snapshot.composition.failures;
                                if failures > state.generation_failures {
                                    state.generation.failed(
                                        failures - state.generation_failures,
                                        snapshot.composition.last_failure.as_deref(),
                                        snapshot.composition.last_failure_thread.as_deref(),
                                    );
                                }
                                state.generation_failures = failures;
                                if state.open {
                                    view.agent
                                        .select_workshop_thread(Some(&snapshot.document.thread_id));
                                }
                                if state
                                    .worker
                                    .as_ref()
                                    .is_some_and(|worker| snapshot.handled >= worker.sent())
                                    && let Some(id) = state.pending_model_delete.take()
                                    && snapshot.error.is_none()
                                    && !snapshot.threads.iter().any(|thread| thread.id == id)
                                {
                                    view.agent.forget_workshop_model(&id);
                                }
                                state.snapshot = Some(snapshot);
                                state.sync_idle_audition();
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
                            // A queued request may start as soon as a snapshot arrives.
                            // Preserve the foreground service during this handoff.
                            view.poll_workshop_queue(cx);
                            let state = &mut view.workshop;
                            if let (Some(snapshot), Some(worker)) = (&state.snapshot, &state.worker)
                            {
                                if !snapshot.working.is_empty() {
                                    state
                                        .generation
                                        .update(Some(generation_status(&snapshot.composition)));
                                } else if snapshot.handled >= worker.sent() {
                                    state.generation.update(None);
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
    }

    fn can_use_workshop_candidate(&self) -> bool {
        if self.startup_open {
            self.projects.is_some() && self.agent.can_leave_project().is_ok()
        } else {
            self.agent.can_open_workshop()
        }
    }
}

/// Touch counterpart to Atelier's waveform scrubber, using the same bounded peak bins.
fn workshop_waveform(
    id: u64,
    timeline: Arc<auris_session::AuditionTimeline>,
    fraction: f32,
    cx: &Context<PianoRoll>,
) -> Stateful<Div> {
    use crate::gpui::{Bounds, canvas, fill, point, size};
    let duration = timeline.duration_seconds;
    let surface = div()
        .id(("workshop-seek", id as usize))
        .w_full()
        .h(px(44.))
        .flex_shrink_0()
        .rounded(px(4.))
        .overflow_hidden()
        .bg(rgb(palette().background))
        .child(
            canvas(
                |_, _, _| (),
                move |bounds, _, window, _| {
                    let peaks = &timeline.peaks;
                    let peak = peaks.iter().copied().fold(0.01_f32, f32::max);
                    let step = bounds.size.width / peaks.len().max(1) as f32;
                    let x = bounds.origin.x + bounds.size.width * fraction;
                    for (index, value) in peaks.iter().enumerate() {
                        let height = (bounds.size.height * (0.9 * value / peak)).max(px(1.));
                        let left = bounds.origin.x + step * index as f32;
                        let top = bounds.origin.y + (bounds.size.height - height) * 0.5;
                        window.paint_quad(fill(
                            Bounds::new(point(left, top), size(step.max(px(1.)), height)),
                            rgb(if left < x {
                                palette().accent
                            } else {
                                palette().border
                            }),
                        ));
                    }
                    window.paint_quad(fill(
                        Bounds::new(point(x, bounds.origin.y), size(px(1.), bounds.size.height)),
                        rgb(palette().warning),
                    ));
                },
            )
            .size_full(),
        );
    pointer_input(surface, cx, move |view, area, phase, position, cx| {
        if matches!(phase, Pointer::End) && area.size.width > px(0.) {
            let fraction = ((position.x - area.origin.x) / area.size.width).clamp(0., 1.);
            view.workshop
                .players
                .entry(id)
                .or_default()
                .seek(f64::from(fraction) * duration);
            cx.notify();
        }
    })
}

impl PianoRoll {
    fn workshop_copy_button(
        &self,
        thread: &str,
        id: u64,
        copy_id: String,
        value: String,
        cx: &Context<Self>,
    ) -> Stateful<Div> {
        let copied = self
            .workshop
            .copied
            .as_ref()
            .is_some_and(|(source, song, part, _)| {
                source == thread && *song == id && *part == copy_id
            });
        let thread = thread.to_owned();
        button(
            crate::gpui::SharedString::from(format!("{copy_id}-{id}")),
            "",
        )
        .size(px(44.))
        .justify_center()
        .child(
            crate::gpui::svg()
                .data(copy_icon(copied))
                .size(px(20.))
                .text_color(rgb(if copied {
                    palette().success
                } else {
                    palette().text
                })),
        )
        .flex_shrink_0()
        .on_click(cx.listener(move |view, _, _, cx| {
            match crate::gpui_android::copy_private_text(&value) {
                Ok(()) => {
                    let timer = cx.spawn(async move |view, cx| {
                        cx.background_executor()
                            .timer(Duration::from_millis(1600))
                            .await;
                        let _ = view.update(cx, |view, cx| {
                            if let Some((_, _, _, task)) = view.workshop.copied.take() {
                                task.detach();
                            }
                            cx.notify();
                        });
                    });
                    view.workshop.copied = Some((thread.clone(), id, copy_id.clone(), timer));
                }
                Err(error) => view.workshop.error = Some(error),
            }
            cx.notify();
        }))
    }

    fn stop_workshop_audio(&mut self) {
        self.workshop.preparing = None;
        self.workshop.captured = None;
        if let Some(id) = self.workshop.listening.take()
            && let Some(player) = self.workshop.players.get_mut(&id)
        {
            player.reset_audio();
        }
    }

    fn toggle_workshop_audio(&mut self, source: Audition, cx: &mut Context<Self>) {
        let id = source.id;
        if self
            .workshop
            .players
            .get(&id)
            .is_some_and(PlayerState::toggle_pause)
        {
            self.workshop.sync_idle_audition();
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
        let loop_start_seconds = source.timeline.loop_start_seconds;
        let audio = source.audio.clone();
        self.workshop.captured = Some(source);
        self.workshop.error = None;
        let task = cx.spawn(async move |view, cx| {
            let prepared = cx
                .background_executor()
                .spawn(async move {
                    auris_session::prepare_looping_output_preview(&audio, rate, loop_start_seconds)
                        .map_err(|e| e.to_string())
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
                        let options = auris_session::OutputPreviewOptions {
                            loop_start_seconds,
                            ..player.options(buffer.duration_seconds())
                        };
                        editor
                            .audition_reference(buffer, options)
                            .map_err(|e| e.to_string())
                    }) {
                        Ok(status) => {
                            player.start(status);
                            v.workshop.listening = Some(id);
                        }
                        Err(e) => {
                            v.workshop.captured = None;
                            v.workshop.error = Some(e)
                        }
                    }
                }
                cx.notify();
            });
        });
        self.workshop.preparing = Some((id, task));
        cx.notify();
    }

    fn workshop_player(&self, source: Audition, cx: &Context<Self>) -> Div {
        let id = source.id;
        let timeline = source.timeline.clone();
        let empty = PlayerState::default();
        let player = self.workshop.players.get(&id).unwrap_or(&empty);
        let display = player.display(
            source.audio.duration_seconds(),
            Some(timeline.duration_seconds),
        );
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
                                v.toggle_workshop_audio(source.clone(), cx)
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
            .when(!timeline.sections.is_empty(), |view| {
                view.child(
                    preview_timeline::sections(
                        &timeline,
                        display.position,
                        |index, label, start, _, current| {
                            div()
                                .id(crate::gpui::SharedString::from(format!(
                                    "song-section-{id}-{index}"
                                )))
                                .size_full()
                                .min_w_0()
                                .rounded(px(4.))
                                .flex()
                                .items_center()
                                .justify_center()
                                .bg(rgb(if current {
                                    palette().selected
                                } else {
                                    palette().raised
                                }))
                                .child(div().min_w_0().text_sm().truncate().child(label))
                                .on_click(cx.listener(move |view, _, _, cx| {
                                    view.workshop.players.entry(id).or_default().seek(start);
                                    cx.notify();
                                }))
                        },
                    )
                    .h(px(40.))
                    .flex_shrink_0(),
                )
            })
            .children(
                preview_timeline::notes(
                    &timeline,
                    display.position,
                    preview_timeline::track_colors(
                        &timeline,
                        |c| rgb(c & 0xffffff).into(),
                        |slot| crate::gpui::hsla((slot as f32 * 0.618034).fract(), 0.65, 0.63, 1.),
                    ),
                    rgb(palette().warning).into(),
                    rgb(palette().background).into(),
                )
                .map(|view| view.flex_shrink_0()),
            )
            .child(workshop_waveform(id, timeline, display.fraction(), cx))
            .child(div().text_sm().child(format!(
                "{} · {} / {}",
                t(Key::PreviewSeek),
                display.elapsed,
                display.total
            )))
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
            Command::QueuedTo(_, _, p, _)
            | Command::AnswerChoice(_, _, _, p)
            | Command::SendTo(_, _, p, _)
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
        if self
            .workshop
            .send_generation(self.agent.workshop_route(request.command))
        {
            self.workshop
                .history
                .dispatched(request.thread, request.target)
        }
    }

    pub(super) fn back_from_workshop(&mut self) {
        if self.workshop.references.songs.take().is_some() {
            return;
        }
        if self.workshop.choosing_model {
            self.agent.close_workshop_models();
            self.workshop.choosing_model = false;
        } else if self.workshop.show_connection {
            self.workshop.show_connection = false;
        } else if self.workshop.confirm_forget {
            self.workshop.confirm_forget = false;
        } else if self.workshop.help.is_some() {
            self.workshop.help = None;
        } else {
            self.close_workshop();
        }
    }

    pub(super) fn close_workshop(&mut self) {
        self.resolve_transfer(false);
        self.stop_workshop_audio();
        if self.workshop.choosing_model {
            self.agent.close_workshop_models();
        }
        self.workshop.composer = None;
        self.workshop.suggestion = None;
        self.workshop.choosing_model = false;
        self.workshop.help = None;
        self.workshop.menu = None;
        self.workshop.deleting = None;
        self.close_agent_file_preview();
        for queue in self.workshop.queues.values_mut() {
            queue.paused = true;
        }
        self.workshop.references = Default::default();
        self.workshop.opening = None;
        self.workshop.correction = None;
        self.workshop.show_memory = false;
        self.workshop.confirm_forget = false;
        self.workshop.open = false;
        self.agent.select_workshop_thread(None);
        self.workshop.show_connection = false;
        // Keep draining snapshots while a composition runs behind another panel.
    }
    fn save_correction(&mut self, cx: &mut Context<Self>) {
        let state = &mut self.workshop;
        if state.pending() {
            return;
        }
        let Some(edit) = state.correction.clone() else {
            return;
        };
        if let Target::Choice(original, chosen) = &edit.target
            && !super::preference_form::valid_choice(original, &edit.text, *chosen)
        {
            state.error = Some(t(Key::PreferenceInvalid).into());
            cx.notify();
            return;
        }
        state.updating_preferences = true;
        state.error = None;
        cx.notify();
        cx.spawn(async move |view, cx| {
            let result = cx
                .background_executor()
                .spawn(async move { edit.save() })
                .await;
            let _ = view.update(cx, |v, cx| {
                let state = &mut v.workshop;
                state.updating_preferences = false;
                match result {
                    Ok(_) => {
                        state.correction = None;
                        state.send(Ok(Command::ReloadPreferences));
                    }
                    Err(err) => state.error = Some(err),
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn correction_form(&self, edit: &Correction, cx: &Context<Self>) -> Div {
        let busy = self.workshop.updating_preferences;
        let (field, save) = match edit.target {
            Target::Digest(_) => (Key::PreferenceDigestEdit, Key::PreferenceDigestSave),
            Target::Choice(..) => (Key::PreferenceRequest, Key::PreferenceSave),
        };
        let mut form = div()
            .flex()
            .flex_col()
            .gap(px(7.))
            .flex_shrink_0()
            .text_sm();
        if matches!(edit.target, Target::Digest(_)) {
            form = form.child(t(Key::PreferenceDigestEditHelp));
        }
        form = form
            .child(
                button("edit-preference-text", t(field))
                    .min_h(px(44.))
                    .when(!busy, |b| {
                        b.on_click(cx.listener(move |v, _, _, cx| {
                            let Some(edit) = &v.workshop.correction else {
                                return;
                            };
                            let text = edit.text.clone();
                            v.request_text_with_mode(
                                field,
                                &text,
                                true,
                                |v, text, cx| {
                                    if let Some(edit) = &mut v.workshop.correction {
                                        edit.text = text.into();
                                        cx.notify();
                                    }
                                },
                                cx,
                            );
                        }))
                    }),
            )
            .child(div().child(edit.text.clone()));
        if let Target::Choice(original, chosen) = &edit.target {
            form = form.child(t(Key::PreferenceChosen));
            for (i, title, description) in super::preference_form::alternatives(original) {
                form = form.child(
                    button(
                        ("preference-alternative", i),
                        format!("{title} — {description}"),
                    )
                    .h_auto()
                    .min_h(px(44.))
                    .block()
                    .py_2()
                    .when(i == *chosen, |b| b.bg(rgb(palette().selected)))
                    .when(!busy, |b| {
                        b.on_click(cx.listener(move |v, _, _, cx| {
                            if let Some(Correction {
                                target: Target::Choice(_, current),
                                ..
                            }) = &mut v.workshop.correction
                            {
                                *current = i;
                                cx.notify();
                            }
                        }))
                    }),
                );
            }
        }
        if busy {
            return form.child(t(Key::PreferenceSaving));
        }
        form.child(super::preference_form::actions(
            px(6.),
            button("cancel-correction", t(Key::Cancel))
                .min_h(px(44.))
                .on_click(cx.listener(|v, _, _, cx| {
                    v.workshop.correction = None;
                    v.workshop.error = None;
                    cx.notify();
                })),
            button("save-correction", t(save))
                .min_h(px(44.))
                .on_click(cx.listener(|v, _, _, cx| v.save_correction(cx))),
        ))
    }

    pub(super) fn render_workshop(
        &self,
        access: &Frame,
        layout: crate::gpui_roll::ConversationLayout,
        cx: &Context<Self>,
    ) -> Div {
        let state = &self.workshop;
        let row = || div().flex().flex_wrap().gap(px(6.)).flex_shrink_0();
        let mut header = row()
            .child(control(
                Some(access),
                button(
                    "exit-workshop",
                    auris_i18n::Key::WorkshopBack.get(ui_language()),
                ),
                (1 << 21) + Key::WorkshopBack as usize,
                t(Key::WorkshopBack).to_owned(),
                false,
                cx,
                |view, cx| {
                    view.back_from_workshop();
                    cx.notify();
                },
            ))
            .child(t(Key::WorkshopTitle));
        let frame = div().flex().flex_col().flex_1().min_h_0().gap(px(6.));
        if state.choosing_model
            && let Some(picker) = self.workshop_model_picker(&access.list_frame(), cx)
        {
            // The shared picker already provides navigation back to this conversation.
            return frame.child(picker);
        }
        if state.show_connection {
            return frame
                .child(header)
                .child(self.render_agent(Some(access), layout, cx));
        }
        header = header.children(self.agent.cloud_notice());
        if self.startup_open && !state.pending() {
            header = header.child(control(
                Some(access),
                button("workshop-connection", t(Key::Settings)),
                (1 << 21) + Key::Settings as usize,
                format!("{} · {}", t(Key::Settings), t(Key::VoiceSetupConnection)),
                false,
                cx,
                |view, cx| {
                    view.workshop.show_connection = true;
                    cx.notify();
                },
            ));
        }
        if let Some(name) = &state.saved {
            header = header.child(
                div()
                    .w_full()
                    .child(format!("{} · {name}", t(Key::MobileSavedLabel))),
            );
        }
        if let Some(error) = &state.error {
            header = header.child(div().w_full().child(crate::agent_errors::agent_error_text(
                error,
                ui_language(),
                true,
            )));
        }
        let activity = |key| {
            div()
                .w_full()
                .flex_shrink_0()
                .text_color(rgb(palette().accent_text))
                .child(t(key))
        };
        let Some(s) = &state.snapshot else {
            return frame.child(header).when(state.error.is_none(), |frame| {
                frame.child(activity(Key::WorkshopLoadingModels))
            });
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
            let new_songs = match &request.command {
                Command::SendTo(_, _, _, files) => files.as_slice(),
                Command::QueuedTo(_, brief, _, _) => brief.attachments.as_slice(),
                _ => &[],
            }
            .iter()
            .filter(|file| auris_agent::workshop::is_project_file(file))
            .filter_map(|file| file.file_stem())
            .map(|stem| {
                Key::WorkshopInputProject
                    .get(ui_language())
                    .replace("{title}", &stem.to_string_lossy())
            });
            let songs = s
                .document
                .inputs
                .iter()
                .map(|input| super::workshop_ui::input_label(input, ui_language()))
                .chain(new_songs)
                .collect::<Vec<_>>();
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
                .when(!songs.is_empty(), |body| {
                    body.child(div().flex_shrink_0().child(t(Key::WorkshopShareSongs)))
                        .children(
                            songs
                                .into_iter()
                                .map(|label| div().flex_shrink_0().child(label)),
                        )
                })
                .child(
                    row()
                        .flex_shrink_0()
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
            header = header.child(div().w_full().child(crate::agent_errors::agent_error_text(
                error,
                ui_language(),
                true,
            )));
        }
        if let Some(edit) = &state.correction {
            return frame.child(header).child(
                div()
                    .id("preference-editor")
                    .flex()
                    .flex_col()
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .child(self.correction_form(edit, cx)),
            );
        }
        let doc = &s.document;
        let pending = state.pending();
        if let Some((thread, entries)) = &state.references.songs
            && thread == &doc.thread_id
        {
            let songs = access.list_frame();
            return frame
                .child(header)
                .child(Frame::attachment_notice(
                    Some(access),
                    1,
                    t(Key::WorkshopAttachProjectHint),
                ))
                .child(
                    div()
                        .id("workshop-songs")
                        .track_scroll(&songs.scroll)
                        .flex()
                        .flex_col()
                        .flex_1()
                        .min_h_0()
                        .overflow_y_scroll()
                        .gap(px(6.))
                        .when(entries.is_empty(), |list| {
                            list.child(songs.status(Key::MobileNoProjects))
                        })
                        .children(entries.iter().enumerate().map(|(idx, entry)| {
                            control(
                                Some(&songs),
                                button(("workshop-song", idx), "")
                                    .child(
                                        div()
                                            .flex_1()
                                            .min_w_0()
                                            .text_ellipsis()
                                            .child(entry.name().to_owned()),
                                    )
                                    .flex_shrink_0()
                                    .min_h(px(44.)),
                                (1 << 20) + idx,
                                entry.name().to_owned(),
                                false,
                                cx,
                                move |v, cx| {
                                    v.attach_workshop_song(idx);
                                    cx.notify();
                                },
                            )
                        })),
                );
        }
        if !pending {
            header = header.child(control(
                Some(access),
                button("workshop-new", t(Key::WorkshopNewThread)),
                (1 << 21) + Key::WorkshopNewThread as usize,
                t(Key::WorkshopNewThread).to_owned(),
                false,
                cx,
                |v, cx| {
                    v.stop_workshop_audio();
                    v.close_agent_file_preview();
                    v.workshop.send(Ok(Command::NewThread));
                    cx.notify();
                },
            ));
            if s.planning || !s.progress.is_empty() {
                header = header.child(control(
                    Some(access),
                    button("workshop-stop", t(Key::WorkshopCancel)),
                    (1 << 21) + Key::WorkshopCancel as usize,
                    t(Key::WorkshopCancel).to_owned(),
                    false,
                    cx,
                    |v, cx| {
                        if let Some(s) = &v.workshop.snapshot
                            && let Some(queue) = v.workshop.queues.get_mut(&s.document.thread_id)
                        {
                            queue.paused = true;
                        }
                        v.workshop.send(Ok(Command::Stop(None)));
                        cx.notify();
                    },
                ));
            }
            {
                header = header.child(control(
                    Some(access),
                    button("workshop-attach-song", t(Key::WorkshopAttachProject)),
                    Key::WorkshopAttachProject as usize,
                    t(Key::WorkshopAttachProject).to_owned(),
                    false,
                    cx,
                    |v, cx| {
                        v.choose_workshop_song();
                        cx.notify();
                    },
                ));
                header = header.child(control(
                    Some(access),
                    button("workshop-attach", t(Key::AttachFiles)),
                    Key::AttachFiles as usize,
                    t(Key::AttachFiles).to_owned(),
                    false,
                    cx,
                    |view, cx| {
                        view.workshop.error = view.pick_workshop_reference().err();
                        cx.notify();
                    },
                ));
            }
        }
        if state.listening.is_some() || state.preparing.is_some() {
            header = header.child(control(
                Some(access),
                button("stop-workshop-audio", t(Key::AgentStop)),
                (1 << 21) + Key::AgentStop as usize,
                t(Key::AgentStop).to_owned(),
                false,
                cx,
                |v, cx| {
                    v.stop_workshop_audio();
                    v.close_agent_file_preview();
                    cx.notify();
                },
            ));
        }
        let reading = access.scrolling(&state.scroll);
        let mut body = div()
            .id("workshop-scroll")
            .track_scroll(&state.scroll)
            .flex()
            .flex_col()
            .flex_1()
            .min_h_0()
            .overflow_y_scroll()
            .gap(px(7.))
            .children(self.workshop_files(&reading, doc, pending, cx));
        let idle = !pending && !s.planning && s.progress.is_empty();
        if idle && self.agent.can_switch_conversation() && !state.show_memory {
            body = body.child(control(
                Some(&reading),
                crate::gpui_agent::model_row("workshop-model", self.agent.workshop_profile_label()),
                1 << 21,
                self.agent.workshop_profile_label(),
                false,
                cx,
                |view, cx| {
                    if view.workshop.pending()
                        || !view.agent.can_switch_conversation()
                        || view
                            .workshop
                            .snapshot
                            .as_ref()
                            .is_none_or(|s| s.planning || !s.progress.is_empty())
                    {
                        return;
                    }
                    match view.agent.workshop_control("/model") {
                        Ok(_) => {
                            view.workshop.choosing_model = view.agent.workshop_models_open();
                            view.watch_agent_if_needed(cx);
                        }
                        Err(error) => view.workshop.error = Some(error),
                    }
                    cx.notify();
                },
            ));
        }
        if s.planning {
            header = header.child(activity(Key::WorkshopPlanning));
        }
        if idle && doc.messages.is_empty() && doc.rounds.is_empty() && !state.show_memory {
            body = body.child(
                super::workshop_ui::greeting(
                    px(5.),
                    |key| {
                        reading.readable(
                            div().text_size(crate::gpui::rems(18. / 16.)).child(t(key)),
                            6,
                            t(key).to_owned(),
                        )
                    },
                    |key| {
                        reading.readable(
                            div()
                                .text_size(crate::gpui::rems(13. / 16.))
                                .text_color(rgb(palette().muted))
                                .child(t(key)),
                            7,
                            t(key).to_owned(),
                        )
                    },
                )
                .flex_shrink_0()
                .p(px(10.))
                .rounded(px(10.))
                .bg(rgb(palette().surface)),
            );
        }
        if idle && !doc.rounds.is_empty() {
            let thread = doc.thread_id.clone();
            body = body.child(control(
                Some(&reading),
                button("workshop-more", t(Key::WorkshopMoreCandidates))
                    .h_auto()
                    .block()
                    .min_h(px(44.))
                    .py_2()
                    .flex_shrink_0(),
                (1 << 21) + Key::WorkshopMoreCandidates as usize,
                t(Key::WorkshopMoreCandidates).to_owned(),
                false,
                cx,
                move |v, cx| {
                    let state = &mut v.workshop;
                    let Some(snapshot) = &state.snapshot else {
                        return;
                    };
                    let doc = &snapshot.document;
                    if state.pending()
                        || snapshot.planning
                        || !snapshot.progress.is_empty()
                        || doc.thread_id != thread
                    {
                        return;
                    }
                    let mut draft = doc.draft.clone();
                    if let Some(prefix) = super::workshop_ui::more_candidates_prefix(
                        &draft,
                        t(Key::WorkshopMoreCandidatesRequest),
                    ) {
                        draft.insert_str(0, &prefix);
                    }
                    let thread = thread.clone();
                    v.request_text_with_mode(
                        Key::WorkshopMoreCandidates,
                        &draft,
                        true,
                        move |v, text, cx| {
                            let state = &mut v.workshop;
                            let Some(snapshot) = &state.snapshot else {
                                return;
                            };
                            if !state.open
                                || state.pending()
                                || snapshot.document.thread_id != thread
                                || snapshot.planning
                                || !snapshot.progress.is_empty()
                            {
                                return;
                            }
                            let files = snapshot.document.draft_attachments.clone();
                            state.send(Ok(Command::ThreadDraft(thread, text.into(), files)));
                            cx.notify();
                        },
                        cx,
                    );
                },
            ));
        }
        if let Some(help) = &state.help {
            body = body.child(div().flex_shrink_0().child(help.clone()));
        }
        body = body.child(control(
            Some(&reading),
            button("workshop-history", t(Key::WorkshopMemoryView))
                .min_h(px(44.))
                .flex_shrink_0(),
            (1 << 21) + Key::WorkshopMemoryView as usize,
            t(Key::WorkshopMemoryView).to_owned(),
            state.show_memory,
            cx,
            |v, cx| {
                v.workshop.show_memory ^= true;
                v.workshop.confirm_forget = false;
                cx.notify();
            },
        ));
        if state.show_memory {
            let enabled = s.preferences.enabled;
            let toggle = button(
                "workshop-memory",
                format!(
                    "{} {}",
                    if enabled { "[x]" } else { "[ ]" },
                    t(Key::WorkshopMemory)
                ),
            )
            .min_h(px(44.))
            .flex_shrink_0();
            body = body.child(toggle.when(idle, |b| {
                b.on_click(cx.listener(move |v, _, _, cx| {
                    v.workshop.send(Ok(Command::Memory(!enabled)));
                    cx.notify();
                }))
            }));
            // The archived choices can outlive an emptied digest.
            if idle {
                let confirming = state.confirm_forget;
                body = body.child(
                    row()
                        .when(confirming, |r| {
                            r.child(
                                button("cancel-forget", t(Key::Cancel))
                                    .min_h(px(44.))
                                    .on_click(cx.listener(|v, _, _, cx| {
                                        v.workshop.confirm_forget = false;
                                        cx.notify();
                                    })),
                            )
                        })
                        .child(
                            button("clear-memory", t(Key::WorkshopForget))
                                .min_h(px(44.))
                                .when(confirming, |b| b.bg(rgb(palette().danger_soft())))
                                .on_click(cx.listener(move |v, _, _, cx| {
                                    if confirming
                                        && v.workshop.confirm_forget
                                        && !v.workshop.pending()
                                    {
                                        v.workshop.send(Ok(Command::Forget));
                                    }
                                    v.workshop.confirm_forget = !confirming;
                                    cx.notify();
                                })),
                        ),
                );
            }
            body = body.child(super::workshop_ui::memory_list(
                &s.preferences,
                px(7.),
                |digest| {
                    div()
                        .text_sm()
                        .child(t(Key::PreferenceDigest))
                        .child(div().child(digest.clone()))
                        .when(s.preferences.digest_edited, |d| {
                            d.child(div().child(t(Key::PreferenceDigestEdited)))
                        })
                        .when(idle, |d| {
                            d.child(
                                button("edit-digest", t(Key::PreferenceDigestEdit))
                                    .min_h(px(44.))
                                    .on_click(cx.listener(move |v, _, _, cx| {
                                        v.workshop.confirm_forget = false;
                                        v.workshop.correction = Some(Correction {
                                            target: Target::Digest(digest.clone()),
                                            text: digest.clone(),
                                        });
                                        cx.notify();
                                    })),
                            )
                        })
                },
                |index, title, selection| {
                    let conversation = selection.conversation.clone();
                    let candidate = selection.candidate;
                    div()
                        .flex()
                        .flex_col()
                        .flex_shrink_0()
                        .text_sm()
                        .child(title)
                        .child(selection.context.clone())
                        .when(idle, |d| {
                            let original = selection.clone();
                            d.child(
                                button(("edit-choice", index), t(Key::PreferenceEdit))
                                    .min_h(px(44.))
                                    .on_click(cx.listener(move |v, _, _, cx| {
                                        v.workshop.confirm_forget = false;
                                        v.workshop.correction = Some(Correction {
                                            target: Target::Choice(
                                                original.clone(),
                                                original.chosen,
                                            ),
                                            text: original.context.clone(),
                                        });
                                        cx.notify();
                                    })),
                            )
                            .child(
                                button(("forget-choice", index), t(Key::WorkshopForgetChoice))
                                    .min_h(px(44.))
                                    .on_click(cx.listener(move |v, _, _, cx| {
                                        v.workshop.confirm_forget = false;
                                        v.workshop.send(Ok(Command::ForgetChoice(
                                            conversation.clone(),
                                            candidate,
                                        )));
                                        cx.notify();
                                    })),
                            )
                        })
                },
            ));
        }
        body = body.child(t(Key::WorkshopThreads));
        if s.threads.iter().any(|thread| thread.archived) {
            body = body.child(
                row().child(
                    button("toggle-workshop-archive", t(Key::WorkshopArchivedThreads))
                        .when(state.archived, |b| b.bg(rgb(palette().selected)))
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
            let mut item = button(("workshop-thread", i), title.clone());
            if active {
                item =
                    reading.read_only(item.bg(rgb(palette().selected)), (1 << 25) + i, title, true);
            } else if !pending {
                item = control(
                    Some(&reading),
                    item,
                    (1 << 19) + i,
                    title,
                    false,
                    cx,
                    move |v, cx| {
                        v.stop_workshop_audio();
                        v.close_agent_file_preview();
                        v.workshop.send(Ok(Command::OpenThread(id.clone())));
                        cx.notify();
                    },
                );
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
                                            v.workshop.pending_model_delete = Some(key.clone());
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
                                            Key::WorkshopRenameThread,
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
        if !doc.messages.is_empty() {
            let thread = doc.thread_id.clone();
            body = body.child(control(
                Some(&reading),
                button("workshop-select-text", t(Key::AgentSelectText)).flex_shrink_0(),
                (1 << 21) + Key::AgentSelectText as usize,
                t(Key::AgentSelectText).to_owned(),
                false,
                cx,
                move |view, cx| {
                    let state = &mut view.workshop;
                    let Some(doc) = state
                        .snapshot
                        .as_ref()
                        .map(|s| &s.document)
                        .filter(|doc| doc.thread_id == thread)
                    else {
                        return;
                    };
                    let mut text = String::new();
                    for message in &doc.messages {
                        if !text.is_empty() {
                            text.push_str("\n\n");
                        }
                        let (role, line) = workshop_transcript_line(message);
                        text.push_str(role);
                        text.push('\n');
                        text.push_str(&line);
                    }
                    if let Err(error) = crate::gpui_android::select_text(&text) {
                        state.error = Some(error);
                        cx.notify();
                    }
                },
            ));
        }
        for (index, message) in doc.messages.iter().enumerate() {
            let (role, text) = workshop_transcript_line(message);
            body = body.child(
                reading.readable(
                    div()
                        .flex_shrink_0()
                        .p(px(6.))
                        .bg(rgb(if message.user {
                            palette().soft
                        } else {
                            palette().surface
                        }))
                        .child(crate::agent_messages::workshop_message(
                            ("song-workshop-message", index),
                            message.user,
                            message.text.clone(),
                        )),
                    16 + index,
                    format!("{role} · {text}"),
                ),
            );
            if !message.user
                && let Some(card) = &message.choices
            {
                let thread = doc.thread_id.clone();
                let open = index + 1 == doc.messages.len();
                let picked = if open {
                    state
                        .choice_picks
                        .as_ref()
                        .filter(|(id, at, _)| *id == thread && *at == index)
                        .map(|(_, _, picks)| picks.clone())
                        .unwrap_or_default()
                } else {
                    doc.messages
                        .get(index + 1)
                        .filter(|reply| reply.user)
                        .map(|reply| card.picked_by(&reply.text))
                        .unwrap_or_default()
                };
                body = body.child(self.choice_rows(
                    Some(&reading),
                    index,
                    format!("song-choices-{index}"),
                    card,
                    &picked,
                    open,
                    open && idle,
                    cx,
                    move |view, option, cx| view.workshop_choice(&thread, index, option, cx),
                ));
            }
            for (slot, file) in message.attachments.iter().enumerate() {
                let thread = doc.thread_id.clone();
                let file = file.clone();
                body = body.child(control(
                    Some(&reading),
                    button(
                        crate::gpui::ElementId::Name(
                            format!("workshop-file-{index}-{slot}").into(),
                        ),
                        attachment_label(&file, false, ""),
                    )
                    .flex_shrink_0(),
                    (5 << 28) + (1 << 26) + (index & 0xffff) * 1024 + slot,
                    attachment_label(&file, false, ""),
                    false,
                    cx,
                    move |view, cx| {
                        view.stop_workshop_audio();
                        view.workshop.error = view
                            .open_workshop_reference(&thread, file.clone(), cx)
                            .err();
                        cx.notify();
                    },
                ));
            }
            body = body.children(
                super::workshop_ui::message_inputs(doc, index, ui_language())
                    .map(|(_, label)| div().flex_shrink_0().child(label)),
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
                .bg(rgb(palette().surface));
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
                    .bg(rgb(if accent {
                        palette().selected
                    } else {
                        palette().raised
                    }))
                    .child(label)
            });
            card = card.children(candidate_header(
                s,
                candidate,
                badges,
                px(5.),
                rgb(palette().muted).into(),
                |field, row| {
                    let (copy_id, _, text) = field.content(candidate);
                    let content = div()
                        .flex_1()
                        .min_w_0()
                        .when(field == CandidateField::Concept, |d| {
                            d.text_sm().text_color(rgb(palette().muted))
                        })
                        .child(text.to_owned());
                    row.flex_shrink_0()
                        .child(content)
                        .child(self.workshop_copy_button(
                            &doc.thread_id,
                            id,
                            copy_id.to_owned(),
                            text.to_owned(),
                            cx,
                        ))
                },
            ));
            let running = s.progress.contains_key(&id);
            if let Some(label) = candidate_activity(s, id, |key| t(key)) {
                card = card.child(
                    div()
                        .text_color(rgb(palette().accent_text))
                        .child(label.to_owned()),
                );
            } else if let Some(error) = &candidate.error {
                card = card.child(crate::agent_errors::agent_error_text(
                    error,
                    ui_language(),
                    true,
                ));
            }
            if let Some(row) = super::workshop_ui::production_breakdown(
                s,
                candidate,
                ui_language(),
                px(6.),
                |part| div().text_sm().text_color(rgb(palette().muted)).child(part),
            ) {
                let key = (doc.thread_id.clone(), id);
                let expanded = state.timing_help.as_ref() == Some(&key);
                card = card
                    .child(
                        row.id(("song-timing", id as usize))
                            .items_center()
                            .min_h(px(44.))
                            .child(
                                div()
                                    .text_color(rgb(palette().accent_text))
                                    .child(if expanded { "−" } else { "?" }),
                            )
                            .on_click(cx.listener(move |v, _, _, cx| {
                                v.workshop.timing_help = (!expanded).then(|| key.clone());
                                cx.notify();
                            })),
                    )
                    .when(expanded, |card| {
                        card.child(
                            div()
                                .text_sm()
                                .text_color(rgb(palette().muted))
                                .child(t(Key::WorkshopTimingTip)),
                        )
                    });
            }
            if !candidate.tools.is_empty() {
                use super::workshop_ui::{tool_counts, tool_details};
                use crate::workshop_tools::{failure_copy, failure_label, tool_summary};
                let key = (doc.thread_id.clone(), id);
                let opened = state.expanded_tools.contains(&key);
                let (total, label) = tool_summary(candidate.tools.values(), t);
                card = card.child(
                    super::disclosure_button(("song-tools-toggle", id as usize), label, opened)
                        .when(total.failed > 0, |d| d.text_color(rgb(palette().danger)))
                        .on_click(cx.listener(move |v, _, _, cx| {
                            let expanded = &mut v.workshop.expanded_tools;
                            if !expanded.remove(&key) {
                                expanded.insert(key.clone());
                                if total.failed > 0 {
                                    v.workshop
                                        .send(Ok(Command::ToolFailures(key.0.clone(), id)));
                                }
                            }
                            cx.notify();
                        })),
                );
                if opened {
                    let template = t(Key::WorkshopToolCounts);
                    card = card.child(
                        tool_details(
                            s,
                            candidate,
                            px(5.),
                            tool_counts(template, &total),
                            |name, usage, elapsed, reason| {
                                let time = super::workshop_ui::tool_elapsed(ui_language(), elapsed);
                                div()
                                    .flex()
                                    .flex_col()
                                    .min_w_0()
                                    .flex_shrink_0()
                                    .child(
                                        div()
                                            .flex()
                                            .items_center()
                                            .gap(px(5.))
                                            .child(div().flex_1().min_w_0().child(name.to_owned()))
                                            .children(
                                                (usage.failed > 0)
                                                    .then(|| {
                                                        failure_copy(ui_language(), name, reason)
                                                    })
                                                    .flatten()
                                                    .map(|value| {
                                                        self.workshop_copy_button(
                                                            &doc.thread_id,
                                                            id,
                                                            format!("song-copy-failure-{name}"),
                                                            value,
                                                            cx,
                                                        )
                                                    }),
                                            ),
                                    )
                                    .when_some(time, |row, label| {
                                        row.child(
                                            div().text_color(rgb(palette().muted)).child(label),
                                        )
                                    })
                                    .child(
                                        div()
                                            .text_color(rgb(palette().muted))
                                            .child(tool_counts(template, usage)),
                                    )
                                    .children((usage.failed > 0).then(|| {
                                        div()
                                            .min_w_0()
                                            .text_sm()
                                            .child(failure_label(ui_language(), reason))
                                    }))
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
                card = card.child(
                    div()
                        .text_sm()
                        .text_color(rgb(palette().muted))
                        .child(count),
                );
            }
            if exhausted {
                card = card.child(div().text_sm().child(t(Key::WorkshopRecoveryLimit)));
            }
            if let Some(source) = state
                .captured
                .as_ref()
                .filter(|c| c.id == id)
                .cloned()
                .or_else(|| Audition::latest(s, id))
            {
                card = card.child(self.workshop_player(source, cx));
            }
            if let Some(song) = s.candidates.get(&id) {
                let lyrics = song.lyrics();
                if !lyrics.is_empty() {
                    card = card
                        .child(
                            div()
                                .text_sm()
                                .text_color(rgb(palette().muted))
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
                        let label = doc.candidate_label(id).unwrap_or_default();
                        let song = candidate.direction.title.clone();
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
                                            crate::gpui_text_input::DialogTitle::new(|lang| {
                                                Key::WorkshopFeedbackTitle
                                                    .get(lang)
                                                    .replace("{label}", &label)
                                                    .replace("{song}", &song)
                                            }),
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
            let loaded = s.candidates.contains_key(&id);
            if candidate.ready && !pending && !loaded && !running {
                card = card.child(
                    button(("load-workshop", id as usize), t(Key::MobileLoad)).on_click(
                        cx.listener(move |v, _, _, cx| {
                            v.workshop.send(Ok(Command::View(round)));
                            cx.notify();
                        }),
                    ),
                );
            }
            if let Some(err) = s.preview_errors.get(&id) {
                card = card.child(err.clone());
            }
            let source = CandidateProject::for_entry(s, candidate, pending);
            let controls = action.controls(
                pending,
                loaded,
                source.is_some(),
                s.planning
                    || !s.progress.is_empty()
                    || !self.can_use_workshop_candidate()
                    || self
                        .editor
                        .as_ref()
                        .is_ok_and(|e| e.session().is_recording()),
            );
            let control = |name: &'static str, key, enabled: bool| {
                button((name, id as usize), t(key))
                    .block()
                    .min_h(px(44.))
                    .h_auto()
                    .py_2()
                    .max_w_full()
                    .text_sm()
                    .when(!enabled, |b| b.opacity(0.45))
            };
            let select = control("workshop-continue", Key::WorkshopContinue, controls.select).when(
                controls.select,
                |b| {
                    let message = super::workshop_ui::selection_message(
                        doc,
                        candidate,
                        t(Key::WorkshopSelectionRequest),
                    );
                    b.on_click(cx.listener(move |v, _, _, cx| {
                        v.request_model(
                            v.agent
                                .workshop_preferences()
                                .map(|p| Command::Select(id, Box::new(p), message.clone())),
                        );
                        cx.notify();
                    }))
                },
            );
            let open = control("workshop-use", Key::WorkshopOpenEditor, controls.open).when(
                controls.open,
                |b| {
                    let source = source.clone();
                    let thread = doc.thread_id.clone();
                    b.on_click(cx.listener(move |v, _, _, cx| {
                        if let Some(source) = &source {
                            v.open_workshop_candidate(id, thread.clone(), source.clone(), cx);
                        }
                    }))
                },
            );
            let retry = control("workshop-action", action.key(), controls.retry).when(
                controls.retry,
                |b| {
                    b.on_click(cx.listener(move |v, _, _, cx| {
                        let prefs = if running {
                            Ok(Default::default())
                        } else {
                            v.agent.workshop_preferences()
                        };
                        v.request_model(prefs.map(|p| action.command(p)));
                        cx.notify();
                    }))
                },
            );
            let save = control("workshop-save", Key::WorkshopSave, controls.save).when_some(
                source,
                |b, source| {
                    let thread = doc.thread_id.clone();
                    let initial = candidate.direction.title.clone();
                    b.on_click(cx.listener(move |v, _, _, cx| {
                        let source = source.clone();
                        let thread = thread.clone();
                        v.request_text(
                            Key::WorkshopSave,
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
                                        .spawn(async move { job().map_err(|err| err.to_string()) })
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
                    }))
                },
            );
            let buttons = super::workshop_ui::candidate_actions(px(6.), select, open, retry, save);
            if controls.open && !self.startup_open {
                card = card.child(
                    div()
                        .text_sm()
                        .text_color(rgb(palette().muted))
                        .child(format!(
                            "{} · {}",
                            t(Key::WorkshopOpenEditor),
                            t(Key::AgentApprovalReplaces)
                        )),
                );
            }
            body = body.child(card.child(buttons));
        }
        let queue = self.workshop_queue_view(layout.queue_height, cx);
        let frame = if layout.side_controls {
            let tools = div()
                .flex()
                .flex_col()
                .gap(px(6.))
                .child(header)
                .children(queue);
            frame.child(layout.split("workshop-side-controls", tools, body.min_w_0()))
        } else if layout.scroll_controls {
            frame
                .child(
                    div()
                        .id("workshop-short-controls")
                        .max_h(crate::gpui::relative(0.33))
                        .overflow_y_scroll()
                        .child(header)
                        .children(queue),
                )
                .child(body)
        } else {
            frame.child(header).child(body).children(queue)
        };
        frame
            .when(!pending || state.composer.is_some(), |frame| {
                frame.child(crate::gpui_agent::inline_composer(
                    layout,
                    state.composer.is_none().then_some(doc.draft.as_str()),
                    state.examples.placeholder(),
                    t(state.submit_label()),
                    cx,
                    Self::focus_workshop_composer,
                    |view, cx| {
                        let Some(snapshot) = &view.workshop.snapshot else {
                            return;
                        };
                        let text = snapshot.document.draft.clone();
                        if text.trim().is_empty() {
                            view.focus_workshop_composer(cx);
                        } else {
                            view.submit_workshop_text(text, cx);
                        }
                    },
                ))
            })
            .children(self.render_agent_file_preview(Some(access), cx))
    }
}

impl PianoRoll {
    fn open_workshop_candidate(
        &mut self,
        id: u64,
        thread: String,
        source: CandidateProject,
        cx: &mut Context<Self>,
    ) {
        if self.workshop.pending() || !self.can_use_workshop_candidate() {
            return;
        }
        let Some(snapshot) = self.workshop.snapshot.as_ref() else {
            return;
        };
        if snapshot.planning
            || !snapshot.progress.is_empty()
            || !source.is_current(snapshot, &thread, id)
        {
            return;
        }
        let selected = snapshot.document.selected;
        let from_startup = self.startup_open;
        let current = |view: &Self| {
            view.editor
                .as_ref()
                .ok()
                .map(|editor| (editor.document().to_owned(), editor.session().revision()))
        };
        let project = current(self);
        if !from_startup && project.is_none() {
            return;
        }
        self.stop_workshop_audio();
        self.close_agent_file_preview();
        self.workshop.opening = Some(cx.spawn(async move |view, cx| {
            let load = source.clone();
            let draft = cx
                .background_executor()
                .spawn(async move { load.draft().map_err(|err| err.to_string()) })
                .await;
            let _ = view.update(cx, |v, cx| {
                if let Some(job) = v.workshop.opening.take() {
                    job.detach();
                }
                let result = v.agent.can_leave_project().and_then(|_| {
                    let snapshot = v.workshop.snapshot.as_ref().ok_or(
                        auris_i18n::Key::MobileNoSongConversation
                            .get(crate::gpui_roll::ui_language()),
                    )?;
                    if !v.workshop.open
                        || v.workshop.pending()
                        || snapshot.planning
                        || !snapshot.progress.is_empty()
                        || !v.can_use_workshop_candidate()
                        || v.startup_open != from_startup
                        || current(v) != project
                        || snapshot.document.selected != selected
                        || !source.is_current(snapshot, &thread, id)
                    {
                        return Err(auris_i18n::Key::MobileCandidateChanged
                            .get(crate::gpui_roll::ui_language())
                            .into());
                    }
                    let library = v.agent.workshop_store()?;
                    let mut conversation = snapshot.document.clone();
                    conversation.selected = Some(id);
                    let draft = draft?;
                    if from_startup {
                        v.prepare_project_switch().map_err(|e| e.to_string())?;
                        let editor = v
                            .project_library()
                            .and_then(|projects| projects.workshop_project(draft))
                            .map_err(|e| e.to_string())?;
                        v.replace_project(Ok(editor));
                    } else {
                        v.editor
                            .as_mut()
                            .map_err(|_| crate::gpui_roll::open_project_first().to_string())?
                            .adopt_workshop(draft)
                            .map_err(|e| e.to_string())?;
                    }
                    Ok((library, conversation))
                });
                match result {
                    Ok((library, conversation)) => {
                        v.reset_score_views();
                        v.close_workshop();
                        v.open_workshop_conversation(library, conversation, cx);
                        v.show_panel(super::Panel::Roll, cx);
                    }
                    Err(e) => v.workshop.error = Some(e),
                }
                cx.notify();
            });
        }));
        cx.notify();
    }

    fn choose_workshop_song(&mut self) {
        if self.workshop.pending() {
            return;
        }
        let Some(snapshot) = &self.workshop.snapshot else {
            return;
        };
        let thread = snapshot.document.thread_id.clone();
        match self
            .project_library()
            .and_then(|library| library.entries(false))
        {
            Ok(entries) => {
                self.workshop.references.songs = Some((thread, entries));
                self.workshop.error = None;
            }
            Err(error) => self.workshop.error = Some(error.to_string()),
        }
    }
    fn attach_workshop_song(&mut self, index: usize) {
        let state = &mut self.workshop;
        let Some((thread, entries)) = state.references.songs.take() else {
            return;
        };
        let Some(entry) = entries.get(index) else {
            return;
        };
        let Some(doc) = state.snapshot.as_ref().map(|s| &s.document) else {
            return;
        };
        if state.pending() || doc.thread_id != thread {
            return;
        }
        let mut files = doc.draft_attachments.clone();
        let path = entry.workshop_document().to_owned();
        if !files.contains(&path) {
            if files.len() >= auris_agent::ATTACHMENT_COUNT_LIMIT {
                state.error = Some(t(Key::AgentAttachmentLimit).into());
                return;
            }
            if let Err(error) = state.check_draft_songs(doc, Some(&path)) {
                state.error = Some(error);
                return;
            }
            files.push(path);
        }
        state.references.approved.allow_project(&thread, entry);
        state.send(Ok(Command::ThreadDraft(thread, doc.draft.clone(), files)));
    }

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
            Err(mpsc::TryRecvError::Disconnected) => Err(auris_i18n::Key::MobileFilePickerClosed
                .get(crate::gpui_roll::ui_language())
                .into()),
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

    fn workshop_choice(
        &mut self,
        thread: &str,
        index: usize,
        option: Option<usize>,
        cx: &mut Context<Self>,
    ) {
        let state = &mut self.workshop;
        let Some(s) = &state.snapshot else { return };
        if !state.open
            || state.pending()
            || state.transfer.is_some()
            || s.planning
            || !s.progress.is_empty()
            || s.document.thread_id != thread
            || index + 1 != s.document.messages.len()
        {
            return;
        }
        let Some(card) = &s.document.messages[index].choices else {
            return;
        };
        let mut picked = state
            .choice_picks
            .take()
            .filter(|(id, at, _)| id == thread && *at == index)
            .map(|(_, _, picks)| picks)
            .unwrap_or_default();
        if let Some(option) = option {
            if card.multiple {
                card.toggle_pick(&mut picked, option);
                state.choice_picks = Some((thread.into(), index, picked));
                cx.notify();
                return;
            }
            picked = vec![option];
        }
        if !card.accepts(&picked) {
            return;
        }
        let command = self
            .agent
            .workshop_preferences()
            .map(|prefs| Command::AnswerChoice(thread.into(), index, picked, Box::new(prefs)));
        self.request_model(command);
        cx.notify();
    }

    fn focus_workshop_composer(&mut self, cx: &mut Context<Self>) {
        let state = &mut self.workshop;
        let Some(s) = &state.snapshot else { return };
        if state.pending() {
            return;
        }
        match crate::gpui_text_input::focus_composer(
            state.examples.placeholder(),
            &s.document.draft,
            state.submit_label(),
            &self.agent.workshop_commands(),
            (!s.planning && s.progress.is_empty()).then_some(Key::MobileBriefSuggest),
        ) {
            Ok(receiver) => {
                state.composer = Some((s.document.thread_id.clone(), receiver));
                state.error = None;
                state.help = None;
            }
            Err(error) => state.error = Some(error),
        }
        cx.notify();
    }

    fn poll_brief_assist(&mut self, cx: &mut Context<Self>) {
        use crate::gpui_text_input::{show_brief_result, take_brief_request};
        let state = &mut self.workshop;
        if !state.open {
            return;
        }
        let Some(snapshot) = &state.snapshot else {
            return;
        };
        let empty = state.composer.is_none() && snapshot.document.draft.is_empty();
        if state.examples.tick(empty, std::time::Instant::now()) {
            cx.notify();
        }
        let Some((thread, _)) = &state.composer else {
            state.suggestion = None;
            return;
        };
        if thread != &snapshot.document.thread_id
            || snapshot.planning
            || !snapshot.progress.is_empty()
        {
            if let Some((id, _)) = state.suggestion.take() {
                show_brief_result(id, None);
            }
            if let Some((id, _)) = take_brief_request() {
                show_brief_result(id, None);
            }
            return;
        }
        if let Some((id, draft)) = take_brief_request() {
            state.suggestion = None;
            if !draft.is_empty() {
                match self.agent.suggest_brief(draft) {
                    Ok(job) => state.suggestion = Some((id, job)),
                    Err(_) => show_brief_result(id, None),
                }
            }
        }
        if let Some((id, job)) = &state.suggestion
            && let Some(result) = job.poll()
        {
            show_brief_result(*id, result.ok().flatten().as_deref());
            state.suggestion = None;
        }
    }

    fn poll_workshop_composer(&mut self, cx: &mut Context<Self>) {
        let state = &mut self.workshop;
        if state.choosing_model && !self.agent.workshop_models_open() {
            state.choosing_model = false;
            state.scroll.set_offset(Default::default());
            cx.notify();
        }
        let Some((thread, receiver)) = &state.composer else {
            return;
        };
        let value = match receiver.try_recv() {
            Err(mpsc::TryRecvError::Empty) => return,
            Err(mpsc::TryRecvError::Disconnected) => None,
            Ok(value) => value,
        };
        let thread = thread.clone();
        state.composer = None;
        cx.notify();
        let Some(value) = value else { return };
        let Some(s) = &state.snapshot else { return };
        if !state.open || s.document.thread_id != thread || state.pending() {
            return;
        }
        if let Some(text) = value.strip_prefix('S')
            && !text.trim().is_empty()
        {
            self.submit_workshop_text(text.to_owned(), cx);
        } else if let Some(text) = value.strip_prefix(['D', 'S']) {
            let files = s.document.draft_attachments.clone();
            state.send(Ok(Command::ThreadDraft(thread, text.into(), files)));
        }
    }

    fn submit_workshop_text(&mut self, text: String, cx: &mut Context<Self>) {
        let Some(s) = &self.workshop.snapshot else {
            return;
        };
        if !self.workshop.open || self.workshop.pending() {
            return;
        }
        let thread = s.document.thread_id.clone();
        let files = s.document.draft_attachments.clone();
        self.workshop.help = None;
        if text.trim().starts_with('/') {
            let result = if (s.planning || !s.progress.is_empty()) && text.trim() != "/help" {
                Err(t(Key::AgentSlashBusy).to_owned())
            } else {
                self.agent.workshop_control(text.trim())
            };
            match result {
                Ok(help) => {
                    self.workshop.scroll.set_offset(Default::default());
                    if help.is_none() {
                        // Model and effort commands report the result in the profile button.
                        self.workshop.show_memory = false;
                        self.workshop.confirm_forget = false;
                    }
                    self.workshop.help = help;
                    self.workshop.choosing_model = self.agent.workshop_models_open();
                    if self.workshop.choosing_model {
                        self.watch_agent_if_needed(cx);
                    }
                    self.workshop
                        .send(Ok(Command::ThreadDraft(thread, String::new(), files)));
                }
                Err(error) => {
                    self.workshop
                        .send(Ok(Command::ThreadDraft(thread, text, files)));
                    self.workshop.error = Some(error);
                }
            }
        } else if self.workshop.should_queue() {
            if let Err(error) = self.queue_workshop_text(&thread, &text) {
                self.workshop
                    .send(Ok(Command::ThreadDraft(thread, text, files)));
                self.workshop.error = Some(error);
            }
        } else {
            let command = self.workshop_submission(&thread).map(|(prefs, files)| {
                Command::SendTo(thread.clone(), text.clone(), Box::new(prefs), files)
            });
            self.request_model(command);
            if let Some(error) = self.workshop.error.take() {
                self.workshop
                    .send(Ok(Command::ThreadDraft(thread, text, files)));
                self.workshop.error = Some(error);
            }
        }
        cx.notify();
    }

    fn workshop_submission(
        &self,
        thread: &str,
    ) -> Result<(auris_session::AgentPreferences, Vec<PathBuf>), String> {
        let doc = &self
            .workshop
            .snapshot
            .as_ref()
            .ok_or(t(Key::WorkshopThreadUnavailable))?
            .document;
        self.workshop.check_draft_songs(doc, None)?;
        self.check_workshop_files(thread, &doc.draft_attachments)
    }

    fn check_workshop_files(
        &self,
        thread: &str,
        files: &[PathBuf],
    ) -> Result<(auris_session::AgentPreferences, Vec<PathBuf>), String> {
        let prefs = self.agent.workshop_preferences()?;
        if !files.is_empty() {
            let store = self.agent.workshop_store()?.thread(thread)?;
            self.workshop
                .references
                .approved
                .check(&store, thread, files)
                .map_err(|file| attachment_label(file, true, t(Key::AgentReattachReference)))?;
        }
        crate::attachment_feedback::workshop(&prefs, files, ui_language())?;
        Ok((prefs, files.to_vec()))
    }

    fn workshop_files(
        &self,
        access: &Frame,
        doc: &Document,
        busy: bool,
        cx: &Context<Self>,
    ) -> Option<Div> {
        if doc.draft_attachments.is_empty() {
            return None;
        }
        let mut panel = div()
            .flex()
            .flex_col()
            .flex_shrink_0()
            .gap(px(4.))
            .when(
                doc.draft_attachments
                    .iter()
                    .any(|file| !auris_agent::workshop::is_project_file(file)),
                |panel| {
                    panel.child(Frame::attachment_notice(
                        Some(access),
                        0,
                        t(Key::AgentAttachmentSendHint),
                    ))
                },
            )
            .when(
                doc.draft_attachments
                    .iter()
                    .any(|file| auris_agent::workshop::is_project_file(file)),
                |panel| {
                    panel.child(Frame::attachment_notice(
                        Some(access),
                        1,
                        t(Key::WorkshopAttachProjectHint),
                    ))
                },
            )
            .children(
                self.agent
                    .attachment_audio_hint(&doc.draft_attachments)
                    .map(|hint| Frame::attachment_notice(Some(access), 2, hint)),
            );
        for (index, path) in doc.draft_attachments.iter().enumerate() {
            let thread = doc.thread_id.clone();
            let file = path.clone();
            let reattach = !self.workshop.references.approved.includes(&thread, &file);
            let label = attachment_label(path, reattach, t(Key::AgentReattachReference));
            let reference = button(("workshop-reference", index), "")
                .flex_1()
                .min_w_0()
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .text_ellipsis()
                        .child(label.clone()),
                )
                .when(!busy, |b| {
                    control(
                        Some(access),
                        b,
                        (1 << 23) + 4 * index,
                        label,
                        false,
                        cx,
                        move |view, cx| {
                            view.stop_workshop_audio();
                            if auris_agent::workshop::is_project_file(&file) {
                                view.choose_workshop_song();
                                cx.notify();
                                return;
                            }
                            if reattach {
                                view.workshop.references.approved.allow(&thread, &file);
                            }
                            view.workshop.error = view
                                .open_workshop_reference(&thread, file.clone(), cx)
                                .err();
                            cx.notify();
                        },
                    )
                });
            let remove =
                button(("workshop-reference-remove", index), t(Key::MenuRemove)).when(!busy, |b| {
                    control(
                        Some(access),
                        b,
                        (1 << 23) + 4 * index + 2,
                        format!(
                            "{} · {}",
                            t(Key::MenuRemove),
                            attachment_label(path, false, "")
                        ),
                        false,
                        cx,
                        move |view, cx| {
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
                        },
                    )
                });
            panel = panel.child(attachment_row(reference, remove));
        }
        Some(panel)
    }
}

fn copy_icon(copied: bool) -> &'static [u8] {
    if copied {
        br#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24"><path d="M4 12l5 5L20 6" fill="none" stroke="black" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"/></svg>"#
    } else {
        br#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="black" stroke-width="2"><rect x="8" y="8" width="13" height="13" rx="2"/><path d="M5 16a2 2 0 0 1-2-2V5a2 2 0 0 1 2-2h9a2 2 0 0 1 2 2v1"/></svg>"#
    }
}
