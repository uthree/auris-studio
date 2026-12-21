//! Score dynamic markings on MIDI clips, edited through [`Session`] with Undo and auto-enabled
//! `PerformanceKind::Dynamics` playback.

use auris_core::time::Ticks;
use auris_core::{
    ClipId, DynamicKind, DynamicMark, DynamicMarkId, Dynamics, MidiClip, NoteTransform,
    PerformanceSlot, PerformanceSlotId,
};

use crate::error::SessionError;
use crate::history::Edit;

use super::Session;

/// Normalises a hairpin so its end strictly follows its start and positions are nonnegative.
fn normalise_mark(mut mark: DynamicMark) -> Result<DynamicMark, SessionError> {
    if mark.at < Ticks::ZERO {
        return Err(SessionError::Dynamics(
            "dynamic mark position must be nonnegative".into(),
        ));
    }
    match &mut mark.kind {
        DynamicKind::Crescendo { end, .. } | DynamicKind::Decrescendo { end, .. } => {
            if *end <= mark.at {
                return Err(SessionError::Dynamics(
                    "a hairpin must end after it starts".into(),
                ));
            }
        }
        DynamicKind::Level { .. } | DynamicKind::Sforzando | DynamicKind::FortePiano => {}
    }
    Ok(mark)
}

/// Ensures the clip carries a [`NoteTransform::Dynamics`] slot so newly placed markings are
/// heard immediately (the user can bypass or tune it in the inspector afterwards).
fn ensure_dynamics_slot(clip: &mut MidiClip) {
    if clip
        .transforms
        .iter()
        .any(|slot| matches!(slot.transform, NoteTransform::Dynamics { .. }))
    {
        return;
    }
    let next_id = PerformanceSlotId(
        clip.transforms
            .iter()
            .map(|slot| slot.id.0)
            .max()
            .unwrap_or(0)
            + 1,
    );
    clip.transforms.push(PerformanceSlot::new(
        next_id,
        NoteTransform::Dynamics {
            settings: Dynamics::default(),
        },
    ));
}

impl Session {
    /// The dynamic markings written on a clip; empty when it has none or is not a note clip.
    pub fn dynamic_marks(&self, clip: ClipId) -> &[DynamicMark] {
        self.project
            .midi_clip(clip)
            .map(|(_, clip)| clip.dynamics.as_slice())
            .unwrap_or_default()
    }

    /// One dynamic marking on a clip.
    pub fn dynamic_mark(&self, clip: ClipId, id: DynamicMarkId) -> Option<&DynamicMark> {
        self.dynamic_marks(clip).iter().find(|mark| mark.id == id)
    }

    /// Places a new dynamic marking on a MIDI clip and returns its clip-local id.
    ///
    /// Automatically installs an enabled [`NoteTransform::Dynamics`] performance slot when the
    /// clip does not already carry one so the marking is heard right away.
    pub fn add_dynamic_mark(
        &mut self,
        clip: ClipId,
        at: Ticks,
        kind: DynamicKind,
    ) -> Result<DynamicMarkId, SessionError> {
        let mut candidate = self.dynamics_clip(clip)?;
        let id = candidate.next_dynamic_mark_id();
        let mark = normalise_mark(DynamicMark::new(id, at, kind))?;
        candidate.dynamics.push(mark);
        ensure_dynamics_slot(&mut candidate);
        self.commit_dynamics(clip, candidate)?;
        Ok(id)
    }

    /// Replaces the dynamic marking with `mark.id`, recording nothing when it is unchanged
    /// (safe to call on every pointer move inside a drag transaction).
    pub fn set_dynamic_mark(
        &mut self,
        clip: ClipId,
        mark: DynamicMark,
    ) -> Result<(), SessionError> {
        let mark = normalise_mark(mark)?;
        let mut candidate = self.dynamics_clip(clip)?;
        let slot = candidate
            .dynamics
            .iter_mut()
            .find(|held| held.id == mark.id)
            .ok_or(SessionError::UnknownDynamicMark(mark.id.0))?;
        if *slot == mark {
            return Ok(());
        }
        *slot = mark;
        self.commit_dynamics(clip, candidate)
    }

    /// Removes a dynamic marking from a MIDI clip.
    pub fn remove_dynamic_mark(
        &mut self,
        clip: ClipId,
        id: DynamicMarkId,
    ) -> Result<(), SessionError> {
        let mut candidate = self.dynamics_clip(clip)?;
        let before = candidate.dynamics.len();
        candidate.dynamics.retain(|mark| mark.id != id);
        if candidate.dynamics.len() == before {
            return Err(SessionError::UnknownDynamicMark(id.0));
        }
        self.commit_dynamics(clip, candidate)
    }

    fn dynamics_clip(&self, clip: ClipId) -> Result<MidiClip, SessionError> {
        let Some((_, target)) = self.project.midi_clip(clip) else {
            return Err(if self.audio_clip_exists(clip) {
                SessionError::NotANoteClip(clip.0)
            } else {
                SessionError::UnknownClip(clip.0)
            });
        };
        Ok(target.clone())
    }

    fn commit_dynamics(&mut self, clip: ClipId, candidate: MidiClip) -> Result<(), SessionError> {
        self.record(Edit::SetDynamics);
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
    use auris_core::DynamicLevel;

    #[test]
    fn adding_a_mark_enables_dynamics_and_shapes_sounding_velocity() {
        let (mut session, _, clip) = session_with_clip();
        let before_depth = undo_depth(&mut session);
        let before: Vec<f32> = session
            .project()
            .midi_clip(clip)
            .unwrap()
            .1
            .sounding_notes(120.0)
            .map(|n| n.velocity)
            .collect();
        let id = session
            .add_dynamic_mark(
                clip,
                Ticks::ZERO,
                DynamicKind::Level {
                    level: DynamicLevel::Pp,
                },
            )
            .unwrap();
        let after: Vec<f32> = session
            .project()
            .midi_clip(clip)
            .unwrap()
            .1
            .sounding_notes(120.0)
            .map(|n| n.velocity)
            .collect();
        assert!(after[0] < before[0] * 0.6);
        assert_eq!(undo_depth(&mut session), before_depth + 1);

        // Move and change to ff.
        session
            .set_dynamic_mark(
                clip,
                DynamicMark::new(
                    id,
                    Ticks::ZERO,
                    DynamicKind::Level {
                        level: DynamicLevel::Ff,
                    },
                ),
            )
            .unwrap();
        let loud: Vec<f32> = session
            .project()
            .midi_clip(clip)
            .unwrap()
            .1
            .sounding_notes(120.0)
            .map(|n| n.velocity)
            .collect();
        assert!(loud[0] > before[0]);

        // Undo returns to pp, second undo restores original before-state.
        session.undo();
        session.undo();
        assert!(session.dynamic_marks(clip).is_empty());
    }
}
