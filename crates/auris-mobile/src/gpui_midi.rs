use crate::gpui_roll::palette;
use crate::gpui_roll::ui_language;
use std::{fs, path::PathBuf, time::Duration};

use auris_i18n::Key;
use auris_session::{MIDI_OCTAVE_LIMIT, MidiPreferences, VelocityCurve, prelude::TrackId};

use crate::{
    editor::{Editor, Result},
    gpui::{Context, Div, Task, div, prelude::*, px, rgb},
};

use super::{
    PianoRoll, button,
    midi_ui::{RECORD_MODES, division_label, input_rows, input_status, velocity_label},
};

// The backend sounds each note as it arrives. This timer refreshes the port list and the UI.
const POLL: Duration = Duration::from_millis(100);

pub(super) struct MidiState {
    pub(super) learning: Option<(TrackId, Option<u64>, u64)>,
    path: Option<PathBuf>,
    pub(super) preferences: MidiPreferences,
    pub(super) foreground: bool,
    poll: Option<Task<()>>,
    opened_audio: bool,
    audio_failed: bool,
    available: Vec<String>,
    connected: Vec<String>,
    sounding: Option<(TrackId, Vec<u8>)>,
    chord: Option<(
        i32,
        auris_session::prelude::MusicalKey,
        auris_session::midi_chord::MidiChordLatch,
    )>,
}

impl MidiState {
    pub(super) fn pitches(&self) -> &[u8] {
        self.sounding
            .as_ref()
            .map_or(&[], |(_, pitches)| pitches.as_slice())
    }

    pub(super) fn begin_chord(&mut self, id: i32, key: auris_session::prelude::MusicalKey) {
        let mut latch = auris_session::midi_chord::MidiChordLatch::default();
        latch.reset_with_held(self.pitches().len());
        self.chord = Some((id, key, latch));
    }

    fn feed_chord(&mut self) {
        let Some((id, key, latch)) = self.chord.as_mut() else {
            return;
        };
        if *id != crate::gpui_text_input::chord_dialog() {
            self.chord = None;
            return;
        }
        let pitches = self
            .sounding
            .as_ref()
            .map_or(&[][..], |(_, pitches)| pitches.as_slice());
        if let Some(name) = latch.update(pitches, *key)
            && let Err(error) = crate::gpui_text_input::update_chord(*id, &name)
        {
            log::warn!("Could not update MIDI chord field: {error}");
        }
    }

    pub(super) fn new(path: Option<PathBuf>) -> Self {
        let mut preferences: MidiPreferences = path
            .as_deref()
            .and_then(|path| fs::read(path).ok())
            .and_then(|bytes| serde_json::from_slice(&bytes).ok())
            .unwrap_or_default();
        // The desktop voice-input setting is not part of keyboard input on Android.
        preferences.voice_input = false;
        preferences.octave = preferences
            .octave
            .clamp(-MIDI_OCTAVE_LIMIT, MIDI_OCTAVE_LIMIT);
        Self {
            learning: None,
            path,
            preferences,
            foreground: false,
            poll: None,
            opened_audio: false,
            audio_failed: false,
            available: Vec::new(),
            connected: Vec::new(),
            sounding: None,
            chord: None,
        }
    }

    fn save(&mut self, preferences: MidiPreferences) -> Result<()> {
        if let Some(path) = &self.path
            && let Some(folder) = path.parent()
        {
            let mut file = tempfile::NamedTempFile::new_in(folder)?;
            serde_json::to_writer(file.as_file_mut(), &preferences)?;
            file.persist(path)?;
        }
        self.preferences = preferences;
        Ok(())
    }

    pub(super) fn sounding(&self, track: TrackId, pitch: u8) -> bool {
        self.sounding
            .as_ref()
            .is_some_and(|(target, notes)| *target == track && notes.contains(&pitch))
    }

    pub(super) fn keeps_audio_open(&self) -> bool {
        self.foreground && self.preferences.enabled && !self.connected.is_empty()
    }
}

impl PianoRoll {
    pub(super) fn midi_foreground(&mut self, active: bool, cx: &mut Context<Self>) {
        self.midi.foreground = active;
        self.sync_midi_poll(cx);
    }

    fn sync_midi_poll(&mut self, cx: &mut Context<Self>) {
        if self.midi.foreground && self.midi.preferences.enabled {
            if self.midi.poll.is_none() {
                self.midi.audio_failed = false;
                self.refresh_midi(cx);
                let executor = cx.background_executor().clone();
                self.midi.poll = Some(cx.spawn(async move |view, cx| {
                    loop {
                        executor.timer(POLL).await;
                        if view.update(cx, Self::refresh_midi).is_err() {
                            break;
                        }
                    }
                }));
            }
        } else {
            self.midi.learning = None;
            self.midi.poll.take();
            if let Ok(editor) = &mut self.editor {
                editor.set_midi_listening(false);
            }
            if std::mem::take(&mut self.midi.opened_audio)
                && self.audio.idle()
                && !self.monitoring_input()
            {
                self.stop_audio(cx);
            }
            self.midi.connected.clear();
            self.midi.sounding = None;
            self.midi.feed_chord();
            cx.notify();
        }
    }

    pub(super) fn begin_lane_learn(
        &mut self,
        track: TrackId,
        lane: Option<u64>,
        cx: &mut Context<Self>,
    ) {
        if !self.midi.preferences.enabled || self.midi.connected.is_empty() {
            self.show_panel(super::Panel::Midi, cx);
            self.message = Some(Key::MobileLearnNeedsMidi.get(ui_language()).into());
            return;
        }
        if self.is_recording() {
            self.message = Some(Key::MobileLearnStopRecording.get(ui_language()).into());
        } else if let Ok(editor) = &mut self.editor {
            let _ = editor.recording_session().take_midi_struck();
            self.midi.learning = Some((track, lane, editor.session().revision()));
            self.message = None;
        }
        cx.notify();
    }

    fn refresh_midi(&mut self, cx: &mut Context<Self>) {
        let recording = self.is_recording();
        let Ok(editor) = &mut self.editor else {
            self.midi.available.clear();
            self.midi.connected.clear();
            self.midi.sounding = None;
            self.midi.feed_chord();
            return;
        };
        if !editor.session().midi_input_enabled() {
            editor.apply_midi_preferences(&self.midi.preferences);
        }
        editor.set_midi_listening(true);
        if !self.audio.active()
            && let Err(error) = editor.poll_transport()
        {
            self.message = Some(error.to_string().into());
            cx.notify();
        }
        let available = editor.session().available_midi_inputs().to_vec();
        let connected = editor.session().midi_inputs();
        let suspended = editor.session().audio_suspended();
        let sounding = editor
            .session()
            .midi_target()
            .filter(|_| !suspended)
            .map(|track| (track, editor.session().midi_sounding()));
        let interrupted = editor.session().calibrating_midi() && connected != self.midi.connected;
        let changed = available != self.midi.available
            || connected != self.midi.connected
            || sounding != self.midi.sounding;
        self.midi.available = available;
        self.midi.connected = connected;
        self.midi.sounding = sounding;
        if changed {
            self.midi.feed_chord();
        }
        let error = editor.take_midi_error();
        // Drain even while idle, so short taps survive a poll but never a new learn request.
        let struck = editor.recording_session().take_midi_struck();
        if let Some((track, lane, revision)) = self.midi.learning {
            if self.panel != super::Panel::DrumLanes
                || recording
                || error.is_some()
                || self.midi.connected.is_empty()
                || editor.track() != track
                || editor.session().revision() != revision
                || editor.session().midi_target() != Some(track)
            {
                self.midi.learning = None;
                cx.notify();
            } else if let Some(&pitch) = struck.last() {
                match editor
                    .recording_session()
                    .learn_drum_lane(track, lane, pitch)
                {
                    Ok(id) => {
                        self.expanded_lane = Some((track, id));
                        self.midi.learning = None;
                        self.message = self
                            .drum_analysis
                            .remember(editor, track)
                            .err()
                            .map(|error| super::failure_text(&error).into());
                    }
                    Err(error) => self.message = Some(super::failure_text(&error).into()),
                }
                cx.notify();
            }
        }
        if let Some(error) = error.as_ref() {
            self.message = Some(
                Key::MidiInputFailed
                    .get(ui_language())
                    .replace("{error}", error)
                    .into(),
            );
        }
        if interrupted {
            self.stop_transport(cx);
            self.message = Some(
                Key::MobileMidiCalibrationInterrupted
                    .get(ui_language())
                    .into(),
            );
            cx.notify();
            return;
        }
        if self.midi.connected.is_empty() {
            self.midi.audio_failed = false;
            if self.midi.opened_audio && self.audio.idle() && !self.monitoring_input() {
                self.midi.opened_audio = false;
                self.stop_audio(cx);
            }
        } else if suspended && !self.midi.audio_failed && !self.audio.needs_resume {
            self.open_midi_output(cx);
        } else if !suspended {
            self.midi.opened_audio = true;
        }
        if changed || error.is_some() {
            cx.notify();
        }
    }

    fn measure_midi_latency(&mut self, cx: &mut Context<Self>) {
        let lang = ui_language();
        if !self.midi.keeps_audio_open()
            || !self
                .editor
                .as_ref()
                .is_ok_and(|e| e.session().midi_target().is_some())
        {
            self.message = Some(Key::MobileMidiCalibrationNeedsInput.get(lang).into());
            cx.notify();
            return;
        }
        if self.audio.playing || self.is_recording() || self.monitoring_input() {
            self.message = Some(Key::MobileStopForCalibration.get(lang).into());
            cx.notify();
            return;
        }
        self.release_audition();
        self.stop_reference_audio();
        match self.start_output(|editor| {
            editor.prepare_midi_audio()?;
            editor.recording_session().start_midi_calibration()?;
            Ok(())
        }) {
            Ok(()) => {
                self.message = None;
                self.midi.opened_audio = true;
                self.midi.audio_failed = false;
                self.audio.set_playing(true);
                self.ensure_audio_poll(cx);
            }
            Err(error) => self.message = Some(super::failure_text(error.as_ref()).into()),
        }
        cx.notify();
    }

    fn open_midi_output(&mut self, cx: &mut Context<Self>) {
        match self.start_output(Editor::prepare_midi_audio) {
            Ok(()) => {
                self.midi.audio_failed = false;
                self.midi.opened_audio = true;
                self.ensure_audio_poll(cx);
            }
            Err(error) => {
                self.midi.audio_failed = true;
                self.message = Some(error.to_string().into());
            }
        }
        cx.notify();
    }

    fn change_midi(&mut self, update: impl FnOnce(&mut MidiPreferences), cx: &mut Context<Self>) {
        let mut preferences = self.midi.preferences.clone();
        update(&mut preferences);
        if let Err(error) = self.midi.save(preferences) {
            self.message = Some(error.to_string().into());
        } else {
            self.message = None;
            if let Ok(editor) = &mut self.editor {
                editor.apply_midi_preferences(&self.midi.preferences);
            }
            self.sync_midi_poll(cx);
            if self.midi.poll.is_some() {
                self.refresh_midi(cx);
            }
        }
        cx.notify();
    }
}

pub(super) fn midi_controls(
    editor: &Editor,
    midi: &MidiState,
    needs_resume: bool,
    cx: &Context<PianoRoll>,
) -> Div {
    let lang = ui_language();
    let session = editor.session();
    let audio = session.audio_preferences();
    let measuring = session.calibrating_midi();
    let note = super::midi_ui::latency_note(audio, measuring, lang);
    if measuring {
        return div()
            .flex()
            .flex_col()
            .gap(px(8.))
            .child(Key::MidiLatency.get(lang))
            .child(note)
            .child(
                button("cancel-midi-latency", Key::Cancel.get(lang))
                    .on_click(cx.listener(|v, _, _, cx| v.stop_transport(cx))),
            );
    }
    let ready = midi.keeps_audio_open() && session.midi_target().is_some();
    let settings = &midi.preferences;
    let keyboards = input_rows(&midi.available, &settings.ignored_inputs);
    let octave = settings.octave;
    let enabled = settings.enabled;
    div()
        .flex()
        .flex_col()
        .gap(px(8.))
        .child(Key::MidiInputsGroup.get(ui_language()))
        .child(
            choice(
                "midi-enabled",
                Key::MidiEnabled.get(ui_language()),
                settings.enabled,
            )
            .on_click(cx.listener(move |view, _, _, cx| {
                view.change_midi(|midi| midi.enabled = !enabled, cx);
            })),
        )
        .children(
            keyboards
                .is_empty()
                .then_some(Key::MidiNoInputs.get(ui_language())),
        )
        .children(
            ((needs_resume || midi.audio_failed) && !midi.connected.is_empty()).then(|| {
                button("resume-midi-audio", Key::MobileResumeMidiAudio.get(lang)).on_click(
                    cx.listener(|view, _, _, cx| {
                        view.message = None;
                        view.open_midi_output(cx);
                    }),
                )
            }),
        )
        .children(keyboards.into_iter().enumerate().map(|(index, name)| {
            let ignored = settings.ignored_inputs.contains(&name);
            let state = input_status(ignored, midi.connected.contains(&name)).get(ui_language());
            let label = format!("{name} · {state}");
            button(("midi-device", index), label)
                .w_full()
                .bg(rgb(if ignored {
                    palette().raised
                } else {
                    palette().selected
                }))
                .on_click(cx.listener(move |view, _, _, cx| {
                    view.change_midi(
                        |midi| {
                            midi.ignored_inputs.retain(|input| input != &name);
                            if !ignored {
                                midi.ignored_inputs.push(name.clone());
                            }
                        },
                        cx,
                    );
                }))
        }))
        .child(Key::MidiLatency.get(lang))
        .child(Key::MidiLatencyNote.get(lang))
        .child(note)
        .child(Key::MobileMidiCalibrationSession.get(lang))
        .when(!ready, |d| {
            d.child(Key::MobileMidiCalibrationNeedsInput.get(lang))
        })
        .child(
            row()
                .child(
                    button("measure-midi-latency", Key::MeasureInputLatency.get(lang))
                        .when(!ready, |b| b.opacity(0.45))
                        .when(ready, |b| {
                            b.on_click(cx.listener(|v, _, _, cx| v.measure_midi_latency(cx)))
                        }),
                )
                .when(audio.midi_calibration.is_some(), |d| {
                    d.child(
                        button("reset-midi-latency", Key::ResetInputLatency.get(lang)).on_click(
                            cx.listener(|v, _, _, cx| {
                                v.reset_keyboard_latency(false, cx);
                            }),
                        ),
                    )
                }),
        )
        .child(format!("{} {octave:+}", Key::MidiOctave.get(ui_language())))
        .child(
            row().children([(-1, "−"), (1, "+")].into_iter().map(|(delta, label)| {
                button(label, label).on_click(cx.listener(move |view, _, _, cx| {
                    view.change_midi(
                        |midi| {
                            midi.octave =
                                (octave + delta).clamp(-MIDI_OCTAVE_LIMIT, MIDI_OCTAVE_LIMIT)
                        },
                        cx,
                    );
                }))
            })),
        )
        .child(Key::MidiVelocity.get(ui_language()))
        .child(row().children(VelocityCurve::ALL.into_iter().map(|curve| {
            let label = velocity_label(curve).get(ui_language());
            choice(label, label, settings.velocity == curve).on_click(
                cx.listener(move |view, _, _, cx| {
                    view.change_midi(|midi| midi.velocity = curve, cx)
                }),
            )
        })))
        .child(Key::NoteRecordModeLabel.get(ui_language()))
        .child(row().children(RECORD_MODES.into_iter().map(|(mode, key)| {
            let label = key.get(ui_language());
            choice(label, label, settings.record_mode == mode).on_click(cx.listener(
                move |view, _, _, cx| view.change_midi(|midi| midi.record_mode = mode, cx),
            ))
        })))
        .child(Key::RecordQuantizeLabel.get(ui_language()))
        .child(row().children(MidiPreferences::DIVISIONS.map(|division| {
            let label =
                division_label(division).unwrap_or(Key::RecordQuantizeOff.get(ui_language()));
            choice(label, label, settings.quantize_division == division).on_click(cx.listener(
                move |view, _, _, cx| {
                    view.change_midi(|midi| midi.quantize_division = division, cx);
                },
            ))
        })))
        .child(
            button("midi-record", auris_i18n::Key::CmdRecord.get(ui_language())).on_click(
                cx.listener(|view, _, _, cx| {
                    view.show_recording(cx);
                }),
            ),
        )
}

fn row() -> Div {
    div().flex().flex_wrap().gap(px(6.))
}

fn choice(id: &'static str, label: &'static str, selected: bool) -> crate::gpui::Stateful<Div> {
    button(id, label).bg(rgb(if selected {
        palette().selected
    } else {
        palette().raised
    }))
}
