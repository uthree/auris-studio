//! Multi-mode filter bank for Prism: eight musical filter architectures with dual-filter routing.
//!
//! Supported models cover classic subtractive and modern wavetable sound design:
//! * **Analog SVF** — 12/24 dB topology-preserving SVF morphing continuously LP ↔ BP ↔ HP.
//! * **Notch SVF** — 12/24 dB SVF morphing LP ↔ Notch ↔ HP.
//! * **Dirty SVF** — nonlinearly driven feedback SVF for aggressive resonant sweeps.
//! * **Ladder** — zero-delay-feedback 4-pole Moog-style transistor ladder with per-stage `tanh`.
//! * **Diode** — acid-style diode ladder with asymmetric clipping and squelchy resonance.
//! * **Formant** — three parallel resonant bandpass formants morphing U → O → A → E → I.
//! * **Comb** — fractionally interpolated feedback comb (`+`/`-` polarity & damping, key-trackable).
//! * **Phaser** — six-stage cascaded all-pass filter with variable notch spread and feedback.

use std::borrow::Cow;
use std::f32::consts::{PI, SQRT_2};

use crate::analog::damping;

/// Available filter models in parameter order.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum FilterModel {
    /// Clean 12/24 dB state-variable filter morphing LP ↔ BP ↔ HP.
    #[default]
    AnalogSvf,
    /// Clean 12/24 dB state-variable filter morphing LP ↔ Notch ↔ HP.
    NotchSvf,
    /// Saturated feedback SVF with gritty resonance.
    DirtySvf,
    /// 4-pole zero-delay-feedback Moog-style transistor ladder.
    Ladder,
    /// TB-303-inspired nonlinear diode ladder.
    Diode,
    /// Three-formant vocal vowel filter (morph sweeps U → O → A → E → I).
    Formant,
    /// Delay-based resonant comb filter (morph sweeps polarity & feedback damping).
    Comb,
    /// Six-stage all-pass phaser filter with resonant feedback.
    Phaser,
}

impl FilterModel {
    /// All filter models in parameter order.
    pub const ALL: [Self; 8] = [
        Self::AnalogSvf,
        Self::NotchSvf,
        Self::DirtySvf,
        Self::Ladder,
        Self::Diode,
        Self::Formant,
        Self::Comb,
        Self::Phaser,
    ];

    /// Display labels in parameter order.
    pub const CHOICES: &'static [Cow<'static, str>] = &[
        Cow::Borrowed("Analog SVF"),
        Cow::Borrowed("Notch SVF"),
        Cow::Borrowed("Dirty SVF"),
        Cow::Borrowed("Ladder"),
        Cow::Borrowed("Diode"),
        Cow::Borrowed("Formant"),
        Cow::Borrowed("Comb"),
        Cow::Borrowed("Phaser"),
    ];

    /// Parses a discrete parameter value.
    #[inline]
    pub fn from_param(value: f32) -> Self {
        let idx = (value.round().max(0.0) as usize).min(Self::ALL.len() - 1);
        Self::ALL[idx]
    }
}

/// Signal routing between Filter 1 and Filter 2.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum FilterRouting {
    /// Sources → Filter 1 → Filter 2.
    #[default]
    Serial,
    /// Sources → Filter 1 and Filter 2 in parallel, summed equally.
    Parallel,
    /// OSC 1 + OSC 2 → Filter 1, OSC 3 + Noise → Filter 2 (Sub follows its direct flag).
    Split,
}

impl FilterRouting {
    /// All routing modes in parameter order.
    pub const ALL: [Self; 3] = [Self::Serial, Self::Parallel, Self::Split];

    /// Display labels in parameter order.
    pub const CHOICES: &'static [Cow<'static, str>] = &[
        Cow::Borrowed("Serial"),
        Cow::Borrowed("Parallel"),
        Cow::Borrowed("Split"),
    ];

    /// Parses a discrete parameter value.
    #[inline]
    pub fn from_param(value: f32) -> Self {
        let idx = (value.round().max(0.0) as usize).min(Self::ALL.len() - 1);
        Self::ALL[idx]
    }
}

/// Per-control-block parameters for one [`MultiFilter`].
#[derive(Clone, Copy, Debug)]
pub struct MultiFilterParams {
    /// Selected filter architecture.
    pub model: FilterModel,
    /// Cutoff / centre frequency in Hz (already clamped within stable Nyquist bounds).
    pub cutoff_hz: f32,
    /// Resonance (`0..=1`).
    pub resonance: f32,
    /// Model-specific morph / blend parameter (`0..=1`).
    pub morph: f32,
    /// Whether 24 dB/oct (4-pole) slope is active where applicable.
    pub four_pole: bool,
    /// Pre-filter drive (`0..=1`).
    pub drive: f32,
    /// Dry/wet mix (`0..=1`).
    pub mix: f32,
    /// Current sample rate in Hz.
    pub sample_rate: f32,
}

/// Comb delay buffer length (power of two): covers down to ~23 Hz at 48 kHz and ~47 Hz at 96 kHz.
const COMB_LEN: usize = 2_048;
const COMB_MASK: usize = COMB_LEN - 1;

/// Five vowel formant triplets `[F1, F2, F3]` in Hz (U, O, A, E, I).
const VOWEL_FORMANTS: [[f32; 3]; 5] = [
    [300.0, 750.0, 2_250.0],
    [480.0, 900.0, 2_450.0],
    [760.0, 1_220.0, 2_600.0],
    [460.0, 2_000.0, 2_750.0],
    [280.0, 2_350.0, 3_150.0],
];

/// Trapezoidal SVF section.
#[derive(Clone, Copy, Debug, Default)]
struct SvfSection {
    ic1: f32,
    ic2: f32,
}

impl SvfSection {
    #[inline]
    fn step(&mut self, input: f32, g: f32, k: f32) -> (f32, f32, f32) {
        let a1 = 1.0 / (1.0 + g * (g + k));
        let a2 = g * a1;
        let a3 = g * a2;
        let v3 = input - self.ic2;
        let v1 = a1 * self.ic1 + a2 * v3;
        let v2 = self.ic2 + a2 * self.ic1 + a3 * v3;
        self.ic1 = settle(2.0 * v1 - self.ic1);
        self.ic2 = settle(2.0 * v2 - self.ic2);
        let lp = v2;
        let bp = v1;
        let hp = input - k * v1 - v2;
        (lp, bp, hp)
    }

    #[inline]
    fn step_dirty(&mut self, input: f32, g: f32, k: f32) -> (f32, f32, f32) {
        let a1 = 1.0 / (1.0 + g * (g + k));
        let a2 = g * a1;
        let a3 = g * a2;
        let v3 = input - self.ic2;
        let v1 = (a1 * self.ic1 + a2 * v3).tanh();
        let v2 = self.ic2 + a2 * self.ic1 + a3 * v3;
        self.ic1 = settle((2.0 * v1 - self.ic1).clamp(-4.0, 4.0));
        self.ic2 = settle((2.0 * v2 - self.ic2).clamp(-4.0, 4.0));
        let lp = v2;
        let bp = v1;
        let hp = input - k * v1 - v2;
        (lp, bp, hp)
    }
}

/// One mono channel of Prism's multi-mode filter.
#[derive(Clone, Debug)]
pub struct MultiFilter {
    svf: [SvfSection; 3],
    ladder: [f32; 4],
    diode_hp: f32,
    comb_buf: Box<[f32; COMB_LEN]>,
    comb_write: usize,
    comb_damp: f32,
    allpass: [f32; 6],
    phaser_fb: f32,
}

impl Default for MultiFilter {
    fn default() -> Self {
        Self::new()
    }
}

impl MultiFilter {
    /// Creates a zeroed multi-mode filter. Allocates its fixed comb buffer once (off RT thread).
    pub fn new() -> Self {
        Self {
            svf: [SvfSection::default(); 3],
            ladder: [0.0; 4],
            diode_hp: 0.0,
            comb_buf: Box::new([0.0; COMB_LEN]),
            comb_write: 0,
            comb_damp: 0.0,
            allpass: [0.0; 6],
            phaser_fb: 0.0,
        }
    }

    /// Clears all internal filter memory without reallocating.
    pub fn reset(&mut self) {
        self.svf = [SvfSection::default(); 3];
        self.ladder = [0.0; 4];
        self.diode_hp = 0.0;
        self.comb_buf.fill(0.0);
        self.comb_write = 0;
        self.comb_damp = 0.0;
        self.allpass = [0.0; 6];
        self.phaser_fb = 0.0;
    }

    /// Processes one sample through the active filter model and dry/wet mix.
    #[inline]
    pub fn process(&mut self, input: f32, p: MultiFilterParams) -> f32 {
        let mix = p.mix.clamp(0.0, 1.0);
        if mix <= 1e-5 {
            return input;
        }
        let driven = if p.drive > 1e-4 {
            let g = 1.0 + p.drive * 6.0;
            (input * g).tanh() / g.tanh()
        } else {
            input
        };
        let wet = match p.model {
            FilterModel::AnalogSvf => self.process_svf(driven, p, false, false),
            FilterModel::NotchSvf => self.process_svf(driven, p, true, false),
            FilterModel::DirtySvf => self.process_svf(driven, p, false, true),
            FilterModel::Ladder => self.process_ladder(driven, p),
            FilterModel::Diode => self.process_diode(driven, p),
            FilterModel::Formant => self.process_formant(driven, p),
            FilterModel::Comb => self.process_comb(driven, p),
            FilterModel::Phaser => self.process_phaser(driven, p),
        };
        let wet = if wet.is_finite() {
            wet.clamp(-8.0, 8.0)
        } else {
            0.0
        };
        input * (1.0 - mix) + wet * mix
    }

    #[inline]
    fn process_svf(&mut self, input: f32, p: MultiFilterParams, notch: bool, dirty: bool) -> f32 {
        let rate = p.sample_rate.max(1.0);
        let fc = clamp_cutoff(p.cutoff_hz, 16.0, rate * 0.45);
        let g = (PI * fc / rate).tan();
        let k = if dirty {
            damping(p.resonance) * 0.85
        } else {
            damping(p.resonance)
        };
        let (lp1, bp1, hp1) = if dirty {
            self.svf[0].step_dirty(input, g, k)
        } else {
            self.svf[0].step(input, g, k)
        };
        let s1 = blend_svf(lp1, bp1, hp1, p.morph, notch);
        if !p.four_pole {
            return s1;
        }
        let (lp2, bp2, hp2) = if dirty {
            self.svf[1].step_dirty(s1, g, SQRT_2)
        } else {
            self.svf[1].step(s1, g, SQRT_2)
        };
        blend_svf(lp2, bp2, hp2, p.morph, notch)
    }

    #[inline]
    fn process_ladder(&mut self, input: f32, p: MultiFilterParams) -> f32 {
        // Zero-delay feedback 4-pole transistor ladder with soft stage saturation.
        let rate = p.sample_rate.max(1.0);
        let fc = clamp_cutoff(p.cutoff_hz, 16.0, rate * 0.44);
        let g = (PI * fc / rate).tan();
        let g_big = g / (1.0 + g);
        let g2 = g_big * g_big;
        let g3 = g2 * g_big;
        let g4 = g2 * g2;

        // Resonance k ∈ [0, 3.85] stops just short of runaway self-oscillation.
        let k = p.resonance.clamp(0.0, 1.0) * 3.85;
        let s = g3 * self.ladder[0] + g2 * self.ladder[1] + g_big * self.ladder[2] + self.ladder[3];
        // Bass compensation (0.5 * k) keeps perceived low end fat as resonance rises.
        let u = (input * (1.0 + 0.35 * k) - k * s) / (1.0 + k * g4);
        let mut x = u.tanh();

        let mut taps = [0.0f32; 4];
        for (idx, state) in self.ladder.iter_mut().enumerate() {
            let v = (x - *state) * g_big;
            let y = v + *state;
            *state = settle(y + v);
            x = y.tanh();
            taps[idx] = x;
        }

        // Morph blends LP (0.0) -> BP (0.5) -> HP (1.0) using classic pole-mixing weights.
        let lp = if p.four_pole { taps[3] } else { taps[1] };
        let bp = 2.0 * (taps[1] - taps[2]);
        let hp = u - 3.0 * taps[0] + 3.0 * taps[1] - taps[2];
        let m = p.morph.clamp(0.0, 1.0);
        if m <= 0.5 {
            let t = m * 2.0;
            lp * (1.0 - t) + bp * t
        } else {
            let t = (m - 0.5) * 2.0;
            bp * (1.0 - t) + hp * t
        }
    }

    #[inline]
    fn process_diode(&mut self, input: f32, p: MultiFilterParams) -> f32 {
        // Acid-inspired diode ladder: asymmetric clipper + resonant feedback high-pass.
        let rate = p.sample_rate.max(1.0);
        let fc = clamp_cutoff(p.cutoff_hz, 16.0, rate * 0.42);
        let g = (PI * fc / rate).tan();
        let g_big = g / (1.0 + g);
        let k = p.resonance.clamp(0.0, 1.0) * 3.5;

        // High-pass the feedback path slightly (controlled by morph) for authentic 303 squelch.
        let fb_hp_coeff = 0.04 + 0.25 * p.morph.clamp(0.0, 1.0);
        self.diode_hp = settle(self.diode_hp + (self.ladder[3] - self.diode_hp) * fb_hp_coeff);
        let fb = self.ladder[3] - 0.65 * self.diode_hp;

        // Asymmetric saturation adds strong even harmonics characteristic of diode ladders.
        let raw = input * 1.25 - k * fb;
        let asym = if raw >= 0.0 {
            raw.tanh()
        } else {
            (raw * 0.85).tanh() * 1.1
        };

        let mut x = asym;
        for state in &mut self.ladder {
            let v = (x - *state) * g_big;
            let y = v + *state;
            *state = settle(y + v);
            x = y;
        }
        if p.four_pole {
            self.ladder[3]
        } else {
            self.ladder[1]
        }
    }

    #[inline]
    fn process_formant(&mut self, input: f32, p: MultiFilterParams) -> f32 {
        let rate = p.sample_rate.max(1.0);
        let max_fc = rate * 0.44;
        // Cutoff shifts all three vowel formants up or down around 1 kHz centre.
        let shift = (p.cutoff_hz / 1_000.0).clamp(0.25, 4.0);
        let pos = p.morph.clamp(0.0, 1.0) * (VOWEL_FORMANTS.len() - 1) as f32;
        let idx = (pos as usize).min(VOWEL_FORMANTS.len() - 2);
        let frac = pos - idx as f32;
        // Higher resonance narrows formant Q for stronger talking vocal character.
        let q = 3.5 + 10.0 * p.resonance.clamp(0.0, 1.0);
        let k = 1.0 / q;

        let weights = [1.0f32, 0.75, 0.5];
        let mut sum = 0.0f32;
        for (band, &w) in weights.iter().enumerate() {
            let f_a = VOWEL_FORMANTS[idx][band];
            let f_b = VOWEL_FORMANTS[idx + 1][band];
            let fc = clamp_cutoff((f_a + (f_b - f_a) * frac) * shift, 40.0, max_fc);
            let g = (PI * fc / rate).tan();
            let (_, bp, _) = self.svf[band].step(input, g, k);
            sum += bp * w;
        }
        // Keep gain roughly unity across vowel positions.
        (sum * 1.15).tanh()
    }

    #[inline]
    fn process_comb(&mut self, input: f32, p: MultiFilterParams) -> f32 {
        let rate = p.sample_rate.max(1.0);
        let fc = clamp_cutoff(p.cutoff_hz, 25.0, rate * 0.45);
        let delay_samples = (rate / fc).clamp(2.0, (COMB_LEN - 3) as f32);

        let read_pos = self.comb_write as f32 - delay_samples;
        let wrapped = if read_pos < 0.0 {
            read_pos + COMB_LEN as f32
        } else {
            read_pos
        };
        let i0 = (wrapped as usize) & COMB_MASK;
        let i1 = (i0 + 1) & COMB_MASK;
        let frac = wrapped - wrapped.floor();
        let delayed = self.comb_buf[i0] + (self.comb_buf[i1] - self.comb_buf[i0]) * frac;

        // Morph: 0..0.5 is positive comb with increasing HF damping; 0.5..1.0 flips polarity (-comb).
        let m = p.morph.clamp(0.0, 1.0);
        let sign = if m >= 0.5 { -1.0 } else { 1.0 };
        let damp = if m < 0.5 { m * 1.4 } else { (m - 0.5) * 1.4 }.clamp(0.0, 0.85);
        self.comb_damp = settle(delayed * (1.0 - damp) + self.comb_damp * damp);

        let fb = p.resonance.clamp(0.0, 1.0) * 0.94 * sign;
        let out = (input + self.comb_damp * fb).tanh();
        self.comb_buf[self.comb_write] = settle(out);
        self.comb_write = (self.comb_write + 1) & COMB_MASK;
        out
    }

    #[inline]
    fn process_phaser(&mut self, input: f32, p: MultiFilterParams) -> f32 {
        let rate = p.sample_rate.max(1.0);
        let base_fc = clamp_cutoff(p.cutoff_hz, 40.0, rate * 0.42);
        let spread = 1.0 + 1.5 * p.morph.clamp(0.0, 1.0);
        let fb = p.resonance.clamp(0.0, 1.0) * 0.85;

        let mut x = (input + self.phaser_fb * fb).tanh();
        for (stage, state) in self.allpass.iter_mut().enumerate() {
            let fc = clamp_cutoff(
                base_fc * spread.powf((stage as f32 - 2.5) * 0.35),
                30.0,
                rate * 0.44,
            );
            let t = (PI * fc / rate).tan();
            let a = (t - 1.0) / (t + 1.0);
            let y = -a * x + *state;
            *state = settle(x + a * y);
            x = y;
        }
        self.phaser_fb = settle(x);
        // Mixing the all-pass cascade with the dry signal carves the moving phase notches.
        0.5 * (input + x)
    }
}

#[inline]
fn blend_svf(lp: f32, bp: f32, hp: f32, morph: f32, notch: bool) -> f32 {
    let m = morph.clamp(0.0, 1.0);
    let mid = if notch { lp + hp } else { bp };
    if m <= 0.5 {
        let t = m * 2.0;
        lp * (1.0 - t) + mid * t
    } else {
        let t = (m - 0.5) * 2.0;
        mid * (1.0 - t) + hp * t
    }
}

#[inline]
fn clamp_cutoff(fc: f32, min_hz: f32, max_hz: f32) -> f32 {
    let hi = max_hz.max(1.0e-3);
    let lo = min_hz.min(hi);
    if fc.is_finite() { fc.clamp(lo, hi) } else { lo }
}

#[inline]
fn settle(value: f32) -> f32 {
    if value.is_finite() && value.abs() >= 1.0e-30 {
        value
    } else {
        0.0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SR: f32 = 48_000.0;

    fn sine_rms(model: FilterModel, cutoff_hz: f32, tone_hz: f32, morph: f32) -> f32 {
        let mut f = MultiFilter::new();
        let params = MultiFilterParams {
            model,
            cutoff_hz,
            resonance: 0.35,
            morph,
            four_pole: true,
            drive: 0.15,
            mix: 1.0,
            sample_rate: SR,
        };
        let mut energy = 0.0f32;
        let total = 4_800;
        let skip = 2_400;
        for i in 0..total {
            let x = (std::f32::consts::TAU * tone_hz * i as f32 / SR).sin() * 0.5;
            let y = f.process(x, params);
            assert!(y.is_finite(), "model {model:?} produced non-finite output");
            if i >= skip {
                energy += y * y;
            }
        }
        (energy / (total - skip) as f32).sqrt()
    }

    #[test]
    fn all_eight_filter_models_are_stable_and_musically_selective() {
        for model in FilterModel::ALL {
            for morph in [0.0f32, 0.5, 1.0] {
                let rms = sine_rms(model, 800.0, 440.0, morph);
                assert!(
                    rms.is_finite() && rms < 4.0,
                    "{model:?} morph {morph}: rms {rms}"
                );
            }
        }
        // Ladder lowpass passes 150 Hz strongly and attenuates 8 kHz heavily.
        let low = sine_rms(FilterModel::Ladder, 700.0, 150.0, 0.0);
        let high = sine_rms(FilterModel::Ladder, 700.0, 8_000.0, 0.0);
        assert!(low > high * 10.0, "ladder low={low} high={high}");

        // Analog SVF highpass (morph=1.0) passes 8 kHz and rejects 120 Hz.
        let hp_low = sine_rms(FilterModel::AnalogSvf, 2_000.0, 120.0, 1.0);
        let hp_high = sine_rms(FilterModel::AnalogSvf, 2_000.0, 8_000.0, 1.0);
        assert!(
            hp_high > hp_low * 10.0,
            "svf hp low={hp_low} high={hp_high}"
        );

        // Comb filter resonates strongly at its fundamental pitch frequency.
        let comb_hit = sine_rms(FilterModel::Comb, 440.0, 440.0, 0.0);
        let comb_notch = sine_rms(FilterModel::Comb, 440.0, 660.0, 0.0);
        assert!(
            comb_hit > comb_notch * 1.5,
            "comb hit={comb_hit} notch={comb_notch}"
        );
    }
}
