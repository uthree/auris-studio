//! Non-destructive note-repeat stage: subdivides sustained notes into rhythmic re-triggers.

use serde::{Deserialize, Serialize};

use crate::time::{TICKS_PER_QUARTER, Ticks};

use super::arpeggiate::StepRate;
use super::{Note, PerformanceContext};

/// Minimum written note length required before [`NoteRepeat`] subdivides a note.
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RepeatMinLength {
    /// Subdivides every note longer than one step.
    All,
    /// Subdivides notes of at least an eighth note (`480` ticks).
    Eighth,
    /// Subdivides notes of at least a quarter note (`960` ticks).
    #[default]
    Quarter,
    /// Subdivides notes of at least a half note (`1920` ticks).
    Half,
}

impl RepeatMinLength {
    /// Minimum written length in ticks.
    pub const fn ticks(self) -> Ticks {
        match self {
            Self::All => Ticks::ZERO,
            Self::Eighth => Ticks(TICKS_PER_QUARTER / 2),
            Self::Quarter => Ticks(TICKS_PER_QUARTER),
            Self::Half => Ticks(TICKS_PER_QUARTER * 2),
        }
    }
}

/// Velocity contour applied across a repeated note's subdivisions.
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RepeatCurve {
    /// Keeps every repetition at the written note's velocity.
    #[default]
    Flat,
    /// Builds gradually from soft to full velocity (drum rolls, risers).
    Crescendo,
    /// Decays gradually from full velocity to soft (echo-like tapering).
    Decrescendo,
    /// Emphasises hits that land on quarter-note beats.
    AccentBeat,
}

fn default_gate() -> f32 {
    0.8
}

/// Settings for [`NoteTransform::NoteRepeat`](super::NoteTransform::NoteRepeat).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct NoteRepeat {
    /// Repetition interval.
    #[serde(default)]
    pub rate: StepRate,
    /// Minimum written note length that triggers repetition; shorter notes pass through unchanged.
    #[serde(default)]
    pub min_length: RepeatMinLength,
    /// Fraction of each repetition step held (`0.1..=1.0`).
    #[serde(default = "default_gate")]
    pub gate: f32,
    /// Velocity shape across the generated repetitions.
    #[serde(default)]
    pub curve: RepeatCurve,
    /// Aligns repetitions to the clip's beat grid rather than each note's own start.
    #[serde(default)]
    pub sync_to_grid: bool,
}

impl Default for NoteRepeat {
    fn default() -> Self {
        Self {
            rate: StepRate::Sixteenth,
            min_length: RepeatMinLength::Quarter,
            gate: default_gate(),
            curve: RepeatCurve::Flat,
            sync_to_grid: false,
        }
    }
}

/// Subdivides qualifying notes in place, returning the source indices that were replaced.
pub(super) fn note_repeat(
    notes: &mut Vec<Note>,
    settings: &NoteRepeat,
    context: PerformanceContext<'_>,
) -> Vec<usize> {
    let step = settings.rate.ticks();
    if step <= Ticks::ZERO {
        return Vec::new();
    }
    let min_ticks = settings.min_length.ticks();
    let gate = settings.gate.clamp(0.1, 1.0);
    let source_len = notes.len();
    let mut suppressed = Vec::new();
    let mut additions = Vec::new();

    for (index, note) in notes.iter().enumerate().take(source_len) {
        if note.length < min_ticks || note.length <= step {
            continue;
        }
        let end = note.end().min(context.length);
        if end <= note.start {
            continue;
        }

        let mut starts = Vec::new();
        starts.push(note.start);
        if settings.sync_to_grid {
            let next_grid = Ticks(((note.start.raw() / step.raw()) + 1) * step.raw());
            let mut at = next_grid;
            while at < end {
                if at > note.start {
                    starts.push(at);
                }
                at += step;
            }
        } else {
            let mut at = note.start + step;
            while at < end {
                starts.push(at);
                at += step;
            }
        }

        if starts.len() < 2 {
            continue;
        }

        suppressed.push(index);
        let count = starts.len();
        for (k, &start) in starts.iter().enumerate() {
            let next_edge = starts.get(k + 1).copied().unwrap_or(end);
            let span = next_edge - start;
            if span <= Ticks::ZERO {
                continue;
            }
            let length = Ticks(((span.raw() as f32 * gate).round() as i64).max(1)).min(span);
            let gain = velocity_gain(settings.curve, k, count, context.start + start);
            additions.push(Note {
                velocity: (note.velocity * gain).clamp(0.0, 1.0),
                drum_voice: note.drum_voice.clone(),
                ..Note::new(note.pitch, start, length)
            });
        }
    }

    notes.extend(additions);
    suppressed
}

fn velocity_gain(curve: RepeatCurve, index: usize, count: usize, abs_tick: Ticks) -> f32 {
    match curve {
        RepeatCurve::Flat => 1.0,
        RepeatCurve::Crescendo => {
            let t = if count <= 1 {
                1.0
            } else {
                index as f32 / (count - 1) as f32
            };
            0.35 + 0.65 * t
        }
        RepeatCurve::Decrescendo => {
            let t = if count <= 1 {
                0.0
            } else {
                index as f32 / (count - 1) as f32
            };
            1.0 - 0.65 * t
        }
        RepeatCurve::AccentBeat => {
            if abs_tick.raw().rem_euclid(TICKS_PER_QUARTER) == 0 {
                1.0
            } else {
                0.72
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::time::SignatureMap;
    use crate::{NoteTransform, performed_notes};

    fn run(notes: Vec<Note>, settings: NoteRepeat) -> Vec<Note> {
        let signatures = SignatureMap::default();
        performed_notes(
            notes,
            &[NoteTransform::NoteRepeat { settings }],
            PerformanceContext {
                bpm: 120.0,
                pass: 0,
                start: Ticks::ZERO,
                length: Ticks(3840),
                signatures: &signatures,
                dynamics: &[],
                harmony: None,
            },
        )
    }

    #[test]
    fn repeats_only_notes_meeting_min_length_threshold() {
        let notes = vec![
            Note::new(60, Ticks(0), Ticks(480)), // eighth note: below Quarter threshold
            Note::new(64, Ticks(960), Ticks(960)), // quarter note: subdivided into four 16ths
        ];
        let heard = run(
            notes,
            NoteRepeat {
                rate: StepRate::Sixteenth,
                min_length: RepeatMinLength::Quarter,
                gate: 0.5,
                curve: RepeatCurve::Flat,
                sync_to_grid: false,
            },
        );
        assert_eq!(heard.len(), 5);
        assert_eq!(heard[0], Note::new(60, Ticks(0), Ticks(480)));
        assert_eq!(
            heard[1..].iter().map(|n| n.start.raw()).collect::<Vec<_>>(),
            vec![960, 1200, 1440, 1680]
        );
        assert!(heard[1..].iter().all(|n| n.length == Ticks(120)));
    }

    #[test]
    fn crescendo_ramps_velocity_upward_across_repetitions() {
        let mut long = Note::new(38, Ticks(0), Ticks(960));
        long.velocity = 1.0;
        let heard = run(
            vec![long],
            NoteRepeat {
                rate: StepRate::Sixteenth,
                min_length: RepeatMinLength::All,
                gate: 0.8,
                curve: RepeatCurve::Crescendo,
                sync_to_grid: false,
            },
        );
        assert_eq!(heard.len(), 4);
        assert!(heard[0].velocity < heard[1].velocity);
        assert!(heard[1].velocity < heard[2].velocity);
        assert!(heard[2].velocity < heard[3].velocity);
        assert!((heard[3].velocity - 1.0).abs() < 1e-5);
    }
}
