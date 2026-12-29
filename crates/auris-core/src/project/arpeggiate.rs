//! Non-destructive arpeggiator stage: turns held chords into rhythmic arpeggio figures.

use serde::{Deserialize, Serialize};

use crate::rng::{Key, Rng};
use crate::time::{TICKS_PER_QUARTER, Ticks};

use super::{Note, PerformanceContext};

/// Rhythmic step rate shared by arpeggiator and note-repeat stages.
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum StepRate {
    /// One step per quarter note (`960` ticks).
    Quarter,
    /// Two steps per beat (`480` ticks).
    Eighth,
    /// Three steps per beat (`320` ticks).
    EighthTriplet,
    /// Four steps per beat (`240` ticks).
    #[default]
    Sixteenth,
    /// Six steps per beat (`160` ticks).
    SixteenthTriplet,
    /// Eight steps per beat (`120` ticks).
    ThirtySecond,
}

impl StepRate {
    /// Duration of one step in ticks.
    pub const fn ticks(self) -> Ticks {
        match self {
            Self::Quarter => Ticks(TICKS_PER_QUARTER),
            Self::Eighth => Ticks(TICKS_PER_QUARTER / 2),
            Self::EighthTriplet => Ticks(TICKS_PER_QUARTER / 3),
            Self::Sixteenth => Ticks(TICKS_PER_QUARTER / 4),
            Self::SixteenthTriplet => Ticks(TICKS_PER_QUARTER / 6),
            Self::ThirtySecond => Ticks(TICKS_PER_QUARTER / 8),
        }
    }
}

/// Pitch order in which held notes are stepped through.
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ArpPattern {
    /// Lowest pitch to highest pitch, repeating.
    #[default]
    Up,
    /// Highest pitch to lowest pitch, repeating.
    Down,
    /// Lowest to highest and back down without repeating the endpoints.
    UpDown,
    /// Highest to lowest and back up without repeating the endpoints.
    DownUp,
    /// Deterministic seeded random choice at each step.
    Random,
}

/// When the arpeggio step index resets to zero.
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ArpReset {
    /// Steps stay locked to the clip's rhythmic grid from tick 0.
    #[default]
    BeatSync,
    /// Resets to step 0 whenever the set of held pitches changes.
    ChordChange,
}

fn default_octaves() -> u8 {
    1
}

fn default_gate() -> f32 {
    0.8
}

/// Settings for [`NoteTransform::Arpeggiate`](super::NoteTransform::Arpeggiate).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Arpeggiate {
    /// Step duration.
    #[serde(default)]
    pub rate: StepRate,
    /// Pitch traversal order.
    #[serde(default)]
    pub pattern: ArpPattern,
    /// Number of octaves to span (`1..=4`).
    #[serde(default = "default_octaves")]
    pub octaves: u8,
    /// Fraction of each step held (`0.05..=1.0`).
    #[serde(default = "default_gate")]
    pub gate: f32,
    /// Whether stepping stays locked to beats or restarts when held notes change.
    #[serde(default)]
    pub reset: ArpReset,
    /// Random seed used by [`ArpPattern::Random`].
    #[serde(default)]
    pub seed: u64,
}

impl Default for Arpeggiate {
    fn default() -> Self {
        Self {
            rate: StepRate::Sixteenth,
            pattern: ArpPattern::Up,
            octaves: default_octaves(),
            gate: default_gate(),
            reset: ArpReset::BeatSync,
            seed: 0,
        }
    }
}

/// Replaces held notes with rhythmic arpeggio steps, returning all original note indices as
/// suppressed.
pub(super) fn arpeggiate(
    notes: &mut Vec<Note>,
    settings: &Arpeggiate,
    context: PerformanceContext<'_>,
) -> Vec<usize> {
    if notes.is_empty() || context.length <= Ticks::ZERO {
        return Vec::new();
    }
    let step = settings.rate.ticks();
    if step <= Ticks::ZERO {
        return Vec::new();
    }
    let octaves = settings.octaves.clamp(1, 4);
    let gate = settings.gate.clamp(0.05, 1.0);
    let source_len = notes.len();
    let suppressed: Vec<usize> = (0..source_len).collect();

    let limit = notes
        .iter()
        .map(Note::end)
        .max()
        .unwrap_or(Ticks::ZERO)
        .min(context.length);

    let mut generated = Vec::new();
    match settings.reset {
        ArpReset::BeatSync => {
            let mut step_index: usize = 0;
            let mut at = Ticks::ZERO;
            while at < limit {
                if let Some(note) = emit_step(
                    &notes[..source_len],
                    at,
                    step,
                    limit,
                    octaves,
                    gate,
                    settings.pattern,
                    settings.seed,
                    context.pass,
                    step_index,
                ) {
                    generated.push(note);
                    step_index += 1;
                }
                at += step;
            }
        }
        ArpReset::ChordChange => {
            let mut edges: Vec<Ticks> = Vec::with_capacity(source_len * 2);
            for note in &notes[..source_len] {
                let start = note.start.max_zero().min(limit);
                let end = note.end().max_zero().min(limit);
                if start < end {
                    edges.push(start);
                    edges.push(end);
                }
            }
            edges.sort();
            edges.dedup();

            for pair in edges.windows(2) {
                let (seg_start, seg_end) = (pair[0], pair[1]);
                if seg_start >= seg_end {
                    continue;
                }
                let mut step_index: usize = 0;
                let mut at = seg_start;
                while at < seg_end {
                    if let Some(note) = emit_step(
                        &notes[..source_len],
                        at,
                        step,
                        seg_end,
                        octaves,
                        gate,
                        settings.pattern,
                        settings.seed,
                        context.pass,
                        step_index,
                    ) {
                        generated.push(note);
                        step_index += 1;
                    } else {
                        break;
                    }
                    at += step;
                }
            }
        }
    }

    notes.extend(generated);
    suppressed
}

#[allow(clippy::too_many_arguments)]
fn emit_step(
    source: &[Note],
    at: Ticks,
    step: Ticks,
    segment_end: Ticks,
    octaves: u8,
    gate: f32,
    pattern: ArpPattern,
    seed: u64,
    pass: u64,
    step_index: usize,
) -> Option<Note> {
    // Collect active notes at `at`, deduplicating by pitch (keeping the loudest).
    let mut held: Vec<(u8, f32, &str)> = Vec::new();
    for note in source {
        if note.start <= at && at < note.end() {
            if let Some(existing) = held.iter_mut().find(|(p, _, _)| *p == note.pitch) {
                if note.velocity > existing.1 {
                    existing.1 = note.velocity;
                }
            } else {
                held.push((note.pitch, note.velocity, note.drum_voice.as_str()));
            }
        }
    }
    if held.is_empty() {
        return None;
    }
    held.sort_by_key(|(pitch, _, _)| *pitch);

    // Expand across octaves.
    let mut pool: Vec<(u8, f32, &str)> = Vec::with_capacity(held.len() * usize::from(octaves));
    for oct in 0..octaves {
        let shift = i32::from(oct) * 12;
        for &(pitch, velocity, voice) in &held {
            let expanded = i32::from(pitch) + shift;
            if expanded <= 127 {
                pool.push((expanded as u8, velocity, voice));
            }
        }
    }
    if pool.is_empty() {
        return None;
    }

    let chosen_idx = select_index(pool.len(), pattern, step_index, seed, pass, at);
    let (pitch, velocity, voice) = pool[chosen_idx];
    let available = (segment_end - at).min(step);
    let length = Ticks(((available.raw() as f32 * gate).round() as i64).max(1)).min(available);
    if length <= Ticks::ZERO {
        return None;
    }

    Some(Note {
        velocity,
        drum_voice: voice.to_owned(),
        ..Note::new(pitch, at, length)
    })
}

fn select_index(
    len: usize,
    pattern: ArpPattern,
    step_index: usize,
    seed: u64,
    pass: u64,
    at: Ticks,
) -> usize {
    if len <= 1 {
        return 0;
    }
    match pattern {
        ArpPattern::Up => step_index % len,
        ArpPattern::Down => len - 1 - (step_index % len),
        ArpPattern::UpDown => {
            let cycle = 2 * (len - 1);
            let pos = step_index % cycle;
            if pos < len { pos } else { cycle - pos }
        }
        ArpPattern::DownUp => {
            let cycle = 2 * (len - 1);
            let pos = step_index % cycle;
            let up = if pos < len { pos } else { cycle - pos };
            len - 1 - up
        }
        ArpPattern::Random => {
            let mut rng = Rng::stream(
                seed,
                &[
                    Key::Word("arpeggiate"),
                    Key::Index(pass),
                    Key::Index(at.raw().max(0) as u64),
                    Key::Index(step_index as u64),
                ],
            );
            (rng.next_u64() as usize) % len
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::time::SignatureMap;
    use crate::{NoteTransform, performed_notes};

    fn run(notes: Vec<Note>, settings: Arpeggiate) -> Vec<Note> {
        let signatures = SignatureMap::default();
        performed_notes(
            notes,
            &[NoteTransform::Arpeggiate { settings }],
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
    fn held_triad_arpeggiates_up_and_up_down() {
        let chord = vec![
            Note::new(60, Ticks(0), Ticks(1920)),
            Note::new(64, Ticks(0), Ticks(1920)),
            Note::new(67, Ticks(0), Ticks(1920)),
        ];

        let up = run(
            chord.clone(),
            Arpeggiate {
                rate: StepRate::Eighth,
                pattern: ArpPattern::Up,
                octaves: 1,
                gate: 0.5,
                reset: ArpReset::BeatSync,
                seed: 0,
            },
        );
        let pitches: Vec<u8> = up.iter().map(|n| n.pitch).collect();
        assert_eq!(pitches, vec![60, 64, 67, 60]);
        assert_eq!(up[0].length, Ticks(240));

        let up_down = run(
            chord,
            Arpeggiate {
                rate: StepRate::Sixteenth,
                pattern: ArpPattern::UpDown,
                octaves: 1,
                gate: 0.8,
                reset: ArpReset::BeatSync,
                seed: 0,
            },
        );
        let ud_pitches: Vec<u8> = up_down.iter().map(|n| n.pitch).collect();
        assert_eq!(ud_pitches, vec![60, 64, 67, 64, 60, 64, 67, 64]);
    }

    #[test]
    fn chord_change_reset_restarts_pattern_when_a_voice_moves() {
        let notes = vec![
            Note::new(60, Ticks(0), Ticks(1920)),
            Note::new(64, Ticks(0), Ticks(960)),
            Note::new(65, Ticks(960), Ticks(960)),
        ];
        let heard = run(
            notes,
            Arpeggiate {
                rate: StepRate::Eighth,
                pattern: ArpPattern::Up,
                octaves: 1,
                gate: 1.0,
                reset: ArpReset::ChordChange,
                seed: 0,
            },
        );
        let pitches: Vec<u8> = heard.iter().map(|n| n.pitch).collect();
        assert_eq!(pitches, vec![60, 64, 60, 65]);
    }

    #[test]
    fn multi_octave_expansion_spans_upward() {
        let chord = vec![
            Note::new(60, Ticks(0), Ticks(1920)),
            Note::new(64, Ticks(0), Ticks(1920)),
        ];
        let heard = run(
            chord,
            Arpeggiate {
                rate: StepRate::Eighth,
                pattern: ArpPattern::Up,
                octaves: 2,
                gate: 0.8,
                reset: ArpReset::BeatSync,
                seed: 0,
            },
        );
        let pitches: Vec<u8> = heard.iter().map(|n| n.pitch).collect();
        assert_eq!(pitches, vec![60, 64, 72, 76]);
    }
}
