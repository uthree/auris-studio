//! `auris.fx.gate` — closes below a threshold: cuts the hiss between hits and chops tails short.
//!
//! The gate opens when the louder channel crosses the threshold, stays open for the hold time
//! after it last did, and then closes over the release time down to the range (full silence at
//! the bottom of it, a duck above). Opening and closing are straight ramps across the whole range,
//! so a closed gate is closed, not a tail that decays for ever. Every channel gets the same gain, so the stereo image does not
//! wander as one side opens before the other. The detector and the gain move per sample, so the
//! result is the same however the host divides the stream.
//!
//! Watched, it publishes [`ResonanceKind::Dynamics`]. The values are the level now, the gain now,
//! the threshold, the range, what the gate is doing — zero closed, one closing, two held open,
//! three open — and how much of the hold is left, from one to zero.

use std::sync::Arc;

use auris_core::AudioBuffer;
use auris_core::param::{ParamDescriptor, ParamId, db_to_gain};
use auris_core::plugin::{
    Effect, Parameterized, PluginCategory, PluginDescriptor, PrepareContext, ProcessContext,
};
use auris_core::resonance::{RESONANCE_CURVE, ResonanceKind, ResonanceMonitor};

use crate::bank::ParamBank;
use crate::telemetry::{LOW_DB, Telemetry, TelemetryCurve, level_curve, level_db};

const P_THRESHOLD_DB: u32 = 0;
const P_ATTACK_MS: u32 = 1;
const P_HOLD_MS: u32 = 2;
const P_RELEASE_MS: u32 = 3;
const P_RANGE_DB: u32 = 4;

/// A noise gate with hold and a floor.
pub struct Gate {
    params: ParamBank,
    sample_rate: f32,
    gain: f32,
    /// Samples left before the gate may start to close.
    hold_left: usize,
    telemetry: Telemetry,
}

/// What a gate lets out for every steady level, as `[in, out]` in dBFS: everything from the
/// threshold up, and what the range leaves of anything under it.
pub fn gate_curve_db(threshold_db: f32, range_db: f32) -> TelemetryCurve {
    let closed_db = level_db(closed_gain(range_db));
    level_curve(|level| {
        if level >= threshold_db {
            level
        } else {
            level + closed_db
        }
    })
}

/// The gain of a closed gate.
fn closed_gain(range_db: f32) -> f32 {
    // The bottom of the range is silence rather than -80 dB of leakage.
    if range_db <= -80.0 {
        0.0
    } else {
        db_to_gain(range_db)
    }
}

impl Default for Gate {
    fn default() -> Self {
        Self::new()
    }
}

impl Gate {
    /// A new gate: opens at -40 dBFS, holds 20 ms, closes over 100 ms to silence.
    pub fn new() -> Self {
        let descriptors = vec![
            ParamDescriptor::decibels(
                P_THRESHOLD_DB,
                "threshold_db",
                "Threshold",
                -80.0,
                0.0,
                -40.0,
            )
            .with_description("Input level in dBFS above which the gate opens to let audio through."),
            ParamDescriptor::new(P_ATTACK_MS, "attack_ms", "Attack", 0.1, 50.0, 1.0)
                .with_description("How quickly the gate opens once the signal exceeds the threshold (ms)."),
            ParamDescriptor::new(P_HOLD_MS, "hold_ms", "Hold", 0.0, 500.0, 20.0)
                .with_description("Minimum time in milliseconds the gate stays open after falling below threshold."),
            ParamDescriptor::new(P_RELEASE_MS, "release_ms", "Release", 5.0, 2_000.0, 100.0)
                .with_description("How smoothly the gate closes back down after the hold time expires (ms)."),
            ParamDescriptor::decibels(P_RANGE_DB, "range_db", "Range", -80.0, 0.0, -80.0)
                .with_description("Maximum attenuation applied when closed; −80 dB silences completely, gentler values act as an expander."),
        ];
        Self {
            params: ParamBank::new(descriptors),
            sample_rate: 48_000.0,
            gain: 0.0,
            hold_left: 0,
            // At rest a gate is shut, so what a row of the history keeps is how far it opened:
            // a hit shorter than a row still shows as one that got through.
            telemetry: Telemetry::with_history(ResonanceKind::Dynamics, [LOW_DB, LOW_DB, 0.0, 0.0]),
        }
    }
}

impl Parameterized for Gate {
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

impl Effect for Gate {
    fn descriptor(&self) -> PluginDescriptor {
        PluginDescriptor::effect(
            "auris.fx.gate",
            "Gate",
            "Silences the signal below a threshold, with hold, release and a floor",
            PluginCategory::Dynamics,
        )
    }

    fn prepare(&mut self, ctx: &PrepareContext) {
        self.sample_rate = ctx.sample_rate as f32;
        self.telemetry.prepare(self.sample_rate);
        self.reset();
    }

    fn reset(&mut self) {
        self.gain = closed_gain(self.params.at(P_RANGE_DB));
        self.hold_left = 0;
        self.telemetry.reset();
    }

    fn process(&mut self, buffer: &mut AudioBuffer, _ctx: &ProcessContext) {
        let view = self.telemetry.open(buffer);
        let watching = self.telemetry.watching();
        let (threshold_db, range_db) = (self.params.at(P_THRESHOLD_DB), self.params.at(P_RANGE_DB));
        let threshold = db_to_gain(threshold_db);
        let rate = self.sample_rate;
        let hold = (self.params.at(P_HOLD_MS) / 1_000.0 * rate) as usize;
        let closed = closed_gain(range_db);
        // Per-sample steps that cross the whole range in the attack and release times.
        let step = |ms: f32| (1.0 - closed) / (ms / 1_000.0 * rate).max(1.0);
        let (rise, fall) = (
            step(self.params.at(P_ATTACK_MS)),
            step(self.params.at(P_RELEASE_MS)),
        );
        for frame in 0..buffer.frame_count() {
            let level = (0..buffer.channel_count())
                .map(|channel| buffer.channel(channel)[frame].abs())
                .fold(0.0f32, f32::max);
            if level >= threshold {
                self.hold_left = hold;
            }
            self.gain = if level >= threshold || self.hold_left > 0 {
                (self.gain + rise).min(1.0)
            } else {
                (self.gain - fall).max(closed)
            };
            self.hold_left = self.hold_left.saturating_sub(1);
            for channel in 0..buffer.channel_count() {
                buffer.channel_mut(channel)[frame] *= self.gain;
            }
            if watching {
                self.telemetry
                    .record([level_db(level), level_db(self.gain), 0.0, 0.0]);
            }
        }

        let (gain, hold_left) = (self.gain, self.hold_left);
        self.telemetry.close(buffer, view, |frame, history| {
            frame.curve = gate_curve_db(threshold_db, range_db);
            frame.curve_len = RESONANCE_CURVE;
            frame.trace_len = history.write([0, 1], &mut frame.trace);
            let [level, ..] = history.now();
            let doing = if level >= threshold_db {
                3.0
            } else if hold_left > 0 {
                2.0
            } else if gain > closed {
                1.0
            } else {
                0.0
            };
            let held = hold_left as f32 / hold.max(1) as f32;
            frame.values[..6].copy_from_slice(&[
                level,
                level_db(gain),
                threshold_db,
                range_db,
                doing,
                held.min(1.0),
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

    const SR: f64 = 48_000.0;

    #[test]
    fn a_hit_passes_and_the_hiss_after_it_is_cut() {
        let frames = 48_000;
        let mut gate = Gate::new();
        gate.prepare(&PrepareContext::new(SR, frames, 1));
        let mut buffer = AudioBuffer::new(1, frames, SR);
        for (n, sample) in buffer.channel_mut(0).iter_mut().enumerate() {
            let hiss = ((n * 7_919) % 101) as f32 / 101.0 - 0.5;
            let tone = if n < 4_800 {
                (std::f32::consts::TAU * 200.0 * n as f32 / SR as f32).sin() * 0.5
            } else {
                0.0
            };
            // -46 dBFS of hiss, under the -40 dB threshold.
            *sample = tone + hiss * 0.01;
        }
        gate.process(
            &mut buffer,
            &ProcessContext::realtime(SR, frames, 0, 120.0, true),
        );
        let peak = |from: usize, to: usize| {
            buffer.channel(0)[from..to]
                .iter()
                .fold(0.0f32, |peak, s| peak.max(s.abs()))
        };
        assert!(peak(480, 4_800) > 0.45, "the hit passes");
        assert!(peak(24_000, 48_000) < 1e-6, "the hiss is gone");
    }

    #[test]
    fn it_says_that_it_is_open_then_held_then_closing_then_closed() {
        let block = 1_600;
        let mut gate = Gate::new();
        gate.set_param_by_key("hold_ms", 100.0);
        gate.set_param_by_key("release_ms", 200.0);
        gate.prepare(&PrepareContext::new(SR, block, 1));
        let monitor = watch(&gate);
        let mut stages = Vec::new();
        for index in 0..20 {
            let level = if index < 3 { 0.5 } else { 0.0 };
            let mut buffer = AudioBuffer::from_planar(vec![vec![level; block]], SR).unwrap();
            let ctx = ProcessContext::realtime(SR, block, 0, 120.0, true);
            gate.process(&mut buffer, &ctx);
            let [_, gain, _, _, doing, held, ..] = monitor.read().unwrap().values;
            match doing as u32 {
                3 => assert!(gain == 0.0 && held > 0.0, "{gain} dB, {held}"),
                2 => assert!(gain == 0.0 && held > 0.0 && held < 1.0, "{gain} dB, {held}"),
                1 => assert!(gain < 0.0 && gain > LOW_DB && held == 0.0, "{gain} dB"),
                _ => assert_eq!((gain, held), (LOW_DB, 0.0)),
            }
            if stages.last() != Some(&doing) {
                stages.push(doing);
            }
        }
        assert_eq!(stages, [3.0, 2.0, 1.0, 0.0]);
    }

    #[test]
    fn the_curve_lets_the_loud_through_and_the_range_out_of_the_rest() {
        for [level, out] in gate_curve_db(-40.0, -30.0) {
            let expected = if level >= -40.0 { level } else { level - 30.0 };
            assert!(
                (out - expected.max(LOW_DB)).abs() < 1.0e-3,
                "{level}: {out}"
            );
        }
        // The bottom of the range is silence.
        assert_eq!(gate_curve_db(-40.0, -80.0)[0][1], LOW_DB);
        assert_eq!(gate_curve_db(0.0, -80.0)[100][1], LOW_DB);
    }
}
