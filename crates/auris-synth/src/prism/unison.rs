//! Per-oscillator unison engine (1–16 voices) with stack modes, stereo spread and phase control.

use std::borrow::Cow;

use crate::render::pan_gains;

/// Maximum unison copies per oscillator, matching Serum and Vital.
pub const MAX_PRISM_UNISON: usize = 16;

/// Pitch arrangement of the unison copies around the root note.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum UnisonStack {
    /// Classic detuned unison around the root pitch.
    #[default]
    Unison,
    /// Detuned unison with the centre voice recessed to widen the stereo image.
    CenterDrop,
    /// Alternates root and +1 octave copies.
    Octave,
    /// Alternates root and -1 octave copies.
    SubOctave,
    /// Alternates root and +7 semitones (fifth).
    Fifth,
    /// Cycles root, +7 st and +12 st (power chord).
    PowerChord,
    /// Cycles root, +4 st, +7 st and +12 st (major chord).
    MajorChord,
    /// Cycles root, +3 st, +7 st and +12 st (minor chord).
    MinorChord,
    /// Places copies on successive integer harmonics (1×, 2×, 3×, …).
    Harmonic,
}

impl UnisonStack {
    /// All stack modes in parameter order.
    pub const ALL: [Self; 9] = [
        Self::Unison,
        Self::CenterDrop,
        Self::Octave,
        Self::SubOctave,
        Self::Fifth,
        Self::PowerChord,
        Self::MajorChord,
        Self::MinorChord,
        Self::Harmonic,
    ];

    /// Display labels in parameter order.
    pub const CHOICES: &'static [Cow<'static, str>] = &[
        Cow::Borrowed("Unison"),
        Cow::Borrowed("Center Drop"),
        Cow::Borrowed("Octave"),
        Cow::Borrowed("Sub Octave"),
        Cow::Borrowed("Fifth"),
        Cow::Borrowed("Power Chord"),
        Cow::Borrowed("Major"),
        Cow::Borrowed("Minor"),
        Cow::Borrowed("Harmonic"),
    ];

    /// Parses a discrete parameter value into a stack mode.
    #[inline]
    pub fn from_param(value: f32) -> Self {
        let index = (value.round().max(0.0) as usize).min(Self::ALL.len() - 1);
        Self::ALL[index]
    }
}

/// Subtle deterministic detune skew per slot so unison copies never beat in a rigid grid.
const DETUNE_SKEW: [f32; MAX_PRISM_UNISON] = [
    0.0, 0.05, -0.07, 0.03, -0.04, 0.06, -0.03, 0.02, -0.05, 0.04, -0.06, 0.03, -0.02, 0.05, -0.04,
    0.01,
];

/// Golden-ratio starting phase offsets used when phase randomisation is enabled.
const GOLDEN_PHASES: [f32; MAX_PRISM_UNISON] = [
    0.000, 0.618, 0.236, 0.854, 0.472, 0.090, 0.708, 0.326, 0.944, 0.562, 0.180, 0.798, 0.416,
    0.034, 0.652, 0.270,
];

/// Precomputed frequency ratios and stereo gains for one oscillator's unison stack.
#[derive(Clone, Copy, Debug)]
pub struct UnisonLayout {
    /// Active unison voice count (`1..=MAX_PRISM_UNISON`).
    pub count: usize,
    /// Frequency multiplier per unison copy.
    pub ratios: [f32; MAX_PRISM_UNISON],
    /// Constant-power `(left, right)` gain per copy, power-normalised across the stack.
    pub gains: [(f32, f32); MAX_PRISM_UNISON],
    /// Highest ratio in the stack, used for band-limit reach calculations.
    pub top_ratio: f32,
}

impl Default for UnisonLayout {
    fn default() -> Self {
        Self::compute(1, 0.0, 0.8, 0.5, UnisonStack::Unison)
    }
}

impl UnisonLayout {
    /// Computes frequency ratios and constant-power stereo gains for the stack.
    pub fn compute(
        voices: usize,
        detune_semitones: f32,
        blend: f32,
        width: f32,
        stack: UnisonStack,
    ) -> Self {
        let count = voices.clamp(1, MAX_PRISM_UNISON);
        let detune = detune_semitones.clamp(0.0, 2.0);
        let blend = blend.clamp(0.0, 1.0);
        let width = width.clamp(0.0, 1.0);

        let mut ratios = [1.0f32; MAX_PRISM_UNISON];
        let mut raw_gains = [(0.0f32, 0.0f32); MAX_PRISM_UNISON];
        let mut power = 0.0f32;
        let mut top_ratio = 1.0f32;

        for slot in 0..count {
            let norm = if count == 1 {
                0.0
            } else {
                2.0 * slot as f32 / (count - 1) as f32 - 1.0
            };
            let skewed = norm + DETUNE_SKEW[slot] * norm.abs();
            let detune_ratio = ((detune * skewed) / 12.0).exp2();
            let stack_ratio = stack_multiplier(stack, slot);
            let ratio = (detune_ratio * stack_ratio).max(0.125);
            ratios[slot] = ratio;
            top_ratio = top_ratio.max(ratio);

            let is_centre = count == 1 || norm.abs() < 1e-4;
            let amp = match stack {
                UnisonStack::CenterDrop if is_centre && count > 1 => (1.0 - 0.7 * blend).max(0.1),
                _ if is_centre => 1.0,
                _ => blend,
            };
            // Alternate left/right panning outward so stereo stays balanced for every voice count.
            let pan = if is_centre {
                0.0
            } else {
                let sign = if slot % 2 == 0 { -1.0 } else { 1.0 };
                let spread = (0.35 + 0.65 * norm.abs()).min(1.0);
                sign * spread * width
            };
            let (l, r) = pan_gains(pan);
            let gain = (l * amp, r * amp);
            raw_gains[slot] = gain;
            power += 0.5 * (gain.0 * gain.0 + gain.1 * gain.1);
        }

        // Normalise RMS power so turning unison from 1 to 16 preserves perceived loudness.
        let norm_gain = if power > 1e-9 {
            (0.5 / power).sqrt()
        } else {
            1.0
        };
        let mut gains = [(0.0f32, 0.0f32); MAX_PRISM_UNISON];
        for slot in 0..count {
            gains[slot] = (raw_gains[slot].0 * norm_gain, raw_gains[slot].1 * norm_gain);
        }

        Self {
            count,
            ratios,
            gains,
            top_ratio,
        }
    }
}

/// Computes the starting cycle phase (`0..1`) for unison copy `slot`.
///
/// When `phase_rand == 0.0`, every copy begins at `base_phase` for a phase-locked punchy attack.
/// Increasing `phase_rand` spreads copies smoothly across the golden-ratio offsets plus
/// deterministic per-note jitter.
#[inline]
pub fn starting_phase(slot: usize, base_phase: f32, phase_rand: f32, jitter: f32) -> f32 {
    let rand = phase_rand.clamp(0.0, 1.0);
    let offset = GOLDEN_PHASES[slot % MAX_PRISM_UNISON] + jitter;
    let phase = base_phase + rand * offset;
    phase - phase.floor()
}

fn stack_multiplier(stack: UnisonStack, slot: usize) -> f32 {
    let semitones = |st: f32| (st / 12.0).exp2();
    match stack {
        UnisonStack::Unison | UnisonStack::CenterDrop => 1.0,
        UnisonStack::Octave => {
            if slot % 2 == 1 {
                2.0
            } else {
                1.0
            }
        }
        UnisonStack::SubOctave => {
            if slot % 2 == 1 {
                0.5
            } else {
                1.0
            }
        }
        UnisonStack::Fifth => {
            if slot % 2 == 1 {
                semitones(7.0)
            } else {
                1.0
            }
        }
        UnisonStack::PowerChord => match slot % 3 {
            1 => semitones(7.0),
            2 => 2.0,
            _ => 1.0,
        },
        UnisonStack::MajorChord => match slot % 4 {
            1 => semitones(4.0),
            2 => semitones(7.0),
            3 => 2.0,
            _ => 1.0,
        },
        UnisonStack::MinorChord => match slot % 4 {
            1 => semitones(3.0),
            2 => semitones(7.0),
            3 => 2.0,
            _ => 1.0,
        },
        UnisonStack::Harmonic => ((slot % 6) + 1) as f32,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unison_power_is_constant_across_voice_counts() {
        for count in [1usize, 2, 4, 7, 12, 16] {
            let layout = UnisonLayout::compute(count, 0.25, 0.85, 0.9, UnisonStack::Unison);
            let power: f32 = layout.gains[..layout.count]
                .iter()
                .map(|(l, r)| 0.5 * (l * l + r * r))
                .sum();
            assert!(
                (power - 0.5).abs() < 1e-4,
                "count {count}: power {power} drifted from 0.5"
            );
        }
    }

    #[test]
    fn phase_random_zero_locks_all_copies_to_base_phase() {
        for slot in 0..MAX_PRISM_UNISON {
            let phase = starting_phase(slot, 0.25, 0.0, 0.37);
            assert!((phase - 0.25).abs() < 1e-6);
        }
    }

    #[test]
    fn stack_modes_produce_expected_pitch_intervals() {
        let major = UnisonLayout::compute(4, 0.0, 1.0, 0.5, UnisonStack::MajorChord);
        assert!((major.ratios[0] - 1.0).abs() < 1e-5);
        assert!((major.ratios[1] - (4.0f32 / 12.0).exp2()).abs() < 1e-5);
        assert!((major.ratios[2] - (7.0f32 / 12.0).exp2()).abs() < 1e-5);
        assert!((major.ratios[3] - 2.0).abs() < 1e-5);
    }
}
