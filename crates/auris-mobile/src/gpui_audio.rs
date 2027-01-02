use crate::gpui_roll::ui_language;
use std::time::{Duration, Instant};

use auris_session::prelude::{Ticks, TrackId};

use crate::{
    editor::{Editor, Result},
    gpui::{Context, Task},
};

#[cfg(target_os = "android")]
use crate::gpui_audio_focus::OutputFocus;

use super::{Panel, PianoRoll};

#[cfg(target_os = "android")]
#[path = "gpui_sung_preview.rs"]
mod sung_preview;

#[path = "../../auris-gpui/src/chord_audition.rs"]
mod chord_audition;

const POLL_INTERVAL: Duration = Duration::from_millis(33);
// Android delivers a tap on release. Give it time to sound and leave room for the release and
// effects before giving back the output. More taps reuse the open stream.
const AUDITION_LENGTH: Duration = Duration::from_millis(220);
const AUDITION_TAIL: Duration = Duration::from_secs(2);

#[derive(PartialEq)]
enum Sounding {
    Chord(TrackId, Vec<u8>, Instant, Ticks),
    Note(TrackId, u8),
    Selection,
}

#[derive(Clone, Copy, PartialEq)]
enum StopReason {
    Explicit,
    #[cfg(target_os = "android")]
    KeepOutput,
    Idle,
}

struct Audition {
    sounding: Option<Sounding>,
    release_at: Instant,
}

#[derive(Default)]
pub(super) struct AudioState {
    poll: Option<Task<()>>,
    pub(super) playing: bool,
    audition: Option<Audition>,
    #[cfg(target_os = "android")]
    sung: sung_preview::Previews,
    reference: Option<auris_session::OutputPreviewStatus>,
    #[cfg(target_os = "android")]
    focus: Option<OutputFocus>,
    #[cfg(target_os = "android")]
    pub(super) needs_resume: bool,
}

impl AudioState {
    pub(super) fn sounding_chord(&self) -> Option<Ticks> {
        match self.audition.as_ref()?.sounding.as_ref()? {
            Sounding::Chord(_, _, _, tick) => Some(*tick),
            _ => None,
        }
    }

    // Monitoring and short auditions can hold focus without running the transport.
    pub(super) fn set_playing(&mut self, running: bool) {
        if self.playing == running {
            return;
        }
        self.playing = running;
        #[cfg(target_os = "android")]
        if let Some(focus) = &self.focus {
            focus.transport_running(running);
        }
    }

    pub(super) fn active(&self) -> bool {
        self.poll.is_some()
    }

    pub(super) fn sounding(&self, track: TrackId, pitch: u8) -> bool {
        self.audition
            .as_ref()
            .and_then(|preview| preview.sounding.as_ref())
            == Some(&Sounding::Note(track, pitch))
    }

    pub(super) fn previewing_selection(&self) -> bool {
        self.audition
            .as_ref()
            .and_then(|preview| preview.sounding.as_ref())
            == Some(&Sounding::Selection)
    }

    #[cfg(target_os = "android")]
    pub(super) fn idle(&self) -> bool {
        !self.playing && self.audition.is_none() && self.reference.is_none()
    }

    pub(super) fn stop_reference_audio(&mut self) {
        if let Some(request) = self.reference.take() {
            request.stop();
        }
    }

    #[cfg(target_os = "android")]
    fn focus_lost(&self) -> bool {
        self.focus.as_ref().is_some_and(OutputFocus::lost)
    }
}

impl PianoRoll {
    #[cfg(target_os = "android")]
    pub(crate) fn reference_audio(&self) -> Option<&auris_session::OutputPreviewStatus> {
        self.audio
            .reference
            .as_ref()
            .filter(|request| request.is_active())
    }

    #[cfg(target_os = "android")]
    pub(crate) fn stop_reference_audio(&mut self) {
        self.agent.midi_render = None;
        self.audio.stop_reference_audio();
    }

    #[cfg(target_os = "android")]
    pub(crate) fn toggle_reference_audio(
        &mut self,
        audio: std::sync::Arc<auris_session::prelude::AudioBuffer>,
        options: auris_session::OutputPreviewOptions,
        cx: &mut Context<Self>,
    ) -> bool {
        if let Some(request) = self.reference_audio() {
            request.set_paused(request.is_playing());
        } else {
            return self.play_reference_audio(audio, options, cx);
        }
        cx.notify();
        true
    }

    #[cfg(target_os = "android")]
    pub(super) fn play_reference_audio(
        &mut self,
        audio: std::sync::Arc<auris_session::prelude::AudioBuffer>,
        options: auris_session::OutputPreviewOptions,
        cx: &mut Context<Self>,
    ) -> bool {
        self.release_audition();
        let started = match self.start_output(|editor| editor.audition_reference(audio, options)) {
            Ok(request) => {
                self.audio.reference = Some(request);
                self.audio.set_playing(false);
                self.audio.audition = None;
                self.count_in_beats = 0;
                self.ensure_audio_poll(cx);
                true
            }
            Err(error) => {
                self.message = Some(error.to_string().into());
                false
            }
        };
        cx.notify();
        started
    }

    #[cfg(target_os = "android")]
    pub(super) fn monitoring_input(&self) -> bool {
        self.editor
            .as_ref()
            .is_ok_and(|editor| editor.session().monitoring())
    }

    #[cfg(target_os = "android")]
    fn keeps_output_open(&self) -> bool {
        self.midi.keeps_audio_open() || self.monitoring_input()
    }

    pub(super) fn start_output<T>(
        &mut self,
        start: impl FnOnce(&mut Editor) -> Result<T>,
    ) -> Result<T> {
        #[cfg(target_os = "android")]
        if self.audio.focus_lost() {
            self.suspend_interrupted_output()?;
            return Err(auris_i18n::Key::MobileFocusChanged
                .get(ui_language())
                .into());
        }
        let editor = self
            .editor
            .as_mut()
            .map_err(|_| crate::gpui_roll::open_project_first())?;
        #[cfg(target_os = "android")]
        let focus = self
            .audio
            .focus
            .is_none()
            .then(OutputFocus::acquire)
            .transpose()?;
        let started = start(editor)?;
        #[cfg(target_os = "android")]
        {
            if focus.is_some() {
                self.audio.focus = focus;
            }
            self.audio.needs_resume = false;
        }
        Ok(started)
    }

    pub(super) fn audition_pitch(&mut self, pitch: u8, velocity: f32, cx: &mut Context<Self>) {
        self.trigger_pitch(pitch, velocity, None, cx);
    }

    pub(super) fn audition_roll_note(
        &mut self,
        note: crate::editor::RollNote,
        velocity: f32,
        cx: &mut Context<Self>,
    ) {
        self.trigger_pitch(note.pitch, velocity, Some(note), cx);
    }

    fn trigger_pitch(
        &mut self,
        pitch: u8,
        velocity: f32,
        note: Option<crate::editor::RollNote>,
        cx: &mut Context<Self>,
    ) {
        self.release_audition();
        #[cfg(target_os = "android")]
        if self.try_sung_preview(pitch, velocity, note, cx) {
            return;
        }
        #[cfg(not(target_os = "android"))]
        let _ = note;
        self.play_instrument_pitch(pitch, velocity, cx);
    }

    fn play_instrument_pitch(&mut self, pitch: u8, velocity: f32, cx: &mut Context<Self>) {
        match self.start_output(|editor| editor.audition_note(pitch, velocity)) {
            Ok(track) => {
                self.audio.audition = Some(Audition {
                    sounding: Some(Sounding::Note(track, pitch)),
                    release_at: Instant::now() + AUDITION_LENGTH,
                });
                self.ensure_audio_poll(cx);
            }
            Err(error) => self.message = Some(error.to_string().into()),
        }
        cx.notify();
    }

    pub(super) fn audition_chord(
        &mut self,
        tick: auris_session::prelude::Ticks,
        sweep: bool,
        cx: &mut Context<Self>,
    ) {
        use chord_audition::{Audition as Action, CHORD_VELOCITY, audition_for};
        let Ok(editor) = &self.editor else { return };
        let pitches = editor.session().harmony_voicing(tick);
        let track = editor.session().audition_track(Some(editor.track()));
        let sounding = match self
            .audio
            .audition
            .as_ref()
            .and_then(|a| a.sounding.as_ref())
        {
            Some(Sounding::Chord(owner, notes, ..)) if sweep && Some(*owner) == track => {
                Some(notes.as_slice())
            }
            _ => None,
        };
        match audition_for(sounding, &pitches) {
            Action::Hold => {
                // Equal voicings can belong to adjoining blocks. Move the highlight
                // without striking the same notes again or extending the safety timer.
                if let Some(Sounding::Chord(_, _, _, at)) = self
                    .audio
                    .audition
                    .as_mut()
                    .and_then(|a| a.sounding.as_mut())
                    && *at != tick
                {
                    *at = tick;
                    cx.notify();
                }
                return;
            }
            Action::Silence => {
                if self.release_audition() {
                    cx.notify();
                }
                return;
            }
            Action::Strike => self.release_audition(),
        };
        let Some(track) = track else {
            self.message = Some(
                auris_i18n::Key::NoInstrumentToHearItOn
                    .get(ui_language())
                    .into(),
            );
            cx.notify();
            return;
        };
        match self.start_output(|editor| editor.audition_chord(track, &pitches, CHORD_VELOCITY)) {
            Ok(()) => {
                let now = Instant::now();
                self.audio.audition = Some(Audition {
                    sounding: Some(Sounding::Chord(track, pitches, now, tick)),
                    release_at: now
                        + if sweep {
                            Duration::from_secs(30)
                        } else {
                            Duration::from_millis(800)
                        },
                });
                self.ensure_audio_poll(cx);
            }
            Err(error) => self.message = Some(error.to_string().into()),
        }
        cx.notify();
    }

    pub(super) fn end_chord_sweep(&mut self) {
        if let Some(Audition {
            sounding: Some(Sounding::Chord(_, _, start, _)),
            release_at,
        }) = &mut self.audio.audition
        {
            // Preserve a short tap even when Android delivers press and release together.
            *release_at = (*start + AUDITION_LENGTH).max(Instant::now());
        }
    }

    pub(super) fn audition_selection(
        &mut self,
        notes: &[crate::editor::RollNote],
        cx: &mut Context<Self>,
    ) {
        self.release_audition();
        match self.start_output(|editor| editor.audition_selection(notes)) {
            Ok(duration) => {
                self.audio.audition = Some(Audition {
                    sounding: Some(Sounding::Selection),
                    release_at: Instant::now() + duration,
                });
                self.ensure_audio_poll(cx);
            }
            Err(error) => self.message = Some(error.to_string().into()),
        }
        cx.notify();
    }

    pub(super) fn toggle_playback(&mut self, cx: &mut Context<Self>) {
        if self.audio.playing {
            self.stop_transport(cx);
            return;
        }
        self.release_audition();
        #[cfg(target_os = "android")]
        {
            self.agent.midi_render = None;
        }
        self.audio.stop_reference_audio();
        let playhead = self.playhead;
        self.message = match self.start_output(|editor| {
            let cue = playhead.unwrap_or_else(|| editor.initial_cue());
            editor.play_from(cue)?;
            Ok(cue)
        }) {
            Ok(cue) => {
                self.audio.set_playing(true);
                self.audio.audition = None;
                self.playhead = Some(cue);
                self.ensure_audio_poll(cx);
                None
            }
            Err(error) => Some(error.to_string().into()),
        };
        cx.notify();
    }

    pub(super) fn stop_audio(&mut self, cx: &mut Context<Self>) {
        if let Err(error) = self.suspend_audio() {
            self.message = Some(error.to_string().into());
        }
        cx.notify();
    }

    pub(super) fn stop_transport(&mut self, cx: &mut Context<Self>) {
        #[cfg(target_os = "android")]
        if self.keeps_output_open() {
            if let Err(error) = self.finish_transport(StopReason::KeepOutput) {
                self.message = Some(error.to_string().into());
            }
            cx.notify();
            return;
        }
        self.stop_audio(cx);
    }

    pub(super) fn release_audition(&mut self) -> bool {
        #[cfg(target_os = "android")]
        self.audio.sung.gate.cancel();
        self.release_sounding_note()
    }

    fn release_sounding_note(&mut self) -> bool {
        let note = self
            .audio
            .audition
            .as_mut()
            .and_then(|preview| preview.sounding.take());
        if let Some(active) = &note
            && let Ok(editor) = &mut self.editor
        {
            match active {
                Sounding::Chord(track, pitches, ..) => editor.release_chord(*track, pitches),
                Sounding::Note(track, pitch) => editor.release_note(*track, *pitch),
                Sounding::Selection => editor.release_selection(),
            }
        }
        note.is_some()
    }

    pub(super) fn suspend_audio(&mut self) -> Result<()> {
        self.finish_transport(StopReason::Explicit)
    }

    #[cfg(target_os = "android")]
    fn suspend_interrupted_output(&mut self) -> Result<()> {
        self.audio.needs_resume = true;
        self.message = None;
        self.suspend_audio()
    }

    fn finish_transport(&mut self, reason: StopReason) -> Result<()> {
        #[cfg(target_os = "android")]
        let keep_output = reason == StopReason::KeepOutput;
        #[cfg(not(target_os = "android"))]
        let keep_output = false;
        #[cfg(target_os = "android")]
        {
            self.agent.midi_render = None;
        }
        let was_playing = self.audio.playing;
        self.audio.set_playing(false);
        // Keep the focus request alive until the actual stream has closed.
        #[cfg(target_os = "android")]
        let _focus = if keep_output {
            None
        } else {
            self.audio.focus.take()
        };
        if !keep_output {
            self.audio.poll.take();
        }
        // Releasing an idle stream must not cancel a cold model still warming
        // the cache. Explicit stops and focus loss always cancel pending taps.
        if reason != StopReason::Idle {
            self.release_audition();
        }
        self.audio.audition = None;
        self.audio.stop_reference_audio();

        self.count_in_beats = 0;
        if let Ok(editor) = &mut self.editor {
            #[cfg(target_os = "android")]
            {
                editor.recording_session().cancel_input_calibration();
                if editor.session().calibrating_midi() || editor.session().calibrating_typing() {
                    editor.recording_session().cancel_typing_calibration();
                }
            }
            #[cfg(target_os = "android")]
            let recorded = editor.stop_recording();
            let stopped = if keep_output {
                editor.halt_transport();
                Ok(())
            } else {
                editor.stop()
            };
            if was_playing {
                self.playhead = Some(editor.playhead());
            }
            #[cfg(target_os = "android")]
            if let Some(report) = recorded? {
                self.report_recording(report);
            }
            stopped?;
        }
        Ok(())
    }

    pub(super) fn ensure_audio_poll(&mut self, cx: &mut Context<Self>) {
        if self.audio.active() {
            return;
        }
        let executor = cx.background_executor().clone();
        self.audio.poll = Some(cx.spawn(async move |view, cx| {
            loop {
                executor.timer(POLL_INTERVAL).await;
                if view.update(cx, Self::poll_audio).ok() != Some(true) {
                    break;
                }
            }
        }));
    }

    fn poll_audio(&mut self, cx: &mut Context<Self>) -> bool {
        #[cfg(target_os = "android")]
        if self.audio.focus_lost() {
            self.detach_poll();
            let stopped = self.suspend_interrupted_output();
            let detail = match stopped {
                Ok(()) => self.message.take().unwrap_or_default(),
                Err(error) => error.to_string().into(),
            };
            let reason = auris_i18n::Key::MobileFocusLost.get(ui_language());
            self.message = Some(if detail.is_empty() {
                reason.into()
            } else {
                format!("{reason} {detail}").into()
            });
            cx.notify();
            return false;
        }
        let Ok(editor) = &mut self.editor else {
            return false;
        };
        #[cfg(target_os = "android")]
        if ((editor.session().calibrating_input() || editor.session().calibrating_typing())
            && (self.panel != Panel::Recording || self.project_browser.open))
            || (editor.session().calibrating_midi()
                && (self.panel != Panel::Midi
                    || self.project_browser.open
                    || !self.midi.keeps_audio_open()))
        {
            // A connected keyboard or input monitor still needs this poll after cancellation.
            let keep_output = self.keeps_output_open();
            if !keep_output {
                self.detach_poll();
            }
            self.stop_transport(cx);
            return keep_output;
        }
        let (position, beats) = match editor.poll_transport() {
            Ok(reading) => reading,
            Err(error) => {
                self.detach_poll();
                self.message = Some(
                    self.suspend_audio()
                        .err()
                        .unwrap_or(error)
                        .to_string()
                        .into(),
                );
                cx.notify();
                return false;
            }
        };
        #[cfg(target_os = "android")]
        let keyboard_result = editor
            .recording_session()
            .take_typing_calibration()
            .or_else(|| editor.recording_session().take_midi_calibration());
        #[cfg(target_os = "android")]
        if let Some(result) = keyboard_result.map(|r| r.map(|_| ())).or_else(|| {
            editor
                .recording_session()
                .take_input_calibration()
                .map(|r| r.map(|_| ()))
        }) {
            self.playhead = Some(position);
            self.audio.set_playing(false);
            self.count_in_beats = 0;
            self.message = result.err().map(|error| super::failure_text(&error).into());
            if self.message.is_none()
                && let Some(library) = &mut self.projects
                && let Err(error) =
                    library.save_audio_preferences(editor.session().audio_preferences())
            {
                self.message = Some(super::failure_text(error.as_ref()).into());
            }
            cx.notify();
        }
        // Input monitoring and live MIDI can change peaks with a stationary playhead.
        let mut repaint = self.panel == Panel::Mixer
            || editor.effect_monitor.watching()
            || (self.panel == Panel::Tracks && !self.arrangement.track_list);
        #[cfg(target_os = "android")]
        {
            repaint |= self.panel == Panel::SignalFlow && !self.project_browser.open;
            self.recording
                .meters
                .sample(editor.session(), POLL_INTERVAL);
            // Monitoring can clip while transport and playhead are stationary.
            let clipped = self.recording.meters.clipped || editor.output_clipped();
            repaint |= clipped != self.last_clipped || (clipped && self.transport_open);
            self.last_clipped = clipped;
            if let Some(status) = editor.session().monitor_status() {
                repaint |= self.panel == Panel::Recording;
                if !status.running {
                    editor.stop_record_monitors();
                    self.message = Some(
                        auris_i18n::Key::MobileMonitorDisconnected
                            .get(ui_language())
                            .into(),
                    );
                    repaint = true;
                } else if status.rebuffers > self.recording.monitor_gaps {
                    self.message = Some(
                        auris_i18n::messages::monitor_gaps(ui_language(), status.rebuffers).into(),
                    );
                    repaint = true;
                }
                self.recording.monitor_gaps = status.rebuffers;
            }
        }
        #[cfg(target_os = "android")]
        if editor.session().is_recording() {
            match editor.poll_recording() {
                Ok(Some(report)) => {
                    self.report_recording(report);
                    return self.finish_punch_playback(position, cx);
                }
                Ok(None) => {
                    if editor
                        .session()
                        .recording_status()
                        .is_some_and(|status| !status.running)
                    {
                        self.detach_poll();
                        self.stop_audio(cx);
                        let report = self.message.take().unwrap_or_default();
                        self.message = Some(
                            format!(
                                "{} {report}",
                                auris_i18n::Key::TakeDeviceLost.get(ui_language())
                            )
                            .into(),
                        );
                        cx.notify();
                        return false;
                    }
                }
                Err(error) => {
                    self.message = Some(error.to_string().into());
                    return self.finish_punch_playback(position, cx);
                }
            }
            repaint = true;
        }
        if self.audio.playing && (self.playhead != Some(position) || self.count_in_beats != beats) {
            self.playhead = Some(position);
            self.count_in_beats = beats;
            repaint = true;
        }
        if let Some(release_at) = self
            .audio
            .audition
            .as_ref()
            .map(|preview| preview.release_at)
        {
            let now = Instant::now();
            if now >= release_at {
                repaint |= self.release_sounding_note();
            }
            if now >= release_at + AUDITION_TAIL {
                self.audio.audition = None;
            }
        }
        if let Some(request) = &self.audio.reference {
            repaint = true;
            if !request.is_active() {
                self.audio.reference = None;
            }
        }
        let idle =
            !self.audio.playing && self.audio.audition.is_none() && self.audio.reference.is_none();
        #[cfg(target_os = "android")]
        let idle = idle && !self.keeps_output_open();
        if idle {
            self.detach_poll();
            if let Err(error) = self.finish_transport(StopReason::Idle) {
                self.message = Some(error.to_string().into());
            }
            cx.notify();
            return false;
        }
        if repaint {
            cx.notify();
        }
        true
    }

    #[cfg(target_os = "android")]
    fn finish_punch_playback(
        &mut self,
        position: auris_session::prelude::Ticks,
        cx: &mut Context<Self>,
    ) -> bool {
        self.playhead = Some(position);
        let keep_output = self.keeps_output_open();
        if !keep_output {
            self.detach_poll();
        }
        self.stop_transport(cx);
        keep_output
    }

    fn detach_poll(&mut self) {
        if let Some(task) = self.audio.poll.take() {
            // The poll is ending from inside its own task.
            task.detach();
        }
    }
}
