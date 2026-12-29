//! `auris.fx.dimension` — Serum-style Hyper multi-voice detune chorus + Dimension stereo expander.
//!
//! Combines two classic synth spatial stages in series:
//! * **Hyper** — four phase-spread modulated delay taps per channel for lush unison thickening.
//! * **Dimension** — four short decorrelated delay taps with complementary L/R polarities for
//!   mono-compatible stereo width without pitch wobble.
//!
//! Watched, it publishes [`ResonanceKind::Modulation`].

use std::f32::consts::TAU;
use std::sync::Arc;

use auris_core::AudioBuffer;
use auris_core::param::{ParamDescriptor, ParamId};
use auris_core::plugin::{
    Effect, Parameterized, PluginCategory, PluginDescriptor, PrepareContext, ProcessContext,
};
use auris_core::resonance::{RESONANCE_CURVE, ResonanceKind, ResonanceMonitor};

use crate::MILLISECONDS_PER_SECOND;
use crate::bank::ParamBank;
use crate::delay_line::DelayLine;
use crate::smooth::SmoothedValue;
use crate::telemetry::{Telemetry, curve};

const P_HYPER_RATE: u32 = 0;
const P_HYPER_DETUNE: u32 = 1;
const P_HYPER_MIX: u32 = 2;
const P_DIM_SIZE: u32 = 3;
const P_DIM_MIX: u32 = 4;

const HYPER_VOICES: usize = 4;
const HYPER_BASE_MS: [f32; HYPER_VOICES] = [7.5, 11.3, 15.1, 19.7];
const HYPER_PHASES: [f32; HYPER_VOICES] = [0.0, 0.25, 0.5, 0.75];
const MAX_HYPER_DEPTH_MS: f32 = 5.5;

const DIM_TAPS_MS: [f32; 4] = [3.7, 7.1, 11.9, 17.3];
const MAX_DIM_SCALE: f32 = 2.0;
const SMOOTH_SECONDS: f32 = 0.030;

/// Multi-voice Hyper chorus and short-delay Dimension stereo expander.
pub struct HyperDimension {
    params: ParamBank,
    sample_rate: f32,
    hyper_lines: Vec<DelayLine>,
    dim_lines: Vec<DelayLine>,
    phase: f32,
    hyper_detune: SmoothedValue,
    hyper_mix: SmoothedValue,
    dim_size: SmoothedValue,
    dim_mix: SmoothedValue,
    telemetry: Telemetry,
}

impl Default for HyperDimension {
    fn default() -> Self {
        Self::new()
    }
}

impl HyperDimension {
    /// Stable plugin registry id.
    pub const ID: &'static str = "auris.fx.dimension";

    /// Creates a new Hyper / Dimension processor.
    pub fn new() -> Self {
        let sample_rate = 48_000.0;
        let descriptors = vec![
            ParamDescriptor::hertz(P_HYPER_RATE, "hyper_rate", "Hyper Rate", 0.05, 6.0, 0.7)
                .with_description("Modulation speed of the four Hyper chorus voices in Hz."),
            ParamDescriptor::percent(P_HYPER_DETUNE, "hyper_detune", "Hyper Detune", 0.35)
                .with_description("Pitch-sweep depth across the four Hyper delay voices."),
            ParamDescriptor::percent(P_HYPER_MIX, "hyper_mix", "Hyper Mix", 0.35)
                .with_description("Dry/wet blend of the Hyper unison chorus stage."),
            ParamDescriptor::percent(P_DIM_SIZE, "dim_size", "Dimension Size", 0.4)
                .with_description("Delay spread of the Dimension stereo expander taps."),
            ParamDescriptor::percent(P_DIM_MIX, "dim_mix", "Dimension Mix", 0.35)
                .with_description("Amount of decorrelated Dimension width added to the signal."),
        ];
        let mut plugin = Self {
            params: ParamBank::new(descriptors),
            sample_rate,
            hyper_lines: Vec::new(),
            dim_lines: Vec::new(),
            phase: 0.0,
            hyper_detune: SmoothedValue::new(0.35, SMOOTH_SECONDS, sample_rate),
            hyper_mix: SmoothedValue::new(0.35, SMOOTH_SECONDS, sample_rate),
            dim_size: SmoothedValue::new(0.4, SMOOTH_SECONDS, sample_rate),
            dim_mix: SmoothedValue::new(0.35, SMOOTH_SECONDS, sample_rate),
            telemetry: Telemetry::new(ResonanceKind::Modulation),
        };
        plugin.snap_to_params();
        plugin
    }

    fn snap_to_params(&mut self) {
        self.hyper_detune.snap_to(self.params.at(P_HYPER_DETUNE));
        self.hyper_mix.snap_to(self.params.at(P_HYPER_MIX));
        self.dim_size.snap_to(self.params.at(P_DIM_SIZE));
        self.dim_mix.snap_to(self.params.at(P_DIM_MIX));
    }

    fn max_delay_samples(sample_rate: f64) -> usize {
        let max_ms = 25.0 + DIM_TAPS_MS[3] * MAX_DIM_SCALE;
        ((max_ms / MILLISECONDS_PER_SECOND) * sample_rate as f32).ceil() as usize + 8
    }
}

impl Parameterized for HyperDimension {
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

impl Effect for HyperDimension {
    fn descriptor(&self) -> PluginDescriptor {
        PluginDescriptor::effect(
            Self::ID,
            "Hyper Dimension",
            "Multi-voice unison chorus paired with a short-delay stereo expander",
            PluginCategory::Modulation,
        )
    }

    fn prepare(&mut self, ctx: &PrepareContext) {
        self.sample_rate = ctx.sample_rate as f32;
        for s in [
            &mut self.hyper_detune,
            &mut self.hyper_mix,
            &mut self.dim_size,
            &mut self.dim_mix,
        ] {
            s.set_time(SMOOTH_SECONDS, self.sample_rate);
        }
        let max_samples = Self::max_delay_samples(ctx.sample_rate);
        let ch = ctx.channel_count.max(1);
        self.hyper_lines.clear();
        self.hyper_lines
            .resize_with(ch, || DelayLine::new(max_samples));
        self.dim_lines.clear();
        self.dim_lines
            .resize_with(ch, || DelayLine::new(max_samples));
        self.phase = 0.0;
        self.telemetry.prepare(self.sample_rate);
        self.snap_to_params();
    }

    fn reset(&mut self) {
        for l in self.hyper_lines.iter_mut().chain(&mut self.dim_lines) {
            l.reset();
        }
        self.phase = 0.0;
        self.telemetry.reset();
        self.snap_to_params();
    }

    fn process(&mut self, buffer: &mut AudioBuffer, _ctx: &ProcessContext) {
        let frames = buffer.frame_count();
        let channels = buffer
            .channel_count()
            .min(self.hyper_lines.len())
            .min(self.dim_lines.len());
        if frames == 0 || channels == 0 {
            return;
        }
        let view = self.telemetry.open(buffer);

        self.hyper_detune.set_target(self.params.at(P_HYPER_DETUNE));
        self.hyper_mix.set_target(self.params.at(P_HYPER_MIX));
        self.dim_size.set_target(self.params.at(P_DIM_SIZE));
        self.dim_mix.set_target(self.params.at(P_DIM_MIX));

        let rate_hz = self.params.at(P_HYPER_RATE);
        let phase_step = TAU * rate_hz / self.sample_rate.max(1.0);
        let ms_to_samples = self.sample_rate / MILLISECONDS_PER_SECOND;

        for frame in 0..frames {
            let detune = self.hyper_detune.next_value();
            let h_mix = self.hyper_mix.next_value();
            let d_size = 0.25 + 1.75 * self.dim_size.next_value();
            let d_mix = self.dim_mix.next_value();
            let depth_ms = detune * MAX_HYPER_DEPTH_MS;

            // Stage 1: Hyper 4-voice modulated chorus.
            let mut post_hyper = [0.0f32; 8];
            let used = channels.min(post_hyper.len());
            for (ch, out_slot) in post_hyper.iter_mut().enumerate().take(used) {
                let x = buffer.sample(ch, frame);
                let line = &mut self.hyper_lines[ch];
                let mut sum = 0.0f32;
                let ch_offset = ch as f32 * std::f32::consts::FRAC_PI_2;
                for v in 0..HYPER_VOICES {
                    let mod_val = (self.phase + HYPER_PHASES[v] * TAU + ch_offset).sin();
                    let delay_samp =
                        ((HYPER_BASE_MS[v] + depth_ms * mod_val) * ms_to_samples).max(1.0);
                    sum += line.read(delay_samp);
                }
                line.write(x);
                let wet = sum * (1.0 / HYPER_VOICES as f32);
                *out_slot = x * (1.0 - h_mix) + wet * h_mix;
            }

            // Stage 2: Dimension 4-tap decorrelated stereo expander.
            let mono_in = if used >= 2 {
                0.5 * (post_hyper[0] + post_hyper[1])
            } else {
                post_hyper[0]
            };
            for (ch, &dry) in post_hyper.iter().enumerate().take(used) {
                let line = &mut self.dim_lines[ch];
                let mut sum = 0.0f32;
                for (tap, &base_ms) in DIM_TAPS_MS.iter().enumerate() {
                    let tap_samp = (base_ms * d_size * ms_to_samples).max(1.0);
                    let sign = if (tap + ch) % 2 == 0 { 1.0 } else { -1.0 };
                    sum += sign * line.read(tap_samp);
                }
                line.write(mono_in);
                let wide = sum * 0.5;
                buffer.channel_mut(ch)[frame] = dry + wide * d_mix * 0.7;
            }

            self.phase = (self.phase + phase_step).rem_euclid(TAU);
        }

        let depth_ms = self.hyper_detune.current() * MAX_HYPER_DEPTH_MS;
        let phase = self.phase;
        let mix = self.hyper_mix.current().max(self.dim_mix.current());
        self.telemetry.close(buffer, view, |frame, _| {
            frame.curve = curve(|along| {
                let a = along * TAU;
                [along, HYPER_BASE_MS[0] + depth_ms * a.sin()]
            });
            frame.curve_len = RESONANCE_CURVE;
            frame.trace = curve(|along| {
                let a = along * TAU;
                [
                    along,
                    HYPER_BASE_MS[1] + depth_ms * (a + std::f32::consts::FRAC_PI_2).sin(),
                ]
            });
            frame.trace_len = RESONANCE_CURVE;
            frame.values[..6].copy_from_slice(&[
                phase / TAU,
                HYPER_BASE_MS[0] + depth_ms * phase.sin(),
                HYPER_BASE_MS[1] + depth_ms * (phase + std::f32::consts::FRAC_PI_2).sin(),
                rate_hz,
                depth_ms,
                mix,
            ]);
        });
    }

    fn tail_frames(&self) -> usize {
        let max_ms = HYPER_BASE_MS[3] + MAX_HYPER_DEPTH_MS + DIM_TAPS_MS[3] * MAX_DIM_SCALE;
        ((max_ms / MILLISECONDS_PER_SECOND) * self.sample_rate).ceil() as usize
    }

    fn resonance_monitor(&self) -> Option<Arc<ResonanceMonitor>> {
        Some(self.telemetry.monitor())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dimension_widens_a_mono_tone_into_stereo() {
        let mut fx = HyperDimension::new();
        fx.set_param_by_key("hyper_mix", 0.0);
        fx.set_param_by_key("dim_mix", 0.8);
        fx.prepare(&PrepareContext::new(48_000.0, 2_048, 2));
        let samples: Vec<f32> = (0..2_048)
            .map(|i| (TAU * 330.0 * i as f32 / 48_000.0).sin() * 0.5)
            .collect();
        let mut buf = AudioBuffer::from_planar(vec![samples.clone(), samples], 48_000.0).unwrap();
        fx.process(
            &mut buf,
            &ProcessContext::realtime(48_000.0, 2_048, 0, 120.0, true),
        );
        assert_ne!(buf.channel(0), buf.channel(1));
    }
}
