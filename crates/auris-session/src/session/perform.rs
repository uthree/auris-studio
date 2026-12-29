//! How a clip's notes are performed, separately from what they are.
//!
//! A [`MidiClip`](auris_core::MidiClip) may carry a stack of
//! [`NoteTransform`](auris_core::NoteTransform)s: humanise, swing, transpose, gate — applied as
//! the clip is played or exported, never to the notes it stores. The piano roll keeps showing
//! the text as written, and the stack is how it is *played*; see `crate::guide` for the
//! contract this is half of. These are the commands that edit the stack, and the one that
//! trades it away: freezing writes the performance into the notes and clears it, the same
//! trade [`Session::freeze_clip`] makes with a recipe.

use auris_core::{
    ClipId, NoteTransform, ParamDescriptor, ParamId, PerformanceKind, PerformanceSlot,
    PerformanceSlotId,
};

use crate::error::SessionError;
use crate::history::Edit;

use super::Session;

impl Session {
    /// The ordered performance slots on a clip, including bypassed stages.
    pub fn clip_performance_slots(&self, clip: ClipId) -> Result<&[PerformanceSlot], SessionError> {
        self.project
            .midi_clip(clip)
            .map(|(_, target)| target.transforms.as_slice())
            .ok_or(SessionError::UnknownClip(clip.0))
    }

    /// The active (enabled) transform stack a clip is performed through, in the order it is applied.
    pub fn clip_transforms(&self, clip: ClipId) -> Result<Vec<NoteTransform>, SessionError> {
        self.project
            .midi_clip(clip)
            .map(|(_, target)| target.active_transforms())
            .ok_or(SessionError::UnknownClip(clip.0))
    }

    /// Replaces a clip's transform stack with enabled slots wrapping `transforms`.
    ///
    /// Records as a repeating edit, so a dial still turning folds into one undo step, and a
    /// stack set to what it already is records nothing at all.
    pub fn set_clip_transforms(
        &mut self,
        clip: ClipId,
        transforms: Vec<NoteTransform>,
    ) -> Result<(), SessionError> {
        let Some((_, target)) = self.project.midi_clip(clip) else {
            return Err(SessionError::UnknownClip(clip.0));
        };
        let unchanged = target.transforms.len() == transforms.len()
            && target
                .transforms
                .iter()
                .zip(&transforms)
                .all(|(slot, next)| slot.enabled && &slot.transform == next);
        if unchanged {
            return Ok(());
        }
        let mut candidate = target.clone();
        candidate.set_transforms(transforms);
        candidate.looped_note_instances()?;

        self.record_repeating(Edit::SetClipTransforms(clip));
        *self
            .project
            .midi_clip_mut(clip)
            .ok_or(SessionError::UnknownClip(clip.0))? = candidate;
        self.invalidate_graph();
        Ok(())
    }

    /// Apply an edit made to the enabled stages returned by [Self::clip_transforms].
    ///
    /// Dials can insert or remove stages, but never reorder them. Keep bypassed slots
    /// in the chain and retain the IDs of surviving stages. Use [Self::move_performance_slot]
    /// for reordering and [Self::set_clip_transforms] for a deliberate full replacement.
    pub fn edit_active_transforms(
        &mut self,
        clip: ClipId,
        transforms: Vec<NoteTransform>,
    ) -> Result<(), SessionError> {
        let slots = self.clip_performance_slots(clip)?;
        if slots
            .iter()
            .filter(|s| s.enabled)
            .map(|s| &s.transform)
            .eq(&transforms)
        {
            return Ok(());
        }
        // The first stage of a kind is the dial target. Match from the end so
        // neutralising it does not transfer its identity to a later duplicate.
        let mut positions = std::collections::HashMap::<_, Vec<usize>>::new();
        for (index, slot) in slots.iter().enumerate().filter(|(_, s)| s.enabled) {
            positions
                .entry(std::mem::discriminant(&slot.transform))
                .or_default()
                .push(index);
        }
        let mut matches = transforms
            .iter()
            .rev()
            .map(|t| {
                positions
                    .get_mut(&std::mem::discriminant(t))
                    .and_then(Vec::pop)
            })
            .collect::<Vec<_>>();
        let mut chain = Vec::with_capacity(slots.len());
        let mut cursor = 0;
        let mut highest = slots.iter().map(|s| s.id.0).max().unwrap_or(0);
        for transform in transforms {
            let id = if let Some(index) = matches.pop().flatten() {
                chain.extend(
                    slots[cursor..index.max(cursor)]
                        .iter()
                        .filter(|s| !s.enabled)
                        .cloned(),
                );
                cursor = cursor.max(index + 1);
                slots[index].id
            } else {
                highest = highest.wrapping_add(1);
                while highest == 0 || slots.iter().any(|s| s.id.0 == highest) {
                    highest = highest.wrapping_add(1);
                }
                PerformanceSlotId(highest)
            };
            chain.push(PerformanceSlot::new(id, transform));
        }
        chain.extend(slots[cursor..].iter().filter(|s| !s.enabled).cloned());
        let mut candidate = self
            .midi_clip(clip)
            .ok_or(SessionError::UnknownClip(clip.0))?
            .clone();
        candidate.transforms = chain;
        candidate.looped_note_instances()?;
        self.record_repeating(Edit::SetClipTransforms(clip));
        *self
            .project
            .midi_clip_mut(clip)
            .ok_or(SessionError::UnknownClip(clip.0))? = candidate;
        self.invalidate_graph();
        Ok(())
    }

    /// Appends a new enabled performance processor of `kind` to `clip` and returns its slot id.
    pub fn add_performance_slot(
        &mut self,
        clip: ClipId,
        kind: PerformanceKind,
    ) -> Result<PerformanceSlotId, SessionError> {
        let Some((_, target)) = self.project.midi_clip(clip) else {
            return Err(SessionError::UnknownClip(clip.0));
        };
        let mut candidate = target.clone();
        let next_id = candidate.next_performance_slot_id();
        let seed = clip
            .0
            .wrapping_mul(0x9E37_79B9_7F4A_7C15)
            .wrapping_add(next_id.0);
        let id = candidate.push_transform(kind.default_transform(seed));
        candidate.looped_note_instances()?;

        self.record(Edit::SetClipTransforms(clip));
        *self
            .project
            .midi_clip_mut(clip)
            .ok_or(SessionError::UnknownClip(clip.0))? = candidate;
        self.invalidate_graph();
        Ok(id)
    }

    /// Removes one performance slot from `clip`.
    pub fn remove_performance_slot(
        &mut self,
        clip: ClipId,
        slot: PerformanceSlotId,
    ) -> Result<(), SessionError> {
        let Some((_, target)) = self.project.midi_clip(clip) else {
            return Err(SessionError::UnknownClip(clip.0));
        };
        let Some(index) = target.transforms.iter().position(|s| s.id == slot) else {
            return Err(SessionError::UnknownPerformanceSlot(slot.0));
        };
        self.record(Edit::SetClipTransforms(clip));
        self.project
            .midi_clip_mut(clip)
            .ok_or(SessionError::UnknownClip(clip.0))?
            .transforms
            .remove(index);
        self.invalidate_graph();
        Ok(())
    }

    /// Toggles whether one performance slot is active without discarding its settings.
    pub fn set_performance_slot_enabled(
        &mut self,
        clip: ClipId,
        slot: PerformanceSlotId,
        enabled: bool,
    ) -> Result<(), SessionError> {
        let Some((_, target)) = self.project.midi_clip(clip) else {
            return Err(SessionError::UnknownClip(clip.0));
        };
        let Some(existing) = target.performance_slot(slot) else {
            return Err(SessionError::UnknownPerformanceSlot(slot.0));
        };
        if existing.enabled == enabled {
            return Ok(());
        }
        let mut candidate = target.clone();
        candidate
            .performance_slot_mut(slot)
            .expect("slot verified above")
            .enabled = enabled;
        candidate.looped_note_instances()?;

        self.record(Edit::SetClipTransforms(clip));
        *self
            .project
            .midi_clip_mut(clip)
            .ok_or(SessionError::UnknownClip(clip.0))? = candidate;
        self.invalidate_graph();
        Ok(())
    }

    /// Moves one performance slot by `delta` positions within `clip`'s chain, clamping at ends.
    pub fn move_performance_slot(
        &mut self,
        clip: ClipId,
        slot: PerformanceSlotId,
        delta: isize,
    ) -> Result<(), SessionError> {
        let Some((_, target)) = self.project.midi_clip(clip) else {
            return Err(SessionError::UnknownClip(clip.0));
        };
        let Some(from) = target.transforms.iter().position(|s| s.id == slot) else {
            return Err(SessionError::UnknownPerformanceSlot(slot.0));
        };
        let len = target.transforms.len();
        let to = (from as isize + delta).clamp(0, len.saturating_sub(1) as isize) as usize;
        if from == to {
            return Ok(());
        }
        let mut candidate = target.clone();
        let item = candidate.transforms.remove(from);
        candidate.transforms.insert(to, item);
        candidate.looped_note_instances()?;

        self.record(Edit::SetClipTransforms(clip));
        *self
            .project
            .midi_clip_mut(clip)
            .ok_or(SessionError::UnknownClip(clip.0))? = candidate;
        self.invalidate_graph();
        Ok(())
    }

    /// Parameter descriptors for one performance slot.
    pub fn performance_slot_descriptors(
        &self,
        clip: ClipId,
        slot: PerformanceSlotId,
    ) -> Result<Vec<ParamDescriptor>, SessionError> {
        let Some((_, target)) = self.project.midi_clip(clip) else {
            return Err(SessionError::UnknownClip(clip.0));
        };
        let Some(entry) = target.performance_slot(slot) else {
            return Err(SessionError::UnknownPerformanceSlot(slot.0));
        };
        Ok(entry.param_descriptors())
    }

    /// Reads one parameter value from a performance slot.
    pub fn performance_param_value(
        &self,
        clip: ClipId,
        slot: PerformanceSlotId,
        param: ParamId,
    ) -> Result<f32, SessionError> {
        let Some((_, target)) = self.project.midi_clip(clip) else {
            return Err(SessionError::UnknownClip(clip.0));
        };
        let Some(entry) = target.performance_slot(slot) else {
            return Err(SessionError::UnknownPerformanceSlot(slot.0));
        };
        Ok(entry.param_value(param))
    }

    /// Writes one parameter value into a performance slot.
    pub fn set_performance_param(
        &mut self,
        clip: ClipId,
        slot: PerformanceSlotId,
        param: ParamId,
        value: f32,
    ) -> Result<(), SessionError> {
        if !value.is_finite() {
            return Ok(());
        }
        let Some((_, target)) = self.project.midi_clip(clip) else {
            return Err(SessionError::UnknownClip(clip.0));
        };
        let Some(existing) = target.performance_slot(slot) else {
            return Err(SessionError::UnknownPerformanceSlot(slot.0));
        };
        let mut candidate = target.clone();
        let entry = candidate
            .performance_slot_mut(slot)
            .expect("slot verified above");
        if !entry.set_param(param, value) || existing == entry {
            return Ok(());
        }
        candidate.looped_note_instances()?;

        self.record_repeating(Edit::SetClipTransforms(clip));
        *self
            .project
            .midi_clip_mut(clip)
            .ok_or(SessionError::UnknownClip(clip.0))? = candidate;
        self.invalidate_graph();
        Ok(())
    }

    /// Writes a clip's performance into its notes and clears the stack, returning how many
    /// notes were written.
    ///
    /// What "keep this performance" means, and the same trade freezing a recipe makes: the
    /// result stops being derived from anything, so nothing can move it afterwards — and it
    /// stops being *performed*, so a looped clip's every repeat now rehearses the first pass
    /// instead of wobbling afresh. The visible phrase uses exactly the same clipping as playback.
    /// Notes outside the clip's window retain their stored text; they cannot influence the
    /// frozen performance or be lost merely because an edge currently hides them.
    ///
    /// The clip's glissandi are baked too: their runs were performed through the same stack, and
    /// a line left behind would strike its run a second time, unperformed.
    ///
    /// A clip with no transforms is left untouched and records no step — there is nothing to
    /// keep.
    pub fn freeze_clip_transforms(&mut self, clip: ClipId) -> Result<usize, SessionError> {
        let Some((_, target)) = self.project.midi_clip(clip) else {
            return Err(SessionError::UnknownClip(clip.0));
        };
        if target.transforms.is_empty() {
            return Ok(0);
        }
        let bpm = self.project.tempo_map.bpm_at(target.start);
        let transforms = target.active_transforms();
        let controllers: Vec<_> = [
            auris_core::project::ClipCurve::SUSTAIN,
            auris_core::project::ClipCurve::BRIGHTNESS,
            auris_core::project::ClipCurve::EXPRESSION,
        ]
        .into_iter()
        .filter(|which| target.has_generated_curve(*which))
        .map(|which| {
            let mut points: Vec<_> = target
                .curve(which)
                .iter()
                .filter(|p| p.at < auris_core::Ticks::ZERO)
                .copied()
                .collect();
            points.extend(target.performed_curve_points(
                which,
                &self.project.tempo_map,
                &self.project.signatures,
                0,
                auris_core::Ticks::ZERO,
                target.length,
            ));
            points.extend(
                target
                    .curve(which)
                    .iter()
                    .filter(|p| p.at > target.length)
                    .copied(),
            );
            (which, points)
        })
        .collect();
        let bend = target.has_pitch_performance().then(|| {
            let mut points: Vec<_> = target
                .bend
                .iter()
                .filter(|point| point.at < auris_core::Ticks::ZERO)
                .copied()
                .collect();
            points.extend(target.performed_bend_points(
                &self.project.tempo_map,
                &self.project.signatures,
                0,
                auris_core::Ticks::ZERO,
                target.length,
            ));
            points.extend(
                target
                    .bend
                    .iter()
                    .filter(|point| point.at > target.length)
                    .copied(),
            );
            points
        });
        // The runs are performed with the written notes and baked with them; their slots come
        // after the written ones, so they land among the additions below.
        let performed = auris_core::performed_note_slots(
            target.source_notes(),
            &transforms,
            auris_core::PerformanceContext {
                bpm,
                pass: 0,
                start: target.start,
                length: target.length,
                signatures: &self.project.signatures,
                dynamics: &target.dynamics,
                harmony: Some(&self.project.harmony),
            },
        );
        let mut performed = performed.into_iter().map(|slot| {
            slot.map(|mut note| {
                if note.start < target.length {
                    note.length = note.length.min(target.length - note.start);
                }
                note
            })
        });
        // Keep original indices and hidden text; phrase stages preserve original-note order
        // and append their additions, which are appended here after the visible originals.
        let mut notes: Vec<_> = target
            .notes
            .iter()
            .filter_map(|note| {
                if note.start >= auris_core::Ticks::ZERO && note.start < target.length {
                    performed
                        .next()
                        .expect("performance retains every source slot")
                } else {
                    Some(note.clone())
                }
            })
            .collect();
        notes.extend(performed.flatten());
        let count = notes.len();
        let mut candidate = target.clone();
        candidate.notes = notes;
        for (which, points) in controllers {
            *candidate.curve_mut(which) = points;
        }
        if let Some(bend) = bend {
            candidate.bend = bend;
        }
        candidate.transforms.clear();
        candidate.glissandi.clear();
        candidate.dynamics.clear();
        candidate.looped_note_instances()?;

        self.record(Edit::FreezeClipTransforms);
        *self
            .project
            .midi_clip_mut(clip)
            .ok_or(SessionError::UnknownClip(clip.0))? = candidate;
        self.invalidate_graph();
        Ok(count)
    }
}

#[cfg(test)]
mod tests {
    use auris_core::time::Ticks;
    use auris_core::{Note, Subdivision};

    use super::*;
    use crate::session::fixtures::{session_with_clip, undo_depth};

    fn swing() -> NoteTransform {
        NoteTransform::Swing {
            percent: 67,
            subdivision: Subdivision::Eighth,
        }
    }

    #[test]
    fn a_transform_cannot_make_one_loop_unsafe() {
        let (mut session, _, clip) = session_with_clip();
        let target = session.project.midi_clip_mut(clip).unwrap();
        target.length = Ticks(1);
        target.notes = (0..1_000)
            .map(|_| Note::new(60, Ticks::ZERO, Ticks(1)))
            .collect();
        session.set_clip_loop(clip, Ticks(250)).unwrap();
        let before = session.project().clone();
        let depth = undo_depth(&mut session);

        let error = session
            .set_clip_transforms(
                clip,
                vec![NoteTransform::Ghost {
                    settings: auris_core::GhostNotes {
                        density: 1.0,
                        velocity: 0.3,
                        pattern: auris_core::GhostPattern::Sixteenths,
                        preserve_rests: false,
                        ..auris_core::GhostNotes::default()
                    },
                }],
            )
            .expect_err("dense ghosts would exceed this clip's expansion limit");

        assert!(error.to_string().contains("reduce its notes or repeats"));
        assert_eq!(session.project(), &before);
        assert_eq!(undo_depth(&mut session), depth);
    }

    #[test]
    fn freezing_partial_upstrokes_removes_skipped_notes_but_preserves_hidden_text() {
        let (mut session, _, clip) = session_with_clip();
        let held = session.project.midi_clip_mut(clip).unwrap();
        held.notes = [48, 60, 64, 67]
            .map(|pitch| auris_core::Note::new(pitch, Ticks(240), Ticks(240)))
            .to_vec();
        held.notes
            .push(auris_core::Note::new(90, Ticks(-240), Ticks(120)));
        let original = held.notes.clone();
        session
            .set_clip_transforms(
                clip,
                vec![NoteTransform::Strum {
                    settings: auris_core::Strum {
                        up_notes: 2,
                        ..auris_core::Strum::default()
                    },
                }],
            )
            .unwrap();
        let expected: Vec<_> = session
            .midi_clip(clip)
            .unwrap()
            .sounding_notes(120.0)
            .collect();
        assert_eq!(expected.len(), 2);
        session.freeze_clip_transforms(clip).unwrap();
        let held = session.midi_clip(clip).unwrap();
        assert_eq!(held.notes.len(), 3);
        assert_eq!(held.notes[2], original[4]);
        assert_eq!(held.sounding_notes(120.0).collect::<Vec<_>>(), expected);
        session.undo();
        assert_eq!(session.midi_clip(clip).unwrap().notes, original);
        assert!(!session.clip_transforms(clip).unwrap().is_empty());
    }

    #[test]
    fn a_stack_is_set_heard_and_undone() {
        let (mut session, _, clip) = session_with_clip();
        session.set_clip_transforms(clip, vec![swing()]).unwrap();
        assert_eq!(session.clip_transforms(clip).unwrap(), &[swing()]);
        // The text has not moved — that is the whole point of the stack.
        assert_eq!(
            session.project().midi_clip(clip).unwrap().1.notes[1].start,
            Ticks::QUARTER
        );

        assert_eq!(session.undo(), Some(Edit::SetClipTransforms(clip)));
        assert!(session.clip_transforms(clip).unwrap().is_empty());
    }

    #[test]
    fn active_edits_preserve_bypassed_slots_ids_and_undo() {
        let (mut session, _, clip) = session_with_clip();
        let gate = session
            .add_performance_slot(clip, PerformanceKind::Gate)
            .unwrap();
        let first = session
            .add_performance_slot(clip, PerformanceKind::Swing)
            .unwrap();
        let second = session
            .add_performance_slot(clip, PerformanceKind::Swing)
            .unwrap();
        session.move_performance_slot(clip, gate, 1).unwrap();
        session
            .set_performance_slot_enabled(clip, gate, false)
            .unwrap();
        let original = session.clip_performance_slots(clip).unwrap().to_vec();
        let revision = session.revision();
        session
            .edit_active_transforms(clip, session.clip_transforms(clip).unwrap())
            .unwrap();
        assert_eq!(session.revision(), revision);
        session.begin_transaction(Edit::SetClipTransforms(clip));
        session
            .edit_active_transforms(clip, vec![swing(), original[2].transform.clone()])
            .unwrap();
        session.end_transaction();
        let edited = session.clip_performance_slots(clip).unwrap().to_vec();
        assert_eq!(edited[0].id, first);
        assert_eq!(&edited[1..], &original[1..]);
        session.begin_transaction(Edit::SetClipTransforms(clip));
        session
            .edit_active_transforms(
                clip,
                vec![
                    original[2].transform.clone(),
                    NoteTransform::Gate { amount: 0.6 },
                ],
            )
            .unwrap();
        session.end_transaction();
        let result = session.clip_performance_slots(clip).unwrap();
        assert_eq!(result.len(), 3);
        assert_eq!(result[0], original[1]);
        assert_eq!(result[1].id, second);
        assert!(result[2].id.0 > second.0);
        assert!(result[2].enabled);
        session.undo();
        assert_eq!(session.clip_performance_slots(clip).unwrap(), edited);
        session.undo();
        assert_eq!(session.clip_performance_slots(clip).unwrap(), original);
    }

    #[test]
    fn setting_the_stack_it_already_has_records_nothing() {
        let (mut session, _, clip) = session_with_clip();
        session.set_clip_transforms(clip, vec![swing()]).unwrap();
        let before = undo_depth(&mut session);
        while session.redo().is_some() {}
        session.set_clip_transforms(clip, vec![swing()]).unwrap();
        assert_eq!(undo_depth(&mut session), before);
    }

    #[test]
    fn freezing_writes_the_performance_into_the_text() {
        let (mut session, _, clip) = session_with_clip();
        // The fixture's notes sit on beats; this one is an offbeat eighth the swing will move.
        let off = session
            .add_note(clip, auris_core::Note::new(67, Ticks(480), Ticks(240)))
            .unwrap();
        session.set_clip_transforms(clip, vec![swing()]).unwrap();
        assert_eq!(session.freeze_clip_transforms(clip).unwrap(), 3);

        let (_, frozen) = session.project().midi_clip(clip).unwrap();
        // The offbeat landed where the swing was sending it: 960 × 0.67 = 643.
        assert_eq!(frozen.notes[off].start, Ticks(643));
        assert!(frozen.transforms.is_empty(), "the stack survived freezing");

        // One step back returns both the straight text and the stack.
        assert_eq!(session.undo(), Some(Edit::FreezeClipTransforms));
        let (_, thawed) = session.project().midi_clip(clip).unwrap();
        assert_eq!(thawed.notes[off].start, Ticks(480));
        assert_eq!(thawed.active_transforms(), vec![swing()]);
    }

    #[test]
    fn freezing_nothing_is_a_quiet_no() {
        let (mut session, _, clip) = session_with_clip();
        let before = undo_depth(&mut session);
        assert_eq!(session.freeze_clip_transforms(clip).unwrap(), 0);
        assert_eq!(undo_depth(&mut session), before);
    }

    #[test]
    fn freezing_pitch_performance_keeps_the_heard_bend_and_undo_restores_authored_points() {
        let (mut session, _, clip) = session_with_clip();
        let source = session.midi_clip(clip).unwrap().notes.clone();
        session.project.midi_clip_mut(clip).unwrap().bend = vec![
            auris_core::project::CurvePoint {
                at: Ticks(-960),
                value: -0.5,
            },
            auris_core::project::CurvePoint {
                at: Ticks::ZERO,
                value: 0.25,
            },
            auris_core::project::CurvePoint {
                at: Ticks(5000),
                value: 0.5,
            },
        ];
        let authored = session.midi_clip(clip).unwrap().bend.clone();
        session
            .set_clip_transforms(
                clip,
                vec![NoteTransform::Pitch {
                    settings: auris_core::PitchPerformance {
                        scoop: 1.0,
                        vibrato: 0.3,
                        fall: 4.0,
                        glide_ms: 100.0,
                        ..auris_core::PitchPerformance::default()
                    },
                }],
            )
            .unwrap();
        let heard = session
            .midi_clip(clip)
            .unwrap()
            .sounding_performance_curve_events(
                auris_core::project::ClipCurve::Bend,
                auris_core::project::CURVE_STEP,
                &session.project.tempo_map,
                &session.project.signatures,
            );
        session.freeze_clip_transforms(clip).unwrap();
        let frozen = session.midi_clip(clip).unwrap();
        assert!(frozen.transforms.is_empty());
        assert_eq!(frozen.notes, source);
        assert_eq!(frozen.bend.first(), authored.first());
        assert_eq!(frozen.bend.last(), authored.last());
        assert_eq!(
            frozen.sounding_curve_events(
                auris_core::project::ClipCurve::Bend,
                auris_core::project::CURVE_STEP
            ),
            heard
        );
        session.undo();
        assert_eq!(session.midi_clip(clip).unwrap().bend, authored);
        assert!(session.midi_clip(clip).unwrap().has_pitch_performance());
    }

    #[test]
    fn freezing_generated_controllers_preserves_playback_and_undo_restores_settings() {
        let (mut session, _, clip) = session_with_clip();
        session.project.midi_clip_mut(clip).unwrap().notes = vec![
            auris_core::Note::new(60, Ticks::ZERO, Ticks(960)),
            auris_core::Note::new(64, Ticks(1920), Ticks(960)),
        ];
        session
            .set_clip_transforms(
                clip,
                vec![
                    NoteTransform::Pedal { amount: 1.0 },
                    NoteTransform::Pitch {
                        settings: auris_core::PitchPerformance {
                            brightness: 0.8,
                            ..auris_core::PitchPerformance::default()
                        },
                    },
                ],
            )
            .unwrap();
        let curves = [
            auris_core::project::ClipCurve::SUSTAIN,
            auris_core::project::ClipCurve::BRIGHTNESS,
        ];
        let heard: Vec<_> = curves
            .iter()
            .map(|which| {
                session
                    .midi_clip(clip)
                    .unwrap()
                    .sounding_performance_curve_events(
                        *which,
                        auris_core::project::CURVE_STEP,
                        &session.project.tempo_map,
                        &session.project.signatures,
                    )
            })
            .collect();
        session.freeze_clip_transforms(clip).unwrap();
        for (which, expected) in curves.into_iter().zip(heard) {
            assert_eq!(
                session
                    .midi_clip(clip)
                    .unwrap()
                    .sounding_curve_events(which, auris_core::project::CURVE_STEP),
                expected
            );
        }
        session.undo();
        assert!(session.midi_clip(clip).unwrap().controllers.is_empty());
        assert_eq!(session.clip_transforms(clip).unwrap().len(), 2);
    }

    #[test]
    fn freezing_articulations_keeps_the_heard_notes_and_undo_restores_the_stack() {
        let (mut session, _, clip) = session_with_clip();
        let original = session.midi_clip(clip).unwrap().notes.clone();
        let stack = vec![
            NoteTransform::Gate { amount: 0.5 },
            NoteTransform::Ghost {
                settings: auris_core::GhostNotes {
                    density: 1.0,
                    velocity: 0.15,
                    pattern: auris_core::GhostPattern::Sixteenths,
                    preserve_rests: false,
                    ..auris_core::GhostNotes::default()
                },
            },
            NoteTransform::Strum {
                settings: auris_core::Strum {
                    spread_ms: 30.0,
                    direction: auris_core::StrokeDirection::HighToLow,
                    clock: auris_core::StrumClock::Attacks,
                    variation: 0.0,
                    ..auris_core::Strum::default()
                },
            },
            NoteTransform::Expression {
                settings: auris_core::Expression {
                    timing: 0.5,
                    velocity: 0.5,
                    seed: 19,
                    ..auris_core::Expression::default()
                },
            },
        ];
        session.set_clip_transforms(clip, stack.clone()).unwrap();
        let expected: Vec<_> = session
            .midi_clip(clip)
            .unwrap()
            .sounding_notes(session.project().tempo_map.bpm_at(Ticks::ZERO))
            .collect();
        assert!(expected.len() > original.len());
        session.freeze_clip_transforms(clip).unwrap();
        let frozen = session.midi_clip(clip).unwrap();
        assert!(frozen.transforms.is_empty());
        assert_eq!(frozen.sounding_notes(120.0).collect::<Vec<_>>(), expected);
        assert_eq!(session.undo(), Some(Edit::FreezeClipTransforms));
        assert_eq!(session.midi_clip(clip).unwrap().notes, original);
        assert_eq!(session.clip_transforms(clip).unwrap(), stack);
    }

    #[test]
    fn an_unknown_clip_is_named_in_the_refusal() {
        let (mut session, _, _) = session_with_clip();
        assert!(matches!(
            session.set_clip_transforms(ClipId(9_999), Vec::new()),
            Err(SessionError::UnknownClip(9_999))
        ));
        assert!(matches!(
            session.freeze_clip_transforms(ClipId(9_999)),
            Err(SessionError::UnknownClip(9_999))
        ));
        assert!(session.clip_transforms(ClipId(9_999)).is_err());
    }

    #[test]
    fn freezing_a_trimmed_phrase_uses_playback_lengths_and_preserves_hidden_notes() {
        let (mut session, _, clip) = session_with_clip();
        let target = session.project.midi_clip_mut(clip).unwrap();
        target.length = Ticks::QUARTER;
        target.notes = vec![
            auris_core::Note::new(60, Ticks::ZERO, Ticks::QUARTER * 2),
            auris_core::Note::new(64, Ticks(1440), Ticks(240)),
        ];
        let hidden = target.notes[1].clone();
        session
            .set_clip_transforms(
                clip,
                vec![
                    NoteTransform::Gate { amount: 0.5 },
                    NoteTransform::Ghost {
                        settings: auris_core::GhostNotes {
                            density: 1.0,
                            velocity: 0.3,
                            pattern: auris_core::GhostPattern::Sixteenths,
                            preserve_rests: false,
                            ..auris_core::GhostNotes::default()
                        },
                    },
                ],
            )
            .unwrap();
        let heard: Vec<_> = session
            .midi_clip(clip)
            .unwrap()
            .sounding_notes(120.0)
            .collect();
        session.freeze_clip_transforms(clip).unwrap();
        let frozen = session.midi_clip(clip).unwrap();
        assert_eq!(frozen.sounding_notes(120.0).collect::<Vec<_>>(), heard);
        assert_eq!(frozen.notes[1], hidden);
        assert_eq!(frozen.notes[0].length, Ticks(480));
    }

    #[test]
    fn performance_slots_support_add_bypass_reorder_params_and_remove() {
        let mut session = Session::new(crate::SessionOptions::headless()).unwrap();
        let track = session.add_default_instrument_track("Guitar").unwrap();
        let clip = session
            .add_midi_clip(track, "Part", Ticks::ZERO, Ticks::QUARTER * 4)
            .unwrap();
        session
            .replace_notes(clip, vec![Note::new(60, Ticks(480), Ticks(480))])
            .unwrap();

        let swing_slot = session
            .add_performance_slot(clip, PerformanceKind::Swing)
            .unwrap();
        let gate_slot = session
            .add_performance_slot(clip, PerformanceKind::Gate)
            .unwrap();
        assert_eq!(session.clip_performance_slots(clip).unwrap().len(), 2);

        // Parameter edit through unified ParamDescriptor surface.
        let descriptors = session
            .performance_slot_descriptors(clip, swing_slot)
            .unwrap();
        assert_eq!(descriptors[0].key, "percent");
        session
            .set_performance_param(clip, swing_slot, ParamId(0), 0.67)
            .unwrap();
        assert!(
            (session
                .performance_param_value(clip, swing_slot, ParamId(0))
                .unwrap()
                - 0.67)
                .abs()
                < 0.01
        );
        let swung_start = session
            .midi_clip(clip)
            .unwrap()
            .sounding_notes(120.0)
            .next()
            .unwrap()
            .start;
        assert_eq!(swung_start, Ticks(643));

        // Bypassing swing restores the straight start while keeping the slot and its setting.
        session
            .set_performance_slot_enabled(clip, swing_slot, false)
            .unwrap();
        let straight_start = session
            .midi_clip(clip)
            .unwrap()
            .sounding_notes(120.0)
            .next()
            .unwrap()
            .start;
        assert_eq!(straight_start, Ticks(480));
        assert!(
            (session
                .performance_param_value(clip, swing_slot, ParamId(0))
                .unwrap()
                - 0.67)
                .abs()
                < 0.01
        );

        // Reordering moves gate before swing.
        session.move_performance_slot(clip, gate_slot, -1).unwrap();
        let ids: Vec<_> = session
            .clip_performance_slots(clip)
            .unwrap()
            .iter()
            .map(|s| s.id)
            .collect();
        assert_eq!(ids, vec![gate_slot, swing_slot]);

        // Removing a slot leaves the other intact.
        session.remove_performance_slot(clip, gate_slot).unwrap();
        assert_eq!(session.clip_performance_slots(clip).unwrap().len(), 1);
        assert_eq!(
            session.clip_performance_slots(clip).unwrap()[0].id,
            swing_slot
        );
    }
}
