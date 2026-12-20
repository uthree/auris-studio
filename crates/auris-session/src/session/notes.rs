//! What is inside a MIDI clip.
//!
//! Adding, deleting, duplicating, transposing, moving and resizing notes, and how hard each is
//! struck. Every one of them takes a [`ClipId`] and an index or a slice of indices, because the
//! piano roll edits a selection and a selection is what a gesture produces.
//!
//! Two of them come in pairs — one note and many — and the many-note form is not a loop over the
//! single-note one: a chord played harder has to keep its shape, so the whole selection is scaled
//! by whatever headroom its loudest note has left.

use auris_core::time::Ticks;
use auris_core::{ClipId, MidiClip, Note};

use crate::error::SessionError;
use crate::history::Edit;

use super::Session;

/// Which of a note's two numbers a quantise pass moves.
///
/// Separate because they are separately wrong. A part played a little ahead of the beat wants its
/// starts tidied and its phrasing left alone; a part played with ragged releases wants the
/// opposite, and doing both to a performance that only needed one is how a take stops sounding
/// like anybody played it.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum Quantize {
    /// Where each note begins.
    Starts,
    /// How long each note is held.
    Lengths,
    /// Both at once.
    Both,
}

impl Quantize {
    /// Whether this pass moves where a note begins.
    pub fn moves_starts(self) -> bool {
        matches!(self, Quantize::Starts | Quantize::Both)
    }

    /// Whether this pass changes how long a note is held.
    pub fn moves_lengths(self) -> bool {
        matches!(self, Quantize::Lengths | Quantize::Both)
    }
}

/// Where one note lands when it is snapped to `grid`.
///
/// Free rather than a method on the command so the rule can be read and checked on its own, which
/// is the whole of what quantising is: nearest division either way, for both numbers.
///
/// A **length never rounds down to nothing**. Snapping to the nearest division would delete every
/// note shorter than half of one, and a note that vanishes because it was played crisply is not a
/// tidying-up. One division is the floor, so a sixteenth-note grid turns a clipped grace note into
/// a sixteenth rather than into silence.
///
/// Nothing here bounds the note against the clip. A note quantised past the end is
/// [`MidiClip::playable_notes`]' business, and it answers the same way it does for a note somebody
/// dragged there: the clip is a window, and dragging its edge back out brings the note back.
pub fn quantized(note: &Note, grid: Ticks, what: Quantize) -> Note {
    let grid = Ticks(grid.raw().max(1));
    let start = match what.moves_starts() {
        true => note.start.max_zero().snap_nearest(grid),
        false => note.start,
    };
    let length = match what.moves_lengths() {
        true => note.length.snap_nearest(grid).max(grid),
        false => note.length,
    };
    Note {
        start,
        length,
        ..note.clone()
    }
}

pub(crate) fn replacement_clip(
    target: &MidiClip,
    notes: Vec<Note>,
) -> Result<MidiClip, SessionError> {
    for (index, note) in notes.iter().enumerate() {
        let field = if note.pitch > 127 {
            Some("pitch must be 0..127")
        } else if !(0.0..=1.0).contains(&note.velocity) {
            Some("velocity must be 0..1")
        } else if note.start.raw() < 0 {
            Some("start must be nonnegative")
        } else if note.length.raw() < 1 {
            Some("length must be at least one tick")
        } else if note
            .start
            .raw()
            .checked_add(note.length.raw())
            .is_none_or(|end| end > target.length.raw())
        {
            Some("length must fit inside the clip")
        } else {
            None
        };
        if let Some(field) = field {
            return Err(SessionError::InvalidNotes(format!(
                "notes[{index}].{field}"
            )));
        }
    }
    let mut candidate = target.clone();
    candidate.notes = notes;
    candidate.looped_note_instances()?;
    Ok(candidate)
}

/// Removes sorted, deduplicated, in-bounds note indices in one stable pass.
fn remove_note_indices(notes: &mut Vec<Note>, doomed: &[usize]) {
    let (Some(&first), Some(&last)) = (doomed.first(), doomed.last()) else {
        return;
    };
    // Single notes and contiguous selections can remove one range directly, including a whole
    // clip or its tail, without scanning the unaffected prefix.
    if last - first == doomed.len() - 1 {
        notes.drain(first..=last);
        return;
    }
    let mut selected = 0;
    let mut note_index = 0;
    notes.retain(|_| {
        let remove = selected < doomed.len() && doomed[selected] == note_index;
        selected += usize::from(remove);
        note_index += 1;
        !remove
    });
}

impl Session {
    /// Replace only a clip's authored notes in one undoable edit.
    /// Validates the entire batch before mutation; identical retries create no history.
    /// Empty input clears notes. Clip curves, recipe, transforms and length are preserved.
    pub fn replace_notes(&mut self, clip: ClipId, notes: Vec<Note>) -> Result<(), SessionError> {
        let (_, target) = self
            .project
            .midi_clip(clip)
            .ok_or(SessionError::UnknownClip(clip.0))?;
        let candidate = replacement_clip(target, notes)?;
        if target.notes == candidate.notes {
            return Ok(());
        }
        self.record(Edit::ExternalChanges);
        *self
            .project
            .midi_clip_mut(clip)
            .ok_or(SessionError::UnknownClip(clip.0))? = candidate;
        self.invalidate_graph();
        Ok(())
    }

    /// Adds a note to a MIDI clip, returning its index.
    pub fn add_note(&mut self, clip: ClipId, note: Note) -> Result<usize, SessionError> {
        let grid = self.project.grid;
        let mut candidate = self
            .project
            .midi_clip(clip)
            .map(|(_, target)| target.clone())
            .ok_or(SessionError::UnknownClip(clip.0))?;
        candidate.notes.push(Note {
            pitch: note.pitch.min(127),
            velocity: Self::finite_unit(note.velocity),
            start: note.start.max_zero(),
            length: Ticks(note.length.raw().max(1)),
            ..note
        });
        candidate.fit_length_to_notes(grid);
        candidate.looped_note_instances()?;
        let index = candidate.notes.len() - 1;

        // Validate the complete candidate before history or document state changes. This keeps a
        // rejected addition atomic and avoids scanning unrelated tracks for a renderer-only
        // complete-graph budget.
        self.record(Edit::AddNote);
        *self
            .project
            .midi_clip_mut(clip)
            .ok_or(SessionError::UnknownClip(clip.0))? = candidate;
        self.invalidate_graph();
        Ok(index)
    }

    /// Removes notes by index. Indices that do not exist are ignored.
    pub fn remove_notes(&mut self, clip: ClipId, indices: &[usize]) -> Result<(), SessionError> {
        self.remove_notes_as(Edit::DeleteNotes, clip, indices)
    }

    /// [`Self::remove_notes`] under a named edit, so a cut undoes as a cut.
    ///
    /// The two are the same removal and differ only in what Undo is called afterwards, which is
    /// worth a parameter and not worth a second copy of the loop.
    pub(super) fn remove_notes_as(
        &mut self,
        edit: Edit,
        clip: ClipId,
        indices: &[usize],
    ) -> Result<(), SessionError> {
        let Some(note_count) = self
            .project
            .midi_clip(clip)
            .map(|(_, clip)| clip.notes.len())
        else {
            return Err(SessionError::UnknownClip(clip.0));
        };
        let mut doomed: Vec<usize> = indices.to_vec();
        doomed.sort_unstable();
        doomed.dedup();
        doomed.retain(|index| *index < note_count);
        if doomed.is_empty() {
            return Ok(());
        }
        self.record(edit);
        if let Some(target) = self.project.midi_clip_mut(clip) {
            // The selection is sorted and deduplicated above. A stable retain pass avoids
            // repeatedly shifting the tail with Vec::remove for large selections.
            remove_note_indices(&mut target.notes, &doomed);
        }
        self.invalidate_graph();
        Ok(())
    }

    /// Copies notes, offset by the length of the selection, and returns the copies' indices.
    ///
    /// Offsetting by the whole selection rather than by one note's length is what makes
    /// repeated duplication chain a figure end to end instead of piling copies on top of it.
    pub fn duplicate_notes(
        &mut self,
        clip: ClipId,
        indices: &[usize],
    ) -> Result<Vec<usize>, SessionError> {
        let Some(target) = self.project.midi_clip(clip).map(|(_, clip)| clip) else {
            return Err(SessionError::UnknownClip(clip.0));
        };
        let chosen: Vec<Note> = indices
            .iter()
            .filter_map(|index| target.notes.get(*index).cloned())
            .collect();
        if chosen.is_empty() {
            return Ok(Vec::new());
        }
        let first = chosen
            .iter()
            .map(|note| note.start)
            .min()
            .unwrap_or_default();
        let last = chosen.iter().map(Note::end).max().unwrap_or_default();
        let offset = last - first;

        self.insert_note_copies(clip, chosen, offset)
    }

    /// Duplicates notes at a clip-relative offset, preserving all their performance data.
    ///
    /// Zero makes copies in place for a subsequent move in the same transaction. Missing
    /// indices are ignored; negative positions stop at the beginning of the clip.
    pub fn duplicate_notes_at_offset(
        &mut self,
        clip: ClipId,
        indices: &[usize],
        offset: Ticks,
    ) -> Result<Vec<usize>, SessionError> {
        let target = self
            .midi_clip(clip)
            .ok_or(SessionError::UnknownClip(clip.0))?;
        let chosen = indices
            .iter()
            .filter_map(|index| target.notes.get(*index).cloned())
            .collect();
        self.insert_note_copies(clip, chosen, offset)
    }

    fn insert_note_copies(
        &mut self,
        clip: ClipId,
        chosen: Vec<Note>,
        offset: Ticks,
    ) -> Result<Vec<usize>, SessionError> {
        if chosen.is_empty() {
            return Ok(Vec::new());
        }

        let grid = self.project.grid;
        let mut candidate = self
            .project
            .midi_clip(clip)
            .map(|(_, target)| target.clone())
            .ok_or(SessionError::UnknownClip(clip.0))?;
        let base = candidate.notes.len();
        for note in chosen {
            candidate.notes.push(Note {
                start: Ticks(note.start.raw().saturating_add(offset.raw())).max_zero(),
                ..note
            });
        }
        candidate.fit_length_to_notes(grid);
        candidate.looped_note_instances()?;
        let copies = (base..candidate.notes.len()).collect();

        self.record(Edit::DuplicateNotes);
        *self
            .project
            .midi_clip_mut(clip)
            .ok_or(SessionError::UnknownClip(clip.0))? = candidate;
        self.invalidate_graph();
        Ok(copies)
    }

    /// Sets how hard the named notes are struck, from 0 to 1.
    ///
    /// The piano roll has painted a velocity heat map since it was written, and there was no
    /// command that could change what it was showing: the one thing the colour said about a note
    /// was the one thing about it nobody could edit.
    pub fn set_note_velocity(
        &mut self,
        clip: ClipId,
        indices: &[usize],
        velocity: f32,
    ) -> Result<(), SessionError> {
        let changes: Vec<(usize, f32)> = indices.iter().map(|index| (*index, velocity)).collect();
        self.set_note_velocities(clip, &changes)
    }

    /// Sets how hard individual notes are struck, each to a value of its own from 0 to 1.
    ///
    /// The per-note form is what a *gesture* needs. Dragging the dynamics of a chord has to keep
    /// the differences between its notes — a phrase written soft-loud-soft is still soft-loud-soft
    /// once it is played harder — so every note in the selection lands somewhere different, and
    /// one value for all of them cannot say that.
    ///
    /// An index that names no note is skipped rather than refused: a selection is held by
    /// position, and half a chord going through is better than a whole gesture failing because
    /// one note was deleted underneath it.
    pub fn set_note_velocities(
        &mut self,
        clip: ClipId,
        changes: &[(usize, f32)],
    ) -> Result<(), SessionError> {
        if self.project.midi_clip(clip).is_none() {
            return Err(SessionError::UnknownClip(clip.0));
        }
        // Nothing to record for a set that changes nothing — a menu applied to a chord already at
        // that level should not push an undo step, and neither should a drag that has not yet
        // travelled far enough to move a note off the value it started on.
        let unchanged = self
            .project
            .midi_clip(clip)
            .map(|(_, target)| {
                changes.iter().all(|(index, velocity)| {
                    target
                        .notes
                        .get(*index)
                        .is_none_or(|note| note.velocity == velocity.clamp(0.0, 1.0))
                })
            })
            .unwrap_or(true);
        if unchanged {
            return Ok(());
        }

        self.record(Edit::SetNoteVelocity);
        let Some(target) = self.project.midi_clip_mut(clip) else {
            return Err(SessionError::UnknownClip(clip.0));
        };
        for (index, velocity) in changes {
            if let Some(note) = target.notes.get_mut(*index) {
                note.velocity = Self::finite_unit(*velocity);
            }
        }
        self.invalidate_graph();
        Ok(())
    }

    /// Moves drum hits by rows in the supplied display order in one undo step.
    /// Unmapped pitches stay put and hits at either edge stop at the outer lane.
    pub fn move_drum_notes_by_row(
        &mut self,
        clip: ClipId,
        origins: &[(usize, Ticks, u8)],
        rows: &[u8],
        offset: i32,
    ) -> Result<(), SessionError> {
        self.begin_transaction(Edit::TransposeNotes);
        for &origin in origins {
            let pitch = origin.2;
            let Some(row) = rows.iter().position(|&p| p == pitch) else {
                continue;
            };
            let target = row
                .saturating_add_signed(offset as isize)
                .min(rows.len() - 1);
            if row != target
                && let Err(error) = self.move_notes(
                    clip,
                    &[origin],
                    Ticks::ZERO,
                    i32::from(rows[target]) - i32::from(pitch),
                )
            {
                self.revert_transaction();
                return Err(error);
            }
        }
        self.end_transaction();
        Ok(())
    }

    /// Shifts notes in pitch, keeping the intervals between them.
    ///
    /// The whole selection moves by the same amount or not at all: clamping each note to the
    /// MIDI range separately would silently flatten a chord into a cluster.
    pub fn transpose_notes(
        &mut self,
        clip: ClipId,
        indices: &[usize],
        semitones: i32,
    ) -> Result<(), SessionError> {
        let Some(target) = self.project.midi_clip(clip).map(|(_, clip)| clip) else {
            return Err(SessionError::UnknownClip(clip.0));
        };
        let pitches: Vec<u8> = indices
            .iter()
            .filter_map(|index| target.notes.get(*index).map(|note| note.pitch))
            .collect();
        let (Some(lowest), Some(highest)) =
            (pitches.iter().min().copied(), pitches.iter().max().copied())
        else {
            return Ok(());
        };
        let shift = semitones.max(-(lowest as i32)).min(127 - highest as i32);
        if shift == 0 {
            return Ok(());
        }

        self.record(Edit::TransposeNotes);
        let Some(target) = self.project.midi_clip_mut(clip) else {
            return Err(SessionError::UnknownClip(clip.0));
        };
        for index in indices {
            if let Some(note) = target.notes.get_mut(*index) {
                note.pitch = (note.pitch as i32 + shift).clamp(0, 127) as u8;
            }
        }
        self.invalidate_graph();
        Ok(())
    }

    /// Moves notes by a tick and pitch delta, from positions captured before the gesture began.
    ///
    /// Repeats fold, which matters only to the callers that arrive without a transaction around
    /// them — a nudge from the keyboard, a scripted run of small moves. A drag records through
    /// `end_transaction` and is one step whatever this says; an arrow key held down for a second
    /// would otherwise be thirty, and shove the real history off the end of the stack.
    pub fn move_notes(
        &mut self,
        clip: ClipId,
        origins: &[(usize, Ticks, u8)],
        delta_ticks: Ticks,
        delta_pitch: i32,
    ) -> Result<(), SessionError> {
        if self.project.midi_clip(clip).is_none() {
            return Err(SessionError::UnknownClip(clip.0));
        }
        let changed = self.project.midi_clip(clip).is_some_and(|(_, target)| {
            origins.iter().any(|(index, start, pitch)| {
                target.notes.get(*index).is_some_and(|note| {
                    let moved = Ticks(start.raw().saturating_add(delta_ticks.raw())).max_zero();
                    let repitched = (*pitch as i32 + delta_pitch).clamp(0, 127) as u8;
                    note.start != moved || note.pitch != repitched
                })
            })
        });
        if !changed {
            return Ok(());
        }
        let grid = self.project.grid;
        let mut candidate = self
            .project
            .midi_clip(clip)
            .map(|(_, target)| target.clone())
            .ok_or(SessionError::UnknownClip(clip.0))?;
        for (index, start, pitch) in origins {
            if let Some(note) = candidate.notes.get_mut(*index) {
                note.start = Ticks(start.raw().saturating_add(delta_ticks.raw())).max_zero();
                note.pitch = (*pitch as i32 + delta_pitch).clamp(0, 127) as u8;
            }
        }
        candidate.fit_length_to_notes(grid);
        candidate.looped_note_instances()?;

        self.record_repeating(Edit::MoveNotes);
        *self
            .project
            .midi_clip_mut(clip)
            .ok_or(SessionError::UnknownClip(clip.0))? = candidate;
        self.invalidate_graph();
        Ok(())
    }

    /// Drags one note's end to `end`, clip-relative.
    pub fn resize_note(
        &mut self,
        clip: ClipId,
        index: usize,
        end: Ticks,
    ) -> Result<(), SessionError> {
        self.resize_notes(clip, &[(index, end)])
    }

    /// Sets clip-relative ends for multiple notes in one undoable edit.
    ///
    /// Missing indices are skipped. Each note keeps at least one tick of duration, and the
    /// clip grows to fit all changed notes. Unchanged ends do not add a history entry.
    pub fn resize_notes(
        &mut self,
        clip: ClipId,
        ends: &[(usize, Ticks)],
    ) -> Result<(), SessionError> {
        let Some(target) = self.project.midi_clip(clip).map(|(_, clip)| clip) else {
            return Err(SessionError::UnknownClip(clip.0));
        };
        if ends.iter().all(|(index, end)| {
            target
                .notes
                .get(*index)
                .is_none_or(|note| note.length == (*end - note.start).max(Ticks(1)))
        }) {
            return Ok(());
        }
        let grid = Ticks(self.project.grid.raw().max(1));
        let mut candidate = target.clone();
        for (index, end) in ends {
            if let Some(note) = candidate.notes.get_mut(*index) {
                // Snapping is a frontend preference; the document minimum is one tick.
                note.length = (*end - note.start).max(Ticks(1));
            }
        }
        candidate.fit_length_to_notes(grid);
        candidate.looped_note_instances()?;

        self.record(Edit::ResizeNote);
        *self
            .project
            .midi_clip_mut(clip)
            .ok_or(SessionError::UnknownClip(clip.0))? = candidate;
        self.invalidate_graph();
        Ok(())
    }

    /// Snaps notes onto a division of the beat, returning how many of them moved.
    ///
    /// `grid` is asked for rather than read off the project so that a frontend offering a
    /// quantise *value* — the thing a person picks in a menu — does not have to move the editing
    /// grid to get it, and so the command line can name a division outright. What the desktop
    /// passes is the grid on screen, because quantising to a division you cannot see is a jump
    /// with no explanation.
    ///
    /// The arithmetic is [`quantized`]'s and this is the bookkeeping around it: an index naming no
    /// note is skipped, a pass that moves nothing records no undo step, and the clip grows to fit
    /// whatever the pass pushed past its end — the same three rules every other note command here
    /// follows.
    pub fn quantize_notes(
        &mut self,
        clip: ClipId,
        indices: &[usize],
        grid: Ticks,
        what: Quantize,
    ) -> Result<usize, SessionError> {
        let Some((_, target)) = self.project.midi_clip(clip) else {
            return Err(SessionError::UnknownClip(clip.0));
        };
        let moving: Vec<usize> = indices
            .iter()
            .copied()
            .filter(|index| {
                target
                    .notes
                    .get(*index)
                    .is_some_and(|note| quantized(note, grid, what) != *note)
            })
            .collect();
        if moving.is_empty() {
            return Ok(0);
        }

        let project_grid = self.project.grid;
        let mut candidate = target.clone();
        for index in &moving {
            if let Some(note) = candidate.notes.get_mut(*index) {
                *note = quantized(note, grid, what);
            }
        }
        candidate.fit_length_to_notes(project_grid);
        candidate.looped_note_instances()?;

        self.record(Edit::QuantizeNotes);
        *self
            .project
            .midi_clip_mut(clip)
            .ok_or(SessionError::UnknownClip(clip.0))? = candidate;
        self.invalidate_graph();
        Ok(moving.len())
    }

    /// A MIDI clip anywhere in the project.
    pub fn midi_clip(&self, clip: ClipId) -> Option<&MidiClip> {
        self.project.midi_clip(clip).map(|(_, clip)| clip)
    }
}

#[cfg(test)]
mod performance_tests;

#[cfg(test)]
mod tests {
    use super::*;
    use crate::session::fixtures::{session, session_with_clip, undo_depth};

    #[test]
    fn adding_a_note_cannot_make_one_loop_unsafe() {
        let mut session = session();
        let track = session.add_default_instrument_track("Dense").unwrap();
        let clip = session
            .add_midi_clip(track, "Loop", Ticks::ZERO, Ticks(1))
            .unwrap();
        session.project.midi_clip_mut(clip).unwrap().notes = (0..1_000)
            .map(|_| Note::new(60, Ticks::ZERO, Ticks(1)))
            .collect();
        session.set_clip_loop(clip, Ticks(500)).unwrap();
        let before = session.project().clone();
        let depth = undo_depth(&mut session);

        let error = session
            .add_note(clip, Note::new(61, Ticks::ZERO, Ticks(1)))
            .expect_err("the extra note would exceed this clip's expansion limit");

        assert!(error.to_string().contains("reduce its notes or repeats"));
        assert_eq!(session.project(), &before);
        assert_eq!(undo_depth(&mut session), depth);
    }

    #[test]
    fn replacing_notes_cannot_make_one_loop_unsafe() {
        let mut session = session();
        let track = session.add_default_instrument_track("Dense").unwrap();
        let clip = session
            .add_midi_clip(track, "Loop", Ticks::ZERO, Ticks(1))
            .unwrap();
        session.project.midi_clip_mut(clip).unwrap().notes = (0..1_000)
            .map(|_| Note::new(60, Ticks::ZERO, Ticks(1)))
            .collect();
        session.set_clip_loop(clip, Ticks(500)).unwrap();
        let before = session.project().clone();
        let depth = undo_depth(&mut session);
        let replacement = (0..1_001)
            .map(|_| Note::new(61, Ticks::ZERO, Ticks(1)))
            .collect();

        let error = session
            .replace_notes(clip, replacement)
            .expect_err("the replacement would exceed this clip's expansion limit");

        assert!(error.to_string().contains("reduce its notes or repeats"));
        assert_eq!(session.project(), &before);
        assert_eq!(undo_depth(&mut session), depth);
    }

    #[test]
    fn resizing_a_group_is_one_edit_and_fits_the_furthest_note() {
        let mut session = session();
        let track = session.add_default_instrument_track("Lead").unwrap();
        let clip = session
            .add_midi_clip(track, "Phrase", Ticks::ZERO, Ticks::QUARTER * 4)
            .unwrap();
        for (pitch, start) in [
            (60, Ticks::ZERO),
            (64, Ticks::QUARTER * 3),
            (67, Ticks::QUARTER),
        ] {
            session
                .add_note(clip, Note::new(pitch, start, Ticks::QUARTER))
                .unwrap();
        }
        let original = session.midi_clip(clip).unwrap().clone();
        let ends = [
            (0, Ticks(-20)),
            (1, Ticks::QUARTER * 8),
            (99, Ticks::QUARTER),
        ];
        session.resize_notes(clip, &ends).unwrap();
        let changed = session.midi_clip(clip).unwrap().clone();
        assert_eq!(changed.notes[0].length, Ticks(1));
        assert_eq!(changed.notes[1].end(), Ticks::QUARTER * 8);
        assert!(changed.length >= Ticks::QUARTER * 8);
        assert_eq!(changed.notes[2], original.notes[2]);
        // Applying identical ends or naming only missing notes must not consume Undo.
        session.resize_notes(clip, &ends).unwrap();
        session.resize_notes(clip, &[(99, Ticks::ZERO)]).unwrap();
        session.resize_notes(clip, &[]).unwrap();
        assert_eq!(session.undo(), Some(Edit::ResizeNote));
        assert_eq!(session.midi_clip(clip).unwrap(), &original);
        session.redo();
        assert_eq!(session.midi_clip(clip).unwrap(), &changed);
        assert!(session.resize_notes(ClipId(u64::MAX), &ends).is_err());
    }

    #[test]
    fn how_hard_a_note_is_struck_can_be_changed() {
        let mut session = session();
        let track = session.add_default_instrument_track("Lead").unwrap();
        let clip = session
            .add_midi_clip(track, "Riff", Ticks::ZERO, Ticks::QUARTER * 4)
            .unwrap();
        let first = session
            .add_note(clip, Note::new(60, Ticks::ZERO, Ticks::QUARTER))
            .unwrap();
        let second = session
            .add_note(clip, Note::new(64, Ticks::QUARTER, Ticks::QUARTER))
            .unwrap();

        session
            .set_note_velocity(clip, &[first, second], 0.25)
            .unwrap();
        let velocities: Vec<f32> = session
            .midi_clip(clip)
            .unwrap()
            .notes
            .iter()
            .map(|note| note.velocity)
            .collect();
        assert_eq!(velocities, vec![0.25, 0.25]);

        assert_eq!(session.undo(), Some(Edit::SetNoteVelocity));
        assert!(session.midi_clip(clip).unwrap().notes[0].velocity > 0.25);

        // Out of range is clamped rather than refused, and a set that changes nothing is not an
        // edit — applying a marking to a chord already at it should not push an undo step.
        session.redo();
        session.set_note_velocity(clip, &[first], 4.0).unwrap();
        assert_eq!(session.midi_clip(clip).unwrap().notes[0].velocity, 1.0);
        let depth = undo_depth(&mut session);
        session.set_note_velocity(clip, &[first], 1.0).unwrap();
        assert_eq!(undo_depth(&mut session), depth);
    }

    #[test]
    fn a_chord_can_be_played_harder_without_losing_its_shape() {
        // What a velocity drag over a selection needs: each note goes somewhere of its own, so
        // the phrasing written into the part survives being made louder.
        let mut session = session();
        let track = session.add_default_instrument_track("Lead").unwrap();
        let clip = session
            .add_midi_clip(track, "Riff", Ticks::ZERO, Ticks::QUARTER * 4)
            .unwrap();
        let quiet = session
            .add_note(clip, Note::new(60, Ticks::ZERO, Ticks::QUARTER))
            .unwrap();
        let loud = session
            .add_note(clip, Note::new(64, Ticks::QUARTER, Ticks::QUARTER))
            .unwrap();

        session
            .set_note_velocities(clip, &[(quiet, 0.4), (loud, 0.6)])
            .unwrap();
        let velocities = |session: &Session| -> Vec<f32> {
            session
                .midi_clip(clip)
                .unwrap()
                .notes
                .iter()
                .map(|note| note.velocity)
                .collect()
        };
        assert_eq!(velocities(&session), vec![0.4, 0.6]);

        // One undo step for the pair, not one each: the whole gesture is a single edit.
        let depth = undo_depth(&mut session);
        session
            .set_note_velocities(clip, &[(quiet, 0.5), (loud, 0.7)])
            .unwrap();
        assert_eq!(velocities(&session), vec![0.5, 0.7]);
        assert_eq!(undo_depth(&mut session), depth + 1);
        assert_eq!(session.undo(), Some(Edit::SetNoteVelocity));
        assert_eq!(velocities(&session), vec![0.4, 0.6]);

        // A note that has gone is skipped, and the rest of the gesture still lands. A selection
        // is held by position, so one missing index must not throw the others away.
        session.remove_notes(clip, &[loud]).unwrap();
        session
            .set_note_velocities(clip, &[(quiet, 0.9), (loud, 0.9)])
            .unwrap();
        assert_eq!(velocities(&session), vec![0.9]);

        assert!(matches!(
            session.set_note_velocities(ClipId(9999), &[(0, 0.5)]),
            Err(SessionError::UnknownClip(_))
        ));
    }

    #[test]
    fn notes_are_clamped_into_range() {
        let mut session = session();
        let track = session.add_default_instrument_track("Lead").unwrap();
        let clip = session
            .add_midi_clip(track, "Riff", Ticks::ZERO, Ticks::from_beats(4.0))
            .unwrap();

        let index = session
            .add_note(
                clip,
                Note {
                    pitch: 200,
                    velocity: 5.0,
                    ..Note::new(200, Ticks(-500), Ticks(0))
                },
            )
            .unwrap();
        let note = session.midi_clip(clip).unwrap().notes[index].clone();
        assert_eq!(note.pitch, 127);
        assert_eq!(note.velocity, 1.0);
        assert_eq!(note.start, Ticks::ZERO);
        assert!(note.length.raw() >= 1);
    }

    #[test]
    fn removing_notes_takes_the_ones_asked_for() {
        let mut session = session();
        let track = session.add_default_instrument_track("Lead").unwrap();
        let clip = session
            .add_midi_clip(track, "Riff", Ticks::ZERO, Ticks::from_beats(4.0))
            .unwrap();
        for pitch in [60, 62, 64, 65] {
            session
                .add_note(clip, Note::new(pitch, Ticks::ZERO, Ticks::QUARTER))
                .unwrap();
        }

        // Out-of-range and duplicate indices must not disturb the rest.
        session.remove_notes(clip, &[0, 2, 2, 99]).unwrap();
        let pitches: Vec<u8> = session
            .midi_clip(clip)
            .unwrap()
            .notes
            .iter()
            .map(|n| n.pitch)
            .collect();
        assert_eq!(pitches, vec![62, 65]);
    }

    #[test]
    fn stale_note_indices_leave_no_history_or_dirty_state() {
        let (mut session, _, clip) = session_with_clip();
        session.forget_history();

        session.remove_notes(clip, &[99]).unwrap();
        session.resize_note(clip, 99, Ticks::QUARTER * 2).unwrap();

        assert!(!session.can_undo());
        assert!(!session.is_dirty());
    }

    #[test]
    fn copying_in_place_preserves_note_data_and_clip_length_and_undoes_once() {
        let (mut session, _, clip) = session_with_clip();
        session.set_note_lyric(clip, 0, "ら").unwrap();
        let original = session.midi_clip(clip).unwrap().clone();
        session.forget_history();
        let copies = session
            .duplicate_notes_at_offset(clip, &[0, 1], Ticks::ZERO)
            .unwrap();
        let changed = session.midi_clip(clip).unwrap().clone();
        assert_eq!(copies, vec![2, 3]);
        assert_eq!(&changed.notes[2..], original.notes.as_slice());
        assert_eq!(changed.length, original.length);
        assert_eq!(session.undo(), Some(Edit::DuplicateNotes));
        assert_eq!(session.midi_clip(clip).unwrap(), &original);
        session.redo();
        assert_eq!(session.midi_clip(clip).unwrap(), &changed);
    }

    #[test]
    fn empty_copy_does_not_consume_history_and_invalid_clips_fail() {
        let (mut session, _, clip) = session_with_clip();
        session.forget_history();
        assert!(
            session
                .duplicate_notes_at_offset(clip, &[99], Ticks::ZERO)
                .unwrap()
                .is_empty()
        );
        assert!(!session.can_undo());
        assert!(
            session
                .duplicate_notes_at_offset(ClipId(u64::MAX), &[], Ticks::ZERO)
                .is_err()
        );
    }

    #[test]
    fn duplicated_notes_chain_after_the_selection() {
        let (mut session, _, clip) = session_with_clip();
        let copies = session.duplicate_notes(clip, &[0, 1]).unwrap();
        assert_eq!(copies, vec![2, 3]);

        let notes = &session.midi_clip(clip).unwrap().notes;
        // The selection spans two quarters, so the copies start one half-note along.
        assert_eq!(notes[2].start, Ticks::from_beats(2.0));
        assert_eq!(notes[2].pitch, 60);
        assert_eq!(notes[3].start, Ticks::from_beats(3.0));
        assert_eq!(notes[3].pitch, 64);
    }

    #[test]
    fn quantising_snaps_each_number_to_the_nearest_division() {
        let sixteenth = Ticks::QUARTER;
        let mut session = session();
        let track = session.add_default_instrument_track("Lead").unwrap();
        let clip = session
            .add_midi_clip(track, "Riff", Ticks::ZERO, Ticks::from_beats(8.0))
            .unwrap();
        // Played a little late and held a little long.
        let late = session
            .add_note(clip, Note::new(60, Ticks(1_010), Ticks(1_050)))
            .unwrap();
        // Played early, and clipped short.
        let early = session
            .add_note(clip, Note::new(64, Ticks(1_870), Ticks(300)))
            .unwrap();

        let moved = session
            .quantize_notes(clip, &[late, early], sixteenth, Quantize::Both)
            .unwrap();
        assert_eq!(moved, 2);
        let notes = &session.midi_clip(clip).unwrap().notes;
        assert_eq!((notes[0].start, notes[0].length), (Ticks(960), Ticks(960)));
        assert_eq!(
            (notes[1].start, notes[1].length),
            (Ticks(1_920), Ticks(960)),
            "a note shorter than half a division becomes one, not nothing"
        );

        // Quantising what is already on the grid moves nothing and is not an undo step.
        let depth = undo_depth(&mut session);
        assert_eq!(
            session
                .quantize_notes(clip, &[late, early], sixteenth, Quantize::Both)
                .unwrap(),
            0
        );
        assert_eq!(undo_depth(&mut session), depth);

        assert!(matches!(
            session.quantize_notes(ClipId(9_999), &[0], sixteenth, Quantize::Both),
            Err(SessionError::UnknownClip(_))
        ));
    }

    #[test]
    fn quantising_lengths_leaves_the_playing_where_it_was() {
        // The point of separating the two: a part played a shade ahead of the beat keeps its
        // feel, and only the ragged releases are tidied. Doing both to a take that needed one
        // is how it stops sounding like anybody played it.
        let mut session = session();
        let track = session.add_default_instrument_track("Lead").unwrap();
        let clip = session
            .add_midi_clip(track, "Riff", Ticks::ZERO, Ticks::from_beats(8.0))
            .unwrap();
        let index = session
            .add_note(clip, Note::new(60, Ticks(910), Ticks(1_050)))
            .unwrap();

        session
            .quantize_notes(clip, &[index], Ticks::QUARTER, Quantize::Lengths)
            .unwrap();
        let note = session.midi_clip(clip).unwrap().notes[index].clone();
        assert_eq!(note.start, Ticks(910), "the playing was moved");
        assert_eq!(note.length, Ticks(960));

        // And the other way round.
        session
            .quantize_notes(clip, &[index], Ticks::QUARTER, Quantize::Starts)
            .unwrap();
        let note = session.midi_clip(clip).unwrap().notes[index].clone();
        assert_eq!(note.start, Ticks(960));
        assert_eq!(note.length, Ticks(960));

        assert_eq!(session.undo(), Some(Edit::QuantizeNotes));
    }

    #[test]
    fn quantising_skips_an_index_that_names_no_note() {
        // A selection is held by position, so one deleted note must not fail the whole pass.
        let mut session = session();
        let track = session.add_default_instrument_track("Lead").unwrap();
        let clip = session
            .add_midi_clip(track, "Riff", Ticks::ZERO, Ticks::from_beats(4.0))
            .unwrap();
        let index = session
            .add_note(clip, Note::new(60, Ticks(37), Ticks::QUARTER))
            .unwrap();

        assert_eq!(
            session
                .quantize_notes(clip, &[index, 99], Ticks::QUARTER, Quantize::Starts)
                .unwrap(),
            1
        );
        assert_eq!(
            session.midi_clip(clip).unwrap().notes[index].start,
            Ticks(0)
        );
    }

    #[test]
    fn transposing_keeps_the_intervals_when_it_would_run_off_the_end() {
        let (mut session, _, clip) = session_with_clip();
        session
            .add_note(clip, Note::new(120, Ticks::ZERO, Ticks::QUARTER))
            .unwrap();

        // +12 would push 120 past 127, so the whole selection moves by 7 instead.
        session.transpose_notes(clip, &[0, 1, 2], 12).unwrap();
        let notes = &session.midi_clip(clip).unwrap().notes;
        assert_eq!(notes[0].pitch, 67);
        assert_eq!(notes[1].pitch, 71);
        assert_eq!(notes[2].pitch, 127);
        assert_eq!(
            notes[1].pitch - notes[0].pitch,
            4,
            "a clamped transposition must not flatten the interval"
        );
    }
}
