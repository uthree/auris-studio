use std::time::{Duration, Instant};

use auris_session::prelude::TrackId;

use crate::{
    editor::Result,
    gpui::{Context, Task},
};

use super::{Panel, PianoRoll};

const POLL_INTERVAL: Duration = Duration::from_millis(33);
// Android delivers a tap on release. Give it time to sound and leave room for the release and
// effects before giving back the output. More taps reuse the open stream.
const AUDITION_LENGTH: Duration = Duration::from_millis(220);
const AUDITION_TAIL: Duration = Duration::from_secs(2);

struct Audition {
    note: Option<(TrackId, u8)>,
    release_at: Instant,
}

#[derive(Default)]
pub(super) struct AudioState {
    poll: Option<Task<()>>,
    pub(super) playing: bool,
    audition: Option<Audition>,
}

impl AudioState {
    pub(super) fn active(&self) -> bool {
        self.poll.is_some()
    }

    pub(super) fn sounding(&self, track: TrackId, pitch: u8) -> bool {
        self.audition.as_ref().and_then(|preview| preview.note) == Some((track, pitch))
    }

    #[cfg(target_os = "android")]
    pub(super) fn idle(&self) -> bool {
        !self.playing && self.audition.is_none()
    }
}

impl PianoRoll {
    pub(super) fn audition_pitch(&mut self, pitch: u8, velocity: f32, cx: &mut Context<Self>) {
        self.release_audition();
        let Ok(editor) = &mut self.editor else {
            return;
        };
        match editor.audition_note(pitch, velocity) {
            Ok(track) => {
                self.audio.audition = Some(Audition {
                    note: Some((track, pitch)),
                    release_at: Instant::now() + AUDITION_LENGTH,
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
        let Ok(editor) = &mut self.editor else {
            return;
        };
        let cue = self.playhead.unwrap_or_else(|| editor.initial_cue());
        self.message = editor
            .play_from(cue)
            .err()
            .map(|error| error.to_string().into());
        if self.message.is_none() {
            self.audio.playing = true;
            self.audio.audition = None;
            self.playhead = Some(cue);
            self.ensure_audio_poll(cx);
        }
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
        if self.midi.keeps_audio_open() {
            if let Err(error) = self.finish_transport(true) {
                self.message = Some(error.to_string().into());
            }
            cx.notify();
            return;
        }
        self.stop_audio(cx);
    }

    pub(super) fn release_audition(&mut self) -> bool {
        let note = self
            .audio
            .audition
            .as_mut()
            .and_then(|preview| preview.note.take());
        if let Some((track, pitch)) = note
            && let Ok(editor) = &mut self.editor
        {
            editor.release_note(track, pitch);
        }
        note.is_some()
    }

    pub(super) fn suspend_audio(&mut self) -> Result<()> {
        self.finish_transport(false)
    }

    fn finish_transport(&mut self, keep_output: bool) -> Result<()> {
        if !keep_output {
            self.audio.poll.take();
        }
        self.release_audition();
        self.audio.audition = None;
        let was_playing = std::mem::take(&mut self.audio.playing);
        self.count_in_beats = 0;
        if let Ok(editor) = &mut self.editor {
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
        let Ok(editor) = &mut self.editor else {
            return false;
        };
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
        let mut repaint = self.panel == Panel::Mixer;
        #[cfg(target_os = "android")]
        if editor.session().is_recording() {
            self.recording.peak = editor.session().input_peak();
            match editor.poll_recording() {
                Ok(Some(report)) => self.report_recording(report),
                Ok(None) => {
                    if editor
                        .session()
                        .recording_status()
                        .is_some_and(|status| !status.running)
                    {
                        self.detach_poll();
                        self.stop_audio(cx);
                        let report = self.message.take().unwrap_or_default();
                        self.message = Some(format!("Input disconnected. {report}").into());
                        cx.notify();
                        return false;
                    }
                }
                Err(error) => self.message = Some(error.to_string().into()),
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
                repaint |= self.release_audition();
            }
            if now >= release_at + AUDITION_TAIL {
                self.audio.audition = None;
                let stop = !self.audio.playing;
                #[cfg(target_os = "android")]
                let stop = stop && !self.midi.keeps_audio_open();
                if stop {
                    self.detach_poll();
                    self.stop_audio(cx);
                    return false;
                }
            }
        }
        if repaint {
            cx.notify();
        }
        true
    }

    fn detach_poll(&mut self) {
        if let Some(task) = self.audio.poll.take() {
            // The poll is ending from inside its own task.
            task.detach();
        }
    }
}
