//! `auris.fx.filter` — one resonant filter with a sweepable cutoff, for automation.
//!
//! The equaliser shapes a tone; this is the filter a sound designer *moves*: a low-pass opening
//! over a riser, a band-pass swept through a whoosh, a high-pass thinning a radio voice. So it is
//! one filter with a cutoff that glides rather than steps, because an automated cutoff jumping
//! between block boundaries is a zipper. The glide runs per sample and the coefficients follow it
//! every [`COEFFICIENT_INTERVAL`] samples of a running clock, so the result does not depend on
//! how the host divides the stream into blocks.

use std::borrow::Cow;

use auris_core::AudioBuffer;
use auris_core::param::{ParamDescriptor, ParamId, db_to_gain};
use auris_core::plugin::{
    Effect, Parameterized, PluginCategory, PluginDescriptor, PrepareContext, ProcessContext,
};

use crate::bank::ParamBank;
use crate::biquad::{Biquad, BiquadCoefficients};
use crate::smooth::SmoothedValue;

const P_MODE: u32 = 0;
const P_CUTOFF: u32 = 1;
const P_RESONANCE: u32 = 2;
const P_OUTPUT_DB: u32 = 3;

static MODE_CHOICES: [Cow<'static, str>; 4] = [
    Cow::Borrowed("Low-pass"),
    Cow::Borrowed("High-pass"),
    Cow::Borrowed("Band-pass"),
    Cow::Borrowed("Notch"),
];

/// How long the cutoff takes to glide to a new value, in seconds.
const CUTOFF_SMOOTHING_SECONDS: f32 = 0.010;

/// Samples between coefficient updates while the cutoff glides.
///
/// Sixteen samples is a third of a millisecond at 48 kHz, well under anything an ear hears as a
/// step, and keeps the trigonometry of a coefficient update off most samples.
pub const COEFFICIENT_INTERVAL: u64 = 16;

/// A resonant low-pass, high-pass, band-pass or notch filter.
pub struct Filter {
    params: ParamBank,
    sample_rate: f32,
    /// Base-2 logarithm of the cutoff, so a glide moves at an even musical rate.
    log_cutoff: SmoothedValue,
    output: SmoothedValue,
    filters: Vec<Biquad>,
    clock: u64,
}

impl Default for Filter {
    fn default() -> Self {
        Self::new()
    }
}

impl Filter {
    /// A new filter at its default settings: a gentle low-pass at 2 kHz.
    pub fn new() -> Self {
        let descriptors = vec![
            ParamDescriptor::new(P_MODE, "mode", "Mode", 0.0, 3.0, 0.0)
                .with_choices(&MODE_CHOICES)
                .with_description("Filter response type: Low-Pass, High-Pass, Band-Pass, or Notch."),
            ParamDescriptor::hertz(P_CUTOFF, "cutoff", "Cutoff", 20.0, 20_000.0, 2_000.0)
                .with_description("Filter cutoff or centre frequency in Hz; smoothed for clean automation sweeps."),
            ParamDescriptor::new(P_RESONANCE, "resonance", "Resonance", 0.5, 12.0, 0.707)
                .with_description("Emphasis peak around the cutoff frequency; 0.707 is flat Butterworth response."),
            ParamDescriptor::decibels(P_OUTPUT_DB, "output_db", "Output", -24.0, 12.0, 0.0)
                .with_description("Post-filter output gain in dB."),
        ];
        let sample_rate = 48_000.0;
        let mut filter = Self {
            params: ParamBank::new(descriptors),
            sample_rate,
            log_cutoff: SmoothedValue::new(11.0, CUTOFF_SMOOTHING_SECONDS, sample_rate),
            output: SmoothedValue::new(1.0, CUTOFF_SMOOTHING_SECONDS, sample_rate),
            filters: Vec::new(),
            clock: 0,
        };
        filter.snap_to_params();
        filter
    }

    fn snap_to_params(&mut self) {
        self.log_cutoff.snap_to(self.params.at(P_CUTOFF).log2());
        self.output.snap_to(db_to_gain(self.params.at(P_OUTPUT_DB)));
        let coefficients = self.coefficients(self.log_cutoff.current());
        for filter in &mut self.filters {
            filter.set_coefficients(coefficients);
        }
    }

    fn coefficients(&self, log_cutoff: f32) -> BiquadCoefficients {
        let rate = f64::from(self.sample_rate);
        // Kept clear of Nyquist, where the bilinear transform's warping makes the filter unstable.
        let cutoff = log_cutoff.exp2().clamp(10.0, self.sample_rate * 0.45);
        let q = self.params.at(P_RESONANCE);
        match self.params.at(P_MODE).round() as u32 {
            1 => BiquadCoefficients::highpass(rate, cutoff, q),
            2 => BiquadCoefficients::bandpass(rate, cutoff, q),
            3 => BiquadCoefficients::notch(rate, cutoff, q),
            _ => BiquadCoefficients::lowpass(rate, cutoff, q),
        }
    }
}

impl Parameterized for Filter {
    fn parameters(&self) -> &[ParamDescriptor] {
        self.params.descriptors()
    }

    fn param(&self, id: ParamId) -> f32 {
        self.params.get(id)
    }

    fn set_param(&mut self, id: ParamId, value: f32) {
        self.params.set(id, value);
    }
}

impl Effect for Filter {
    fn descriptor(&self) -> PluginDescriptor {
        PluginDescriptor::effect(
            "auris.fx.filter",
            "Filter",
            "A resonant low-pass, high-pass, band-pass or notch filter with a gliding cutoff",
            PluginCategory::Equalizer,
        )
    }

    fn prepare(&mut self, ctx: &PrepareContext) {
        self.sample_rate = ctx.sample_rate as f32;
        self.log_cutoff
            .set_time(CUTOFF_SMOOTHING_SECONDS, self.sample_rate);
        self.output
            .set_time(CUTOFF_SMOOTHING_SECONDS, self.sample_rate);
        self.filters.clear();
        self.filters.resize_with(ctx.channel_count.max(1), || {
            Biquad::new(BiquadCoefficients::identity())
        });
        self.clock = 0;
        self.snap_to_params();
    }

    fn reset(&mut self) {
        for filter in &mut self.filters {
            filter.reset();
        }
        self.clock = 0;
        self.snap_to_params();
    }

    fn process(&mut self, buffer: &mut AudioBuffer, _ctx: &ProcessContext) {
        let frames = buffer.frame_count();
        let channels = buffer.channel_count().min(self.filters.len());
        self.log_cutoff.set_target(self.params.at(P_CUTOFF).log2());
        self.output
            .set_target(db_to_gain(self.params.at(P_OUTPUT_DB)));
        // Mode and resonance are not smoothed: they reach the coefficients at the next update,
        // at most a third of a millisecond away, wherever the block happens to start.
        for frame in 0..frames {
            let log_cutoff = self.log_cutoff.next_value();
            let output = self.output.next_value();
            if self.clock.is_multiple_of(COEFFICIENT_INTERVAL) {
                let coefficients = self.coefficients(log_cutoff);
                for filter in &mut self.filters {
                    filter.set_coefficients(coefficients);
                }
            }
            self.clock = self.clock.wrapping_add(1);
            for (channel, filter) in self.filters.iter_mut().enumerate().take(channels) {
                let sample = &mut buffer.channel_mut(channel)[frame];
                *sample = filter.process_sample(*sample) * output;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SR: f64 = 48_000.0;

    fn rms_after(filter: &mut Filter, hz: f32) -> f32 {
        filter.prepare(&PrepareContext::new(SR, 9_600, 1));
        let mut buffer = AudioBuffer::new(1, 9_600, SR);
        for (n, sample) in buffer.channel_mut(0).iter_mut().enumerate() {
            *sample = (std::f32::consts::TAU * hz * n as f32 / SR as f32).sin();
        }
        filter.process(
            &mut buffer,
            &ProcessContext::realtime(SR, 9_600, 0, 120.0, true),
        );
        let tail = &buffer.channel(0)[4_800..];
        (tail.iter().map(|s| s * s).sum::<f32>() / tail.len() as f32).sqrt()
    }

    #[test]
    fn a_low_pass_keeps_the_lows_and_cuts_the_highs() {
        let mut filter = Filter::new();
        filter.set_param_by_key("cutoff", 1_000.0);
        let low = rms_after(&mut filter, 100.0);
        let high = rms_after(&mut filter, 10_000.0);
        assert!(
            (low - std::f32::consts::FRAC_1_SQRT_2).abs() < 0.02,
            "{low}"
        );
        // Two poles: about 40 dB down a decade above the cutoff.
        assert!(high < 0.015, "{high}");
    }

    #[test]
    fn a_band_pass_peaks_at_its_cutoff() {
        let mut filter = Filter::new();
        filter.set_param_by_key("mode", 2.0);
        filter.set_param_by_key("cutoff", 2_000.0);
        filter.set_param_by_key("resonance", 4.0);
        let centre = rms_after(&mut filter, 2_000.0);
        let off = rms_after(&mut filter, 500.0);
        assert!(centre > 0.65, "{centre}");
        assert!(off < centre * 0.2, "{off}");
    }
}
