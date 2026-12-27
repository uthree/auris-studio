//! `auris.fx.ring_mod` — multiplies the signal by a sine, for metallic and robotic tones.
//!
//! A ring modulator replaces every partial `f` of its input with the pair `f ± carrier`, which is
//! why a voice through one turns into a robot and a bell into something inharmonic. The carrier
//! keeps its phase across blocks and glides between frequencies per sample, so the result is the
//! same however the host divides the stream.
//!
//! Watched, it publishes [`ResonanceKind::Carrier`]. The values are the carrier's frequency as it
//! glides and its phase from zero to one, what the signal is being multiplied by now, the mix,
//! and the frequency of the loudest partial coming in, or zero when nothing steady is.

use std::sync::Arc;

use auris_core::AudioBuffer;
use auris_core::param::{ParamDescriptor, ParamId};
use auris_core::plugin::{
    Effect, Parameterized, PluginCategory, PluginDescriptor, PrepareContext, ProcessContext,
};
use auris_core::resonance::{RESONANCE_CURVE, ResonanceKind, ResonanceMonitor};

use crate::bank::ParamBank;
use crate::smooth::SmoothedValue;
use crate::telemetry::{Telemetry, TelemetryCurve, curve};

const P_FREQUENCY: u32 = 0;
const P_MIX: u32 = 1;

/// How long a frequency or mix change takes to glide, in seconds.
const SMOOTHING_SECONDS: f32 = 0.020;

/// What the signal is multiplied by over one turn of the carrier, as `[turns, gain]`: a sine
/// when nothing of the dry signal is mixed in, and a steady one when nothing else is.
pub fn ring_mod_cycle(mix: f32) -> TelemetryCurve {
    curve(|along| {
        [
            along,
            multiplier(mix, (std::f32::consts::TAU * along).sin()),
        ]
    })
}

/// The two frequencies a ring modulator makes of one: the carrier less it and the carrier and it,
/// in hertz. A difference that comes out negative is heard as the same frequency above zero.
pub fn ring_mod_sidebands(carrier_hz: f32, partial_hz: f32) -> [f32; 2] {
    [(carrier_hz - partial_hz).abs(), carrier_hz + partial_hz]
}

#[inline]
fn multiplier(mix: f32, carrier: f32) -> f32 {
    1.0 - mix + mix * carrier
}

/// Periods [`Partial`] wants before it answers, and how long it waits for them, in seconds.
const PERIODS: u32 = 4;
const LONGEST_LOOK_SECONDS: f32 = 0.25;

/// How often a signal comes up through zero, which is the frequency of its loudest partial when
/// it has one that stands out.
///
/// Timed from the first crossing to the last rather than counted over a window, so a handful of
/// periods tells a low note as well as a high one.
#[derive(Clone, Copy, Default)]
struct Partial {
    /// A peak that falls away in some tens of milliseconds, for telling a wave from a ripple.
    peak: f32,
    /// Whether the signal has been well below zero since it last came up through it.
    below: bool,
    /// Samples looked at, and where in them the first and the latest crossing were.
    looked: u32,
    first: u32,
    latest: u32,
    crossings: u32,
    hz: f32,
}

impl Partial {
    #[inline]
    fn feed(&mut self, sample: f32) {
        self.peak = (self.peak * 0.9995).max(sample.abs());
        if sample < -0.25 * self.peak {
            self.below = true;
        } else if self.below && sample >= 0.0 {
            self.below = false;
            if self.crossings == 0 {
                self.first = self.looked;
            }
            self.latest = self.looked;
            self.crossings += 1;
        }
        self.looked += 1;
    }

    /// The frequency, as far as can be told: zero when nothing has repeated for a while.
    fn hz(&mut self, sample_rate: f32) -> f32 {
        let periods = self.crossings.saturating_sub(1);
        if periods >= PERIODS || self.looked as f32 > LONGEST_LOOK_SECONDS * sample_rate {
            let frames = self.latest - self.first;
            *self = Self {
                peak: self.peak,
                below: self.below,
                hz: periods as f32 * sample_rate / frames.max(1) as f32,
                ..Self::default()
            };
        }
        self.hz
    }
}

/// A sine carrier multiplied into the signal, blended with the dry input.
pub struct RingModulator {
    params: ParamBank,
    sample_rate: f32,
    frequency: SmoothedValue,
    mix: SmoothedValue,
    /// Carrier phase in cycles, `0..1`.
    phase: f64,
    /// The partial coming in, followed only while somebody is looking.
    partial: Partial,
    telemetry: Telemetry,
}

impl Default for RingModulator {
    fn default() -> Self {
        Self::new()
    }
}

impl RingModulator {
    /// A new ring modulator: a 440 Hz carrier, fully wet.
    pub fn new() -> Self {
        let descriptors = vec![
            ParamDescriptor::hertz(P_FREQUENCY, "frequency", "Frequency", 1.0, 5_000.0, 440.0)
                .with_description("Sine carrier frequency in Hz; low rates give tremolo, audio rates create metallic sidebands."),
            ParamDescriptor::percent(P_MIX, "mix", "Mix", 1.0)
                .with_description("Dry/wet balance between the original signal (0%) and ring-modulated output (100%)."),
        ];
        let sample_rate = 48_000.0;
        let mut plugin = Self {
            params: ParamBank::new(descriptors),
            sample_rate,
            frequency: SmoothedValue::new(440.0, SMOOTHING_SECONDS, sample_rate),
            mix: SmoothedValue::new(1.0, SMOOTHING_SECONDS, sample_rate),
            phase: 0.0,
            partial: Partial::default(),
            telemetry: Telemetry::new(ResonanceKind::Carrier),
        };
        plugin.snap_to_params();
        plugin
    }

    fn snap_to_params(&mut self) {
        self.frequency.snap_to(self.params.at(P_FREQUENCY));
        self.mix.snap_to(self.params.at(P_MIX));
    }
}

impl Parameterized for RingModulator {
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

impl Effect for RingModulator {
    fn descriptor(&self) -> PluginDescriptor {
        PluginDescriptor::effect(
            "auris.fx.ring_mod",
            "Ring Modulator",
            "Multiplies the signal by a sine carrier, for metallic and robotic tones",
            PluginCategory::Modulation,
        )
    }

    fn prepare(&mut self, ctx: &PrepareContext) {
        self.sample_rate = ctx.sample_rate as f32;
        self.frequency.set_time(SMOOTHING_SECONDS, self.sample_rate);
        self.mix.set_time(SMOOTHING_SECONDS, self.sample_rate);
        self.phase = 0.0;
        self.telemetry.prepare(self.sample_rate);
        self.snap_to_params();
    }

    fn reset(&mut self) {
        self.phase = 0.0;
        self.partial = Partial::default();
        self.telemetry.reset();
        self.snap_to_params();
    }

    fn process(&mut self, buffer: &mut AudioBuffer, _ctx: &ProcessContext) {
        let view = self.telemetry.open(buffer);
        let watching = self.telemetry.watching();
        self.frequency.set_target(self.params.at(P_FREQUENCY));
        self.mix.set_target(self.params.at(P_MIX));
        let rate = f64::from(self.sample_rate.max(1.0));
        for frame in 0..buffer.frame_count() {
            let carrier = (std::f64::consts::TAU * self.phase).sin() as f32;
            let mix = self.mix.next_value();
            self.phase = (self.phase + f64::from(self.frequency.next_value()) / rate).fract();
            let gain = multiplier(mix, carrier);
            if watching {
                self.partial
                    .feed(buffer.channels().iter().map(|channel| channel[frame]).sum());
            }
            for channel in 0..buffer.channel_count() {
                buffer.channel_mut(channel)[frame] *= gain;
            }
        }

        let (frequency, mix, phase) = (self.frequency.current(), self.mix.current(), self.phase);
        self.telemetry.close(buffer, view, |frame, _| {
            frame.curve = ring_mod_cycle(mix);
            frame.curve_len = RESONANCE_CURVE;
            let carrier = (std::f64::consts::TAU * phase).sin() as f32;
            frame.values[..5].copy_from_slice(&[
                frequency,
                phase as f32,
                multiplier(mix, carrier),
                mix,
                self.partial.hz(self.sample_rate),
            ]);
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

    #[test]
    fn a_sine_through_the_ring_becomes_its_sum_and_difference() {
        const SR: f64 = 48_000.0;
        let frames = 48_000;
        let mut ring = RingModulator::new();
        ring.set_param_by_key("frequency", 100.0);
        ring.prepare(&PrepareContext::new(SR, frames, 1));
        let mut buffer = AudioBuffer::new(1, frames, SR);
        for (n, sample) in buffer.channel_mut(0).iter_mut().enumerate() {
            *sample = (std::f64::consts::TAU * 1_000.0 * n as f64 / SR).sin() as f32;
        }
        ring.process(
            &mut buffer,
            &ProcessContext::realtime(SR, frames, 0, 120.0, true),
        );
        // Correlate with each candidate partial: 900 and 1100 Hz carry the energy, 1000 none.
        let level = |hz: f64| {
            let (mut re, mut im) = (0.0f64, 0.0f64);
            for (n, sample) in buffer.channel(0).iter().enumerate() {
                let angle = std::f64::consts::TAU * hz * n as f64 / SR;
                re += f64::from(*sample) * angle.cos();
                im += f64::from(*sample) * angle.sin();
            }
            2.0 * (re * re + im * im).sqrt() / frames as f64
        };
        assert_eq!(ring_mod_sidebands(100.0, 1_000.0), [900.0, 1_100.0]);
        for sideband in ring_mod_sidebands(100.0, 1_000.0).map(f64::from) {
            assert!((level(sideband) - 0.5).abs() < 0.02, "{}", level(sideband));
        }
        assert!(level(1_000.0) < 0.01, "{}", level(1_000.0));
    }

    #[test]
    fn the_partial_coming_in_is_told_by_how_often_it_repeats() {
        const SR: f32 = 48_000.0;
        let told = |wave: &dyn Fn(f32) -> f32| {
            let mut ring = RingModulator::new();
            ring.prepare(&PrepareContext::new(f64::from(SR), 480, 2));
            let monitor = watch(&ring);
            for block in 0..100 {
                let mut buffer = AudioBuffer::stereo(480, f64::from(SR));
                for (n, sample) in buffer.channel_mut(1).iter_mut().enumerate() {
                    *sample = wave((block * 480 + n) as f32 / SR);
                }
                let ctx = ProcessContext::realtime(f64::from(SR), 480, 0, 120.0, true);
                ring.process(&mut buffer, &ctx);
            }
            monitor.read().unwrap().values[4]
        };
        let sine = |hz: f32, t: f32| (std::f32::consts::TAU * hz * t).sin();
        for hz in [55.0, 440.0, 3_000.0] {
            let heard = told(&|t| 0.3 * sine(hz, t));
            assert!(
                (heard / hz - 1.0).abs() < 0.01,
                "{hz} Hz was heard as {heard}"
            );
        }
        // A ripple on a larger wave is not a wave of its own.
        let heard = told(&|t| 0.3 * sine(110.0, t) + 0.05 * sine(2_500.0, t));
        assert!((heard / 110.0 - 1.0).abs() < 0.03, "heard as {heard}");
        assert_eq!(told(&|_| 0.0), 0.0);
    }

    #[test]
    fn a_cycle_of_the_multiplier_leaves_the_dry_signal_its_share() {
        let ends = |mix: f32| {
            let cycle = ring_mod_cycle(mix);
            let low = cycle.iter().fold(f32::MAX, |low, [_, gain]| low.min(*gain));
            let high = cycle
                .iter()
                .fold(f32::MIN, |high, [_, gain]| high.max(*gain));
            (low, high)
        };
        assert_eq!(ends(0.0), (1.0, 1.0));
        let (low, high) = ends(1.0);
        assert!((low + 1.0).abs() < 1.0e-3 && (high - 1.0).abs() < 1.0e-3);
        let (low, high) = ends(0.25);
        assert!((low - 0.5).abs() < 1.0e-3 && (high - 1.0).abs() < 1.0e-3);
    }
}
