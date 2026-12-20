//! Lend hardware to a detached agent score while recording a part.
use super::{PianoRoll, button, ui_language};
use crate::gpui_roll::palette;
use crate::{
    gpui::{Context, Div, Task, div, prelude::*, px, rgb},
    gpui_audio_focus::OutputFocus,
};
use auris_i18n::Key;
use auris_session::{
    LAYOUT, NoteRecordMode, Session, SessionOptions, TypingRole,
    prelude::{ClipId, Note, Ticks, TrackId, midi_name},
};
use std::time::Duration;

pub(super) struct Take {
    _poll: Task<()>,
    session: Session,
    focus: OutputFocus,
    track: TrackId,
    clip: ClipId,
}

impl Take {
    fn finish(mut self) -> Result<Vec<Note>, String> {
        self.session.release_typed_notes();
        let report = self.session.stop_recording();
        self.session.stop();
        self.session.set_midi_input(false);
        self.session
            .set_audio_suspended(true)
            .map_err(|e| e.to_string())?;
        report.map_err(|e| e.to_string())?;
        self.session
            .fold_reference_take(self.clip, &[self.clip])
            .map_err(|e| e.to_string())?;
        self.session
            .midi_clip(self.clip)
            .map(|clip| clip.notes.clone())
            .ok_or_else(|| Key::AgentMusicUnavailable.get(ui_language()).into())
    }
}

impl PianoRoll {
    pub(crate) fn start_reference_take(&mut self, voice: bool, cx: &mut Context<Self>) {
        if self.reference_take.is_some()
            || self.agent.midi.is_none()
            || self.is_recording()
            || self.audio.playing
            || self.monitoring_input()
            || !self.midi.foreground
        {
            self.agent.status = Some(Key::AgentMusicUnavailable.get(ui_language()).into());
            cx.notify();
            return;
        }
        self.stop_reference_audio();
        self.midi_foreground(false, cx);
        match self.open_reference_take(voice, cx) {
            Ok(take) => {
                self.reference_take = Some(take);
                self.agent.status = None;
            }
            Err(error) => {
                self.agent.status = Some(error.to_string());
                self.midi_foreground(true, cx);
            }
        }
        cx.notify();
    }

    fn open_reference_take(
        &mut self,
        voice: bool,
        cx: &mut Context<Self>,
    ) -> crate::editor::Result<Take> {
        self.suspend_audio()?;
        let source = self
            .editor
            .as_ref()
            .map_err(|_| crate::gpui_roll::open_project_first())?
            .session();
        let draft = self
            .agent
            .midi
            .as_ref()
            .ok_or(Key::MobileMidiReferenceMissing.get(ui_language()))?;
        let part = &draft.score.tracks[draft.track];
        let focus = OutputFocus::acquire()?;
        let mut options = SessionOptions::headless().with_sample_rate(source.sample_rate());
        options.audio = true;
        options.audio_suspended = true;
        let mut session = Session::new(options)?;
        session.set_reference_timeline(&draft.score, Ticks::ZERO)?;
        let track = if part.channel == 9 {
            session.add_default_drum_track(&part.name)?
        } else {
            session.add_default_instrument_track(&part.name)?
        };
        let length = part
            .notes
            .iter()
            .map(Note::end)
            .max()
            .unwrap_or(Ticks::ZERO)
            .max(Ticks::QUARTER * 8);
        let clip = session.add_midi_clip(track, &part.name, Ticks::ZERO, length)?;
        session.replace_notes(clip, part.notes.clone())?;
        session.forget_history();
        session.set_audio_preferences(source.audio_preferences().clone())?;
        session.set_audio_suspended(false)?;
        if !session.audio_status().running {
            return Err(Key::NoAudioOutput.get(ui_language()).into());
        }
        session.apply_midi_preferences(&self.midi.preferences);
        session.set_voice_input(voice);
        session.set_midi_target(Some(track));
        session.set_midi_input(self.midi.preferences.enabled);
        session.set_note_record_mode(NoteRecordMode::Merge);
        session.set_count_in_bars(source.count_in_bars());
        session.set_metronome(source.metronome());
        session.set_musical_typing(true);
        session.start_recording_from(Some(track), Ticks(draft.start))?;
        focus.transport_running(true);
        let executor = cx.background_executor().clone();
        let poll = cx.spawn(async move |view, cx| {
            loop {
                executor.timer(Duration::from_millis(60)).await;
                if view
                    .update(cx, |view, cx| {
                        let Some(take) = &mut view.reference_take else {
                            return false;
                        };
                        take.session.poll();
                        if take.focus.lost()
                            || take.session.take_output_changed()
                            || !take.session.is_recording()
                        {
                            view.stop_reference_take(true, cx);
                            return false;
                        }
                        cx.notify();
                        true
                    })
                    .ok()
                    != Some(true)
                {
                    break;
                }
            }
        });
        Ok(Take {
            session,
            focus,
            track,
            clip,
            _poll: poll,
        })
    }
    pub(super) fn stop_reference_take(&mut self, resume: bool, cx: &mut Context<Self>) {
        if let Some(take) = self.reference_take.take() {
            let result = take.finish().and_then(|notes| {
                let draft = self
                    .agent
                    .midi
                    .as_mut()
                    .ok_or_else(|| Key::AgentMusicUnavailable.get(ui_language()).to_owned())?;
                draft.land_take(notes)
            });
            self.agent.status = result.err();
            if resume {
                self.midi_foreground(true, cx);
            }
            cx.notify();
        }
    }
    pub(super) fn render_reference_take(&self, take: &Take, cx: &Context<Self>) -> Div {
        let lang = ui_language();
        let beat = take.session.playhead().0 as f64 / Ticks::QUARTER.0 as f64 + 1.;
        let count = take.session.count_in_beats_left();
        let label = if take.session.following_voice() {
            Key::AgentMidiVoice
        } else {
            Key::AgentMidiRecord
        };
        let keys = take_keys(&take.session, true, cx);
        div()
            .flex()
            .flex_col()
            .flex_1()
            .min_h_0()
            .gap(px(12.))
            .child(div().text_color(rgb(palette().danger)).child(format!(
                "●  {}   {}  {}",
                label.get(lang),
                Key::AgentMidiBeats.get(lang),
                if count > 0 {
                    format!("−{count}")
                } else {
                    format!("{beat:.2}")
                }
            )))
            .child(
                button("stop-reference-take", Key::AgentMidiStop.get(lang))
                    .on_click(cx.listener(|view, _, _, cx| view.stop_reference_take(true, cx))),
            )
            .child(
                div()
                    .id("reference-keys")
                    .overflow_y_scroll()
                    .flex_1()
                    .min_h_0()
                    .child(keys),
            )
    }
}

/// Use the same pitch layout and raw touch timing for project and reference takes.
pub(super) fn take_keys(session: &Session, reference: bool, cx: &Context<PianoRoll>) -> Div {
    let typing = session.typing_keyboard();
    let mut keys = div().flex().flex_wrap().gap(px(6.));
    for (index, &(key, role)) in LAYOUT.iter().enumerate() {
        let (text, active) = match role {
            TypingRole::Note(step) => {
                let pitch = typing.root() + step;
                (
                    midi_name(pitch),
                    typing.sounding().any(|p| i32::from(p) == pitch),
                )
            }
            TypingRole::OctaveDown => ("−12".into(), false),
            TypingRole::OctaveUp => ("+12".into(), false),
            _ => continue,
        };
        // Claim the raw drag on contact. A synthesized tap arrives only at
        // release and would record a down/up pair within the same frame.
        use super::pointer_input::{Pointer, pointer_input_with_kind};
        let surface = button(("record-key", index), text)
            .relative()
            .bg(rgb(if active {
                palette().selected
            } else {
                palette().raised
            }))
            .min_h(px(60.));
        keys = keys.child(pointer_input_with_kind(
            surface,
            cx,
            move |view, _, phase, _, _, cx| {
                let target = if reference {
                    view.reference_take
                        .as_mut()
                        .map(|take| (&mut take.session, take.track))
                } else {
                    view.editor.as_mut().ok().and_then(|editor| {
                        let session = editor.recording_session();
                        let track = session.note_take_track()?;
                        Some((session, track))
                    })
                };
                if let Some((session, track)) = target {
                    match phase {
                        Pointer::Start => {
                            session.typing_press(track, key);
                        }
                        Pointer::End | Pointer::Cancel => {
                            session.typing_release(key);
                        }
                        Pointer::Move => return,
                    }
                    cx.notify();
                }
            },
        ));
    }
    keys
}
