//! `auris.fx.trance_gate` — rhythmically chops audio to the song tempo using step patterns.
//!
//! A trance gate (also known as a step gate or slicer) turns a sustained sound into a rhythmic
//! pulse by opening and closing its amplitude on a tempo-synced grid. Step positions are derived
//! directly from [`ProcessContext::playhead_samples`] and [`ProcessContext::bpm`], so the pattern
//! locks to the timeline regardless of block size. Short linear attack and release ramps keep
//! transitions click-free while still reaching full silence when closed.
//!
//! Watched, it publishes [`ResonanceKind::Dynamics`]. The curve is one 16-step cycle of the
//! pattern as `[step, gain]`, the trace is a history of `[level, gain]` in dBFS, and the values
//! are the level now, the gain now, the current step position in `0..16`, then pattern, rate,
//! gate, swing and depth.

use std::borrow::Cow;
use std::sync::Arc;

use auris_core::AudioBuffer;
use auris_core::param::{ParamDescriptor, ParamId, ParamUnit};
use auris_core::plugin::{
    Effect, Parameterized, PluginCategory, PluginDescriptor, PrepareContext, ProcessContext,
};
use auris_core::resonance::{RESONANCE_CURVE, ResonanceKind, ResonanceMonitor};

use crate::MILLISECONDS_PER_SECOND;
use crate::bank::ParamBank;
use crate::smooth::SmoothedValue;
use crate::telemetry::{LOW_DB, Telemetry, TelemetryCurve, curve, level_db};

const P_PATTERN: u32 = 0;
const P_RATE: u32 = 1;
const P_GATE: u32 = 2;
const P_ATTACK_MS: u32 = 3;
const P_RELEASE_MS: u32 = 4;
const P_SWING: u32 = 5;
const P_DEPTH: u32 = 6;

/// Number of steps in every built-in rhythmic pattern.
pub const PATTERN_STEPS: usize = 16;

/// Ramp time for depth parameter changes, in seconds.
const DEPTH_SMOOTHING_SECONDS: f32 = 0.020;

/// Built-in 16-step rhythmic gate patterns.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum GatePattern {
    /// Every step active — an even rhythmic chopper.
    Straight,
    /// Classic syncopated trance gate groove.
    Classic,
    /// Active on every offbeat step.
    Offbeat,
    /// 3+3+2 tresillo rhythm repeated across the bar.
    Tresillo,
    /// Driving gallop (1-x-3-4) on every group of four steps.
    Gallop,
    /// Syncopated pattern with bouncing accents.
    Syncopated,
    /// Sparse opening that tightens into a 16th-note stutter at the end of the bar.
    Stutter,
    /// Two steps on, two steps off — a half-time pulse.
    Pulse,
}

impl GatePattern {
    /// Converts a choice parameter index into a [`GatePattern`].
    pub fn from_index(index: usize) -> Self {
        match index {
            0 => Self::Straight,
            1 => Self::Classic,
            2 => Self::Offbeat,
            3 => Self::Tresillo,
            4 => Self::Gallop,
            5 => Self::Syncopated,
            6 => Self::Stutter,
            7 => Self::Pulse,
            _ => Self::Classic,
        }
    }

    /// The 16-step on/off mask for this pattern.
    pub const fn steps(self) -> [bool; PATTERN_STEPS] {
        match self {
            Self::Straight => [
                true, true, true, true, true, true, true, true, true, true, true, true, true, true,
                true, true,
            ],
            Self::Classic => [
                true, false, true, true, false, true, false, true, true, false, true, true, false,
                true, true, false,
            ],
            Self::Offbeat => [
                false, true, false, true, false, true, false, true, false, true, false, true,
                false, true, false, true,
            ],
            Self::Tresillo => [
                true, false, false, true, false, false, true, false, true, false, false, true,
                false, false, true, false,
            ],
            Self::Gallop => [
                true, false, true, true, true, false, true, true, true, false, true, true, true,
                false, true, true,
            ],
            Self::Syncopated => [
                true, false, true, false, false, true, true, false, true, false, false, true,
                false, true, true, false,
            ],
            Self::Stutter => [
                true, false, false, false, true, false, false, false, true, false, true, false,
                true, true, true, true,
            ],
            Self::Pulse => [
                true, true, false, false, true, true, false, false, true, true, false, false, true,
                true, false, false,
            ],
        }
    }
}

/// Labels for the pattern parameter, in value order.
static PATTERN_CHOICES: [Cow<'static, str>; 8] = [
    Cow::Borrowed("Straight"),
    Cow::Borrowed("Classic"),
    Cow::Borrowed("Offbeat"),
    Cow::Borrowed("Tresillo"),
    Cow::Borrowed("Gallop"),
    Cow::Borrowed("Syncopated"),
    Cow::Borrowed("Stutter"),
    Cow::Borrowed("Pulse"),
];

/// Labels for the step rate parameter, in value order.
static RATE_CHOICES: [Cow<'static, str>; 6] = [
    Cow::Borrowed("1/4"),
    Cow::Borrowed("1/8"),
    Cow::Borrowed("1/8T"),
    Cow::Borrowed("1/16"),
    Cow::Borrowed("1/16T"),
    Cow::Borrowed("1/32"),
];

/// Length of one step in beats for each entry of [`RATE_CHOICES`].
fn rate_beats(choice: usize) -> f64 {
    match choice {
        0 => 1.0,
        1 => 0.5,
        2 => 1.0 / 3.0,
        3 => 0.25,
        4 => 1.0 / 6.0,
        5 => 0.125,
        _ => 0.25,
    }
}

/// Maps a continuous step position onto `(step_index, phase_in_step)` with optional swing.
///
/// Swing delays every odd-indexed step within its two-step pair: at `swing = 0.0` the pair splits
/// evenly at `1.0`, and at `swing = 0.667` it approaches a 2:1 triplet shuffle.
fn step_position(total_steps: f64, swing: f64) -> (usize, f64) {
    let wrapped = total_steps.rem_euclid(PATTERN_STEPS as f64);
    let pair = (wrapped * 0.5).floor() as usize;
    let pair_phase = wrapped - (pair * 2) as f64;
    let split = 1.0 + swing.clamp(0.0, 0.75) * 0.5;
    if pair_phase < split {
        ((pair * 2) % PATTERN_STEPS, pair_phase / split)
    } else {
        (
            (pair * 2 + 1) % PATTERN_STEPS,
            (pair_phase - split) / (2.0 - split),
        )
    }
}

/// Gain across one 16-step cycle of a trance gate, as `[step, gain]`.
pub fn trance_gate_cycle(pattern: f32, gate: f32, swing: f32, depth: f32) -> TelemetryCurve {
    let steps = GatePattern::from_index(pattern.round().max(0.0) as usize).steps();
    let duty = f64::from(gate.clamp(0.05, 1.0));
    let swing = f64::from(swing.clamp(0.0, 0.75));
    let depth = depth.clamp(0.0, 1.0);
    curve(|along| {
        let x = along * PATTERN_STEPS as f32;
        let pos = f64::from(x).min(PATTERN_STEPS as f64 - 1.0e-6);
        let (step_idx, phase_in_step) = step_position(pos, swing);
        let open = steps[step_idx] && phase_in_step < duty;
        let gain = if open { 1.0 } else { 1.0 - depth };
        [x, gain]
    })
}

/// Tempo-synced rhythmic step gate with preset patterns, gate length, swing and envelope smoothing.
pub struct TranceGate {
    params: ParamBank,
    sample_rate: f32,
    /// Current gate envelope in `0.0..=1.0`, shared across all channels to preserve stereo imaging.
    envelope: f32,
    depth: SmoothedValue,
    telemetry: Telemetry,
}

impl Default for TranceGate {
    fn default() -> Self {
        Self::new()
    }
}

impl TranceGate {
    /// A new trance gate: Classic pattern at 1/16 steps, 50% gate length, 3 ms attack, 15 ms release.
    pub fn new() -> Self {
        let sample_rate = 48_000.0;
        let descriptors = vec![
            ParamDescriptor::new(P_PATTERN, "pattern", "Pattern", 0.0, 0.0, 1.0)
                .with_choices(&PATTERN_CHOICES)
                .with_description("Built-in 16-step rhythmic pattern that controls which steps open the gate."),
            ParamDescriptor::new(P_RATE, "rate", "Rate", 0.0, 0.0, 3.0)
                .with_choices(&RATE_CHOICES)
                .with_description("Note value of each step in the pattern, locked to the song tempo."),
            ParamDescriptor::new(P_GATE, "gate", "Gate", 0.05, 1.0, 0.5)
                .with_unit(ParamUnit::Percent)
                .with_description("Portion of each active step that stays open; lower values sound more staccato, 100% ties consecutive steps."),
            ParamDescriptor::new(P_ATTACK_MS, "attack_ms", "Attack", 0.5, 50.0, 3.0)
                .with_unit(ParamUnit::Milliseconds)
                .with_description("Fade-in time in milliseconds when a step opens, preventing clicks or creating swells."),
            ParamDescriptor::new(P_RELEASE_MS, "release_ms", "Release", 0.5, 100.0, 15.0)
                .with_unit(ParamUnit::Milliseconds)
                .with_description("Fade-out time in milliseconds when a step closes."),
            ParamDescriptor::new(P_SWING, "swing", "Swing", 0.0, 0.75, 0.0)
                .with_unit(ParamUnit::Percent)
                .with_description("Delays every second step for a shuffled groove; 0% is straight."),
            ParamDescriptor::percent(P_DEPTH, "depth", "Depth", 1.0)
                .with_description("How deeply closed steps attenuate the signal; 100% mutes completely, lower values create rhythmic tremolo."),
        ];
        let mut plugin = Self {
            params: ParamBank::new(descriptors),
            sample_rate,
            envelope: 0.0,
            depth: SmoothedValue::new(1.0, DEPTH_SMOOTHING_SECONDS, sample_rate),
            telemetry: Telemetry::with_history(ResonanceKind::Dynamics, [LOW_DB, 0.0, 0.0, 0.0]),
        };
        plugin.snap_to_params();
        plugin
    }

    fn snap_to_params(&mut self) {
        self.depth.snap_to(self.params.at(P_DEPTH));
    }
}

impl Parameterized for TranceGate {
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

impl Effect for TranceGate {
    fn descriptor(&self) -> PluginDescriptor {
        PluginDescriptor::effect(
            "auris.fx.trance_gate",
            "Trance Gate",
            "Chops audio rhythmically to the song tempo using step patterns",
            PluginCategory::Modulation,
        )
    }

    fn prepare(&mut self, ctx: &PrepareContext) {
        self.sample_rate = ctx.sample_rate as f32;
        self.depth
            .set_time(DEPTH_SMOOTHING_SECONDS, self.sample_rate);
        self.telemetry.prepare(self.sample_rate);
        self.reset();
    }

    fn reset(&mut self) {
        self.envelope = 0.0;
        self.telemetry.reset();
        self.snap_to_params();
    }

    fn resonance_monitor(&self) -> Option<Arc<ResonanceMonitor>> {
        Some(self.telemetry.monitor())
    }

    fn process(&mut self, buffer: &mut AudioBuffer, ctx: &ProcessContext) {
        let frames = buffer.frame_count();
        let channels = buffer.channel_count();
        if frames == 0 || channels == 0 {
            return;
        }
        let view = self.telemetry.open(buffer);
        let watching = self.telemetry.watching();

        let pattern_param = self.params.at(P_PATTERN);
        let rate_param = self.params.at(P_RATE);
        let gate_param = self.params.at(P_GATE);
        let swing_param = self.params.at(P_SWING);
        let depth_param = self.params.at(P_DEPTH);

        let pattern = GatePattern::from_index(pattern_param.round() as usize).steps();
        let step_beats = rate_beats(rate_param.round() as usize);
        let gate_duty = f64::from(gate_param);
        let swing = f64::from(swing_param);

        let sample_rate = if self.sample_rate.is_finite() && self.sample_rate > 0.0 {
            self.sample_rate
        } else {
            48_000.0
        };
        let bpm = if ctx.bpm.is_finite() && ctx.bpm > 0.0 {
            ctx.bpm
        } else {
            120.0
        };
        let samples_per_step = f64::from(sample_rate) * 60.0 / bpm * step_beats;
        let inv_samples_per_step = 1.0 / samples_per_step.max(1.0);

        let attack_step =
            1.0 / (self.params.at(P_ATTACK_MS) / MILLISECONDS_PER_SECOND * sample_rate).max(1.0);
        let release_step =
            1.0 / (self.params.at(P_RELEASE_MS) / MILLISECONDS_PER_SECOND * sample_rate).max(1.0);

        self.depth.set_target(depth_param);
        let mut last_step_pos = 0.0f32;
        let mut last_gain = 1.0f32;

        for frame in 0..frames {
            let level = if watching {
                (0..channels)
                    .map(|channel| buffer.channel(channel)[frame].abs())
                    .fold(0.0f32, f32::max)
            } else {
                0.0
            };

            let target = if ctx.is_playing {
                let sample_pos = ctx.playhead_samples + frame as u64;
                let total_steps = sample_pos as f64 * inv_samples_per_step;
                last_step_pos = total_steps.rem_euclid(PATTERN_STEPS as f64) as f32;
                let (step_idx, phase_in_step) = step_position(total_steps, swing);
                if pattern[step_idx] && phase_in_step < gate_duty {
                    1.0
                } else {
                    0.0
                }
            } else {
                // Leave the gate open when the transport is stopped so auditioning and tails pass through.
                last_step_pos = 0.0;
                1.0
            };

            if target > self.envelope {
                self.envelope = (self.envelope + attack_step).min(target);
            } else if target < self.envelope {
                self.envelope = (self.envelope - release_step).max(target);
            }

            let depth = self.depth.next_value();
            let gain = 1.0 - depth * (1.0 - self.envelope);
            last_gain = gain;
            for channel in 0..channels {
                buffer.channel_mut(channel)[frame] *= gain;
            }
            if watching {
                self.telemetry
                    .record([level_db(level), level_db(gain), 0.0, 0.0]);
            }
        }

        self.telemetry.close(buffer, view, |frame, history| {
            frame.curve = trance_gate_cycle(pattern_param, gate_param, swing_param, depth_param);
            frame.curve_len = RESONANCE_CURVE;
            frame.trace_len = history.write([0, 1], &mut frame.trace);
            let [heard, ..] = history.now();
            frame.values = [
                heard,
                level_db(last_gain),
                last_step_pos,
                pattern_param,
                rate_param,
                gate_param,
                swing_param,
                depth_param,
            ];
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SR: f64 = 48_000.0;

    fn dc_buffer(frames: usize) -> AudioBuffer {
        let mut buffer = AudioBuffer::stereo(frames, SR);
        for channel in buffer.channels_mut() {
            channel.fill(1.0);
        }
        buffer
    }

    #[test]
    fn straight_pattern_chops_each_step_according_to_gate_duty() {
        // At 120 BPM and 1/16 rate, one step is 0.125 s = 6,000 samples.
        let step_samples = 6_000usize;
        let frames = step_samples * 4;
        let mut gate = TranceGate::new();
        gate.set_param_by_key("pattern", 0.0); // Straight
        gate.set_param_by_key("rate", 3.0); // 1/16
        gate.set_param_by_key("gate", 0.5); // 50% duty -> open 0..3000, closed 3000..6000
        gate.set_param_by_key("attack_ms", 1.0);
        gate.set_param_by_key("release_ms", 1.0);
        gate.set_param_by_key("depth", 1.0);
        gate.prepare(&PrepareContext::new(SR, frames, 2));

        let mut buffer = dc_buffer(frames);
        gate.process(
            &mut buffer,
            &ProcessContext::realtime(SR, frames, 0, 120.0, true),
        );

        // Well inside the open half of each step, gain must be 1.0; well inside the closed half, 0.0.
        for step in 0..4 {
            let base = step * step_samples;
            assert!(
                (buffer.channel(0)[base + 1_500] - 1.0).abs() < 1.0e-5,
                "step {step} open region was {}",
                buffer.channel(0)[base + 1_500]
            );
            assert!(
                buffer.channel(0)[base + 4_500].abs() < 1.0e-5,
                "step {step} closed region was {}",
                buffer.channel(0)[base + 4_500]
            );
            // Stereo channels receive identical gain.
            assert_eq!(
                buffer.channel(0)[base + 1_500],
                buffer.channel(1)[base + 1_500]
            );
        }
    }

    #[test]
    fn offbeat_pattern_mutes_downbeats_and_opens_upbeats() {
        let step_samples = 6_000usize;
        let frames = step_samples * 4;
        let mut gate = TranceGate::new();
        gate.set_param_by_key("pattern", 2.0); // Offbeat
        gate.set_param_by_key("rate", 3.0); // 1/16
        gate.set_param_by_key("gate", 0.5);
        gate.set_param_by_key("attack_ms", 1.0);
        gate.set_param_by_key("release_ms", 1.0);
        gate.prepare(&PrepareContext::new(SR, frames, 1));

        let mut buffer = AudioBuffer::new(1, frames, SR);
        buffer.channel_mut(0).fill(1.0);
        gate.process(
            &mut buffer,
            &ProcessContext::realtime(SR, frames, 0, 120.0, true),
        );

        // Steps 0 and 2 are inactive; steps 1 and 3 are active.
        assert!(buffer.channel(0)[1_500].abs() < 1.0e-5);
        assert!((buffer.channel(0)[step_samples + 1_500] - 1.0).abs() < 1.0e-5);
        assert!(buffer.channel(0)[step_samples * 2 + 1_500].abs() < 1.0e-5);
        assert!((buffer.channel(0)[step_samples * 3 + 1_500] - 1.0).abs() < 1.0e-5);
    }

    #[test]
    fn full_gate_ties_consecutive_active_steps() {
        let step_samples = 6_000usize;
        let frames = step_samples * 3;
        let mut gate = TranceGate::new();
        gate.set_param_by_key("pattern", 0.0); // Straight (all steps active)
        gate.set_param_by_key("rate", 3.0); // 1/16
        gate.set_param_by_key("gate", 1.0); // 100% duty
        gate.set_param_by_key("attack_ms", 1.0);
        gate.set_param_by_key("release_ms", 1.0);
        gate.prepare(&PrepareContext::new(SR, frames, 1));

        let mut buffer = AudioBuffer::new(1, frames, SR);
        buffer.channel_mut(0).fill(1.0);
        gate.process(
            &mut buffer,
            &ProcessContext::realtime(SR, frames, 0, 120.0, true),
        );

        // After the initial 1 ms (48 samples) attack, every sample stays at 1.0 across step boundaries.
        for (n, &sample) in buffer.channel(0).iter().enumerate().skip(100) {
            assert!(
                (sample - 1.0).abs() < 1.0e-5,
                "frame {n} dipped to {sample} at 100% gate"
            );
        }
    }

    #[test]
    fn depth_scales_attenuation_when_closed() {
        let step_samples = 6_000usize;
        let frames = step_samples * 2;
        let mut gate = TranceGate::new();
        gate.set_param_by_key("pattern", 2.0); // Offbeat -> step 0 is closed
        gate.set_param_by_key("rate", 3.0);
        gate.set_param_by_key("depth", 0.5);
        gate.prepare(&PrepareContext::new(SR, frames, 1));

        let mut buffer = AudioBuffer::new(1, frames, SR);
        buffer.channel_mut(0).fill(1.0);
        gate.process(
            &mut buffer,
            &ProcessContext::realtime(SR, frames, 0, 120.0, true),
        );

        // Closed step at 50% depth attenuates to 0.5 instead of silence.
        assert!((buffer.channel(0)[1_500] - 0.5).abs() < 1.0e-4);
    }

    #[test]
    fn swing_delays_odd_steps() {
        // With swing = 0.5, the split within a 2-step pair moves from 1.0 to 1.25.
        let (step_at_1, _) = step_position(1.0, 0.5);
        assert_eq!(step_at_1, 0, "at 1.0 steps with swing, still in step 0");
        let (step_at_1_3, _) = step_position(1.3, 0.5);
        assert_eq!(step_at_1_3, 1, "past 1.25 steps, enters delayed step 1");
    }

    #[test]
    fn transport_stopped_keeps_gate_open() {
        let frames = 4_800;
        let mut gate = TranceGate::new();
        gate.set_param_by_key("pattern", 2.0); // Offbeat -> step 0 would be muted if playing
        gate.set_param_by_key("attack_ms", 1.0);
        gate.prepare(&PrepareContext::new(SR, frames, 1));

        let mut buffer = AudioBuffer::new(1, frames, SR);
        buffer.channel_mut(0).fill(1.0);
        gate.process(
            &mut buffer,
            &ProcessContext::realtime(SR, frames, 0, 120.0, false),
        );

        assert!((buffer.channel(0)[frames - 1] - 1.0).abs() < 1.0e-5);
    }
}
