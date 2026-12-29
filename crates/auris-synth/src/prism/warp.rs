//! Time-domain wavetable warp modes and cross-oscillator modulation (FM / AM / RM).
//!
//! Every warp mode estimates its upper harmonic bandwidth stretch so the wavetable reader chooses
//! a safe mipmap level and limits phase modulation indices before energy can fold over Nyquist.

use std::borrow::Cow;
use std::f32::consts::{PI, TAU};

use super::tables::{TableReader, smoothstep};

/// Real-time oscillator warp and cross-modulation modes.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum WarpMode {
    /// Pure wavetable playback with no distortion.
    #[default]
    Off,
    /// Hard sync (unwindowed): repeats the cycle `1..16×` faster and resets on every fundamental.
    Sync,
    /// Half-windowed hard sync: softens the restart edge with a half-cycle Hann fade.
    SyncHalfWindow,
    /// Full-windowed hard sync: crossfades the end of the cycle cleanly into the next start.
    SyncFullWindow,
    /// Squeezes waveform phase inward toward the centre of the cycle.
    BendPlus,
    /// Stretches waveform phase outward away from the centre.
    BendMinus,
    /// Bipolar bend (`0.5` is neutral; below stretches outward, above squeezes inward).
    BendBipolar,
    /// Pulse-width style phase compression of the first half of the cycle.
    Pwm,
    /// Asymmetric phase skew (tilts one half forward, the other back).
    Asym,
    /// Inverts waveform polarity past the warp split point.
    Flip,
    /// Mirrors the waveform symmetrically around the warp split point.
    Mirror,
    /// Quantises the phase read index into staircase steps.
    Quantize,
    /// Sine wavefolding driven by `1 + 5 * amount`.
    Wavefold,
    /// Frequency/phase modulation from the next oscillator (`OSC1←OSC2`, `OSC2←OSC3`, `OSC3←OSC1`).
    FmNext,
    /// Amplitude modulation from the next oscillator (retains carrier).
    AmNext,
    /// Ring modulation with the next oscillator (pure sidebands).
    RmNext,
    /// Frequency/phase modulation from the sub oscillator.
    FmSub,
    /// Frequency/phase modulation from the noise oscillator.
    FmNoise,
}

impl WarpMode {
    /// Every warp mode in parameter order.
    pub const ALL: [Self; 18] = [
        Self::Off,
        Self::Sync,
        Self::SyncHalfWindow,
        Self::SyncFullWindow,
        Self::BendPlus,
        Self::BendMinus,
        Self::BendBipolar,
        Self::Pwm,
        Self::Asym,
        Self::Flip,
        Self::Mirror,
        Self::Quantize,
        Self::Wavefold,
        Self::FmNext,
        Self::AmNext,
        Self::RmNext,
        Self::FmSub,
        Self::FmNoise,
    ];

    /// Display labels in parameter order.
    pub const CHOICES: &'static [Cow<'static, str>] = &[
        Cow::Borrowed("Off"),
        Cow::Borrowed("Sync"),
        Cow::Borrowed("Sync (1/2 Win)"),
        Cow::Borrowed("Sync (Full Win)"),
        Cow::Borrowed("Bend +"),
        Cow::Borrowed("Bend -"),
        Cow::Borrowed("Bend +/-"),
        Cow::Borrowed("PWM"),
        Cow::Borrowed("Asym"),
        Cow::Borrowed("Flip"),
        Cow::Borrowed("Mirror"),
        Cow::Borrowed("Quantize"),
        Cow::Borrowed("Wavefold"),
        Cow::Borrowed("FM (Next Osc)"),
        Cow::Borrowed("AM (Next Osc)"),
        Cow::Borrowed("RM (Next Osc)"),
        Cow::Borrowed("FM (Sub)"),
        Cow::Borrowed("FM (Noise)"),
    ];

    /// Parses a discrete parameter value into a warp mode.
    #[inline]
    pub fn from_param(value: f32) -> Self {
        let index = (value.round().max(0.0) as usize).min(Self::ALL.len() - 1);
        Self::ALL[index]
    }
}

/// Estimates how much wider a warp mode spreads the oscillator's bandwidth so the wavetable
/// mipmap selector keeps upper harmonics below Nyquist.
#[inline]
pub fn bandwidth_stretch(mode: WarpMode, amount: f32) -> f32 {
    let a = amount.clamp(0.0, 1.0);
    match mode {
        WarpMode::Off => 1.0,
        WarpMode::Sync | WarpMode::SyncHalfWindow | WarpMode::SyncFullWindow => {
            let ratio = 1.0 + 11.0 * a * a;
            ratio + (ratio - 1.0).min(1.5)
        }
        WarpMode::BendPlus | WarpMode::BendMinus => 1.0 + 3.0 * a,
        WarpMode::BendBipolar => 1.0 + 3.0 * (2.0 * a - 1.0).abs(),
        WarpMode::Pwm => 1.0 + 4.0 * a,
        WarpMode::Asym => 1.0 + 2.5 * a,
        WarpMode::Flip | WarpMode::Mirror => 1.0 + 2.0 * a,
        WarpMode::Quantize => 1.0 + 2.0 * a,
        WarpMode::Wavefold => 1.0 + 5.0 * a,
        WarpMode::FmNext | WarpMode::FmSub | WarpMode::FmNoise => 1.0 + 6.0 * a,
        WarpMode::AmNext | WarpMode::RmNext => 2.0,
    }
}

/// Evaluates one sample of `reader` at `phase` (`0..1`) under `mode`, `amount` (`0..1`),
/// external modulator sample `mod_signal`, and carrier reach `reach` (fundamental / Nyquist).
#[inline]
pub fn render_warped(
    reader: &TableReader<'_>,
    phase: f32,
    mode: WarpMode,
    amount: f32,
    mod_signal: f32,
    reach: f32,
) -> f32 {
    render_warped_with(|p| reader.read(p), phase, mode, amount, mod_signal, reach)
}

/// Evaluates one warped sample from any cycle lookup function `read_at(phase)`, enabling
/// dual-stage warping where a spectrally warped cycle feeds directly into any time-domain warp.
#[inline]
pub fn render_warped_with(
    read_at: impl Fn(f32) -> f32,
    phase: f32,
    mode: WarpMode,
    amount: f32,
    mod_signal: f32,
    reach: f32,
) -> f32 {
    let p = phase - phase.floor();
    let a = amount.clamp(0.0, 1.0);
    match mode {
        WarpMode::Off => read_at(p),
        WarpMode::Sync => {
            let max_ratio = (1.0 / reach.max(1e-6) - 2.0).max(1.0);
            let ratio = (1.0 + 11.0 * a * a).min(max_ratio);
            read_at(p * ratio)
        }
        WarpMode::SyncHalfWindow => {
            let max_ratio = (1.0 / reach.max(1e-6) - 2.5).max(1.0);
            let ratio = (1.0 + 11.0 * a * a).min(max_ratio);
            let win = (p * PI).sin();
            read_at(p * ratio) * (1.0 - 0.5 * a + 0.5 * a * win)
        }
        WarpMode::SyncFullWindow => {
            let max_ratio = (1.0 / reach.max(1e-6) - 3.0).max(1.0);
            let ratio = (1.0 + 11.0 * a * a).min(max_ratio);
            let here = read_at(p * ratio);
            let fade = smoothstep((p - 0.6) / 0.4);
            if fade <= 0.0 {
                here
            } else {
                let next = read_at((p - 1.0) * ratio);
                here + (next - here) * fade
            }
        }
        WarpMode::BendPlus => read_at(bend_phase(p, a)),
        WarpMode::BendMinus => read_at(bend_phase(p, -a)),
        WarpMode::BendBipolar => read_at(bend_phase(p, 2.0 * a - 1.0)),
        WarpMode::Pwm => {
            // Compresses the full waveform into [0, width] and holds end value for the remainder.
            let width = (1.0 - 0.88 * a).max(0.08);
            if p < width {
                read_at(p / width)
            } else {
                read_at(0.0)
            }
        }
        WarpMode::Asym => {
            // Moves midpoint from 0.5 to [0.5, 0.92].
            let split = 0.5 + 0.42 * a;
            let warped = if p < split {
                0.5 * (p / split)
            } else {
                0.5 + 0.5 * ((p - split) / (1.0 - split).max(1e-4))
            };
            read_at(warped)
        }
        WarpMode::Flip => {
            let s = read_at(p);
            if a <= 0.0 {
                s
            } else {
                let split = 1.0 - a;
                if p > split { -s } else { s }
            }
        }
        WarpMode::Mirror => {
            if a <= 0.0 {
                return read_at(p);
            }
            let split = (1.0 - 0.5 * a).max(0.5);
            let warped = if p < split {
                p / split
            } else {
                1.0 - (p - split) / (1.0 - split).max(1e-4)
            };
            read_at(warped)
        }
        WarpMode::Quantize => {
            if a <= 1e-4 {
                return read_at(p);
            }
            // Steps drop smoothly from 64 down to 2 as amount approaches 1.
            let steps = (64.0 * (1.0 / 32.0f32).powf(a)).max(2.0);
            let q = (p * steps).floor() / steps;
            read_at(q)
        }
        WarpMode::Wavefold => {
            let max_drive = (1.0 / reach.max(1e-6) - 2.0).clamp(1.0, 6.0);
            let drive = (1.0 + 5.0 * a).min(max_drive);
            (read_at(p) * drive).sin()
        }
        WarpMode::FmNext | WarpMode::FmSub | WarpMode::FmNoise => {
            // Hold phase deviation inside what Nyquist can carry to prevent harsh high-note aliasing.
            let headroom = ((1.0 - reach) / reach.max(1e-4)).max(0.0);
            let max_cycles = (headroom * 0.12).min(1.25);
            let depth = (a * 1.25).min(max_cycles);
            read_at(p + depth * mod_signal)
        }
        WarpMode::AmNext => {
            let carrier = read_at(p);
            let modulator = 0.5 + 0.5 * mod_signal;
            carrier * (1.0 - a + a * modulator)
        }
        WarpMode::RmNext => {
            let carrier = read_at(p);
            carrier * (1.0 - a + a * mod_signal)
        }
    }
}

/// Smoothly pinches (`amount > 0`) or stretches (`amount < 0`) phase around `0.5`.
#[inline]
fn bend_phase(p: f32, amount: f32) -> f32 {
    if amount.abs() <= 1e-5 {
        return p;
    }
    let exp = (amount.clamp(-1.0, 1.0) * 2.5).exp2();
    let centred = 2.0 * p - 1.0;
    let warped = centred.signum() * centred.abs().powf(exp);
    0.5 * (warped + 1.0)
}

/// Phase-continuous sine helper for sub/modulator arithmetic.
#[inline]
pub fn fast_sine(phase: f32) -> f32 {
    (phase * TAU).sin()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::prism::tables::FactoryTables;

    #[test]
    fn every_warp_mode_renders_finite_bounded_audio() {
        let table = FactoryTables::shared().get(0);
        let reader = table.reader(0.5, 0.02);
        for mode in WarpMode::ALL {
            for amount in [0.0f32, 0.5, 1.0] {
                for step in 0..64 {
                    let p = step as f32 / 64.0;
                    let mod_sig = (p * TAU * 2.0).sin();
                    let sample = render_warped(&reader, p, mode, amount, mod_sig, 0.02);
                    assert!(
                        sample.is_finite() && sample.abs() <= 2.5,
                        "mode {mode:?} amount {amount}: sample {sample}"
                    );
                }
            }
        }
    }

    #[test]
    fn bend_bipolar_is_identity_at_midpoint() {
        for i in 0..32 {
            let p = i as f32 / 32.0;
            assert!((bend_phase(p, 0.0) - p).abs() < 1e-6);
        }
    }
}
