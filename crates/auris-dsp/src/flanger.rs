//! `auris.fx.flanger` — short modulated feedback delay flanger with stereo phase offset.
//!
//! Watched, it publishes [`ResonanceKind::Modulation`].

use std::f32::consts::{PI, TAU};
use std::sync::Arc;

use auris_core::AudioBuffer;
use auris_core::param::{ParamDescriptor, ParamId, ParamUnit};
use auris_core::plugin::{
    Effect, Parameterized, PluginCategory, PluginDescriptor, PrepareContext, ProcessContext,
};
use auris_core::resonance::{RESONANCE_CURVE, ResonanceKind, ResonanceMonitor};

use crate::MILLISECONDS_PER_SECOND;
use crate::bank::ParamBank;
use crate::delay_line::DelayLine;
use crate::smooth::SmoothedValue;
use crate::telemetry::{Telemetry, curve};

const P_RATE_HZ: u32 = 0;
const P_DEPTH_MS: u32 = 1;
const P_DELAY_MS: u32 = 2;
const P_FEEDBACK: u32 = 3;
const P_STEREO: u32 = 4;
const P_MIX: u32 = 5;

const MAX_DELAY_MS: f32 = 10.0;
const MAX_DEPTH_MS: f32 = 5.0;
const SMOOTH_SECONDS: f32 = 0.030;

/// Short-delay feedback flanger with bipolar resonance and stereo sweep offset.
pub struct Flanger {
    params: ParamBank,
    sample_rate: f32,
    lines: Vec<DelayLine>,
    phase: f32,
    depth_ms: SmoothedValue,
    delay_ms: SmoothedValue,
    feedback: SmoothedValue,
    mix: SmoothedValue,
    telemetry: Telemetry,
}

impl Default for Flanger {
    fn default() -> Self {
        Self::new()
    }
}

impl Flanger {
    /// Stable plugin registry id.
    pub const ID: &'static str = "auris.fx.flanger";

    /// Creates a new stereo flanger.
    pub fn new() -> Self {
        let sample_rate = 48_000.0;
        let descriptors = vec![
            ParamDescriptor::hertz(P_RATE_HZ, "rate_hz", "Rate", 0.05, 8.0, 0.35)
                .with_description("Speed of the flanger delay sweep LFO in Hz."),
            ParamDescriptor::new(P_DEPTH_MS, "depth_ms", "Depth", 0.0, MAX_DEPTH_MS, 1.8)
                .with_unit(ParamUnit::Milliseconds)
                .with_description(
                    "Modulation sweep amplitude around the base delay in milliseconds.",
                ),
            ParamDescriptor::new(P_DELAY_MS, "delay_ms", "Delay", 0.2, MAX_DELAY_MS, 2.2)
                .with_unit(ParamUnit::Milliseconds)
                .with_description("Centre comb delay time in milliseconds."),
            ParamDescriptor::new(P_FEEDBACK, "feedback", "Feedback", -0.92, 0.92, 0.5)
                .with_description(
                    "Bipolar feedback creating metallic positive or hollow negative jet sweeps.",
                ),
            ParamDescriptor::percent(P_STEREO, "stereo", "Stereo", 0.5)
                .with_description("LFO phase offset between left and right channels."),
            ParamDescriptor::percent(P_MIX, "mix", "Mix", 0.5)
                .with_description("Dry/wet blend between the direct signal and flanged copy."),
        ];
        let mut plugin = Self {
            params: ParamBank::new(descriptors),
            sample_rate,
            lines: Vec::new(),
            phase: 0.0,
            depth_ms: SmoothedValue::new(1.8, SMOOTH_SECONDS, sample_rate),
            delay_ms: SmoothedValue::new(2.2, SMOOTH_SECONDS, sample_rate),
            feedback: SmoothedValue::new(0.5, SMOOTH_SECONDS, sample_rate),
            mix: SmoothedValue::new(0.5, SMOOTH_SECONDS, sample_rate),
            telemetry: Telemetry::new(ResonanceKind::Modulation),
        };
        plugin.snap_to_params();
        plugin
    }

    fn snap_to_params(&mut self) {
        self.depth_ms.snap_to(self.params.at(P_DEPTH_MS));
        self.delay_ms.snap_to(self.params.at(P_DELAY_MS));
        self.feedback.snap_to(self.params.at(P_FEEDBACK));
        self.mix.snap_to(self.params.at(P_MIX));
    }
}

impl Parameterized for Flanger {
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

impl Effect for Flanger {
    fn descriptor(&self) -> PluginDescriptor {
        PluginDescriptor::effect(
            Self::ID,
            "Flanger",
            "Short modulated feedback delay for sweeping comb and jet effects",
            PluginCategory::Modulation,
        )
    }

    fn prepare(&mut self, ctx: &PrepareContext) {
        self.sample_rate = ctx.sample_rate as f32;
        for s in [
            &mut self.depth_ms,
            &mut self.delay_ms,
            &mut self.feedback,
            &mut self.mix,
        ] {
            s.set_time(SMOOTH_SECONDS, self.sample_rate);
        }
        let max_samples = (((MAX_DELAY_MS + MAX_DEPTH_MS + 2.0) / MILLISECONDS_PER_SECOND)
            * ctx.sample_rate as f32)
            .ceil() as usize
            + 8;
        self.lines.clear();
        self.lines
            .resize_with(ctx.channel_count.max(1), || DelayLine::new(max_samples));
        self.phase = 0.0;
        self.telemetry.prepare(self.sample_rate);
        self.snap_to_params();
    }

    fn reset(&mut self) {
        for l in &mut self.lines {
            l.reset();
        }
        self.phase = 0.0;
        self.telemetry.reset();
        self.snap_to_params();
    }

    fn process(&mut self, buffer: &mut AudioBuffer, _ctx: &ProcessContext) {
        let frames = buffer.frame_count();
        let channels = buffer.channel_count().min(self.lines.len());
        if frames == 0 || channels == 0 {
            return;
        }
        let view = self.telemetry.open(buffer);

        self.depth_ms.set_target(self.params.at(P_DEPTH_MS));
        self.delay_ms.set_target(self.params.at(P_DELAY_MS));
        self.feedback.set_target(self.params.at(P_FEEDBACK));
        self.mix.set_target(self.params.at(P_MIX));

        let rate_hz = self.params.at(P_RATE_HZ);
        let stereo_rad = self.params.at(P_STEREO) * PI;
        let phase_step = TAU * rate_hz / self.sample_rate.max(1.0);
        let ms_to_samples = self.sample_rate / MILLISECONDS_PER_SECOND;

        for frame in 0..frames {
            let depth = self.depth_ms.next_value();
            let base = self.delay_ms.next_value();
            let fb = self.feedback.next_value();
            let mix = self.mix.next_value();

            for (ch, line) in self.lines.iter_mut().enumerate().take(channels) {
                let lfo = (self.phase + ch as f32 * stereo_rad).sin();
                let d_ms = (base + depth * lfo).clamp(0.15, MAX_DELAY_MS + MAX_DEPTH_MS);
                let delayed = crate::settled(line.read((d_ms * ms_to_samples).max(1.0)));
                let dry = buffer.sample(ch, frame);
                let written = crate::settled((dry + delayed * fb).clamp(-4.0, 4.0));
                line.write(written);
                buffer.channel_mut(ch)[frame] = dry * (1.0 - mix) + delayed * mix;
            }
            self.phase = (self.phase + phase_step).rem_euclid(TAU);
        }

        let base = self.delay_ms.current();
        let depth = self.depth_ms.current();
        let phase = self.phase;
        let mix = self.mix.current();
        self.telemetry.close(buffer, view, |frame, _| {
            frame.curve = curve(|along| {
                let d =
                    (base + depth * (along * TAU).sin()).clamp(0.15, MAX_DELAY_MS + MAX_DEPTH_MS);
                [along, d]
            });
            frame.curve_len = RESONANCE_CURVE;
            frame.trace = curve(|along| {
                let d = (base + depth * (along * TAU + stereo_rad).sin())
                    .clamp(0.15, MAX_DELAY_MS + MAX_DEPTH_MS);
                [along, d]
            });
            frame.trace_len = RESONANCE_CURVE;
            let l_ms = (base + depth * phase.sin()).clamp(0.15, MAX_DELAY_MS + MAX_DEPTH_MS);
            let r_ms = (base + depth * (phase + stereo_rad).sin())
                .clamp(0.15, MAX_DELAY_MS + MAX_DEPTH_MS);
            frame.values[..6].copy_from_slice(&[phase / TAU, l_ms, r_ms, rate_hz, depth, mix]);
        });
    }

    fn tail_frames(&self) -> usize {
        let max_ms = MAX_DELAY_MS + MAX_DEPTH_MS;
        ((max_ms / MILLISECONDS_PER_SECOND) * self.sample_rate * 4.0).ceil() as usize
    }

    fn resonance_monitor(&self) -> Option<Arc<ResonanceMonitor>> {
        Some(self.telemetry.monitor())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn flanger_produces_sweeping_stereo_comb_output() {
        let mut fx = Flanger::new();
        fx.prepare(&PrepareContext::new(48_000.0, 2_048, 2));
        let samples: Vec<f32> = (0..2_048)
            .map(|i| (TAU * 220.0 * i as f32 / 48_000.0).sin() * 0.5)
            .collect();
        let mut buf = AudioBuffer::from_planar(vec![samples.clone(), samples], 48_000.0).unwrap();
        fx.process(
            &mut buf,
            &ProcessContext::realtime(48_000.0, 2_048, 0, 120.0, true),
        );
        assert_ne!(buf.channel(0), buf.channel(1));
    }
}
