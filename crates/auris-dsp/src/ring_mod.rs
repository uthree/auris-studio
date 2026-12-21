//! `auris.fx.ring_mod` — multiplies the signal by a sine, for metallic and robotic tones.
//!
//! A ring modulator replaces every partial `f` of its input with the pair `f ± carrier`, which is
//! why a voice through one turns into a robot and a bell into something inharmonic. The carrier
//! keeps its phase across blocks and glides between frequencies per sample, so the result is the
//! same however the host divides the stream.

use auris_core::AudioBuffer;
use auris_core::param::{ParamDescriptor, ParamId};
use auris_core::plugin::{
    Effect, Parameterized, PluginCategory, PluginDescriptor, PrepareContext, ProcessContext,
};

use crate::bank::ParamBank;
use crate::smooth::SmoothedValue;

const P_FREQUENCY: u32 = 0;
const P_MIX: u32 = 1;

/// How long a frequency or mix change takes to glide, in seconds.
const SMOOTHING_SECONDS: f32 = 0.020;

/// A sine carrier multiplied into the signal, blended with the dry input.
pub struct RingModulator {
    params: ParamBank,
    sample_rate: f32,
    frequency: SmoothedValue,
    mix: SmoothedValue,
    /// Carrier phase in cycles, `0..1`.
    phase: f64,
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
        self.snap_to_params();
    }

    fn reset(&mut self) {
        self.phase = 0.0;
        self.snap_to_params();
    }

    fn process(&mut self, buffer: &mut AudioBuffer, _ctx: &ProcessContext) {
        self.frequency.set_target(self.params.at(P_FREQUENCY));
        self.mix.set_target(self.params.at(P_MIX));
        let rate = f64::from(self.sample_rate.max(1.0));
        for frame in 0..buffer.frame_count() {
            let carrier = (std::f64::consts::TAU * self.phase).sin() as f32;
            let mix = self.mix.next_value();
            self.phase = (self.phase + f64::from(self.frequency.next_value()) / rate).fract();
            let gain = 1.0 - mix + mix * carrier;
            for channel in 0..buffer.channel_count() {
                buffer.channel_mut(channel)[frame] *= gain;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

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
        assert!((level(900.0) - 0.5).abs() < 0.02, "{}", level(900.0));
        assert!((level(1_100.0) - 0.5).abs() < 0.02, "{}", level(1_100.0));
        assert!(level(1_000.0) < 0.01, "{}", level(1_000.0));
    }
}
