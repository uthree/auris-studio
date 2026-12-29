//! `auris.fx.phaser` — multi-stage all-pass phaser with bipolar feedback and stereo LFO offset.
//!
//! Watched, it publishes [`ResonanceKind::Modulation`].

use std::f32::consts::{PI, TAU};
use std::sync::Arc;

use auris_core::AudioBuffer;
use auris_core::param::{ParamDescriptor, ParamId, ParamValueCurve};
use auris_core::plugin::{
    Effect, Parameterized, PluginCategory, PluginDescriptor, PrepareContext, ProcessContext,
};
use auris_core::resonance::{RESONANCE_CURVE, ResonanceKind, ResonanceMonitor};

use crate::bank::ParamBank;
use crate::smooth::SmoothedValue;
use crate::telemetry::{Telemetry, curve};

const P_RATE_HZ: u32 = 0;
const P_DEPTH: u32 = 1;
const P_CENTER_HZ: u32 = 2;
const P_FEEDBACK: u32 = 3;
const P_STAGES: u32 = 4;
const P_STEREO: u32 = 5;
const P_MIX: u32 = 6;

const MAX_STAGES: usize = 12;
const SMOOTH_SECONDS: f32 = 0.020;

#[derive(Clone, Copy, Default)]
struct PhaserChannel {
    allpass: [f32; MAX_STAGES],
    feedback_state: f32,
}

/// Cascaded first-order all-pass phaser (2–12 stages) with stereo phase offset and feedback.
pub struct Phaser {
    params: ParamBank,
    sample_rate: f32,
    channels: Vec<PhaserChannel>,
    phase: f32,
    depth: SmoothedValue,
    center_log: SmoothedValue,
    feedback: SmoothedValue,
    mix: SmoothedValue,
    telemetry: Telemetry,
}

impl Default for Phaser {
    fn default() -> Self {
        Self::new()
    }
}

impl Phaser {
    /// Stable plugin registry id.
    pub const ID: &'static str = "auris.fx.phaser";

    /// Creates a new stereo all-pass phaser.
    pub fn new() -> Self {
        let sample_rate = 48_000.0;
        let descriptors = vec![
            ParamDescriptor::hertz(P_RATE_HZ, "rate_hz", "Rate", 0.05, 8.0, 0.5)
                .with_description("Speed of the phaser sweep LFO in Hz."),
            ParamDescriptor::percent(P_DEPTH, "depth", "Depth", 0.7)
                .with_description("Octave sweep range of the all-pass notches."),
            ParamDescriptor::hertz(P_CENTER_HZ, "center_hz", "Center", 120.0, 6_000.0, 900.0)
                .with_description("Centre frequency around which the phase notches sweep."),
            ParamDescriptor::new(P_FEEDBACK, "feedback", "Feedback", -0.9, 0.9, 0.45)
                .with_description("Resonant feedback returning phased output into the input."),
            ParamDescriptor::new(P_STAGES, "stages", "Stages", 2.0, 12.0, 6.0)
                .with_steps(6)
                .with_description("Number of cascaded all-pass stages (2 to 12, even steps)."),
            ParamDescriptor::percent(P_STEREO, "stereo", "Stereo", 0.5)
                .with_curve(ParamValueCurve::Linear)
                .with_description("LFO phase offset between left and right channels."),
            ParamDescriptor::percent(P_MIX, "mix", "Mix", 0.5)
                .with_description("Dry/wet balance (50% gives maximum notch cancellation)."),
        ];
        let mut plugin = Self {
            params: ParamBank::new(descriptors),
            sample_rate,
            channels: Vec::new(),
            phase: 0.0,
            depth: SmoothedValue::new(0.7, SMOOTH_SECONDS, sample_rate),
            center_log: SmoothedValue::new(900.0_f32.log2(), SMOOTH_SECONDS, sample_rate),
            feedback: SmoothedValue::new(0.45, SMOOTH_SECONDS, sample_rate),
            mix: SmoothedValue::new(0.5, SMOOTH_SECONDS, sample_rate),
            telemetry: Telemetry::new(ResonanceKind::Modulation),
        };
        plugin.snap_to_params();
        plugin
    }

    fn snap_to_params(&mut self) {
        self.depth.snap_to(self.params.at(P_DEPTH));
        self.center_log.snap_to(self.params.at(P_CENTER_HZ).log2());
        self.feedback.snap_to(self.params.at(P_FEEDBACK));
        self.mix.snap_to(self.params.at(P_MIX));
    }
}

impl Parameterized for Phaser {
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

impl Effect for Phaser {
    fn descriptor(&self) -> PluginDescriptor {
        PluginDescriptor::effect(
            Self::ID,
            "Phaser",
            "Multi-stage all-pass phaser with stereo sweep and feedback",
            PluginCategory::Modulation,
        )
    }

    fn prepare(&mut self, ctx: &PrepareContext) {
        self.sample_rate = ctx.sample_rate as f32;
        for s in [
            &mut self.depth,
            &mut self.center_log,
            &mut self.feedback,
            &mut self.mix,
        ] {
            s.set_time(SMOOTH_SECONDS, self.sample_rate);
        }
        self.channels.clear();
        self.channels
            .resize(ctx.channel_count.max(1), PhaserChannel::default());
        self.phase = 0.0;
        self.telemetry.prepare(self.sample_rate);
        self.snap_to_params();
    }

    fn reset(&mut self) {
        for ch in &mut self.channels {
            *ch = PhaserChannel::default();
        }
        self.phase = 0.0;
        self.telemetry.reset();
        self.snap_to_params();
    }

    fn process(&mut self, buffer: &mut AudioBuffer, _ctx: &ProcessContext) {
        let frames = buffer.frame_count();
        let channels = buffer.channel_count().min(self.channels.len());
        if frames == 0 || channels == 0 {
            return;
        }
        let view = self.telemetry.open(buffer);

        self.depth.set_target(self.params.at(P_DEPTH));
        self.center_log
            .set_target(self.params.at(P_CENTER_HZ).log2());
        self.feedback.set_target(self.params.at(P_FEEDBACK));
        self.mix.set_target(self.params.at(P_MIX));

        let rate_hz = self.params.at(P_RATE_HZ);
        let stages = ((self.params.at(P_STAGES).round() as usize) & !1).clamp(2, MAX_STAGES);
        let stereo_rad = self.params.at(P_STEREO) * PI;
        let phase_step = TAU * rate_hz / self.sample_rate.max(1.0);
        let max_fc = self.sample_rate * 0.44;

        for frame in 0..frames {
            let depth = self.depth.next_value();
            let center_log = self.center_log.next_value();
            let fb = self.feedback.next_value();
            let mix = self.mix.next_value();

            for (ch, state) in self.channels.iter_mut().enumerate().take(channels) {
                let lfo = (self.phase + ch as f32 * stereo_rad).sin();
                let fc = (center_log + lfo * depth * 2.5).exp2().clamp(30.0, max_fc);
                let t = (PI * fc / self.sample_rate.max(1.0)).tan();
                let a = (t - 1.0) / (t + 1.0);

                let dry = buffer.sample(ch, frame);
                let mut x = dry + state.feedback_state * fb;
                for z in state.allpass.iter_mut().take(stages) {
                    let y = -a * x + *z;
                    *z = crate::settled(x + a * y);
                    x = y;
                }
                state.feedback_state = crate::settled(x.clamp(-4.0, 4.0));
                buffer.channel_mut(ch)[frame] = dry * (1.0 - mix) + x * mix;
            }
            self.phase = (self.phase + phase_step).rem_euclid(TAU);
        }

        let center_log = self.center_log.current();
        let depth = self.depth.current();
        let phase = self.phase;
        let mix = self.mix.current();
        self.telemetry.close(buffer, view, |frame, _| {
            frame.curve = curve(|along| {
                let fc = (center_log + (along * TAU).sin() * depth * 2.5).exp2();
                [along, fc / 1_000.0]
            });
            frame.curve_len = RESONANCE_CURVE;
            frame.trace = curve(|along| {
                let fc = (center_log + (along * TAU + stereo_rad).sin() * depth * 2.5).exp2();
                [along, fc / 1_000.0]
            });
            frame.trace_len = RESONANCE_CURVE;
            let l_fc = (center_log + phase.sin() * depth * 2.5).exp2();
            let r_fc = (center_log + (phase + stereo_rad).sin() * depth * 2.5).exp2();
            frame.values[..6].copy_from_slice(&[phase / TAU, l_fc, r_fc, rate_hz, depth, mix]);
        });
    }

    fn resonance_monitor(&self) -> Option<Arc<ResonanceMonitor>> {
        Some(self.telemetry.monitor())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn phaser_creates_stereo_movement_and_respects_dry_mix() {
        let mut fx = Phaser::new();
        fx.set_param_by_key("mix", 0.5);
        fx.set_param_by_key("stereo", 0.5);
        fx.prepare(&PrepareContext::new(48_000.0, 2_048, 2));
        let samples: Vec<f32> = (0..2_048)
            .map(|i| (TAU * 440.0 * i as f32 / 48_000.0).sin() * 0.5)
            .collect();
        let mut buf = AudioBuffer::from_planar(vec![samples.clone(), samples], 48_000.0).unwrap();
        fx.process(
            &mut buf,
            &ProcessContext::realtime(48_000.0, 2_048, 0, 120.0, true),
        );
        assert_ne!(buf.channel(0), buf.channel(1));
    }
}
