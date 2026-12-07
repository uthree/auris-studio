//! Glissandi: runs written on a clip as a line, edited here and heard everywhere.
//!
//! The line is text and the run it strikes is performance — see [`Glissando`] — so every command
//! here edits the line and rebuilds the graph, and only [`Session::bake_glissando`] writes notes.
//! A run belongs on an instrument: a drum track's keys name sounds rather than a scale, and a
//! singer's notes need words a run does not have, so both are refused.

use auris_core::time::Ticks;
use auris_core::{ClipId, Glissando, GlissandoId, MidiClip, PitchClasses, TrackKind};

use crate::error::SessionError;
use crate::history::Edit;

use super::Session;

impl Session {
    /// The glissandi written on a clip; empty when it has none or is not a note clip.
    pub fn glissandi(&self, clip: ClipId) -> &[Glissando] {
        self.project
            .midi_clip(clip)
            .map(|(_, clip)| clip.glissandi.as_slice())
            .unwrap_or_default()
    }

    /// One glissando.
    pub fn glissando(&self, clip: ClipId, id: GlissandoId) -> Option<&Glissando> {
        self.glissandi(clip).iter().find(|line| line.id == id)
    }

    /// Writes a straight run from `from` to `to`, each a time in the clip and a pitch, striking
    /// the pitch classes in `steps`, and returns its id.
    pub fn add_glissando(
        &mut self,
        clip: ClipId,
        from: (Ticks, f32),
        to: (Ticks, f32),
        steps: PitchClasses,
    ) -> Result<GlissandoId, SessionError> {
        let mut candidate = self.glissando_clip(clip)?;
        let id = GlissandoId(
            candidate
                .glissandi
                .iter()
                .map(|line| line.id.0)
                .max()
                .unwrap_or(0)
                + 1,
        );
        let line = Glissando::new(id, from, to, steps);
        if !line.is_drawn() {
            return Err(SessionError::Glissando(
                "a run needs two different moments".into(),
            ));
        }
        candidate.glissandi.push(line);
        self.commit_glissandi(clip, candidate, Edit::SetGlissando)?;
        Ok(id)
    }

    /// Replaces the glissando with `line`'s id by `line`, normalised: its points, its steps,
    /// its force and how it is held.
    ///
    /// A drag of a point calls this on every move inside a transaction, which is why it records
    /// nothing when the line comes out as it already was.
    pub fn set_glissando(&mut self, clip: ClipId, mut line: Glissando) -> Result<(), SessionError> {
        line.normalise();
        if !line.is_drawn() {
            return Err(SessionError::Glissando(
                "a run needs two different moments".into(),
            ));
        }
        let mut candidate = self.glissando_clip(clip)?;
        let slot = candidate
            .glissandi
            .iter_mut()
            .find(|held| held.id == line.id)
            .ok_or(SessionError::UnknownGlissando(line.id.0))?;
        if *slot == line {
            return Ok(());
        }
        *slot = line;
        self.commit_glissandi(clip, candidate, Edit::SetGlissando)
    }

    /// Takes a glissando off the clip.
    pub fn remove_glissando(&mut self, clip: ClipId, id: GlissandoId) -> Result<(), SessionError> {
        let mut candidate = self.glissando_clip(clip)?;
        let before = candidate.glissandi.len();
        candidate.glissandi.retain(|line| line.id != id);
        if candidate.glissandi.len() == before {
            return Err(SessionError::UnknownGlissando(id.0));
        }
        self.commit_glissandi(clip, candidate, Edit::SetGlissando)
    }

    /// Writes the notes a glissando strikes into the clip and takes the line off, returning how
    /// many notes were written.
    ///
    /// What is written is the run as the line strikes it, before the performance stack: the
    /// stack goes on performing it exactly as it did, now as written notes. That is the whole
    /// difference between this and [`Self::freeze_clip_transforms`], which bakes the runs along
    /// with everything else it performs.
    pub fn bake_glissando(&mut self, clip: ClipId, id: GlissandoId) -> Result<usize, SessionError> {
        let mut candidate = self.glissando_clip(clip)?;
        let index = candidate
            .glissandi
            .iter()
            .position(|line| line.id == id)
            .ok_or(SessionError::UnknownGlissando(id.0))?;
        let line = candidate.glissandi.remove(index);
        let notes = line.notes();
        let count = notes.len();
        candidate.notes.extend(notes);
        candidate.notes.sort_by_key(|note| (note.start, note.pitch));
        self.commit_glissandi(clip, candidate, Edit::BakeGlissando)?;
        Ok(count)
    }

    /// A copy of the clip to edit, once it is known to be on a track that can play a run.
    fn glissando_clip(&self, clip: ClipId) -> Result<MidiClip, SessionError> {
        let Some((track, target)) = self.project.midi_clip(clip) else {
            return Err(if self.audio_clip_exists(clip) {
                SessionError::NotANoteClip(clip.0)
            } else {
                SessionError::UnknownClip(clip.0)
            });
        };
        let kind = &self
            .project
            .track(track)
            .ok_or(SessionError::UnknownTrack(track.0))?
            .kind;
        if !matches!(kind, TrackKind::Instrument(_)) {
            return Err(SessionError::WrongTrackKind {
                id: track.0,
                actual: kind.label(),
                expected: "an instrument track",
            });
        }
        Ok(target.clone())
    }

    /// Checks the edited clip against the loop budget before anything changes, then puts it in.
    fn commit_glissandi(
        &mut self,
        clip: ClipId,
        mut candidate: MidiClip,
        edit: Edit,
    ) -> Result<(), SessionError> {
        candidate.fit_length_to_notes(self.project.grid);
        candidate.looped_note_instances()?;
        self.record(edit);
        *self
            .project
            .midi_clip_mut(clip)
            .ok_or(SessionError::UnknownClip(clip.0))? = candidate;
        self.invalidate_graph();
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::session::fixtures::{session_with_clip, undo_depth};

    fn beats(beats: f64) -> Ticks {
        Ticks::from_beats(beats)
    }

    #[test]
    fn a_run_is_written_heard_and_undone() {
        let (mut session, _, clip) = session_with_clip();
        let written = session.project().midi_clip(clip).unwrap().1.notes.len();
        let heard = |session: &Session| {
            session
                .project()
                .midi_clip(clip)
                .unwrap()
                .1
                .sounding_notes(120.0)
                .count()
        };
        let before = heard(&session);
        let depth = undo_depth(&mut session);

        let id = session
            .add_glissando(
                clip,
                (beats(0.0), 60.0),
                (beats(1.0), 72.0),
                PitchClasses::WHITE,
            )
            .unwrap();
        assert_eq!(heard(&session), before + 7);
        assert_eq!(
            session.project().midi_clip(clip).unwrap().1.notes.len(),
            written
        );
        assert_eq!(undo_depth(&mut session), depth + 1);

        session.undo();
        assert!(session.glissando(clip, id).is_none());
        assert_eq!(heard(&session), before);
    }

    #[test]
    fn a_line_is_reshaped_and_an_unchanged_one_records_nothing() {
        let (mut session, _, clip) = session_with_clip();
        let id = session
            .add_glissando(
                clip,
                (beats(0.0), 60.0),
                (beats(1.0), 72.0),
                PitchClasses::WHITE,
            )
            .unwrap();
        let mut line = session.glissando(clip, id).unwrap().clone();
        let depth = undo_depth(&mut session);
        session.set_glissando(clip, line.clone()).unwrap();
        assert_eq!(undo_depth(&mut session), depth);

        line.steps = PitchClasses::CHROMATIC;
        session.set_glissando(clip, line).unwrap();
        assert_eq!(session.glissando(clip, id).unwrap().notes().len(), 12);
        assert_eq!(undo_depth(&mut session), depth + 1);
    }

    #[test]
    fn baking_writes_the_run_as_notes_and_sounds_the_same() {
        let (mut session, _, clip) = session_with_clip();
        let id = session
            .add_glissando(
                clip,
                (beats(0.0), 72.0),
                (beats(1.0), 60.0),
                PitchClasses::WHITE,
            )
            .unwrap();
        let sorted = |session: &Session| {
            let mut notes: Vec<_> = session
                .project()
                .midi_clip(clip)
                .unwrap()
                .1
                .sounding_notes(120.0)
                .map(|note| (note.start, note.pitch, note.length))
                .collect();
            notes.sort();
            notes
        };
        let heard = sorted(&session);
        assert_eq!(session.bake_glissando(clip, id).unwrap(), 7);
        assert!(session.glissandi(clip).is_empty());
        assert_eq!(sorted(&session), heard);
    }

    #[test]
    fn freezing_the_performance_bakes_the_runs_with_it() {
        let (mut session, _, clip) = session_with_clip();
        session
            .add_glissando(
                clip,
                (beats(0.0), 60.0),
                (beats(1.0), 72.0),
                PitchClasses::WHITE,
            )
            .unwrap();
        session
            .set_clip_transforms(
                clip,
                vec![auris_core::NoteTransform::Transpose { semitones: 2 }],
            )
            .unwrap();
        let mut heard: Vec<_> = session
            .project()
            .midi_clip(clip)
            .unwrap()
            .1
            .sounding_notes(120.0)
            .map(|note| (note.start, note.pitch))
            .collect();
        heard.sort();

        session.freeze_clip_transforms(clip).unwrap();
        let frozen = session.project().midi_clip(clip).unwrap().1;
        assert!(
            frozen.glissandi.is_empty(),
            "a baked run must not play twice"
        );
        let mut after: Vec<_> = frozen
            .sounding_notes(120.0)
            .map(|note| (note.start, note.pitch))
            .collect();
        after.sort();
        assert_eq!(after, heard);
    }

    #[test]
    fn a_run_is_refused_on_a_drum_track_and_on_a_single_moment() {
        let (mut session, _, clip) = session_with_clip();
        let flat = session.add_glissando(
            clip,
            (beats(1.0), 60.0),
            (beats(1.0), 72.0),
            PitchClasses::WHITE,
        );
        assert!(matches!(flat, Err(SessionError::Glissando(_))));

        let drums = session
            .add_drum_track("Drums", "auris.synth.noisedrum")
            .unwrap();
        let drum_clip = session
            .add_midi_clip(drums, "Beat", Ticks::ZERO, beats(4.0))
            .unwrap();
        let refused = session.add_glissando(
            drum_clip,
            (beats(0.0), 36.0),
            (beats(1.0), 48.0),
            PitchClasses::WHITE,
        );
        assert!(matches!(refused, Err(SessionError::WrongTrackKind { .. })));
    }

    #[test]
    fn removing_a_run_that_is_not_there_says_so() {
        let (mut session, _, clip) = session_with_clip();
        assert!(matches!(
            session.remove_glissando(clip, GlissandoId(9)),
            Err(SessionError::UnknownGlissando(9))
        ));
    }
}
