//! `auris.fx.gain` — level, stereo position and stereo width.
//!
//! Watched, it publishes [`ResonanceKind::Stereo`]. The values are the gain in decibels as it
//! glides, the pan, the width as it glides, whether the polarity is turned over, how alike the
//! two sides are going in and coming out — one for the same, minus one for opposite — and what
//! the pan makes of the left side and of the right. One channel of sound is on both sides.

use std::sync::Arc;

use auris_core::AudioBuffer;
use auris_core::param::{ParamDescriptor, ParamId, ParamUnit, db_to_gain, gain_to_db, pan_gains};
use auris_core::plugin::{
    Effect, Parameterized, PluginCategory, PluginDescriptor, PrepareContext, ProcessContext,
};
use auris_core::resonance::{ResonanceFrame, ResonanceKind, ResonanceMonitor};

use crate::bank::ParamBank;
use crate::smooth::{SmoothedValue, one_pole_coefficient};
use crate::telemetry::{Telemetry, TelemetryCurve, stride};

const P_GAIN_DB: u32 = 0;
const P_PAN: u32 = 1;
const P_WIDTH: u32 = 2;
const P_INVERT: u32 = 3;

/// Ramp time for gain and pan moves. Long enough to remove the step discontinuity that causes
/// zipper noise, short enough that a fader still feels immediate.
const SMOOTHING_SECONDS: f32 = 0.020;

/// Compensation applied to [`pan_gains`], whose constant-power law is `1/sqrt(2)` per side at
/// centre. A utility plugin has to be transparent at its defaults, so centre pan is normalised
/// to unity here; the trade-off is the usual +3 dB at the extremes.
const CENTRE_COMPENSATION: f32 = std::f32::consts::SQRT_2;

/// What becomes of the two sides: how much of the left and of the right there is in the left
/// that comes out, and then in the right.
pub fn stereo_matrix(gain_db: f32, pan: f32, width: f32, invert: bool) -> [[f32; 2]; 2] {
    let gain = db_to_gain(gain_db) * if invert { -1.0 } else { 1.0 };
    let (left, right) = side_gains(pan);
    // What width leaves of a side on its own side, and what it moves to the other.
    let (own, other) = (0.5 + 0.5 * width, 0.5 - 0.5 * width);
    [
        [own, other].map(|share| share * gain * left),
        [other, own].map(|share| share * gain * right),
    ]
}

/// What the pan makes of the left side and of the right.
fn side_gains(pan: f32) -> (f32, f32) {
    let (left, right) = pan_gains(pan);
    (left * CENTRE_COMPENSATION, right * CENTRE_COMPENSATION)
}

/// How far back [`Likeness`] remembers, in seconds: long enough that a bass note does not swing it.
const LIKENESS_SECONDS: f32 = 0.1;

/// How alike the two sides of a sound have been over the last moments, whatever its level.
#[derive(Clone, Copy, Default)]
struct Likeness {
    left: f32,
    right: f32,
    both: f32,
}

impl Likeness {
    #[inline]
    fn feed(&mut self, left: f32, right: f32, keep: f32) {
        self.left = crate::settled(self.left * keep + left * left);
        self.right = crate::settled(self.right * keep + right * right);
        self.both = crate::settled(self.both * keep + left * right);
    }

    /// One for the same, zero for unrelated, minus one for opposite; and zero for silence on
    /// either side, which is not like anything.
    fn get(&self) -> f32 {
        let power = (self.left * self.right).sqrt();
        if power > 1.0e-9 {
            (self.both / power).clamp(-1.0, 1.0)
        } else {
            0.0
        }
    }
}

/// Writes samples spread over a block down as `[left, right]`, and answers how many there are.
fn pairs(buffer: &AudioBuffer, into: &mut TelemetryCurve) -> usize {
    let taken = (0..buffer.frame_count()).step_by(stride(buffer.frame_count()));
    let len = taken.len();
    let left = buffer.channel(0);
    let right = buffer.channel(buffer.channel_count().min(2) - 1);
    for (point, frame) in into.iter_mut().zip(taken) {
        *point = [left[frame], right[frame]].map(crate::settled);
    }
    len
}

/// Gain, pan, stereo width and polarity.
pub struct GainPan {
    params: ParamBank,
    gain: SmoothedValue,
    left: SmoothedValue,
    right: SmoothedValue,
    polarity: SmoothedValue,
    width: SmoothedValue,
    sample_rate: f32,
    /// How alike the sides are going in and coming out, kept only while somebody is looking.
    likeness: [Likeness; 2],
    telemetry: Telemetry,
}

impl Default for GainPan {
    fn default() -> Self {
        Self::new()
    }
}

impl GainPan {
    /// A new instance at its default settings (unity gain, centred, unchanged width).
    pub fn new() -> Self {
        let sample_rate = 48_000.0;
        let descriptors = vec![
            ParamDescriptor::decibels(P_GAIN_DB, "gain_db", "Gain", -60.0, 12.0, 0.0)
                .with_description("Output level adjustment in dB; useful for trim automation without moving the main fader."),
            ParamDescriptor::new(P_PAN, "pan", "Pan", -1.0, 1.0, 0.0)
                .with_unit(ParamUnit::Pan)
                .with_description("Stereo balance from hard left (−1) through centre (0) to hard right (+1)."),
            ParamDescriptor::new(P_WIDTH, "width", "Width", 0.0, 2.0, 1.0)
                .with_description("Stereo spread: 0% collapses to mono, 100% is unchanged, up to 200% widens the sides."),
            ParamDescriptor::toggle(P_INVERT, "invert", "Phase Invert", false)
                .with_description("Flips signal polarity by 180 degrees to resolve phase cancellation between layered tracks."),
        ];
        let mut plugin = Self {
            params: ParamBank::new(descriptors),
            gain: SmoothedValue::new(1.0, SMOOTHING_SECONDS, sample_rate),
            left: SmoothedValue::new(1.0, SMOOTHING_SECONDS, sample_rate),
            right: SmoothedValue::new(1.0, SMOOTHING_SECONDS, sample_rate),
            polarity: SmoothedValue::new(1.0, SMOOTHING_SECONDS, sample_rate),
            width: SmoothedValue::new(1.0, SMOOTHING_SECONDS, sample_rate),
            sample_rate,
            likeness: [Likeness::default(); 2],
            telemetry: Telemetry::new(ResonanceKind::Stereo),
        };
        plugin.snap_to_params();
        plugin
    }

    fn snap_to_params(&mut self) {
        self.gain.snap_to(db_to_gain(self.params.at(P_GAIN_DB)));
        let (left, right) = side_gains(self.params.at(P_PAN));
        self.left.snap_to(left);
        self.right.snap_to(right);
        self.polarity.snap_to(if self.params.flag(P_INVERT) {
            -1.0
        } else {
            1.0
        });
        self.width.snap_to(self.params.at(P_WIDTH));
    }

    /// Hands over what `view` was opened for, now that the block has been through.
    fn publish(&mut self, buffer: &AudioBuffer, view: Option<ResonanceFrame>) {
        let gain_db = gain_to_db(self.gain.current());
        let (pan, width) = (self.params.at(P_PAN), self.width.current());
        let invert = f32::from(u8::from(self.params.flag(P_INVERT)));
        let [going_in, coming_out] = self.likeness.map(|likeness| likeness.get());
        let (left, right) = (self.left.current(), self.right.current());
        self.telemetry.close(buffer, view, |frame, _| {
            frame.trace_len = pairs(buffer, &mut frame.trace);
            frame.values = [
                gain_db, pan, width, invert, going_in, coming_out, left, right,
            ];
        });
    }
}

impl Parameterized for GainPan {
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

impl Effect for GainPan {
    fn descriptor(&self) -> PluginDescriptor {
        PluginDescriptor::effect(
            "auris.fx.gain",
            "Gain & Pan",
            "Level, stereo position, stereo width and polarity",
            PluginCategory::Utility,
        )
    }

    fn prepare(&mut self, ctx: &PrepareContext) {
        self.sample_rate = ctx.sample_rate as f32;
        for smoother in [
            &mut self.gain,
            &mut self.left,
            &mut self.right,
            &mut self.polarity,
            &mut self.width,
        ] {
            smoother.set_time(SMOOTHING_SECONDS, self.sample_rate);
        }
        self.telemetry.prepare(self.sample_rate);
        self.snap_to_params();
    }

    fn reset(&mut self) {
        self.likeness = [Likeness::default(); 2];
        self.telemetry.reset();
        self.snap_to_params();
    }

    fn process(&mut self, buffer: &mut AudioBuffer, _ctx: &ProcessContext) {
        let frames = buffer.frame_count();
        if frames == 0 {
            return;
        }
        let mut view = self.telemetry.open(buffer);
        let watching = self.telemetry.watching();
        if let Some(frame) = &mut view {
            frame.curve_len = pairs(buffer, &mut frame.curve);
        }

        self.polarity.set_target(if self.params.flag(P_INVERT) {
            -1.0
        } else {
            1.0
        });
        self.width.set_target(self.params.at(P_WIDTH));
        self.gain.set_target(db_to_gain(self.params.at(P_GAIN_DB)));
        let (left_gain, right_gain) = side_gains(self.params.at(P_PAN));
        self.left.set_target(left_gain);
        self.right.set_target(right_gain);

        if buffer.channel_count() < 2 {
            let mut gain = self.gain;
            let mut polarity = self.polarity;
            for sample in buffer.channel_mut(0)[..frames].iter_mut() {
                *sample *= gain.next_value() * polarity.next_value();
            }
            self.gain = gain;
            self.polarity = polarity;
            // One channel is as like itself as can be.
            let whole = Likeness {
                left: 1.0,
                right: 1.0,
                both: 1.0,
            };
            self.likeness = [whole; 2];
            return self.publish(buffer, view);
        }

        // Every channel must see the same gain curve, so the ramp state is captured before the
        // stereo pair and replayed for any channel beyond it.
        let gain_at_block_start = self.gain;
        let polarity_at_block_start = self.polarity;
        let keep = one_pole_coefficient(LIKENESS_SECONDS, self.sample_rate);
        {
            let (head, tail) = buffer.channels_mut().split_at_mut(1);
            let left_channel = &mut head[0][..frames];
            let right_channel = &mut tail[0][..frames];
            for (left, right) in left_channel.iter_mut().zip(right_channel.iter_mut()) {
                let gain = self.gain.next_value();
                let left_pan = self.left.next_value();
                let right_pan = self.right.next_value();
                let polarity = self.polarity.next_value();
                let width = self.width.next_value();

                // Mid/side: width 0 collapses to mono, 1 is untouched, 2 doubles the sides.
                let left_in = *left * polarity;
                let right_in = *right * polarity;
                let mid = (left_in + right_in) * 0.5;
                let side = (right_in - left_in) * 0.5 * width;
                if watching {
                    self.likeness[0].feed(*left, *right, keep);
                }
                *left = (mid - side) * gain * left_pan;
                *right = (mid + side) * gain * right_pan;
                if watching {
                    self.likeness[1].feed(*left, *right, keep);
                }
            }
        }

        // Surround channels keep the level change but neither pan nor width apply to them.
        for channel in buffer.channels_mut().iter_mut().skip(2) {
            let mut gain = gain_at_block_start;
            let mut polarity = polarity_at_block_start;
            for sample in channel[..frames].iter_mut() {
                *sample *= gain.next_value() * polarity.next_value();
            }
        }
        self.publish(buffer, view);
    }

    fn resonance_monitor(&self) -> Option<Arc<ResonanceMonitor>> {
        Some(self.telemetry.monitor())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::telemetry::watch;

    fn prepared() -> GainPan {
        let mut plugin = GainPan::new();
        plugin.prepare(&PrepareContext::new(48_000.0, 512, 2));
        plugin
    }

    fn context(frames: usize) -> ProcessContext {
        ProcessContext::realtime(48_000.0, frames, 0, 120.0, true)
    }

    fn tone(frames: usize) -> AudioBuffer {
        let step = std::f32::consts::TAU * 1_000.0 / 48_000.0;
        let samples: Vec<f32> = (0..frames).map(|n| (step * n as f32).sin()).collect();
        AudioBuffer::from_planar(vec![samples.clone(), samples], 48_000.0).unwrap()
    }

    #[test]
    fn defaults_are_bit_transparent() {
        let mut plugin = prepared();
        let input = tone(256);
        let mut buffer = input.clone();
        plugin.process(&mut buffer, &context(256));
        for channel in 0..2 {
            for (out, expected) in buffer.channel(channel).iter().zip(input.channel(channel)) {
                assert!((out - expected).abs() < 1e-6, "{out} != {expected}");
            }
        }
    }

    #[test]
    fn minus_six_db_halves_the_amplitude() {
        let mut plugin = prepared();
        plugin.set_param_by_key("gain_db", -6.0206);
        // The ramp is 20 ms; give it a full second to settle before measuring.
        let mut buffer = tone(48_000);
        plugin.process(&mut buffer, &context(48_000));
        let tail = buffer.slice(24_000, 24_000);
        assert!(
            (gain_to_db(tail.peak()) + 6.0206).abs() < 0.05,
            "peak was {} dB",
            gain_to_db(tail.peak())
        );
    }

    #[test]
    fn hard_left_silences_the_right_channel() {
        let mut plugin = prepared();
        plugin.set_param_by_key("pan", -1.0);
        let mut buffer = tone(48_000);
        plugin.process(&mut buffer, &context(48_000));
        let tail = buffer.slice(24_000, 24_000);
        assert!(
            tail.channel_peak(1) < 1e-5,
            "right was {}",
            tail.channel_peak(1)
        );
        // Constant power normalised to unity at centre puts +3 dB on the remaining side.
        assert!(
            (gain_to_db(tail.channel_peak(0)) - 3.0103).abs() < 0.05,
            "left was {} dB",
            gain_to_db(tail.channel_peak(0))
        );
    }

    #[test]
    fn zero_width_collapses_to_mono() {
        let mut plugin = prepared();
        plugin.set_param_by_key("width", 0.0);
        let left = vec![-1.0; 48_000];
        let right = vec![1.0; 48_000];
        let mut buffer = AudioBuffer::from_planar(vec![left, right], 48_000.0).unwrap();
        plugin.process(&mut buffer, &context(48_000));
        assert!(
            buffer.channel(0)[0].abs() > 0.9,
            "the width starts a ramp instead of stepping to zero"
        );
        // Perfectly anti-correlated input is pure side, so width 0 leaves nothing.
        assert!(
            buffer.channel(0)[47_999].abs() < 1e-6,
            "tail was {}",
            buffer.channel(0)[47_999]
        );
    }

    #[test]
    fn phase_invert_flips_the_sign() {
        let mut plugin = prepared();
        plugin.set_param_by_key("invert", 1.0);
        let input = vec![1.0; 48_000];
        let mut buffer = AudioBuffer::from_planar(vec![input.clone(), input], 48_000.0).unwrap();
        plugin.process(&mut buffer, &context(48_000));
        assert!(
            buffer.channel(0)[0] > 0.9,
            "polarity starts a ramp instead of stepping across zero"
        );
        assert!((buffer.channel(0)[47_999] + 1.0).abs() < 1e-6);
    }

    #[test]
    fn silence_stays_silent() {
        let mut plugin = prepared();
        plugin.set_param_by_key("gain_db", 12.0);
        let mut buffer = AudioBuffer::stereo(128, 48_000.0);
        plugin.process(&mut buffer, &context(128));
        assert_eq!(buffer.peak(), 0.0);
    }

    #[test]
    fn the_matrix_is_what_becomes_of_either_side() {
        for (gain_db, pan, width, invert) in [
            (0.0, 0.0, 1.0, false),
            (-6.0, 0.4, 0.3, true),
            (3.0, -0.8, 1.7, false),
        ] {
            let matrix = stereo_matrix(gain_db, pan, width, invert);
            for (side, sound) in [[1.0, 0.0], [0.0, 1.0]].into_iter().enumerate() {
                let mut plugin = GainPan::new();
                plugin.set_param_by_key("gain_db", gain_db);
                plugin.set_param_by_key("pan", pan);
                plugin.set_param_by_key("width", width);
                plugin.set_param_by_key("invert", f32::from(u8::from(invert)));
                plugin.prepare(&PrepareContext::new(48_000.0, 64, 2));
                let samples = sound.map(|level| vec![level; 64]).to_vec();
                let mut buffer = AudioBuffer::from_planar(samples, 48_000.0).unwrap();
                plugin.process(&mut buffer, &context(64));
                for (out, row) in matrix.iter().enumerate() {
                    let heard = buffer.channel(out)[63];
                    assert!(
                        (heard - row[side]).abs() < 1.0e-5,
                        "{heard} is not {}",
                        row[side]
                    );
                }
            }
        }
    }

    #[test]
    fn it_tells_how_alike_the_sides_were_and_how_alike_it_made_them() {
        let step = std::f32::consts::TAU * 1_000.0 / 48_000.0;
        let likeness = |right: &dyn Fn(f32) -> f32, width: f32| {
            let mut plugin = prepared();
            plugin.set_param_by_key("width", width);
            plugin.reset();
            let monitor = watch(&plugin);
            let left = (0..24_000).map(|n| (step * n as f32).sin()).collect();
            let right = (0..24_000).map(|n| right(step * n as f32)).collect();
            let mut buffer = AudioBuffer::from_planar(vec![left, right], 48_000.0).unwrap();
            plugin.process(&mut buffer, &context(24_000));
            let frame = monitor.read().unwrap();
            assert_eq!(frame.trace_len, frame.curve_len);
            [frame.values[4], frame.values[5]]
        };
        let near = |[going_in, coming_out]: [f32; 2], expected: [f32; 2]| {
            (going_in - expected[0]).abs() < 0.01 && (coming_out - expected[1]).abs() < 0.01
        };
        assert!(near(likeness(&f32::sin, 1.0), [1.0, 1.0]));
        assert!(near(likeness(&|phase| -phase.sin(), 1.0), [-1.0, -1.0]));
        // A quarter of a turn apart they have nothing in common until they are folded together.
        assert!(near(likeness(&f32::cos, 1.0), [0.0, 0.0]));
        assert!(near(likeness(&f32::cos, 0.0), [0.0, 1.0]));
        assert!(near(likeness(&|_| 0.0, 1.0), [0.0, 0.0]));
    }

    #[test]
    fn one_channel_is_seen_on_both_sides() {
        let mut plugin = GainPan::new();
        plugin.set_param_by_key("gain_db", -6.0206);
        plugin.prepare(&PrepareContext::new(48_000.0, 64, 1));
        let monitor = watch(&plugin);
        let mut buffer = AudioBuffer::from_planar(vec![vec![0.5; 64]], 48_000.0).unwrap();
        plugin.process(&mut buffer, &context(64));
        let frame = monitor.read().unwrap();
        assert_eq!((frame.curve_len, frame.trace_len), (64, 64));
        assert_eq!(frame.curve[63], [0.5, 0.5]);
        let [left, right] = frame.trace[63];
        assert!((left - 0.25).abs() < 1.0e-5 && left == right);
        assert_eq!(frame.values[4..6], [1.0, 1.0]);
    }
}
