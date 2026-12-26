//! `auris.fx.transient` — turns the attack and the body of each hit up or down, at any level.
//!
//! A compressor reacts to how *loud* something is; a transient shaper reacts to how fast it is
//! *changing*, so a soft hit and a hard one get the same treatment. It follows the level twice:
//! a fast follower that tracks every attack, and a slow one that lags behind. While the fast one
//! is above the slow one a hit is starting, and the gap (in decibels) scales the attack gain;
//! while a slow-release follower sits above the fast one the hit is ringing out, and that gap
//! scales the sustain gain. Punchier drums, tighter booms, snappier footsteps — or the reverse.
//!
//! Watched, it publishes [`ResonanceKind::Dynamics`], with a second history where the others of
//! that kind have a curve: what comes out does not depend on what goes in alone, so there is no
//! curve to draw. The curve is a history of the fast and the slow follower and the trace one of
//! the sustain follower and the gain. The values are those four now, in that order, and then the
//! attack, sustain and output gains they are scaled by.

use std::sync::Arc;

use auris_core::AudioBuffer;
use auris_core::param::{ParamDescriptor, ParamId, db_to_gain, gain_to_db};
use auris_core::plugin::{
    Effect, Parameterized, PluginCategory, PluginDescriptor, PrepareContext, ProcessContext,
};
use auris_core::resonance::{ResonanceKind, ResonanceMonitor};

use crate::bank::ParamBank;
use crate::smooth::one_pole_coefficient;
use crate::telemetry::{LOW_DB, Telemetry, level_db};

const P_ATTACK_DB: u32 = 0;
const P_SUSTAIN_DB: u32 = 1;
const P_OUTPUT_DB: u32 = 2;

/// The fast follower: rises in a millisecond, falls in fifty — slow enough that it ripples by
/// under two decibels on a steady 50 Hz tone.
const FAST_ATTACK: f32 = 0.001;
const FAST_RELEASE: f32 = 0.050;
/// The slow follower: rises in twenty milliseconds, so it lags every attack by about that much.
const SLOW_ATTACK: f32 = 0.020;
/// The sustain follower: rises fast but falls over a second, so it stays above the fast
/// follower for as long as a hit is decaying.
const SUSTAIN_RELEASE: f32 = 1.0;

/// A gap between followers this small, in decibels, is the ripple of a steady tone rather than a
/// hit starting or ringing out, and shapes nothing.
const DEAD_ZONE_DB: f32 = 3.0;
/// How far past the dead zone, in decibels, the gap has to open for the full gain to apply.
const FULL_SCALE_GAP_DB: f32 = 6.0;

/// Below this the followers are silence and nothing is shaped, in dBFS.
const FLOOR_DB: f32 = -90.0;

/// Attack and sustain gains driven by how fast the level is changing.
pub struct TransientShaper {
    params: ParamBank,
    sample_rate: f32,
    fast: f32,
    slow: f32,
    sustain: f32,
    coefficients: [f32; 4],
    telemetry: Telemetry,
}

impl Default for TransientShaper {
    fn default() -> Self {
        Self::new()
    }
}

impl TransientShaper {
    /// A new shaper: six decibels more attack, sustain unchanged.
    pub fn new() -> Self {
        let descriptors = vec![
            ParamDescriptor::decibels(P_ATTACK_DB, "attack_db", "Attack", -24.0, 24.0, 6.0)
                .with_description("Boosts (+) or softens (−) the initial percussive transient of each hit in dB."),
            ParamDescriptor::decibels(P_SUSTAIN_DB, "sustain_db", "Sustain", -24.0, 24.0, 0.0)
                .with_description("Boosts (+) or tightens (−) the body and decay tail following each transient in dB."),
            ParamDescriptor::decibels(P_OUTPUT_DB, "output_db", "Output", -24.0, 12.0, 0.0)
                .with_description("Post-shaper output trim in dB."),
        ];
        let mut plugin = Self {
            params: ParamBank::new(descriptors),
            sample_rate: 48_000.0,
            fast: 0.0,
            slow: 0.0,
            sustain: 0.0,
            coefficients: [0.0; 4],
            telemetry: Telemetry::with_history(
                ResonanceKind::Dynamics,
                [LOW_DB, LOW_DB, LOW_DB, 0.0],
            ),
        };
        plugin.set_rate(48_000.0);
        plugin
    }

    fn set_rate(&mut self, sample_rate: f32) {
        self.sample_rate = sample_rate;
        self.coefficients = [FAST_ATTACK, FAST_RELEASE, SLOW_ATTACK, SUSTAIN_RELEASE]
            .map(|seconds| one_pole_coefficient(seconds, sample_rate));
    }
}

/// One step of a peak follower with separate rise and fall coefficients.
#[inline]
fn follow(state: f32, input: f32, rise: f32, fall: f32) -> f32 {
    let coefficient = if input > state { rise } else { fall };
    input + (state - input) * coefficient
}

impl Parameterized for TransientShaper {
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

impl Effect for TransientShaper {
    fn descriptor(&self) -> PluginDescriptor {
        PluginDescriptor::effect(
            "auris.fx.transient",
            "Transient Shaper",
            "Turns the attack and the sustain of each hit up or down, whatever its level",
            PluginCategory::Dynamics,
        )
    }

    fn prepare(&mut self, ctx: &PrepareContext) {
        self.set_rate(ctx.sample_rate as f32);
        self.telemetry.prepare(self.sample_rate);
        self.reset();
    }

    fn reset(&mut self) {
        self.telemetry.reset();
        self.fast = 0.0;
        self.slow = 0.0;
        self.sustain = 0.0;
    }

    fn process(&mut self, buffer: &mut AudioBuffer, _ctx: &ProcessContext) {
        let view = self.telemetry.open(buffer);
        let watching = self.telemetry.watching();
        let attack_db = self.params.at(P_ATTACK_DB);
        let sustain_db = self.params.at(P_SUSTAIN_DB);
        let output_db = self.params.at(P_OUTPUT_DB);
        let output = db_to_gain(output_db);
        let [fast_rise, fast_fall, slow_rise, sustain_fall] = self.coefficients;
        for frame in 0..buffer.frame_count() {
            let level = (0..buffer.channel_count())
                .map(|channel| buffer.channel(channel)[frame].abs())
                .fold(0.0f32, f32::max);
            self.fast = follow(self.fast, level, fast_rise, fast_fall);
            // The slow follower falls with the fast one, so it only lags on the way up.
            self.slow = follow(self.slow, level, slow_rise, fast_fall);
            self.sustain = follow(self.sustain, level, fast_rise, sustain_fall);
            let fast_db = gain_to_db(self.fast).max(FLOOR_DB);
            let rising = share(fast_db - gain_to_db(self.slow).max(FLOOR_DB));
            let ringing = share(gain_to_db(self.sustain).max(FLOOR_DB) - fast_db);
            let shaped_db = attack_db * rising + sustain_db * ringing;
            let gain = db_to_gain(shaped_db) * output;
            for channel in 0..buffer.channel_count() {
                buffer.channel_mut(channel)[frame] *= gain;
            }
            if watching {
                self.telemetry.record([
                    level_db(self.fast),
                    level_db(self.slow),
                    level_db(self.sustain),
                    shaped_db,
                ]);
            }
        }

        self.telemetry.close(buffer, view, |frame, history| {
            frame.curve_len = history.write([0, 1], &mut frame.curve);
            frame.trace_len = history.write([2, 3], &mut frame.trace);
            let [fast, slow, sustain, shaped] = history.now();
            frame.values[..7].copy_from_slice(&[
                fast, slow, sustain, shaped, attack_db, sustain_db, output_db,
            ]);
        });
    }

    fn resonance_monitor(&self) -> Option<Arc<ResonanceMonitor>> {
        Some(self.telemetry.monitor())
    }
}

/// How much of the attack or sustain gain a gap between followers earns: none inside the dead
/// zone, all of it once the gap is [`FULL_SCALE_GAP_DB`] past it.
fn share(gap_db: f32) -> f32 {
    ((gap_db - DEAD_ZONE_DB) / FULL_SCALE_GAP_DB).clamp(0.0, 1.0)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::telemetry::watch;

    const SR: f64 = 48_000.0;

    /// A 200 Hz hit that starts at once and decays over half a second, its RMS over the first
    /// 10 ms and over 100..400 ms after shaping with `attack_db` and `sustain_db`.
    fn shaped(attack_db: f32, sustain_db: f32) -> (f32, f32) {
        let frames = 24_000;
        let mut shaper = TransientShaper::new();
        shaper.set_param_by_key("attack_db", attack_db);
        shaper.set_param_by_key("sustain_db", sustain_db);
        shaper.prepare(&PrepareContext::new(SR, frames, 1));
        let mut buffer = AudioBuffer::new(1, frames, SR);
        for (n, sample) in buffer.channel_mut(0).iter_mut().enumerate() {
            let t = n as f64 / SR;
            *sample = ((std::f64::consts::TAU * 200.0 * t).sin() * (-t * 8.0).exp() * 0.5) as f32;
        }
        shaper.process(
            &mut buffer,
            &ProcessContext::realtime(SR, frames, 0, 120.0, true),
        );
        let rms = |from: usize, to: usize| {
            let part = &buffer.channel(0)[from..to];
            (part.iter().map(|s| s * s).sum::<f32>() / part.len() as f32).sqrt()
        };
        (rms(0, 480), rms(4_800, 19_200))
    }

    #[test]
    fn attack_raises_the_onset_and_sustain_the_tail() {
        let (onset, tail) = shaped(0.0, 0.0);
        let (punchy_onset, punchy_tail) = shaped(12.0, 0.0);
        assert!(
            gain_to_db(punchy_onset / onset) > 6.0,
            "{punchy_onset} vs {onset}"
        );
        assert!(gain_to_db(punchy_tail / tail).abs() < 1.0);
        let (_, dry_tail) = shaped(0.0, -12.0);
        assert!(gain_to_db(dry_tail / tail) < -6.0, "{dry_tail} vs {tail}");
    }

    #[test]
    fn a_steady_bass_tone_is_left_alone() {
        let frames = 48_000;
        let mut shaper = TransientShaper::new();
        shaper.set_param_by_key("attack_db", 12.0);
        shaper.set_param_by_key("sustain_db", 12.0);
        shaper.prepare(&PrepareContext::new(SR, frames, 1));
        let mut buffer = AudioBuffer::new(1, frames, SR);
        for (n, sample) in buffer.channel_mut(0).iter_mut().enumerate() {
            *sample = (std::f64::consts::TAU * 50.0 * n as f64 / SR).sin() as f32 * 0.5;
        }
        let dry = buffer.clone();
        shaper.process(
            &mut buffer,
            &ProcessContext::realtime(SR, frames, 0, 120.0, true),
        );
        let rms = |b: &AudioBuffer| {
            let part = &b.channel(0)[24_000..48_000];
            (part.iter().map(|s| s * s).sum::<f32>() / part.len() as f32).sqrt()
        };
        let change = gain_to_db(rms(&buffer) / rms(&dry));
        assert!(change.abs() < 0.5, "a held 50 Hz tone moved by {change} dB");
    }

    #[test]
    fn a_hit_is_seen_as_the_followers_parting() {
        let frames = 96_000;
        let mut shaper = TransientShaper::new();
        shaper.set_param_by_key("attack_db", 12.0);
        shaper.prepare(&PrepareContext::new(SR, frames, 1));
        let monitor = watch(&shaper);
        // One second of a quiet tone, and then a hit over it.
        let mut buffer = AudioBuffer::new(1, frames, SR);
        for (n, sample) in buffer.channel_mut(0).iter_mut().enumerate() {
            let t = n as f32 / SR as f32;
            let hit = if n >= 48_000 {
                (-(t - 1.0) * 8.0).exp() * 0.5
            } else {
                0.0
            };
            *sample = (std::f32::consts::TAU * 200.0 * t).sin() * (0.01 + hit);
        }
        shaper.process(
            &mut buffer,
            &ProcessContext::realtime(SR, frames, 0, 120.0, true),
        );

        let frame = monitor.read().unwrap();
        assert_eq!(frame.curve_len, frame.trace_len);
        let rows = &frame.trace[..frame.trace_len];
        // The quiet tone began from nothing, which was a hit of its own.
        let hit = (8..rows.len()).find(|row| rows[*row][1] > 6.0).unwrap();
        let when = auris_core::resonance::history_seconds(hit, rows.len());
        assert!((when + 1.0).abs() < 0.05, "it was {when} s ago");
        let [fast, slow] = frame.curve[hit];
        assert!(fast > slow + 3.0, "fast {fast} dB, slow {slow} dB");
        // Half a second earlier there was nothing to tell apart.
        assert!(rows[hit - 16][1].abs() < 1.0);
        assert_eq!(frame.values[4..7], [12.0, 0.0, 0.0]);
    }
}
