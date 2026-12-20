//! Editing time within a MIDI clip, in its own tick coordinates.

use std::{
    collections::{BTreeMap, BTreeSet},
    ops::Range,
};

use auris_core::{
    ClipId, MidiClip, Note,
    project::{ClipCurve, CurvePoint, curve_at, released_value},
    time::Ticks,
};

use crate::{Edit, SessionError};

use super::{Clipboard, Session};

/// A clipboard span of notes and MIDI curves, measured from the start of the copied interval.
#[derive(Clone, Debug, PartialEq)]
pub struct CopiedClipTime {
    length: Ticks,
    notes: Vec<Note>,
    curves: BTreeMap<ClipCurve, Vec<CurvePoint>>,
}

impl Session {
    /// Copies a span of one MIDI clip, including its rests. The range may include a silent
    /// part of the surrounding bar, but must meet the clip.
    pub fn copy_clip_time(
        &mut self,
        clip: ClipId,
        range: Range<Ticks>,
    ) -> Result<(), SessionError> {
        let clip = self
            .midi_clip(clip)
            .ok_or(SessionError::UnknownClip(clip.0))?;
        self.clipboard = Clipboard::ClipTime(Box::new(capture(clip, range)?));
        Ok(())
    }

    /// Inserts the copied span at a clip-relative position. The notes and curve points are
    /// scaled to the destination width, so a bar may be pasted in a different meter.
    pub fn paste_clip_time(
        &mut self,
        clip: ClipId,
        at: Ticks,
        width: Ticks,
    ) -> Result<(), SessionError> {
        let Clipboard::ClipTime(block) = &self.clipboard else {
            return Err(invalid("copy a bar before pasting it"));
        };
        let block = block.clone();
        self.edit_clip_time(clip, at..at, width, Some(&block), Edit::PasteNotes)
    }

    /// Inserts a copy immediately after a clip-relative span, leaving the clipboard available
    /// for other edits. The destination width is measured in the meter at the insertion point.
    pub fn duplicate_clip_time(
        &mut self,
        clip: ClipId,
        range: Range<Ticks>,
        width: Ticks,
    ) -> Result<(), SessionError> {
        let source = self
            .midi_clip(clip)
            .ok_or(SessionError::UnknownClip(clip.0))?;
        let end = range.end;
        let block = capture(source, range)?;
        self.edit_clip_time(clip, end..end, width, Some(&block), Edit::DuplicateNotes)
    }

    /// Inserts silence at a clip-relative position, shifting the notes and curves after it.
    pub fn insert_clip_time(
        &mut self,
        clip: ClipId,
        at: Ticks,
        width: Ticks,
    ) -> Result<(), SessionError> {
        self.edit_clip_time(clip, at..at, width, None, Edit::InsertClipTime)
    }

    /// Removes the part of a clip-relative interval inside the clip and closes the gap.
    /// Removing the whole interval occupied by a clip deletes that clip.
    pub fn delete_clip_time(
        &mut self,
        clip: ClipId,
        range: Range<Ticks>,
    ) -> Result<(), SessionError> {
        let source = self
            .midi_clip(clip)
            .ok_or(SessionError::UnknownClip(clip.0))?;
        let intersection = range.start.max_zero()..range.end.min(source.length);
        self.edit_clip_time(clip, intersection, Ticks::ZERO, None, Edit::DeleteClipTime)
    }

    fn edit_clip_time(
        &mut self,
        clip: ClipId,
        range: Range<Ticks>,
        width: Ticks,
        block: Option<&CopiedClipTime>,
        edit: Edit,
    ) -> Result<(), SessionError> {
        let source = self
            .midi_clip(clip)
            .ok_or(SessionError::UnknownClip(clip.0))?;
        if range.start < Ticks::ZERO
            || range.end < range.start
            || width < Ticks::ZERO
            || (range.is_empty() && width == Ticks::ZERO)
        {
            return Err(invalid("choose time inside or after the clip"));
        }
        let at = range.start.min(source.length);
        let end = range.end.min(source.length);
        let padding = range.start - at;
        let inserted = checked_sum(padding, width)?;
        let delta = inserted - (end - at);
        let new_length = checked_sum(source.length, delta)?;
        checked_sum(source.start, new_length)?;
        if new_length == Ticks::ZERO {
            self.record(edit);
            self.project.remove_clip(clip);
            self.invalidate_graph();
            return Ok(());
        }

        let mut candidate = source.clone();
        candidate.length = new_length;
        candidate.length_is_explicit = true;
        if candidate.loop_end > source.length {
            candidate.loop_end = checked_sum(candidate.loop_end, delta)?;
            checked_sum(candidate.start, candidate.loop_end)?;
        } else if candidate.loop_end > new_length {
            candidate.loop_end = Ticks::ZERO;
        }

        candidate.notes = splice_notes(&source.notes, at..end, inserted, delta);
        if let Some(block) = block {
            candidate
                .notes
                .extend(block.notes.iter().cloned().map(|mut note| {
                    let start = scaled(note.start, block.length, width).min(width - Ticks(1));
                    note.length = (scaled(note.end(), block.length, width) - start).max(Ticks(1));
                    note.start = range.start + start;
                    note
                }));
        }
        let lanes: BTreeSet<_> = source
            .curves()
            .chain(
                block
                    .into_iter()
                    .flat_map(|block| block.curves.keys().copied()),
            )
            .collect();
        for lane in lanes {
            let copied = block.and_then(|block| {
                block
                    .curves
                    .get(&lane)
                    .map(|points| (points.as_slice(), block.length))
            });
            *candidate.curve_mut(lane) =
                splice_curve(source.curve(lane), lane, at..end, inserted, padding, copied);
        }
        candidate.forget_empty_curves();
        candidate.comments.retain_mut(|comment| {
            if comment.at >= end {
                comment.at = shift(comment.at, delta);
                true
            } else {
                comment.at < at
            }
        });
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

fn invalid(message: &str) -> SessionError {
    SessionError::InvalidNotes(message.into())
}

fn checked_sum(a: Ticks, b: Ticks) -> Result<Ticks, SessionError> {
    a.raw()
        .checked_add(b.raw())
        .map(Ticks)
        .ok_or_else(|| invalid("the edit is too far along the timeline"))
}

fn shift(at: Ticks, delta: Ticks) -> Ticks {
    Ticks(at.raw().saturating_add(delta.raw()))
}

fn scaled(at: Ticks, from: Ticks, to: Ticks) -> Ticks {
    let from = i128::from(from.raw());
    let at = i128::from(at.raw());
    let to = i128::from(to.raw());
    Ticks(((at * to + from / 2) / from) as i64)
}

fn capture(clip: &MidiClip, range: Range<Ticks>) -> Result<CopiedClipTime, SessionError> {
    if range.is_empty() || range.start >= clip.length || range.end <= Ticks::ZERO {
        return Err(invalid("choose a bar that overlaps the clip"));
    }
    let length = range
        .end
        .raw()
        .checked_sub(range.start.raw())
        .map(Ticks)
        .ok_or_else(|| invalid("the copied time is too long"))?;
    let notes = clip
        .playable_notes()
        .filter_map(|mut note| {
            let start = note.start.max(range.start);
            let end = note.end().min(range.end);
            if start >= end {
                return None;
            }
            note.start = start - range.start;
            note.length = end - start;
            Some(note)
        })
        .collect();
    let curves = clip
        .curves()
        .map(|lane| {
            let points = clip.curve(lane);
            let mut copy = vec![CurvePoint {
                at: Ticks::ZERO,
                value: curve_at(points, range.start.max_zero()),
            }];
            let last = range.end - Ticks(1);
            copy.extend(
                points
                    .iter()
                    .filter(|point| {
                        range.start < point.at && point.at < last && point.at < clip.length
                    })
                    .map(|point| CurvePoint {
                        at: point.at - range.start,
                        ..*point
                    }),
            );
            push_point(
                &mut copy,
                length - Ticks(1),
                curve_at(points, last.min(clip.length - Ticks(1))),
            );
            (lane, copy)
        })
        .collect();
    Ok(CopiedClipTime {
        length,
        notes,
        curves,
    })
}

fn splice_notes(notes: &[Note], removed: Range<Ticks>, inserted: Ticks, delta: Ticks) -> Vec<Note> {
    let mut result = Vec::with_capacity(notes.len());
    for note in notes {
        let start = note.start;
        let end = shift(start, note.length);
        if end <= removed.start {
            result.push(note.clone());
            continue;
        }
        if start >= removed.end {
            result.push(Note {
                start: shift(start, delta),
                ..note.clone()
            });
            continue;
        }
        if inserted == Ticks::ZERO && start < removed.start && end > removed.end {
            // The two heard parts meet again when the gap closes.
            result.push(Note {
                length: note.length + delta,
                ..note.clone()
            });
            continue;
        }
        if start < removed.start {
            result.push(Note {
                length: removed.start - start,
                ..note.clone()
            });
        }
        if end > removed.end {
            result.push(Note {
                start: removed.start + inserted,
                length: end - removed.end,
                ..note.clone()
            });
        }
    }
    result
}

fn push_point(points: &mut Vec<CurvePoint>, at: Ticks, value: f32) {
    let point = CurvePoint { at, value };
    if let Some(last) = points.last_mut().filter(|last| last.at == at) {
        *last = point;
    } else {
        points.push(point);
    }
}

fn splice_curve(
    source: &[CurvePoint],
    lane: ClipCurve,
    removed: Range<Ticks>,
    inserted: Ticks,
    padding: Ticks,
    copied: Option<(&[CurvePoint], Ticks)>,
) -> Vec<CurvePoint> {
    let mut points: Vec<_> = source
        .iter()
        .copied()
        .take_while(|point| point.at < removed.start)
        .collect();
    let value = |at| {
        if source.is_empty() {
            released_value(lane)
        } else {
            curve_at(source, at)
        }
    };
    if removed.start > Ticks::ZERO {
        let before = removed.start - Ticks(1);
        push_point(&mut points, before, value(before));
    }
    if let Some((copied, length)) = copied {
        if padding > Ticks::ZERO {
            let before = removed.start + padding - Ticks(1);
            push_point(&mut points, before, value(removed.start));
        }
        let width = inserted - padding;
        for point in copied {
            let at = scaled(point.at, length, width).min(width - Ticks(1));
            push_point(&mut points, removed.start + padding + at, point.value);
        }
    } else if inserted > Ticks::ZERO {
        let held = value(removed.start);
        push_point(&mut points, removed.start, held);
        push_point(&mut points, removed.start + inserted - Ticks(1), held);
    }
    push_point(&mut points, removed.start + inserted, value(removed.end));
    let delta = removed.start + inserted - removed.end;
    for point in source.iter().filter(|point| point.at > removed.end) {
        push_point(&mut points, shift(point.at, delta), point.value);
    }
    points
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::session::fixtures::session;

    fn empty_clip() -> (Session, ClipId) {
        let mut session = session();
        let track = session.add_default_instrument_track("MIDI").unwrap();
        let clip = session
            .add_midi_clip(track, "Clip", Ticks::ZERO, Ticks(960))
            .unwrap();
        (session, clip)
    }

    #[test]
    fn copying_time_keeps_rests_and_clips_sustains_to_the_copied_span() {
        let (mut session, clip) = empty_clip();
        let length = session.midi_clip(clip).unwrap().length;
        session
            .add_note(clip, Note::new(60, Ticks(20), Ticks(100)))
            .unwrap();
        session
            .add_note(clip, Note::new(64, Ticks(180), Ticks(100)))
            .unwrap();
        session.copy_clip_time(clip, Ticks(60)..Ticks(240)).unwrap();
        session.paste_clip_time(clip, length, Ticks(360)).unwrap();
        let clip = session.midi_clip(clip).unwrap();
        assert_eq!(clip.length, length + Ticks(360));
        assert_eq!(
            (clip.notes[2].start, clip.notes[2].length),
            (length, Ticks(120))
        );
        assert_eq!(
            (clip.notes[3].start, clip.notes[3].length),
            (length + Ticks(240), Ticks(120))
        );
    }

    #[test]
    fn a_silent_bar_is_a_clipboard_span() {
        let (mut session, clip) = empty_clip();
        session
            .copy_clip_time(clip, Ticks::ZERO..Ticks(960))
            .unwrap();
        assert!(!session.clipboard().is_empty());
        session
            .paste_clip_time(clip, Ticks::ZERO, Ticks(720))
            .unwrap();
        let clip = session.midi_clip(clip).unwrap();
        assert_eq!(clip.length, Ticks(1680));
        assert!(clip.notes.is_empty());
    }

    #[test]
    fn deleting_time_joins_a_held_note_and_preserves_the_adjacent_curve() {
        let (mut session, clip) = empty_clip();
        session
            .add_note(clip, Note::new(60, Ticks(0), Ticks(400)))
            .unwrap();
        session.set_curve_point(clip, ClipCurve::Bend, Ticks(0), 0.);
        session.set_curve_point(clip, ClipCurve::Bend, Ticks(400), 2.);
        let before = session.midi_clip(clip).unwrap().clone();

        session
            .delete_clip_time(clip, Ticks(100)..Ticks(300))
            .unwrap();
        let after = session.midi_clip(clip).unwrap();
        assert_eq!(after.notes.len(), 1);
        assert_eq!(after.notes[0].length, Ticks(200));
        for (before_tick, after_tick) in [(99, 99), (300, 100), (400, 200)] {
            assert_eq!(
                before.curve_at(ClipCurve::Bend, Ticks(before_tick)),
                after.curve_at(ClipCurve::Bend, Ticks(after_tick))
            );
        }
        assert_eq!(session.undo(), Some(Edit::DeleteClipTime));
        assert_eq!(session.midi_clip(clip), Some(&before));
    }
}
