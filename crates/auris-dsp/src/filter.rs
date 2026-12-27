//! `auris.fx.filter` — one resonant filter with a sweepable cutoff, for automation.
//!
//! The equaliser shapes a tone; this is the filter a sound designer *moves*: a low-pass opening
//! over a riser, a band-pass swept through a whoosh, a high-pass thinning a radio voice. So it is
//! one filter with a cutoff that glides rather than steps, because an automated cutoff jumping
//! between block boundaries is a zipper. The glide runs per sample and the coefficients follow it
//! every [`COEFFICIENT_INTERVAL`] samples of a running clock, so the result does not depend on
//! how the host divides the stream into blocks.
//!
//! Watched, it publishes [`ResonanceKind::Filter`]: the curve is [`filter_response_db`] with the
//! cutoff where it has glided to, and the trace a history of the cutoff and of what it is on its
//! way to, both in hertz. The values are those two now, the resonance, the mode, and the output
//! in decibels.

use std::borrow::Cow;
use std::sync::Arc;

use auris_core::AudioBuffer;
use auris_core::param::{ParamDescriptor, ParamId, db_to_gain, gain_to_db};
use auris_core::plugin::{
    Effect, Parameterized, PluginCategory, PluginDescriptor, PrepareContext, ProcessContext,
};
use auris_core::resonance::{RESONANCE_CURVE, ResonanceKind, ResonanceMonitor};

use crate::bank::ParamBank;
use crate::biquad::{Biquad, BiquadCoefficients};
use crate::smooth::SmoothedValue;
use crate::telemetry::{Telemetry, TelemetryCurve, curve};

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

/// Lowest and highest frequency [`filter_response_db`] answers for, which is as far as the
/// cutoff goes.
const RESPONSE_HZ: [f32; 2] = [20.0, 20_000.0];

/// What the filter lets through at every frequency, as `[hertz, decibels]`, with the parameters
/// as the effect has them.
pub fn filter_response_db(
    mode: f32,
    cutoff_hz: f32,
    resonance: f32,
    output_db: f32,
    sample_rate: f64,
) -> TelemetryCurve {
    let filter = coefficients(mode, cutoff_hz, resonance, sample_rate as f32);
    let [low, high] = RESPONSE_HZ;
    let at = |hz: f32| [hz, filter.magnitude_db(hz, sample_rate) + output_db];
    let mut points = curve(|along| at(low * (high / low).powf(along)));
    // The nearest point is moved onto the cutoff, or a sharp peak would be taller and shorter by
    // turns as it slid between two of them.
    let along = (cutoff_hz / low).ln() / (high / low).ln();
    let nearest = (along * (RESONANCE_CURVE - 1) as f32).round() as usize;
    if let Some(point) = points.get_mut(nearest) {
        *point = at(cutoff_hz);
    }
    points
}

fn coefficients(mode: f32, cutoff_hz: f32, q: f32, sample_rate: f32) -> BiquadCoefficients {
    let rate = f64::from(sample_rate);
    // Kept clear of Nyquist, where the bilinear transform's warping makes the filter unstable.
    let cutoff = cutoff_hz.clamp(10.0, sample_rate * 0.45);
    match mode.round() as u32 {
        1 => BiquadCoefficients::highpass(rate, cutoff, q),
        2 => BiquadCoefficients::bandpass(rate, cutoff, q),
        3 => BiquadCoefficients::notch(rate, cutoff, q),
        _ => BiquadCoefficients::lowpass(rate, cutoff, q),
    }
}

/// A resonant low-pass, high-pass, band-pass or notch filter.
pub struct Filter {
    params: ParamBank,
    sample_rate: f32,
    /// Base-2 logarithm of the cutoff, so a glide moves at an even musical rate.
    log_cutoff: SmoothedValue,
    output: SmoothedValue,
    filters: Vec<Biquad>,
    clock: u64,
    telemetry: Telemetry,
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
            telemetry: Telemetry::with_history(ResonanceKind::Filter, [0.0; 4]),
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
        coefficients(
            self.params.at(P_MODE),
            log_cutoff.exp2(),
            self.params.at(P_RESONANCE),
            self.sample_rate,
        )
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
        self.telemetry.prepare(self.sample_rate);
        self.snap_to_params();
    }

    fn reset(&mut self) {
        for filter in &mut self.filters {
            filter.reset();
        }
        self.clock = 0;
        self.telemetry.reset();
        self.snap_to_params();
    }

    fn process(&mut self, buffer: &mut AudioBuffer, _ctx: &ProcessContext) {
        let view = self.telemetry.open(buffer);
        let watching = self.telemetry.watching();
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
            if watching {
                self.telemetry
                    .record([log_cutoff, self.log_cutoff.target(), 0.0, 0.0]);
            }
        }

        let [cutoff, target] = [self.log_cutoff.current(), self.log_cutoff.target()].map(f32::exp2);
        let output_db = gain_to_db(self.output.current());
        let (mode, resonance) = (self.params.at(P_MODE), self.params.at(P_RESONANCE));
        let rate = f64::from(self.sample_rate);
        self.telemetry.close(buffer, view, |frame, history| {
            frame.curve = filter_response_db(mode, cutoff, resonance, output_db, rate);
            frame.curve_len = RESONANCE_CURVE;
            frame.trace_len = history.write([0, 1], &mut frame.trace);
            for point in &mut frame.trace[..frame.trace_len] {
                *point = point.map(f32::exp2);
            }
            frame.values[..5].copy_from_slice(&[cutoff, target, resonance, mode, output_db]);
        });
    }

    fn resonance_monitor(&self) -> Option<Arc<ResonanceMonitor>> {
        Some(self.telemetry.monitor())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::telemetry::watch;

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

    #[test]
    fn the_curve_is_what_a_sine_gets() {
        for mode in 0..MODE_CHOICES.len() {
            let points = filter_response_db(mode as f32, 1_000.0, 2.0, -3.0, SR);
            let mut filter = Filter::new();
            filter.set_param_by_key("mode", mode as f32);
            filter.set_param_by_key("cutoff", 1_000.0);
            filter.set_param_by_key("resonance", 2.0);
            filter.set_param_by_key("output_db", -3.0);
            for [hz, expected] in points.into_iter().skip(33).step_by(11) {
                let heard = gain_to_db(rms_after(&mut filter, hz) * std::f32::consts::SQRT_2);
                assert!(
                    (heard - expected).abs() < 0.3 || (heard < -40.0 && expected < -40.0),
                    "mode {mode}: {hz} Hz came out at {heard} dB, not {expected} dB"
                );
            }
            assert!(points.iter().any(|[hz, _]| *hz == 1_000.0));
            assert!(points.windows(2).all(|pair| pair[0][0] < pair[1][0]));
        }
        // A cutoff at either end, and past what the rate can hold, is still a curve.
        for cutoff in [20.0, 20_000.0] {
            let points = filter_response_db(0.0, cutoff, 12.0, 0.0, 22_050.0);
            assert!(points.iter().flatten().all(|value| value.is_finite()));
        }
    }

    #[test]
    fn the_history_follows_the_cutoff_to_where_it_is_going() {
        let mut filter = Filter::new();
        filter.set_param_by_key("cutoff", 400.0);
        filter.prepare(&PrepareContext::new(SR, 48_000, 1));
        let monitor = watch(&filter);
        let play = |filter: &mut Filter, frames| {
            let ctx = ProcessContext::realtime(SR, frames, 0, 120.0, true);
            filter.process(&mut AudioBuffer::new(1, frames, SR), &ctx);
            monitor.read().unwrap()
        };
        let frame = play(&mut filter, 48_000);
        let near = |value: f32, hz: f32| (value / hz - 1.0).abs() < 1.0e-3;
        assert!(near(frame.values[0], 400.0) && near(frame.values[1], 400.0));

        // Two milliseconds after it is sent on its way, it is still on it.
        filter.set_param_by_key("cutoff", 4_000.0);
        filter.telemetry.reset();
        let frame = play(&mut filter, 96);
        let [cutoff, target, ..] = frame.values;
        assert!(near(target, 4_000.0));
        assert!(cutoff > 450.0 && cutoff < 1_500.0, "{cutoff} Hz");
        assert!(frame.curve.iter().any(|[hz, _]| near(*hz, cutoff)));

        let frame = play(&mut filter, 48_000);
        let rows = &frame.trace[..frame.trace_len];
        assert!(rows.windows(2).all(|pair| pair[1][0] >= pair[0][0] * 0.999));
        assert!(near(rows[rows.len() - 1][0], 4_000.0));
    }
}
