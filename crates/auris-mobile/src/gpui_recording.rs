use crate::gpui_roll::ui_language;
use std::{sync::mpsc::TryRecvError, time::Duration};

use auris_i18n::Key;
use auris_session::prelude::{AudioDeviceInfo, RecordingReport, Seconds, TrackId};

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
    recording_ui::{input_choices, input_label, monitoring_summary, recording_summary},
};

#[derive(Default)]
pub(super) struct RecordingState {
    route: crate::music_route::MusicRoute,
    route_watch: Option<crate::gpui::Task<()>>,
    devices: Vec<AudioDeviceInfo>,
    requesting: bool,
    pub(super) peak: f32,
    pub(super) monitor_gaps: u64,
}

#[derive(Clone, Copy)]
enum MicrophoneUse {
    Calibrate,
    Melody,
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
                        if changed
                            && view.editor.as_ref().is_ok_and(|e| {
                                e.session().calibrating_input() || e.session().calibrating_midi()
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
                .text_color(rgb(0xffcc85))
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
        .bg(rgb(if recording {
            RECORD_COLOR
        } else if self.panel == Panel::Recording {
            0x26635f
        } else {
            0x354760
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
                            MicrophoneUse::Calibrate => view.measure_input(cx),
                            MicrophoneUse::Melody => {
                                view.start_reference_take(true, cx);
                                Ok(())
                            }
                            MicrophoneUse::Record => view.start_take(Editor::start_recording, cx),
                            MicrophoneUse::Monitor(track) => view.set_monitor(track, true, cx),
                        };
                        if let Err(error) = result {
                            view.message = Some(super::failure_text(error.as_ref()).into());
                        }
                    } else {
                        view.message =
                            Some("Allow microphone access in Android app settings.".into());
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn measure_input(&mut self, cx: &mut Context<Self>) -> Result<()> {
        if self.audio.playing || self.monitoring_input() || self.is_recording() {
            return Err(Key::MobileStopForCalibration.get(ui_language()).into());
        }
        self.release_audition();
        self.stop_reference_audio();
        self.start_output(|editor| {
            editor.start_audio()?;
            if let Err(error) = editor.recording_session().start_input_calibration() {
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
        self.recording.peak = 0.;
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

pub(super) fn recording_controls(
    editor: &mut Editor,
    state: &RecordingState,
    cx: &Context<PianoRoll>,
) -> Div {
    let panel = div().flex().flex_col().gap(px(8.));
    let lang = ui_language();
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
    if let Some(status) = session.recording_status() {
        let elapsed = Seconds(status.seconds).format_clock();
        return panel
            .child(if session.recording_notes() {
                format!("Recording MIDI {elapsed}")
            } else {
                format!("Recording {elapsed} · {}", status.device)
            })
            .children(
                (status.dropped_frames > 0)
                    .then(|| format!("{} frames dropped", status.dropped_frames)),
            )
            .children((!session.recording_notes()).then(|| {
                level_meter(
                    "Input level",
                    MeterReading {
                        peaks: [state.peak, 0.],
                        stereo: false,
                    },
                    state.peak >= 1.,
                )
            }))
            .child(
                button(
                    "stop-recording",
                    auris_i18n::Key::MobileStopRec.get(ui_language()),
                )
                .on_click(cx.listener(|view, _, _, cx| view.stop_transport(cx))),
            );
    }

    let language = ui_language();
    let selected = editor.track();
    let current = session.audio_preferences().input_device.as_deref();
    let device_buttons = std::iter::once((None, "System default".to_owned())).chain(
        state
            .devices
            .iter()
            .map(|device| (Some(device.name.clone()), device.name.clone())),
    );
    let targets =
        !session.armed_tracks().is_empty() || session.is_record_target(selected, Some(selected));
    let panel = panel
        .children(editor.can_record_midi().then(|| {
            button("start-midi-recording", "Start MIDI recording")
                .bg(rgb(RECORD_COLOR))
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
                div().child("Waiting for microphone permission…")
            } else {
                div().child(
                    button("start-recording", "Start recording")
                        .bg(rgb(RECORD_COLOR))
                        .on_click(cx.listener(|view, _, _, cx| {
                            view.request_microphone(MicrophoneUse::Record, cx);
                        })),
                )
            }
        }))
        .children(session.monitoring().then(|| {
            level_meter(
                "Input level",
                MeterReading {
                    peaks: [state.peak, 0.],
                    stereo: false,
                },
                state.peak >= 1.,
            )
        }))
        .child("Input device")
        .child(
            div()
                .flex()
                .flex_wrap()
                .gap(px(4.))
                .children(device_buttons.enumerate().map(|(index, (device, label))| {
                    button(("record-device", index), label)
                        .bg(choice_color(current == device.as_deref()))
                        .on_click(cx.listener(move |view, _, _, cx| {
                            view.edit(|editor| editor.set_record_device(device.clone()), cx);
                        }))
                })),
        )
        .child(Key::InputLatency.get(language))
        .child(Key::MobileCalibrationNote.get(language))
        .child(super::recording_ui::input_latency_note(
            session.audio_preferences(),
            false,
            language,
        ))
        .child(
            div()
                .flex()
                .flex_wrap()
                .gap(px(6.))
                .child(
                    button(
                        "measure-input-latency",
                        Key::MeasureInputLatency.get(language),
                    )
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
                            button("reset-input-latency", Key::ResetInputLatency.get(language))
                                .on_click(cx.listener(|view, _, _, cx| {
                                    if let Ok(editor) = &mut view.editor {
                                        editor.recording_session().clear_input_calibration();
                                    }
                                    cx.notify();
                                })),
                        )
                    },
                ),
        )
        .child(
            button("add-record-track", "+ Audio Track").on_click(cx.listener(|view, _, _, cx| {
                view.edit(
                    |editor| {
                        editor.add_record_track("Audio");
                        Ok(())
                    },
                    cx,
                );
            })),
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
                        Some(input) => format!("{} · Input {}", track.name, input_label(input)),
                        None if implicit => format!("{} · Auto input", track.name),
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
                                        Key::CmdToggleMonitoring.get(language),
                                        cx,
                                    )),
                            )
                            .children((id == selected).then(|| {
                                let (mono, stereo) = input_choices(channels);
                                let inputs = std::iter::once((
                                    None,
                                    Key::MenuInputOff.get(language).to_owned(),
                                ))
                                .chain(mono.map(|input| {
                                    (Some(input), format!("Mono {}", input_label(input)))
                                }))
                                .chain(stereo.map(|input| {
                                    (Some(input), format!("Stereo {}", input_label(input)))
                                }));
                                div().flex().flex_wrap().gap(px(4.)).children(
                                    inputs.enumerate().map(|(index, (input, label))| {
                                        button(("record-input", index), label)
                                            .bg(choice_color(armed == input))
                                            .on_click(cx.listener(move |view, _, _, cx| {
                                                view.edit(
                                                    |editor| editor.set_record_input(id, input),
                                                    cx,
                                                );
                                            }))
                                    }),
                                )
                            })),
                    )
                }),
        )
        .child(
            button("record-midi-settings", "MIDI Settings")
                .on_click(cx.listener(|view, _, _, cx| view.show_panel(Panel::Midi, cx))),
        )
}

fn choice_color(selected: bool) -> crate::gpui::Rgba {
    rgb(if selected { 0x26635f } else { 0x354760 })
}
