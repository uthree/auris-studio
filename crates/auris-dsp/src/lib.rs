//! Audio effects and DSP primitives for Auris Studio.
//!
//! The crate is split in two halves:
//!
//! * **Primitives** — [`adsr`], [`biquad`], [`delay_line`], [`envelope`] and [`smooth`] are plain
//!   DSP building blocks with no plugin machinery attached. Instruments in `auris-synth` and
//!   `auris-sampler` use them too.
//! * **Effects** — one type per [`auris_core::plugin::Effect`] implementation, all bundled by
//!   [`DspPack`] so an application installs the whole set with
//!   `registry.install::<DspPack>()`.
//!
//! # Realtime contract
//!
//! Every `process` method here is allocation-free, lock-free and panic-free: all buffers are
//! sized in `prepare`, and every slice index is derived from `min`-clamped lengths.

#![warn(missing_docs)]

mod bank;
mod telemetry;

/// Divisor for parameters stored in milliseconds.
///
/// Dividing by 1000 rather than multiplying by `1.0e-3` matters: `1.0e-3` is not exactly
/// representable in `f32`, so `10 ms * 48000 * 1.0e-3` lands on 480.000023 samples instead of
/// 480, and a delay set to a whole number of samples would then interpolate between two taps.
pub(crate) const MILLISECONDS_PER_SECOND: f32 = 1_000.0;

/// State below this magnitude is flushed to zero by [`settled`].
///
/// Well above the largest subnormal `f32` (about 1.2e-38) and far below anything audible, so a
/// decaying filter tail cannot drag the audio thread into microcoded denormal arithmetic.
pub(crate) const DENORMAL_FLOOR: f32 = 1.0e-30;

/// A recirculating state variable, settled: denormals flushed to zero, and NaN or infinity
/// replaced by it.
///
/// Every feedback loop in the crate passes its state through this. The denormal half is about
/// speed — see [`DENORMAL_FLOOR`]. The non-finite half is about recovery: arithmetic never
/// clears a NaN (`0.0 * NaN` is still `NaN`, and a NaN fails every comparison a plain flush
/// could ask), so one non-finite sample from a broken import or a misbehaving plugin would
/// otherwise latch the loop silent until `reset` — long after the audio itself recovered, with
/// nothing on screen to say why. Zeroed, the loop heals itself within one pass: the same answer
/// [`EnvelopeFollower::process`] and [`DelayLine::read`] give a non-finite value.
#[inline]
pub(crate) fn settled(value: f32) -> f32 {
    if value.is_finite() && value.abs() >= DENORMAL_FLOOR {
        value
    } else {
        0.0
    }
}

pub mod adsr;
pub mod band_energy;
pub mod biquad;
pub mod chorus;
pub mod compressor;
pub mod delay;
pub mod delay_line;
pub mod dimension;
pub mod distortion;
pub mod drum_analysis;
pub mod envelope;
pub mod envelope_measure;
pub mod eq;
pub mod filter;
pub mod flanger;
pub mod gain;
pub mod gate;
pub mod granular;
pub mod guitar_amp;
pub mod limiter;
pub mod loudness;
pub mod mel;
pub mod modulation;
pub mod multiband;
pub mod pack;
pub mod phaser;
pub mod pitch_shift;
pub mod reference_features;
pub mod reverb;
pub mod ring_mod;
pub mod smooth;
pub mod spatial;
pub mod spectrogram;
pub mod spectrum;
pub mod stretch;
pub mod timbre;
pub mod trance_gate;
pub mod transient;
pub mod true_peak;

pub use adsr::{Adsr, EnvelopeStage};
pub use biquad::{Biquad, BiquadCoefficients};
pub use chorus::{Chorus, chorus_cycle, chorus_detune_cents};
pub use compressor::{Compressor, compressor_curve_db};
pub use delay::{Delay, delay_time_ms, echo_taps};
pub use delay_line::DelayLine;
pub use dimension::HyperDimension;
pub use distortion::{Distortion, DistortionMode, distortion_curve};
pub use envelope::{EnvelopeFollower, EnvelopeMode};
pub use envelope_measure::{EnvelopeProbe, MeasuredEnvelope};
pub use eq::{
    BAND_COUNT as EQ_BAND_COUNT, EqBandKind, EqBandLayout, EqBandSetting, Equalizer,
    ID as EQUALIZER_ID, LAYOUT as EQ_LAYOUT, response_db as eq_response_db,
};
pub use filter::{Filter, filter_response_db};
pub use flanger::Flanger;
pub use gain::{GainPan, stereo_matrix};
pub use gate::{Gate, gate_curve_db};
pub use granular::{GranularCloud, GranularMode, grain_pitches, grain_rate};
pub use guitar_amp::{GuitarAmp, guitar_amp_curve, guitar_amp_response_db};
pub use limiter::{Limiter, limiter_curve_db};
pub use loudness::{LoudnessMeter, integrated_lufs, k_weighting, loudness_quantile};
pub use multiband::MultibandCompressor;
pub use pack::DspPack;
pub use phaser::Phaser;
pub use pitch_shift::{PitchShifter, pitch_shift_fade};
pub use reverb::{Reverb, reverb_combs_ms, reverb_decay};
pub use ring_mod::{RingModulator, ring_mod_cycle, ring_mod_sidebands};
pub use smooth::{DcBlocker, SmoothedValue, one_pole_coefficient};
pub use spatial::{
    Spatial, SphericalDirection, air_absorption_cutoff_hz, cartesian_to_spherical,
    distance_attenuation,
};
pub use spectrogram::Spectrogram;
pub use spectrum::{
    SILENCE_DB, SpectrumAnalyzer, bands_from_bins, bands_from_bins_interpolated, chroma_from_bins,
};
pub use telemetry::{TelemetryCurve, TelemetryResponse};
pub use trance_gate::{GatePattern, TranceGate, trance_gate_cycle};
pub use transient::TransientShaper;

#[cfg(test)]
mod performance_tests;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn settled_flushes_denormals_at_the_documented_floor() {
        assert_eq!(settled(1.0e-32), 0.0);
        assert_eq!(settled(-1.0e-32), 0.0);
        assert_eq!(settled(DENORMAL_FLOOR), DENORMAL_FLOOR);
        assert_eq!(settled(1.0e-25), 1.0e-25);
        assert_eq!(settled(f32::NAN), 0.0);
        assert_eq!(settled(f32::INFINITY), 0.0);
    }
}
