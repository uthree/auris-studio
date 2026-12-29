//! Vital-style real-time frequency-domain spectral warping for Prism oscillators.
//!
//! Because every factory wavetable already stores its normalised harmonic amplitudes per frame,
//! spectral morphing runs **without a forward FFT**: it interpolates the 256 partials directly,
//! applies the selected frequency-domain warp, zeroes every harmonic above Nyquist for automatic
//! alias-free band limiting, and synthesises one 512-point cycle via a pre-allocated inverse real
//! FFT (~3 µs per update, zero allocations on the audio thread).

use std::borrow::Cow;
use std::f32::consts::{PI, TAU};
use std::sync::Arc;

use realfft::num_complex::Complex32;
use realfft::{ComplexToReal, RealFftPlanner};

use super::tables::{FRAME_RMS, MAX_HARMONICS, WaveTable};

/// Samples in a dynamically synthesised spectral cycle (covers up to 255 harmonics cleanly).
pub const SPEC_SIZE: usize = 512;

/// Vital-inspired frequency-domain spectral warp modes (runs concurrently with time-domain warp).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum SpectralWarpMode {
    /// No spectral warping (reads the standard 2048-point mipmapped wavetable directly).
    #[default]
    Off,
    /// Scales harmonic spacing upward or downward while keeping the fundamental anchored.
    HarmonicStretch,
    /// Shifts the spectral envelope (formants) up or down without moving the pitch.
    FormantShift,
    /// Blurs harmonic energy across neighbouring partials for lush, shimmering textures.
    Smear,
    /// Zero-phase brickwall spectral low-pass trimming upper harmonics cleanly.
    SpectralLowPass,
    /// Zero-phase spectral high-pass hollowing out lower harmonics above the fundamental.
    SpectralHighPass,
    /// Frequency-domain comb notches with zero phase smearing.
    SpectralComb,
    /// Shepard-tone cyclical octave harmonic weighting for endless rising/falling illusions.
    Shepard,
}

impl SpectralWarpMode {
    /// All spectral warp modes in parameter order.
    pub const ALL: [Self; 8] = [
        Self::Off,
        Self::HarmonicStretch,
        Self::FormantShift,
        Self::Smear,
        Self::SpectralLowPass,
        Self::SpectralHighPass,
        Self::SpectralComb,
        Self::Shepard,
    ];

    /// Display labels in parameter order.
    pub const CHOICES: &'static [Cow<'static, str>] = &[
        Cow::Borrowed("Off"),
        Cow::Borrowed("Harmonic Stretch"),
        Cow::Borrowed("Formant Shift"),
        Cow::Borrowed("Smear"),
        Cow::Borrowed("Spectral LP"),
        Cow::Borrowed("Spectral HP"),
        Cow::Borrowed("Spectral Comb"),
        Cow::Borrowed("Shepard"),
    ];

    /// Parses a discrete parameter value.
    #[inline]
    pub fn from_param(value: f32) -> Self {
        let idx = (value.round().max(0.0) as usize).min(Self::ALL.len() - 1);
        Self::ALL[idx]
    }
}

/// Pre-allocated inverse FFT workspace producing band-limited [`SPEC_SIZE`]-point cycles with
/// zero heap allocations on the audio callback thread.
pub struct SpectralSynth {
    ifft: Arc<dyn ComplexToReal<f32>>,
    base: [f32; MAX_HARMONICS],
    warped: [f32; MAX_HARMONICS],
    spectrum: Vec<Complex32>,
    scratch: Vec<Complex32>,
    time: Vec<f32>,
}

impl Clone for SpectralSynth {
    fn clone(&self) -> Self {
        Self::new()
    }
}

impl Default for SpectralSynth {
    fn default() -> Self {
        Self::new()
    }
}

impl SpectralSynth {
    /// Allocates the IFFT plan and scratch buffers (call in `prepare` or `new`, never in `process`).
    pub fn new() -> Self {
        let mut planner = RealFftPlanner::<f32>::new();
        let ifft = planner.plan_fft_inverse(SPEC_SIZE);
        let spectrum = ifft.make_input_vec();
        let scratch = ifft.make_scratch_vec();
        let time = ifft.make_output_vec();
        Self {
            ifft,
            base: [0.0; MAX_HARMONICS],
            warped: [0.0; MAX_HARMONICS],
            spectrum,
            scratch,
            time,
        }
    }

    /// Synthesises one spectrally warped, Nyquist-band-limited cycle into `out`.
    ///
    /// `reach` is the effective fundamental frequency divided by Nyquist (`0..1`).
    pub fn render_cycle(
        &mut self,
        table: &WaveTable,
        position: f32,
        mode: SpectralWarpMode,
        amount: f32,
        reach: f32,
        out: &mut [f32; SPEC_SIZE + 1],
    ) {
        table.sample_partials(position, &mut self.base);
        apply_spectral_warp(&self.base, &mut self.warped, mode, amount.clamp(0.0, 1.0));

        // Band-limit automatically by zeroing harmonics that would land at or above Nyquist.
        let max_bin = ((1.0 / reach.max(1e-5)).floor() as usize).min(SPEC_SIZE / 2 - 1);
        let mut power = 0.0f32;
        for &amp in self.warped.iter().take(max_bin) {
            power += amp * amp * 0.5;
        }
        let gain = if power > 1e-10 {
            FRAME_RMS / power.sqrt()
        } else {
            0.0
        };

        self.spectrum.fill(Complex32::new(0.0, 0.0));
        let scale = -0.5 * gain;
        for (index, &amp) in self.warped.iter().take(max_bin).enumerate() {
            if amp != 0.0 {
                self.spectrum[index + 1].im = amp * scale;
            }
        }

        let _ =
            self.ifft
                .process_with_scratch(&mut self.spectrum, &mut self.time, &mut self.scratch);
        out[..SPEC_SIZE].copy_from_slice(&self.time[..SPEC_SIZE]);
        out[SPEC_SIZE] = out[0];
    }
}

/// Reads a dynamically synthesised [`SPEC_SIZE`]-point cycle at wrapped phase `phase`.
#[inline]
pub fn read_spectral_cycle(cycle: &[f32; SPEC_SIZE + 1], phase: f32) -> f32 {
    let wrapped = phase - phase.floor();
    let place = wrapped * SPEC_SIZE as f32;
    let idx = (place as usize) & (SPEC_SIZE - 1);
    let frac = place - place.floor();
    let a = cycle[idx];
    let b = cycle[idx + 1];
    a + (b - a) * frac
}

/// Transforms harmonic amplitudes `src` (`1..=MAX_HARMONICS`) into `dst` under `mode` and `amount`.
pub fn apply_spectral_warp(
    src: &[f32; MAX_HARMONICS],
    dst: &mut [f32; MAX_HARMONICS],
    mode: SpectralWarpMode,
    amount: f32,
) {
    let a = amount.clamp(0.0, 1.0);
    if mode == SpectralWarpMode::Off || a <= 1e-5 {
        dst.copy_from_slice(src);
        return;
    }
    dst.fill(0.0);

    match mode {
        SpectralWarpMode::Off => dst.copy_from_slice(src),
        SpectralWarpMode::HarmonicStretch => {
            // 0.5 = neutral; <0.5 compresses harmonics inward, >0.5 stretches them outward.
            let ratio = ((a - 0.5) * 2.4).exp2();
            dst[0] = src[0];
            for (i, slot) in dst.iter_mut().enumerate().skip(1) {
                let target_pos = i as f32 / ratio;
                *slot = sample_harmonic(src, target_pos);
            }
        }
        SpectralWarpMode::FormantShift => {
            // Shifts the spectral envelope across harmonics by ±2 octaves while preserving harmonic 1.
            let shift = ((a - 0.5) * 4.0).exp2();
            for (i, slot) in dst.iter_mut().enumerate() {
                let h = (i + 1) as f32;
                let source_pos = (h / shift) - 1.0;
                *slot = sample_harmonic(src, source_pos);
            }
        }
        SpectralWarpMode::Smear => {
            // Spreads each partial across neighbouring bins with a radius growing up to 12 bins.
            let radius = (1.0 + 11.0 * a).round() as usize;
            let norm = 1.0 / (2 * radius + 1) as f32;
            for i in 0..MAX_HARMONICS {
                let lo = i.saturating_sub(radius);
                let hi = (i + radius).min(MAX_HARMONICS - 1);
                let mut sum = 0.0f32;
                for &v in &src[lo..=hi] {
                    sum += v;
                }
                dst[i] = src[i] * (1.0 - a) + (sum * norm) * a;
            }
        }
        SpectralWarpMode::SpectralLowPass => {
            // Exponentially sweeps cutoff harmonic from 256 down to 1.
            let cutoff = (MAX_HARMONICS as f32) * (1.0 / MAX_HARMONICS as f32).powf(a);
            let knee = (cutoff * 0.25).max(1.0);
            for i in 0..MAX_HARMONICS {
                let h = (i + 1) as f32;
                let gain = if h <= cutoff {
                    1.0
                } else {
                    (1.0 - (h - cutoff) / knee).clamp(0.0, 1.0)
                };
                dst[i] = src[i] * gain;
            }
        }
        SpectralWarpMode::SpectralHighPass => {
            // Sweeps high-pass harmonic from 1 up to 64, gently keeping fundamental presence at low amounts.
            let cutoff = 1.0 + 63.0 * a * a;
            let knee = (cutoff * 0.25).max(1.0);
            for i in 0..MAX_HARMONICS {
                let h = (i + 1) as f32;
                let gain = if h >= cutoff {
                    1.0
                } else {
                    (1.0 - (cutoff - h) / knee).clamp(0.0, 1.0)
                };
                dst[i] = src[i] * gain;
            }
        }
        SpectralWarpMode::SpectralComb => {
            // Periodic spectral comb teeth whose spacing tightens with amount.
            let freq = 0.06 + 0.44 * a;
            for i in 0..MAX_HARMONICS {
                let h = (i + 1) as f32;
                let tooth = (PI * h * freq).sin().powi(2);
                dst[i] = src[i] * (1.0 - a + a * tooth);
            }
        }
        SpectralWarpMode::Shepard => {
            // Cyclical octave weighting shifting across log2(harmonic) as amount sweeps 0..1.
            for i in 0..MAX_HARMONICS {
                let h = (i + 1) as f32;
                let oct = h.log2();
                let bell = 0.5 - 0.5 * (TAU * (oct * 0.5 - a)).cos();
                let window = (-(oct - 3.5).powi(2) / 6.0).exp();
                dst[i] = src[i] * (0.15 + 0.85 * bell * (0.4 + 0.6 * window));
            }
        }
    }
}

#[inline]
fn sample_harmonic(src: &[f32; MAX_HARMONICS], pos: f32) -> f32 {
    if pos < 0.0 || pos >= (MAX_HARMONICS - 1) as f32 {
        return 0.0;
    }
    let idx = pos as usize;
    let frac = pos - idx as f32;
    src[idx] + (src[idx + 1] - src[idx]) * frac
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::prism::tables::FactoryTables;

    #[test]
    fn every_spectral_warp_mode_synthesises_normalised_band_limited_cycles() {
        let table = FactoryTables::shared().get(0); // Basic Shapes
        let mut synth = SpectralSynth::new();
        let mut cycle = [0.0f32; SPEC_SIZE + 1];

        for mode in SpectralWarpMode::ALL {
            for amount in [0.0f32, 0.35, 0.75, 1.0] {
                synth.render_cycle(table, 0.45, mode, amount, 0.02, &mut cycle);
                assert!(cycle.iter().all(|s| s.is_finite()), "{mode:?} {amount}");
                assert!((cycle[0] - cycle[SPEC_SIZE]).abs() < 1e-6);
                let rms = (cycle[..SPEC_SIZE].iter().map(|s| s * s).sum::<f32>()
                    / SPEC_SIZE as f32)
                    .sqrt();
                if mode != SpectralWarpMode::SpectralHighPass || amount < 0.99 {
                    assert!(
                        (rms - FRAME_RMS).abs() < 0.08,
                        "{mode:?} {amount}: rms {rms} drifted from {FRAME_RMS}"
                    );
                }
            }
        }
    }

    #[test]
    fn spectral_low_pass_reduces_high_harmonic_energy() {
        let table = FactoryTables::shared().get(0);
        let mut base = [0.0f32; MAX_HARMONICS];
        table.sample_partials(0.5, &mut base); // Sawtooth-like
        let mut filtered = [0.0f32; MAX_HARMONICS];
        apply_spectral_warp(
            &base,
            &mut filtered,
            SpectralWarpMode::SpectralLowPass,
            0.75,
        );
        let hi_before: f32 = base[32..].iter().map(|x| x * x).sum();
        let hi_after: f32 = filtered[32..].iter().map(|x| x * x).sum();
        assert!(hi_before > 0.001);
        assert!(
            hi_after < hi_before * 0.01,
            "before={hi_before} after={hi_after}"
        );
    }
}
