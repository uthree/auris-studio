use crate::gpui_roll::palette;
use crate::gpui_roll::ui_language;
use std::{sync::mpsc::TryRecvError, time::Duration};

use auris_i18n::Key;
use auris_session::prelude::{AudioDeviceInfo, RecordingReport, TrackId};

use crate::{
    editor::{Editor, Result},
    gpui::{Context, Div, ElementId, Stateful, div, prelude::*, px, rgb},
};

use super::{
    Panel, PianoRoll,
    arrangement::RECORD_COLOR,
    button,
    meter_widget::MeterReading,
    mixer::level_meter,
    recording_ui::{self, input_choices, input_label, monitoring_summary, recording_summary},
};

#[derive(Default)]
pub(super) struct RecordingState {
    route: crate::music_route::MusicRoute,
    route_watch: Option<crate::gpui::Task<()>>,
    devices: Vec<AudioDeviceInfo>,
    outputs: Vec<AudioDeviceInfo>,
    checked_output: Option<auris_session::AudioStatus>,
    requesting: bool,
    pub(super) meters: recording_ui::InputMeters,
    pub(super) monitor_gaps: u64,
}

#[derive(Clone, Copy)]
enum MicrophoneUse {
    Calibrate,
    Melody,
    Voice(TrackId),
    Record,
    Monitor(TrackId),
}

impl PianoRoll {
    pub(super) fn watch_music_route(&mut self, cx: &mut Context<Self>) {
        if !matches!(self.panel, Panel::Recording | Panel::Midi)
            || !self.analysis_foreground
            || self.project_browser.open
        {
            self.recording.route_watch = None;
            self.recording.route = Default::default();
            return;
        }
        if self.recording.route_watch.is_some() {
            return;
        }
        let executor = cx.background_executor().clone();
        self.recording.route_watch = Some(cx.spawn(async move |view, cx| {
            loop {
                let route = executor
                    .spawn(async { crate::gpui_audio_focus::music_output_route() })
                    .await;
                if view
                    .update(cx, |view, cx| {
                        if !matches!(view.panel, Panel::Recording | Panel::Midi)
                            || view.project_browser.open
                            || !view.analysis_foreground
                        {
                            if let Some(task) = view.recording.route_watch.take() {
                                task.detach();
                            }
                            view.recording.route = Default::default();
                            return false;
                        }
                        let before = view.recording.route.bluetooth;
                        let changed = view.recording.route.observe(route);
                        if changed {
                            view.recording.checked_output = None;
                        }
                        if changed
                            && view.editor.as_ref().is_ok_and(|e| {
                                e.session().calibrating_input()
                                    || e.session().calibrating_midi()
                                    || e.session().calibrating_typing()
                            })
                        {
                            view.stop_transport(cx);
                            view.message =
                                Some(Key::MobileOutputRouteInterrupted.get(ui_language()).into());
                        }
                        if changed || before != view.recording.route.bluetooth {
                            cx.notify();
                        }
                        true
                    })
                    .ok()
                    != Some(true)
                {
                    break;
                }
                executor.timer(Duration::from_secs(1)).await;
            }
        }));
    }

    pub(super) fn route_warning(&self) -> Option<Div> {
        let key = match self.recording.route.bluetooth {
            Some(false) => return None,
            Some(true) => Key::MobileBluetoothOutput,
            None => Key::MobileUnknownOutput,
        };
        Some(
            div()
                .flex_shrink_0()
                .text_color(rgb(palette().warning))
                .child(key.get(ui_language())),
        )
    }

    pub(super) fn is_recording(&self) -> bool {
        self.editor
            .as_ref()
            .is_ok_and(|editor| editor.session().is_recording())
    }

    pub(super) fn record_button(&self, cx: &Context<Self>) -> Stateful<Div> {
        let recording = self.is_recording();
        button(
            "record",
            if recording {
                auris_i18n::Key::MobileStopRec.get(ui_language())
            } else {
                auris_i18n::Key::CmdRecord.get(ui_language())
            },
        )
        .when(recording, |b| b.text_color(rgb(0xffffff)))
        .bg(rgb(if recording {
            RECORD_COLOR
        } else if self.panel == Panel::Recording {
            palette().selected
        } else {
            palette().raised
        }))
        .on_click(cx.listener(|view, _, _, cx| {
            if view.is_recording() {
                view.stop_transport(cx);
            } else {
                view.show_recording(cx);
            }
        }))
    }

    pub(super) fn show_recording(&mut self, cx: &mut Context<Self>) {
        if let Ok(editor) = &self.editor {
            self.recording.devices = editor.session().input_devices();
            self.recording.checked_output = None;
            self.recording.outputs = editor.session().output_devices();
            self.show_panel(Panel::Recording, cx);
        }
    }

    pub(crate) fn request_melody_voice(&mut self, cx: &mut Context<Self>) {
        self.stop_reference_audio();
        self.request_microphone(MicrophoneUse::Melody, cx);
    }
    fn request_microphone(&mut self, request: MicrophoneUse, cx: &mut Context<Self>) {
        if self.recording.requesting {
            return;
        }
        let Ok(editor) = &self.editor else { return };
        let document = editor.document().to_owned();
        let panel = self.panel;
        let receiver = match crate::gpui_microphone::request() {
            Ok(receiver) => receiver,
            Err(error) => {
                self.message = Some(error.into());
                cx.notify();
                return;
            }
        };
        self.recording.requesting = true;
        self.message = None;
        cx.notify();
        let executor = cx.background_executor().clone();
        cx.spawn(async move |view, cx| {
            let granted = loop {
                match receiver.try_recv() {
                    Ok(granted) => break granted,
                    Err(TryRecvError::Disconnected) => break false,
                    Err(TryRecvError::Empty) => executor.timer(Duration::from_millis(33)).await,
                }
            };
            let _ = view.update(cx, |view, cx| {
                view.recording.requesting = false;
                if view.panel == panel
                    && !view.project_browser.open
                    && view
                        .editor
                        .as_ref()
                        .is_ok_and(|editor| editor.document() == document.as_path())
                {
                    if granted {
                        let result = match request {
                            MicrophoneUse::Calibrate => view.measure_latency(false, cx),
                            MicrophoneUse::Melody => {
                                view.start_reference_take(true, cx);
                                Ok(())
                            }
                            MicrophoneUse::Voice(track) => {
                                if view.editor.as_ref().is_ok_and(|editor| {
                                    editor.track() == track && editor.can_record_notes()
                                }) {
                                    view.start_take(Editor::start_voice_recording, cx)
                                } else {
                                    Ok(())
                                }
                            }
                            MicrophoneUse::Record => view.start_take(Editor::start_recording, cx),
                            MicrophoneUse::Monitor(track) => view.set_monitor(track, true, cx),
                        };
                        if let Err(error) = result {
                            view.message = Some(super::failure_text(error.as_ref()).into());
                        }
                    } else {
                        view.message = Some(Key::MobileMicrophoneDenied.get(ui_language()).into());
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub(super) fn reset_keyboard_latency(&mut self, typing: bool, cx: &mut Context<Self>) {
        let Ok(editor) = &mut self.editor else { return };
        let session = editor.recording_session();
        if typing {
            session.clear_typing_calibration();
        } else {
            session.clear_midi_calibration();
        }
        self.persist_audio_setup(cx);
    }

    fn check_output(&mut self, cx: &mut Context<Self>) {
        self.recording.checked_output = None;
        // The normal idle poll releases the stream and focus unless playback,
        // monitoring or the MIDI keyboard still needs them.
        match self.start_output(|editor| {
            editor.start_audio()?;
            Ok(editor.session().audio_status())
        }) {
            Ok(status) => {
                self.recording.checked_output = Some(status);
                self.message = None;
                self.ensure_audio_poll(cx);
            }
            Err(error) => self.message = Some(super::failure_text(error.as_ref()).into()),
        }
        cx.notify();
    }

    fn change_output(
        &mut self,
        update: impl FnOnce(&mut auris_session::AudioPreferences),
        cx: &mut Context<Self>,
    ) {
        if self.audio.playing || self.is_recording() || self.monitoring_input() {
            self.message = Some(Key::MobileStopForOutput.get(ui_language()).into());
            cx.notify();
            return;
        }
        let Ok(editor) = &mut self.editor else { return };
        let session = editor.recording_session();
        let previous = session.audio_preferences().clone();
        let mut next = previous.clone();
        update(&mut next);
        if next == previous {
            return;
        }
        self.recording.checked_output = None;
        if let Err(error) = session.set_audio_preferences(next) {
            let _ = session.set_audio_preferences(previous);
            self.message = Some(super::failure_text(&error).into());
            cx.notify();
            return;
        }
        self.persist_audio_setup(cx);
    }

    fn persist_audio_setup(&mut self, cx: &mut Context<Self>) {
        let Ok(editor) = &self.editor else { return };
        self.message = self.projects.as_mut().and_then(|library| {
            library
                .save_audio_preferences(editor.session().audio_preferences())
                .err()
                .map(|error| super::failure_text(error.as_ref()).into())
        });
        cx.notify();
    }

    fn measure_latency(&mut self, typing: bool, cx: &mut Context<Self>) -> Result<()> {
        if self.audio.playing || self.monitoring_input() || self.is_recording() {
            return Err(Key::MobileStopForCalibration.get(ui_language()).into());
        }
        self.release_audition();
        self.stop_reference_audio();
        self.start_output(|editor| {
            editor.start_audio()?;
            let session = editor.recording_session();
            let result = if typing {
                session.start_typing_calibration()
            } else {
                session.start_input_calibration()
            };
            if let Err(error) = result {
                let _ = editor.stop();
                return Err(error.into());
            }
            Ok(())
        })?;
        self.audio.set_playing(true);
        self.ensure_audio_poll(cx);
        Ok(())
    }

    fn toggle_monitor(&mut self, track: TrackId, cx: &mut Context<Self>) {
        let Ok(editor) = &self.editor else { return };
        if editor.session().is_monitored(track) {
            if let Err(error) = self.set_monitor(track, false, cx) {
                self.message = Some(error.to_string().into());
                cx.notify();
            }
        } else {
            self.request_microphone(MicrophoneUse::Monitor(track), cx);
        }
    }

    fn set_monitor(&mut self, track: TrackId, enabled: bool, cx: &mut Context<Self>) -> Result<()> {
        if enabled {
            self.start_output(|editor| editor.set_record_monitor(track, true))?;
            self.ensure_audio_poll(cx);
        } else if let Ok(editor) = &mut self.editor {
            editor.set_record_monitor(track, false)?;
        }
        let status = self
            .editor
            .as_ref()
            .ok()
            .and_then(|editor| editor.session().monitor_status());
        self.recording.monitor_gaps = status.as_ref().map_or(0, |status| status.rebuffers);
        self.message = Some(monitoring_summary(status.as_ref(), ui_language()).into());
        cx.notify();
        Ok(())
    }

    fn start_take(
        &mut self,
        start: fn(&mut Editor, Option<auris_session::prelude::Ticks>) -> Result<()>,
        cx: &mut Context<Self>,
    ) -> Result<()> {
        self.release_audition();
        let playing = self.audio.playing;
        let playhead = self.playhead;
        let cue = self.start_output(|editor| {
            let cue = (!playing).then(|| playhead.unwrap_or_else(|| editor.initial_cue()));
            start(editor, cue)?;
            Ok(cue)
        })?;
        if let Some(cue) = cue {
            self.playhead = Some(cue);
        }
        self.recording.meters.level = 0.;
        self.audio.set_playing(true);
        self.ensure_audio_poll(cx);
        Ok(())
    }

    pub(super) fn report_recording(&mut self, report: RecordingReport) {
        if let Ok(editor) = &self.editor
            && let Some(take) = report.takes.iter().find(|take| take.clip.is_some())
            && let Some(clip) = editor
                .clip_rows(take.track)
                .find(|clip| Some(clip.id) == take.clip)
        {
            self.panel = Panel::Arrangement;
            self.arrangement
                .reveal_bar(editor.signatures().bar_of(clip.start));
        }
        self.message = Some(recording_summary(&report, ui_language()).into());
    }
}

fn input_buttons(
    id: TrackId,
    armed: Option<auris_session::InputChannels>,
    channels: usize,
    cx: &Context<PianoRoll>,
) -> Div {
    let lang = ui_language();
    let (mono, stereo) = input_choices(channels);
    let choices = std::iter::once((None, Key::MenuInputOff.get(lang).to_owned()))
        .chain(mono.map(|input| {
            (
                Some(input),
                format!("{} {}", Key::ExportMono.get(lang), input_label(input)),
            )
        }))
        .chain(stereo.map(|input| {
            (
                Some(input),
                format!("{} {}", Key::VisualizerStereo.get(lang), input_label(input)),
            )
        }));
    div()
        .flex()
        .flex_wrap()
        .gap(px(4.))
        .children(choices.enumerate().map(|(index, (input, label))| {
            button(("record-input", index), label)
                .bg(choice_color(armed == input))
                .on_click(cx.listener(move |view, _, _, cx| {
                    view.arrangement.input_picker = None;
                    view.edit(|editor| editor.set_record_input(id, input), cx);
                }))
        }))
}

pub(super) fn track_input_picker(
    editor: &mut Editor,
    id: TrackId,
    cx: &Context<PianoRoll>,
) -> Option<Div> {
    let track = editor.project().track(id)?;
    track.kind.as_audio()?;
    let title = format!(
        "{} · {}",
        track.name,
        Key::MenuRecordInput.get(ui_language())
    );
    let channels = editor.input_channels();
    Some(
        div()
            .flex()
            .flex_col()
            .gap(px(4.))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(6.))
                    .child(div().flex_1().min_w_0().truncate().child(title))
                    .child(
                        button("close-track-input", Key::Close.get(ui_language())).on_click(
                            cx.listener(|view, _, _, cx| {
                                view.arrangement.input_picker = None;
                                cx.notify();
                            }),
                        ),
                    ),
            )
            .child(input_buttons(
                id,
                editor.session().track_arm(id),
                channels,
                cx,
            )),
    )
}

pub(super) fn track_input_buttons(
    editor: &Editor,
    track: TrackId,
    index: usize,
    compact: bool,
    cx: &Context<PianoRoll>,
) -> Div {
    use super::track_latch::{Latch, arm_latch};
    let lang = ui_language();
    let session = editor.session();
    let input = session.track_arm(track);
    let state = arm_latch(
        input.is_some(),
        session.is_record_target(track, Some(editor.track())),
    );
    let arm = button(("track-arm", index), Key::RecordInitial.get(lang))
        .when(state == Latch::On, |button| {
            button.bg(rgb(RECORD_COLOR)).text_color(rgb(0xffffff))
        })
        .when(state == Latch::Ready, |button| {
            button.border_2().border_color(rgb(palette().danger))
        })
        .on_click(cx.listener(move |view, _, _, cx| {
            view.edit_with_status(
                |editor| {
                    let session = editor.recording_session();
                    let name = session
                        .project()
                        .track(track)
                        .map(|t| t.name.clone())
                        .unwrap_or_default();
                    if session.track_arm(track).is_some() {
                        session.disarm_track(track);
                        return Ok(Some(auris_i18n::messages::disarmed_track(
                            ui_language(),
                            &name,
                        )));
                    }
                    session.arm_track(track, None)?;
                    Ok(session.track_arm(track).map(|channels| {
                        auris_i18n::messages::armed_on_input(
                            ui_language(),
                            &name,
                            input_label(channels),
                        )
                    }))
                },
                cx,
            );
        }));
    let monitor = monitor_button(
        ("track-monitor", index),
        track,
        session.is_monitored(track),
        Key::MonitorInitial.get(lang),
        cx,
    );
    let label = match input {
        Some(channels) => format!(
            "{} {}",
            Key::MobileRecordInput.get(lang),
            input_label(channels)
        ),
        None if state == Latch::Ready => Key::MobileAutomaticInput.get(lang).to_owned(),
        None => Key::MobileRecordInput.get(lang).to_owned(),
    };
    let picker = button(("track-input", index), "")
        .px(px(6.))
        .min_w_0()
        .text_sm()
        .justify_center()
        .when(compact, |button| button.w_full())
        .when(!compact, |button| button.flex_1())
        .child(div().truncate().child(label))
        .on_click(cx.listener(move |view, _, _, cx| {
            let current = &mut view.arrangement.input_picker;
            *current = (*current != Some(track)).then_some(track);
            cx.notify();
        }));
    div()
        .flex()
        .flex_shrink_0()
        .items_center()
        .when(compact, |row| row.flex_col())
        .px(px(4.))
        .gap(px(4.))
        .child(picker)
        .child(
            div()
                .flex()
                .gap(px(4.))
                .flex_shrink_0()
                .children([arm, monitor].map(|button| {
                    button
                        .w(px(44.))
                        .h(px(44.))
                        .flex_shrink_0()
                        .justify_center()
                })),
        )
}

pub(super) fn monitor_button(
    id: impl Into<ElementId>,
    track: TrackId,
    enabled: bool,
    label: &'static str,
    cx: &Context<PianoRoll>,
) -> Stateful<Div> {
    button(id, label)
        .bg(choice_color(enabled))
        .on_click(cx.listener(move |view, _, _, cx| view.toggle_monitor(track, cx)))
}

impl RecordingState {
    pub(super) fn track_meter(&self, editor: &Editor, track: TrackId) -> Option<Div> {
        let (level, clipped) = self.meters.for_track(editor.session(), track)?;
        Some(super::mixer::vertical_meter(
            MeterReading {
                peaks: [level; 2],
                stereo: false,
            },
            clipped,
        ))
    }
}

fn input_meter(state: &RecordingState, live: bool, cx: &Context<PianoRoll>) -> Div {
    let meters = &state.meters;
    level_meter(
        Key::MobileInputLevel.get(ui_language()),
        MeterReading {
            peaks: [if live { meters.level } else { 0. }, 0.],
            stereo: false,
        },
        meters.clipped,
    )
    .children(
        meters
            .clipped
            .then(|| super::mixer::clear_clips_button("input-clear-clips", cx)),
    )
}

pub(super) fn recording_controls(
    editor: &mut Editor,
    state: &RecordingState,
    cx: &Context<PianoRoll>,
) -> Div {
    let panel = div().flex().flex_col().gap(px(8.));
    let lang = ui_language();
    if editor.session().calibrating_typing() {
        use super::pointer_input::{Pointer, pointer_input};
        let tap = button("typing-calibration-tap", Key::MobileTypingTap.get(lang))
            .relative()
            .w_full()
            .min_h(px(76.))
            .justify_center()
            .bg(rgb(palette().selected));
        return panel
            .child(Key::TypingLatency.get(lang))
            .child(super::midi_ui::typing_latency_note(
                editor.session().audio_preferences(),
                true,
                lang,
            ))
            .child(pointer_input(tap, cx, |view, _, phase, _, _| {
                if matches!(phase, Pointer::Start)
                    && let Ok(editor) = &mut view.editor
                {
                    editor.recording_session().tap_typing_calibration();
                }
            }))
            .child(
                button("cancel-typing-latency", Key::Cancel.get(lang))
                    .on_click(cx.listener(|view, _, _, cx| view.stop_transport(cx))),
            );
    }
    if editor.session().calibrating_input() {
        return panel
            .child(Key::InputLatency.get(lang))
            .child(super::recording_ui::input_latency_note(
                editor.session().audio_preferences(),
                true,
                lang,
            ))
            .child(
                button("cancel-input-latency", Key::Cancel.get(lang))
                    .on_click(cx.listener(|view, _, _, cx| view.stop_transport(cx))),
            );
    }
    let channels = editor.input_channels();
    let session = editor.session();
    let live = session.audio_status();
    let output = super::recording_ui::output_line(&live, session.audio_suspended(), lang);
    let beats = session.count_in_beats_left();
    if let Some(status) = session.recording_status()
        && let Some((elapsed, trouble)) =
            super::recording_ui::take_display(Some(&status), beats, lang)
    {
        let label = if beats > 0 {
            Key::CountIn.get(lang)
        } else {
            Key::RecordingStarted.get(lang)
        };
        return panel
            .child(if session.following_voice() {
                format!("{label} · {} {elapsed}", Key::VoiceInputBadge.get(lang))
            } else if session.musical_typing() {
                format!("{label} · {} {elapsed}", Key::CmdMusicalTyping.get(lang))
            } else if session.recording_notes() {
                format!("{label} MIDI {elapsed}")
            } else {
                format!("{label} {elapsed} · {}", status.device)
            })
            .children(trouble)
            .child(output)
            .children(
                (!session.recording_notes())
                    .then(|| input_meter(state, session.input_is_open(), cx)),
            )
            .child(
                button(
                    "stop-recording",
                    auris_i18n::Key::MobileStopRec.get(ui_language()),
                )
                .on_click(cx.listener(|view, _, _, cx| view.stop_transport(cx))),
            )
            .children(
                session
                    .musical_typing()
                    .then(|| super::reference_take::take_keys(session, false, cx)),
            );
    }

    let requested = session.audio_preferences().block_frames;
    let selected = editor.track();
    let audio = session.audio_preferences();
    let device_list = |output: bool, devices: &[AudioDeviceInfo]| {
        let current = if output {
            audio.device.as_deref()
        } else {
            audio.input_device.as_deref()
        };
        let id = if output {
            "playback-device"
        } else {
            "record-device"
        };
        div().flex().flex_col().gap(px(4.)).children(
            super::recording_ui::device_choices(current, devices, false, lang)
                .into_iter()
                .enumerate()
                .map(|(index, (device, label, detail))| {
                    div()
                        .flex()
                        .flex_col()
                        .flex_shrink_0()
                        .child(
                            button((id, index), label)
                                .bg(choice_color(current == device.as_deref()))
                                .on_click(cx.listener(move |view, _, _, cx| {
                                    if output {
                                        view.change_output(
                                            |audio| {
                                                *audio =
                                                    super::recording_ui::output_device_preferences(
                                                        audio,
                                                        device.clone(),
                                                    );
                                            },
                                            cx,
                                        );
                                    } else if let Ok(editor) = &mut view.editor {
                                        let result = editor.set_record_device(device.clone());
                                        view.persist_audio_setup(cx);
                                        if let Err(error) = result {
                                            view.message =
                                                Some(super::failure_text(error.as_ref()).into());
                                        }
                                    }
                                })),
                        )
                        .child(detail)
                }),
        )
    };
    let targets =
        !session.armed_tracks().is_empty() || session.is_record_target(selected, Some(selected));
    let panel = panel
        .children((!state.requesting && editor.can_record_notes()).then(|| {
            button("start-keyboard-recording", Key::CmdMusicalTyping.get(lang))
                .bg(rgb(RECORD_COLOR))
                .text_color(rgb(0xffffff))
                .on_click(cx.listener(|view, _, window, cx| {
                    window.focus(&view.roll_focus, cx);
                    view.message = view
                        .start_take(Editor::start_keyboard_recording, cx)
                        .err()
                        .map(|error| super::failure_text(error.as_ref()).into());
                    cx.notify();
                }))
        }))
        .children(editor.can_record_notes().then(|| {
            if state.requesting {
                div().child(Key::MobileWaitingMicrophone.get(lang))
            } else {
                div()
                    .flex()
                    .flex_col()
                    .gap(px(4.))
                    .flex_shrink_0()
                    .child(
                        button("record-voice-notes", Key::MenuVoiceInput.get(lang))
                            .bg(rgb(RECORD_COLOR))
                            .text_color(rgb(0xffffff))
                            .on_click(cx.listener(move |view, _, _, cx| {
                                view.request_microphone(MicrophoneUse::Voice(selected), cx);
                            })),
                    )
                    .child(Key::VoiceInputNote.get(lang))
            }
        }))
        .children((!state.requesting && editor.can_record_midi()).then(|| {
            button("start-midi-recording", Key::MobileRecordMidi.get(lang))
                .bg(rgb(RECORD_COLOR))
                .text_color(rgb(0xffffff))
                .on_click(cx.listener(|view, _, _, cx| {
                    view.message = view
                        .start_take(Editor::start_midi_recording, cx)
                        .err()
                        .map(|error| error.to_string().into());
                    cx.notify();
                }))
        }))
        .children(targets.then(|| {
            if state.requesting {
                div().child(Key::MobileWaitingMicrophone.get(lang))
            } else {
                div().child(
                    button("start-recording", Key::CmdRecord.get(lang))
                        .bg(rgb(RECORD_COLOR))
                        .text_color(rgb(0xffffff))
                        .on_click(cx.listener(|view, _, _, cx| {
                            view.request_microphone(MicrophoneUse::Record, cx);
                        })),
                )
            }
        }))
        .children(
            (session.monitoring() || state.meters.clipped)
                .then(|| input_meter(state, session.input_is_open(), cx)),
        )
        .child(
            button("refresh-record-devices", Key::RefreshAudioDevices.get(lang)).on_click(
                cx.listener(|view, _, _, cx| {
                    if let Ok(editor) = &view.editor {
                        view.recording.devices = editor.session().input_devices();
                        view.recording.checked_output = None;
                        view.recording.outputs = editor.session().output_devices();
                        cx.notify();
                    }
                }),
            ),
        )
        .child(Key::OutputDevice.get(lang))
        .child(output)
        .children(
            live.gpu
                .as_ref()
                .map(|gpu| auris_i18n::messages::gpu_in_use(lang, gpu)),
        )
        .when(!live.running, |panel| {
            panel
                .child(
                    button("check-output", Key::MobileCheckOutput.get(lang))
                        .on_click(cx.listener(|view, _, _, cx| view.check_output(cx))),
                )
                .children(state.checked_output.as_ref().map(|checked| {
                    div()
                        .flex()
                        .flex_col()
                        .child(Key::MobileLastOutputCheck.get(lang))
                        .child(super::recording_ui::output_line(checked, false, lang))
                        .child(super::recording_ui::actual_buffer_note(Some(checked), lang))
                }))
        })
        .child(device_list(true, &state.outputs))
        .child(Key::SampleRate.get(lang))
        .child(
            div().flex().flex_wrap().gap(px(4.)).children(
                super::recording_ui::sample_rate_choices(audio, &state.outputs, lang)
                    .into_iter()
                    .enumerate()
                    .map(|(index, (rate, label, detail))| {
                        let text = if detail.is_empty() {
                            label
                        } else {
                            format!("{label} · {detail}")
                        };
                        button(("playback-rate", index), text)
                            .bg(choice_color(audio.sample_rate == rate))
                            .on_click(cx.listener(move |view, _, _, cx| {
                                view.change_output(|audio| audio.sample_rate = rate, cx);
                            }))
                    }),
            ),
        )
        .child(Key::BufferSize.get(lang))
        .child(Key::RequestedBufferNote.get(lang))
        .children(
            live.running
                .then(|| super::recording_ui::actual_buffer_note(Some(&live), lang)),
        )
        .child(
            div().flex().flex_wrap().gap(px(4.)).children(
                super::recording_ui::buffer_choices(requested, Some(&live), lang)
                    .into_iter()
                    .map(|(frames, label)| {
                        button(("audio-buffer", frames as usize), label)
                            .bg(choice_color(frames == requested))
                            .on_click(cx.listener(move |view, _, _, cx| {
                                view.change_output(|audio| audio.block_frames = frames, cx);
                            }))
                    }),
            ),
        )
        .child(Key::InputDevice.get(lang))
        .child(device_list(false, &state.devices))
        .child(Key::TypingLatency.get(lang))
        .child(Key::MobileTypingLatencyNote.get(lang))
        .child(super::midi_ui::typing_latency_note(
            session.audio_preferences(),
            false,
            lang,
        ))
        .child(
            div()
                .flex()
                .flex_wrap()
                .gap(px(6.))
                .child(
                    button("measure-typing-latency", Key::MeasureInputLatency.get(lang)).on_click(
                        cx.listener(|view, _, window, cx| {
                            window.focus(&view.roll_focus, cx);
                            view.message = view
                                .measure_latency(true, cx)
                                .err()
                                .map(|error| super::failure_text(error.as_ref()).into());
                            cx.notify();
                        }),
                    ),
                )
                .when(
                    session.audio_preferences().typing_calibration.is_some(),
                    |d| {
                        d.child(
                            button("reset-typing-latency", Key::ResetInputLatency.get(lang))
                                .on_click(cx.listener(|view, _, _, cx| {
                                    view.reset_keyboard_latency(true, cx);
                                })),
                        )
                    },
                ),
        )
        .child(Key::InputLatency.get(lang))
        .child(Key::MobileCalibrationNote.get(lang))
        .child(super::recording_ui::input_latency_note(
            session.audio_preferences(),
            false,
            lang,
        ))
        .child(
            div()
                .flex()
                .flex_wrap()
                .gap(px(6.))
                .child(
                    button("measure-input-latency", Key::MeasureInputLatency.get(lang))
                        .when(state.requesting, |b| b.opacity(0.5))
                        .on_click(cx.listener(|view, _, _, cx| {
                            if view.audio.playing || view.monitoring_input() {
                                view.message =
                                    Some(Key::MobileStopForCalibration.get(ui_language()).into());
                                cx.notify();
                                return;
                            }
                            view.request_microphone(MicrophoneUse::Calibrate, cx);
                        })),
                )
                .when(
                    session.audio_preferences().input_calibration().is_some(),
                    |row| {
                        row.child(
                            button("reset-input-latency", Key::ResetInputLatency.get(lang))
                                .on_click(cx.listener(|view, _, _, cx| {
                                    if let Ok(editor) = &mut view.editor {
                                        editor.recording_session().clear_input_calibration();
                                    }
                                    view.persist_audio_setup(cx);
                                })),
                        )
                    },
                ),
        )
        .child(
            button("add-record-track", Key::CmdAddAudioTrack.get(lang)).on_click(cx.listener(
                |view, _, _, cx| {
                    view.edit(
                        |editor| {
                            editor.add_record_track(Key::TrackKindAudio.get(ui_language()));
                            Ok(())
                        },
                        cx,
                    );
                },
            )),
        );
    panel
        .children(
            session
                .project()
                .tracks
                .iter()
                .enumerate()
                .filter_map(|(index, track)| {
                    track.kind.as_audio()?;
                    let id = track.id;
                    let armed = session.track_arm(id);
                    let implicit = session.is_record_target(id, Some(selected));
                    let label = match armed {
                        Some(input) => format!(
                            "{} · {} {}",
                            track.name,
                            Key::MobileRecordInput.get(lang),
                            input_label(input)
                        ),
                        None if implicit => {
                            format!("{} · {}", track.name, Key::MobileAutomaticInput.get(lang))
                        }
                        None => track.name.clone(),
                    };
                    Some(
                        div()
                            .flex()
                            .flex_col()
                            .gap(px(4.))
                            .flex_shrink_0()
                            .child(
                                div()
                                    .flex()
                                    .gap(px(4.))
                                    .flex_wrap()
                                    .child(
                                        button(("record-track", index), label)
                                            .bg(choice_color(id == selected))
                                            .on_click(cx.listener(move |view, _, _, cx| {
                                                view.edit(|editor| editor.select(index as i32), cx);
                                            })),
                                    )
                                    .child(monitor_button(
                                        ("record-monitor", index),
                                        id,
                                        session.is_monitored(id),
                                        Key::CmdToggleMonitoring.get(lang),
                                        cx,
                                    )),
                            )
                            .children(
                                (id == selected).then(|| input_buttons(id, armed, channels, cx)),
                            ),
                    )
                }),
        )
        .child(
            button("record-midi-settings", Key::SetupOpenMidi.get(lang))
                .on_click(cx.listener(|view, _, _, cx| view.show_panel(Panel::Midi, cx))),
        )
}

fn choice_color(selected: bool) -> crate::gpui::Rgba {
    rgb(if selected {
        palette().selected
    } else {
        palette().raised
    })
}

impl PianoRoll {
    pub(super) fn release_take_keys(&mut self) {
        if let Ok(editor) = &mut self.editor
            && editor.session().musical_typing()
        {
            editor.recording_session().release_typed_notes();
        }
    }

    pub(super) fn play_take_key(&mut self, key: &str, down: bool, cx: &mut Context<Self>) {
        let Ok(editor) = &mut self.editor else { return };
        let session = editor.recording_session();
        if session.calibrating_typing() {
            if down {
                if key == "escape" {
                    self.stop_transport(cx);
                } else {
                    session.tap_typing_calibration();
                }
            }
            cx.stop_propagation();
            return;
        }
        let Some(track) = session.note_take_track() else {
            return;
        };
        if !session.musical_typing() {
            return;
        }
        let claimed = if down {
            session.typing_press(track, key)
        } else {
            session.typing_release(key)
        };
        if claimed {
            cx.stop_propagation();
            cx.notify();
        }
    }
}
