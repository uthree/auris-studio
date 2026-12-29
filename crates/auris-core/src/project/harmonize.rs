//! Non-destructive harmoniser stage: adds a harmony voice following the song's scale or chord.

use serde::{Deserialize, Serialize};

use crate::harmony::Harmony;
use crate::theory::key::Key;
use crate::theory::pitch::PitchClass;

use super::performance::milliseconds;
use super::{Note, PerformanceContext};

/// How the harmoniser chooses the added voice's pitch.
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum HarmonizeMode {
    /// Moves by diatonic scale degrees in the song's active key.
    #[default]
    Scale,
    /// Snaps the harmony voice onto the active chord's tones, falling back to the key's scale
    /// where no chord is written.
    Chord,
    /// Shifts by a fixed chromatic interval regardless of key or chord.
    Chromatic,
}

fn default_interval() -> i8 {
    3
}

fn default_velocity() -> f32 {
    0.75
}

fn default_keep_original() -> bool {
    true
}

/// Settings for [`NoteTransform::Harmonize`](super::NoteTransform::Harmonize).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Harmonize {
    /// Whether the added pitch follows the key's scale, the active chord, or a fixed interval.
    #[serde(default)]
    pub mode: HarmonizeMode,
    /// Musical interval from the source note (e.g. `3` for a third above, `-3` for a third below,
    /// `5` for a fifth above, `-8` for an octave below). Valid values are `-8..=-2` and `2..=8`;
    /// `0` or `±1` acts as unison.
    #[serde(default = "default_interval")]
    pub interval: i8,
    /// Loudness of the harmony voice relative to the source note (`0.0..=1.5`).
    #[serde(default = "default_velocity")]
    pub velocity: f32,
    /// Keeps the original note alongside the harmony voice. When `false`, only the harmony voice
    /// sounds (useful for dedicated harmony tracks or layers).
    #[serde(default = "default_keep_original")]
    pub keep_original: bool,
    /// Optional delay on the harmony voice in milliseconds (`0.0..=50.0`) for a wider ensemble feel.
    #[serde(default)]
    pub spread_ms: f32,
}

impl Default for Harmonize {
    fn default() -> Self {
        Self {
            mode: HarmonizeMode::Scale,
            interval: default_interval(),
            velocity: default_velocity(),
            keep_original: default_keep_original(),
            spread_ms: 0.0,
        }
    }
}

/// Ordered interval choices exposed to the parameter UI (`-8va` to `+8va`, omitting unison).
pub const HARMONIZE_INTERVALS: [i8; 14] = [-8, -7, -6, -5, -4, -3, -2, 2, 3, 4, 5, 6, 7, 8];

/// Applies the harmoniser stage in place, returning source indices suppressed when
/// `keep_original` is `false` and the shifted pitch leaves the MIDI range.
pub(super) fn harmonize(
    notes: &mut Vec<Note>,
    settings: &Harmonize,
    context: PerformanceContext<'_>,
) -> Vec<usize> {
    let mut suppressed = Vec::new();
    let velocity_scale = settings.velocity.clamp(0.0, 1.5);
    let spread = if settings.spread_ms > 0.0 {
        milliseconds(settings.spread_ms.clamp(0.0, 50.0), context.bpm)
    } else {
        crate::time::Ticks::ZERO
    };
    let default_harmony = Harmony::default();
    let harmony = context.harmony.unwrap_or(&default_harmony);
    let source_len = notes.len();
    let mut additions = Vec::with_capacity(if settings.keep_original {
        source_len
    } else {
        0
    });

    for (index, note) in notes.iter_mut().enumerate().take(source_len) {
        let abs_tick = context.start + note.start;
        let shifted = harmonized_pitch(
            note.pitch,
            settings.mode,
            settings.interval,
            harmony,
            abs_tick,
        );

        if settings.keep_original {
            let Some(pitch) = shifted else {
                continue;
            };
            if pitch == note.pitch && spread == crate::time::Ticks::ZERO {
                continue;
            }
            let start = note.start + spread;
            if start >= context.length {
                continue;
            }
            let length = note.length.min(context.length - start);
            if length <= crate::time::Ticks::ZERO {
                continue;
            }
            let mut voice = Note {
                velocity: (note.velocity * velocity_scale).clamp(0.0, 1.0),
                drum_voice: note.drum_voice.clone(),
                ..Note::new(pitch, start, length)
            };
            voice.velocity = voice.velocity.clamp(0.0, 1.0);
            additions.push(voice);
        } else {
            let Some(pitch) = shifted else {
                suppressed.push(index);
                continue;
            };
            let start = note.start + spread;
            if start >= context.length {
                suppressed.push(index);
                continue;
            }
            let length = note.length.min(context.length - start);
            if length <= crate::time::Ticks::ZERO {
                suppressed.push(index);
                continue;
            }
            note.pitch = pitch;
            note.start = start;
            note.length = length;
            note.velocity = (note.velocity * velocity_scale).clamp(0.0, 1.0);
        }
    }

    notes.extend(additions);
    suppressed
}

fn harmonized_pitch(
    pitch: u8,
    mode: HarmonizeMode,
    interval: i8,
    harmony: &Harmony,
    abs_tick: crate::time::Ticks,
) -> Option<u8> {
    if interval == 0 || interval.abs() == 1 {
        return Some(pitch);
    }
    let target = match mode {
        HarmonizeMode::Chromatic => i32::from(pitch) + chromatic_semitones(interval),
        HarmonizeMode::Scale => {
            let key = harmony.key_at(abs_tick);
            scale_step_pitch(i32::from(pitch), key, interval)
        }
        HarmonizeMode::Chord => {
            let key = harmony.key_at(abs_tick);
            let scale_target = scale_step_pitch(i32::from(pitch), key, interval);
            if let Some(chord) = harmony.chord_at(abs_tick) {
                snap_to_chord(
                    i32::from(pitch),
                    scale_target,
                    interval > 0,
                    &chord.classes(),
                )
            } else {
                scale_target
            }
        }
    };
    u8::try_from(target).ok().filter(|&p| p <= 127)
}

fn chromatic_semitones(interval: i8) -> i32 {
    let sign = i32::from(interval.signum());
    let semitones = match interval.abs() {
        2 => 2,
        3 => 4,
        4 => 5,
        5 => 7,
        6 => 9,
        7 => 11,
        8 => 12,
        other => i32::from(other),
    };
    sign * semitones
}

/// Moves `pitch` by a musical interval (`+3` = two scale steps up, `-3` = two scale steps down)
/// within `key`. Off-scale pitches anchor to their nearest lower scale degree first.
fn scale_step_pitch(pitch: i32, key: Key, interval: i8) -> i32 {
    let steps = key.scale.steps();
    if steps.is_empty() {
        return pitch + chromatic_semitones(interval);
    }
    let scale_len = steps.len() as i32;
    let tonic = key.tonic.semitones();
    let rel = pitch - tonic;
    let octave = rel.div_euclid(12);
    let within = rel.rem_euclid(12);

    // Find the greatest scale degree <= within (or exact match).
    let base_degree = steps.iter().rposition(|&s| s <= within).unwrap_or(0) as i32;

    let degree_delta = i32::from(interval.signum()) * (i32::from(interval.abs()) - 1);
    let total_degree = octave * scale_len + base_degree + degree_delta;
    let target_octave = total_degree.div_euclid(scale_len);
    let target_step = steps[total_degree.rem_euclid(scale_len) as usize];
    tonic + target_octave * 12 + target_step
}

/// Snaps `target` to the nearest pitch whose pitch class belongs to `chord_classes`, preferring
/// the requested direction away from `source` so the harmony does not collapse onto unison.
fn snap_to_chord(source: i32, target: i32, ascending: bool, chord_classes: &[PitchClass]) -> i32 {
    if chord_classes.is_empty() {
        return target;
    }
    let is_chord_tone = |midi: i32| {
        let pc = PitchClass::new(midi);
        chord_classes.contains(&pc)
    };

    let mut best: Option<(i32, i32)> = None; // (distance_to_target, candidate_midi)
    for delta in -12..=12 {
        let candidate = target + delta;
        if !(0..=127).contains(&candidate) || !is_chord_tone(candidate) {
            continue;
        }
        if ascending && candidate <= source {
            continue;
        }
        if !ascending && candidate >= source {
            continue;
        }
        let dist = (candidate - target).abs();
        if best.is_none_or(|(best_dist, _)| dist < best_dist) {
            best = Some((dist, candidate));
        }
    }
    best.map_or(target, |(_, midi)| midi)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::harmony::Harmony;
    use crate::theory::chart::Chart;
    use crate::theory::scale::ScaleId;
    use crate::time::{SignatureMap, Ticks, TimeSignature};
    use crate::{NoteTransform, performed_notes};

    fn run(notes: Vec<Note>, settings: Harmonize, harmony: Option<&Harmony>) -> Vec<Note> {
        let signatures = SignatureMap::default();
        performed_notes(
            notes,
            &[NoteTransform::Harmonize { settings }],
            PerformanceContext {
                bpm: 120.0,
                pass: 0,
                start: Ticks::ZERO,
                length: Ticks(3840 * 4),
                signatures: &signatures,
                dynamics: &[],
                harmony,
            },
        )
    }

    #[test]
    fn scale_mode_adds_diatonic_thirds_above_and_below() {
        let harmony = Harmony::in_key(Key::new(PitchClass::new(0), ScaleId::Major));
        let melody = vec![
            Note::new(60, Ticks(0), Ticks(480)),   // C4
            Note::new(62, Ticks(480), Ticks(480)), // D4
            Note::new(64, Ticks(960), Ticks(480)), // E4
        ];

        let up = run(
            melody.clone(),
            Harmonize {
                mode: HarmonizeMode::Scale,
                interval: 3,
                ..Harmonize::default()
            },
            Some(&harmony),
        );
        let added_up: Vec<u8> = up[3..].iter().map(|n| n.pitch).collect();
        assert_eq!(added_up, vec![64, 65, 67]); // E4, F4, G4

        let down = run(
            melody,
            Harmonize {
                mode: HarmonizeMode::Scale,
                interval: -3,
                ..Harmonize::default()
            },
            Some(&harmony),
        );
        let added_down: Vec<u8> = down[3..].iter().map(|n| n.pitch).collect();
        assert_eq!(added_down, vec![57, 59, 60]); // A3, B3, C4
    }

    #[test]
    fn chord_mode_snaps_harmony_to_active_chord_tones() {
        let mut harmony = Harmony::in_key(Key::new(PitchClass::new(0), ScaleId::Major));
        let chart = Chart::parse("| I | IV |").unwrap();
        harmony.stamp(&chart, Ticks::ZERO, 2, TimeSignature::new(4, 4));

        // Bar 1 (I = C-E-G): G4 (67) + 3rd -> C5 (72), not B4 (71).
        // Bar 2 (IV = F-A-C): C4 (60) + 3rd -> F4 (65), not E4 (64).
        let notes = vec![
            Note::new(67, Ticks(0), Ticks(480)),
            Note::new(60, Ticks(3840), Ticks(480)),
        ];
        let heard = run(
            notes,
            Harmonize {
                mode: HarmonizeMode::Chord,
                interval: 3,
                ..Harmonize::default()
            },
            Some(&harmony),
        );
        let added: Vec<u8> = heard[2..].iter().map(|n| n.pitch).collect();
        assert_eq!(added, vec![72, 65]);
    }

    #[test]
    fn keep_original_false_outputs_only_the_harmony_voice() {
        let harmony = Harmony::in_key(Key::new(PitchClass::new(0), ScaleId::Major));
        let heard = run(
            vec![Note::new(60, Ticks(0), Ticks(480))],
            Harmonize {
                mode: HarmonizeMode::Chromatic,
                interval: 5,
                keep_original: false,
                velocity: 1.0,
                spread_ms: 0.0,
            },
            Some(&harmony),
        );
        assert_eq!(heard.len(), 1);
        assert_eq!(heard[0].pitch, 67);
    }
}
