//! Single-note voice auditions for the Android roll.
use super::{Audition, Context, Duration, Instant, Panel, PianoRoll, TrackId};
use crate::editor::RollNote;
use auris_session::prelude::AudioBuffer;
use std::sync::{Arc, atomic::Ordering};

#[derive(Default)]
pub(super) struct Previews {
    pub(super) gate: crate::preview_gate::PreviewGate,
    cache: Vec<(Key, Arc<AudioBuffer>)>,
}

#[derive(PartialEq)]
struct Key {
    document: String,
    revision: u64,
    track: TrackId,
    pitch: u8,
    phonemes: Vec<String>,
}

impl PianoRoll {
    pub(super) fn try_sung_preview(
        &mut self,
        pitch: u8,
        velocity: f32,
        note: Option<RollNote>,
        cx: &mut Context<Self>,
    ) -> bool {
        let Ok(editor) = &mut self.editor else {
            return false;
        };
        let track = editor.track();
        let session = editor.singer_session();
        let Some(singer) = session
            .project()
            .track(track)
            .and_then(|row| row.kind.as_singer())
        else {
            return false;
        };
        let Some(voice) = &singer.voice else {
            return false;
        };
        let speaker = voice.speaker.clone();
        let seed = singer.take.as_ref().map_or(0, |take| take.seed);
        let phonemes = note
            .and_then(|note| {
                let (owner, clip) = session.project().midi_clip(note.clip)?;
                let original = clip.notes.get(note.index)?;
                (owner == track && original.pitch == pitch).then(|| original.phonemes.clone())
            })
            .unwrap_or_default();
        let key = Key {
            document: session.document_instance().to_owned(),
            revision: session.revision(),
            track,
            pitch,
            phonemes,
        };
        if let Some((_, buffer)) = self.audio.sung.cache.iter().find(|(old, _)| old == &key) {
            log::debug!("Reusing singer note preview");
            self.play_sung_buffer(track, pitch, buffer.clone(), cx);
            return true;
        }
        // Never queue model loads behind a take or a flurry of taps.
        if self.audio.sung.gate.busy() || self.singer.busy() || session.is_recording() {
            return false;
        }
        let Ok(render) = session.prepare_sung_preview(track, pitch, &key.phonemes, seed) else {
            return false;
        };
        let Ok(job) = session.begin_singer_voice_load_for_automatic_access(track) else {
            return false;
        };
        let Some(cancel) = self.audio.sung.gate.begin() else {
            return false;
        };
        let timeout = cancel.clone();
        let document = session.agent_document();
        let timer = cx.background_executor().timer(Duration::from_millis(300));
        cx.spawn(async move |view, cx| {
            timer.await;
            let _ = view.update(cx, |view, cx| {
                if view.panel == Panel::Roll
                    && view.editor.as_ref().is_ok_and(|editor| {
                        editor.track() == track
                            && document.matches(editor.session())
                            && !editor.session().is_recording()
                    })
                    && view.audio.sung.gate.fallback(&timeout)
                {
                    view.play_instrument_pitch(pitch, velocity, cx);
                }
            });
        })
        .detach();
        cx.spawn(async move |view, cx| {
            let flag = cancel.clone();
            let result = cx
                .background_executor()
                .spawn(async move {
                    let load = job.run(&flag).ok()??;
                    let id = load.speaker_id(speaker.as_deref()).ok()?;
                    if flag.load(Ordering::Relaxed) {
                        return None;
                    }
                    let audio = render.run(load.model(), id).ok()?;
                    Some((load, audio))
                })
                .await;
            let _ = view.update(cx, |view, cx| {
                let Some(play) = view.audio.sung.gate.finish(&cancel) else {
                    return;
                };
                let Ok(editor) = &mut view.editor else { return };
                if view.panel != Panel::Roll || editor.track() != track || view.singer.busy() {
                    return;
                }
                let session = editor.singer_session();
                if session.document_instance() != key.document
                    || session.revision() != key.revision
                    || session.is_recording()
                {
                    return;
                }
                let Some((load, (samples, rate))) = result else {
                    if play {
                        view.play_instrument_pitch(pitch, velocity, cx);
                    }
                    return;
                };
                if session.continue_singer_voice_load(load).is_none() {
                    return;
                }
                log::info!(
                    "Singer note preview rendered ({} samples, play={play})",
                    samples.len()
                );
                let buffer = session.singer_preview_buffer(&samples, rate);
                let cache = &mut view.audio.sung.cache;
                if cache.len() >= 16 {
                    cache.remove(0);
                }
                cache.push((key, buffer.clone()));
                // A cold model may take seconds. Warm it for the next tap without
                // starting playback after the user has moved on.
                if play {
                    view.play_sung_buffer(track, pitch, buffer, cx);
                }
            });
        })
        .detach();
        true
    }

    fn play_sung_buffer(
        &mut self,
        track: TrackId,
        pitch: u8,
        buffer: Arc<AudioBuffer>,
        cx: &mut Context<Self>,
    ) {
        let duration = Duration::from_secs_f64(buffer.frame_count() as f64 / buffer.sample_rate());
        match self.start_output(|editor| {
            editor.start_audio()?;
            editor.singer_session().play_singer_preview(track, &buffer);
            Ok(())
        }) {
            Ok(()) => {
                self.audio.audition = Some(Audition {
                    sounding: Some(super::Sounding::Note(track, pitch)),
                    release_at: Instant::now() + duration,
                });
                self.ensure_audio_poll(cx);
            }
            Err(error) => self.message = Some(error.to_string().into()),
        }
        cx.notify();
    }
}
