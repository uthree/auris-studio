//! `auris.fx.delay` — a feedback delay with damping, tempo sync and a ping-pong mode.
//!
//! Watched, it publishes [`ResonanceKind::Echo`]. The response is not in decibels but the
//! loudness of what is in the two lines, half of the points to each: from the sample written
//! last to the one about to be heard, so a sound is seen travelling along it. The values are the
//! time of one repeat in seconds as it glides, then the feedback, the damping frequency, the mix,
//! and whether the repeats change sides.

use std::borrow::Cow;
use std::sync::Arc;

use auris_core::AudioBuffer;
use auris_core::param::{ParamDescriptor, ParamId, ParamUnit, ParamValueCurve};
use auris_core::plugin::{
    Effect, Parameterized, PluginCategory, PluginDescriptor, PrepareContext, ProcessContext,
    TailContext,
};
use auris_core::resonance::{RESONANCE_CURVE, RESONANCE_RESPONSE, ResonanceKind, ResonanceMonitor};

use crate::MILLISECONDS_PER_SECOND;
use crate::bank::ParamBank;
use crate::delay_line::DelayLine;
use crate::smooth::SmoothedValue;
use crate::telemetry::{Telemetry, TelemetryCurve, outline};

const P_TIME_MS: u32 = 0;
const P_FEEDBACK: u32 = 1;
const P_DAMPING_HZ: u32 = 2;
const P_MIX: u32 = 3;
const P_PING_PONG: u32 = 4;
const P_SYNC: u32 = 5;

/// Labels for the sync parameter, in value order. A dot is a dotted note, `T` a triplet.
static SYNC_CHOICES: [Cow<'static, str>; 10] = [
    Cow::Borrowed("Free"),
    Cow::Borrowed("1/1"),
    Cow::Borrowed("1/2."),
    Cow::Borrowed("1/2"),
    Cow::Borrowed("1/4."),
    Cow::Borrowed("1/4"),
    Cow::Borrowed("1/8."),
    Cow::Borrowed("1/8"),
    Cow::Borrowed("1/8T"),
    Cow::Borrowed("1/16"),
];

/// The length of one repeat under each entry of [`SYNC_CHOICES`], in beats.
///
/// `None` is the `Free` position: the time knob speaks and the tempo does not. The mapping is
/// a free function so what a menu entry *means* can be asserted without building a plugin.
fn sync_beats(choice: usize) -> Option<f32> {
    match choice {
        1 => Some(4.0),
        2 => Some(3.0),
        3 => Some(2.0),
        4 => Some(1.5),
        5 => Some(1.0),
        6 => Some(0.75),
        7 => Some(0.5),
        8 => Some(1.0 / 3.0),
        9 => Some(0.25),
        _ => None,
    }
}

/// Longest delay the plugin offers, and therefore the length of every delay line.
const MAX_TIME_MS: f32 = 2_000.0;
const MIN_TIME_MS: f32 = 1.0;

/// Ramp time for the delay length. Moving the read head gradually is what gives a delay its
/// familiar tape-style pitch slide instead of a click.
const TIME_SMOOTHING_SECONDS: f32 = 0.050;
/// Ramp time for the dry/wet balance.
const MIX_SMOOTHING_SECONDS: f32 = 0.020;

/// Longest tail the plugin will ask the offline renderer to keep rendering, in seconds.
///
/// At 95 % feedback the true -60 dB point is well over a minute away, which nobody wants
/// appended to an export.
const MAX_TAIL_SECONDS: f32 = 10.0;

/// The quietest echo [`echo_taps`] lists, 48 dB under the first.
const FAINTEST_TAP: f32 = 0.004;

/// The time between repeats, in milliseconds: the `sync` choice's note length at `bpm`, or
/// `time_ms` when the choice is to run free.
///
/// Clamped to the range the time knob offers, because the lines are that long and a whole note
/// at a crawl does not get to read past them.
pub fn delay_time_ms(time_ms: f32, sync: f32, bpm: f64) -> f32 {
    match sync_beats(sync.round() as usize) {
        Some(beats) => {
            (beats * 60.0 * MILLISECONDS_PER_SECOND / bpm as f32).clamp(MIN_TIME_MS, MAX_TIME_MS)
        }
        None => time_ms,
    }
}

/// What a delay makes of one click in the middle of the stereo field: the left channel's echoes
/// and the right's, each as `[seconds, level]` with the click at zero, and how many each has.
///
/// The levels are those of the lows, which the damping lets by. It ends where an echo is 48 dB
/// under the first.
pub fn echo_taps(seconds: f32, feedback: f32, ping_pong: bool) -> [(TelemetryCurve, usize); 2] {
    let mut sides = [([[0.0; 2]; RESONANCE_CURVE], 0); 2];
    let mut level = 1.0;
    for repeat in 0..2 * RESONANCE_CURVE {
        if level < FAINTEST_TAP {
            break;
        }
        for (side, (points, len)) in sides.iter_mut().enumerate() {
            // The first repeat is on the left, and each after it on the other side.
            if (!ping_pong || repeat % 2 == side) && *len < RESONANCE_CURVE {
                points[*len] = [(repeat + 1) as f32 * seconds, level];
                *len += 1;
            }
        }
        level *= feedback;
    }
    sides
}

/// A stereo feedback delay.
///
/// The damping filter sits **inside** the feedback loop only, so the first repeat is a bit-exact
/// copy of the input and each subsequent one is progressively darker — the behaviour of an
/// analogue bucket-brigade line.
pub struct Delay {
    params: ParamBank,
    sample_rate: f32,
    lines: Vec<DelayLine>,
    damping_state: Vec<f32>,
    time: SmoothedValue,
    mix: SmoothedValue,
    /// Tempo of the last processed block, so a synced delay can answer [`Effect::tail_frames`]
    /// between blocks. Held at the default until the first block says otherwise.
    bpm: f64,
    /// Whether any block has told us the tempo yet. The first one to do so *snaps* the delay
    /// length rather than gliding to it: no audio has passed, so there is nothing to slide,
    /// and a render at any tempo but the default would otherwise open with a pitch swoop.
    tempo_heard: bool,
    telemetry: Telemetry,
}

impl Default for Delay {
    fn default() -> Self {
        Self::new()
    }
}

impl Delay {
    /// A new delay at its default settings.
    pub fn new() -> Self {
        let sample_rate = 48_000.0;
        let descriptors = vec![
            ParamDescriptor::new(
                P_TIME_MS,
                "time_ms",
                "Time",
                MIN_TIME_MS,
                MAX_TIME_MS,
                350.0,
            )
            .with_unit(ParamUnit::Milliseconds)
            .with_curve(ParamValueCurve::Logarithmic)
            .with_description("Delay time in milliseconds when Sync is set to Free."),
            // 0.95 is the highest feedback that still decays; above it the loop runs away.
            ParamDescriptor::new(P_FEEDBACK, "feedback", "Feedback", 0.0, 0.95, 0.35)
                .with_unit(ParamUnit::Percent)
                .with_description("Fraction of each echo fed back into the delay line; higher values create longer repeat trails."),
            ParamDescriptor::hertz(
                P_DAMPING_HZ,
                "damping_hz",
                "Damping",
                200.0,
                20_000.0,
                6_000.0,
            )
            .with_description("Low-pass cutoff inside the feedback loop; lower frequencies make each repeat darker."),
            ParamDescriptor::percent(P_MIX, "mix", "Mix", 0.3)
                .with_description("Dry/wet balance; set to 100% when using the delay on a dedicated return bus."),
            ParamDescriptor::toggle(P_PING_PONG, "ping_pong", "Ping-Pong", false)
                .with_description("Alternates echoes between the left and right stereo channels."),
            ParamDescriptor::new(P_SYNC, "sync", "Sync", 0.0, 0.0, 0.0)
                .with_choices(&SYNC_CHOICES)
                .with_description("Locks the delay time to a rhythmic note division of the song tempo, or Free for milliseconds."),
        ];
        let mut plugin = Self {
            params: ParamBank::new(descriptors),
            sample_rate,
            lines: Vec::new(),
            damping_state: Vec::new(),
            time: SmoothedValue::new(0.0, TIME_SMOOTHING_SECONDS, sample_rate),
            mix: SmoothedValue::new(0.0, MIX_SMOOTHING_SECONDS, sample_rate),
            bpm: 120.0,
            tempo_heard: false,
            telemetry: Telemetry::new(ResonanceKind::Echo),
        };
        plugin.snap_to_params();
        plugin
    }

    /// The current delay length, whichever authority is speaking. A synced one goes by the last
    /// block's tempo.
    fn delay_in_samples(&self) -> f32 {
        self.delay_in_samples_at_bpm(self.bpm)
    }

    fn delay_in_samples_at_bpm(&self, bpm: f64) -> f32 {
        let milliseconds = delay_time_ms(self.params.at(P_TIME_MS), self.params.at(P_SYNC), bpm);
        milliseconds * self.sample_rate / MILLISECONDS_PER_SECOND
    }

    fn snap_to_params(&mut self) {
        self.time.snap_to(self.delay_in_samples());
        self.mix.snap_to(self.params.at(P_MIX));
    }

    /// One-pole low-pass coefficient for the damping filter, as `y += a * (x - y)`.
    ///
    /// `a = 1 - exp(-2 pi fc / fs)` is the impulse-invariant mapping of a first-order RC
    /// section. Its digital -3 dB point closely approximates `fc` only while `fc` is well below
    /// Nyquist; the error grows as the requested cutoff approaches half the sample rate.
    fn damping_alpha(&self) -> f32 {
        let cutoff = self.params.at(P_DAMPING_HZ);
        if self.sample_rate <= 0.0 {
            return 1.0;
        }
        let a = 1.0 - (-std::f32::consts::TAU * cutoff / self.sample_rate).exp();
        a.clamp(0.0, 1.0)
    }

    fn tail_frames_at_bpm(&self, bpm: f64) -> usize {
        let delay_samples = self.delay_in_samples_at_bpm(bpm).max(1.0);
        let feedback = self.params.at(P_FEEDBACK);
        // Each trip round the loop scales the signal by `feedback`; count the trips it takes to
        // fall 60 dB (a factor of 1000).
        let repeats = if feedback <= 1.0e-4 {
            1.0
        } else {
            ((0.001f32).ln() / feedback.ln()).max(1.0)
        };
        let frames = delay_samples * repeats;
        frames.clamp(0.0, MAX_TAIL_SECONDS * self.sample_rate) as usize
    }
}

impl Parameterized for Delay {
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

impl Effect for Delay {
    fn descriptor(&self) -> PluginDescriptor {
        PluginDescriptor::effect(
            "auris.fx.delay",
            "Delay",
            "Feedback delay with damping, tempo sync and a ping-pong mode",
            PluginCategory::Delay,
        )
    }

    fn prepare(&mut self, ctx: &PrepareContext) {
        self.sample_rate = ctx.sample_rate as f32;
        let channels = ctx.channel_count.max(1);
        let capacity =
            (MAX_TIME_MS * self.sample_rate / MILLISECONDS_PER_SECOND).ceil() as usize + 2;

        self.lines.clear();
        self.lines
            .resize_with(channels, || DelayLine::new(capacity));
        self.damping_state.clear();
        self.damping_state.resize(channels, 0.0);

        self.time.set_time(TIME_SMOOTHING_SECONDS, self.sample_rate);
        self.mix.set_time(MIX_SMOOTHING_SECONDS, self.sample_rate);
        self.tempo_heard = false;
        self.telemetry.prepare(self.sample_rate);
        self.snap_to_params();
    }

    fn reset(&mut self) {
        for line in &mut self.lines {
            line.reset();
        }
        self.damping_state.fill(0.0);
        // A fresh pass must snap to its own first tempo rather than glide from the last pass.
        self.tempo_heard = false;
        self.telemetry.reset();
        self.snap_to_params();
    }

    fn process(&mut self, buffer: &mut AudioBuffer, ctx: &ProcessContext) {
        let frames = buffer.frame_count();
        let channels = buffer.channel_count().min(self.lines.len());
        if frames == 0 || channels == 0 {
            return;
        }
        let view = self.telemetry.open(buffer);

        // Remembered rather than merely used: `tail_frames` has no context to ask, and a synced
        // delay's tail is as long as the tempo says. A tempo that is not a tempo changes nothing.
        if ctx.bpm.is_finite() && ctx.bpm > 0.0 {
            let first = !self.tempo_heard;
            self.tempo_heard = true;
            self.bpm = ctx.bpm;
            if first {
                self.time.snap_to(self.delay_in_samples());
            }
        }

        let feedback = self.params.at(P_FEEDBACK);
        let alpha = self.damping_alpha();
        self.time.set_target(self.delay_in_samples());
        self.mix.set_target(self.params.at(P_MIX));

        let ping_pong = self.params.flag(P_PING_PONG) && channels >= 2;
        let time_at_block_start = self.time;
        let mix_at_block_start = self.mix;

        // Ping-pong only has a meaning for the stereo pair; anything beyond it falls through to
        // the plain per-channel path below rather than being left undelayed.
        let first_plain_channel = if ping_pong { 2 } else { 0 };

        if ping_pong {
            let (left_lines, right_lines) = self.lines.split_at_mut(1);
            let (left_channels, right_channels) = buffer.channels_mut().split_at_mut(1);
            let left_line = &mut left_lines[0];
            let right_line = &mut right_lines[0];
            let mut left_damp = self.damping_state[0];
            let mut right_damp = self.damping_state[1];

            let left = &mut left_channels[0][..frames];
            let right = &mut right_channels[0][..frames];
            for (left_sample, right_sample) in left.iter_mut().zip(right.iter_mut()) {
                let delay = self.time.next_value();
                let mix = self.mix.next_value();
                // Settled reads: a non-finite slot in the ring (one bad input sample) stays out
                // of both the wet mix and the feedback path, and heals when overwritten.
                let delayed_left = crate::settled(left_line.read(delay));
                let delayed_right = crate::settled(right_line.read(delay));

                left_damp = crate::settled(left_damp + alpha * (delayed_right - left_damp));
                right_damp = crate::settled(right_damp + alpha * (delayed_left - right_damp));
                // The input enters on the left only, summed to mono, and every repeat crosses to
                // the other side. Feeding each side its own input made a centred source — most
                // tracks — repeat identically on both, and the mode inaudible where it is used.
                let mono = 0.5 * (*left_sample + *right_sample);
                left_line.write(mono + feedback * left_damp);
                right_line.write(feedback * right_damp);

                *left_sample = *left_sample * (1.0 - mix) + delayed_left * mix;
                *right_sample = *right_sample * (1.0 - mix) + delayed_right * mix;
            }
            self.damping_state[0] = left_damp;
            self.damping_state[1] = right_damp;
        }

        for channel in first_plain_channel..channels {
            // Replay the identical ramp on every channel.
            let mut time = time_at_block_start;
            let mut mix = mix_at_block_start;
            let mut damp = self.damping_state[channel];
            let line = &mut self.lines[channel];

            for sample in buffer.channel_mut(channel)[..frames].iter_mut() {
                let delay = time.next_value();
                let wet_amount = mix.next_value();
                let delayed = crate::settled(line.read(delay));
                damp = crate::settled(damp + alpha * (delayed - damp));
                line.write(*sample + feedback * damp);
                *sample = *sample * (1.0 - wet_amount) + delayed * wet_amount;
            }

            self.damping_state[channel] = damp;
            self.time = time;
            self.mix = mix;
        }

        let (delay, mix) = (self.time.current(), self.mix.current());
        let seconds = delay / self.sample_rate;
        let damping_hz = self.params.at(P_DAMPING_HZ);
        self.telemetry.close(buffer, view, |frame, _| {
            [
                (frame.curve, frame.curve_len),
                (frame.trace, frame.trace_len),
            ] = echo_taps(seconds, feedback, ping_pong);
            for (side, into) in frame
                .response
                .chunks_mut(RESONANCE_RESPONSE / 2)
                .enumerate()
            {
                // One channel of sound is on both sides.
                let line = &self.lines[side.min(channels - 1)];
                outline(delay as usize, into, |ago| line.read(1.0 + ago as f32));
            }
            frame.values[..5].copy_from_slice(&[
                seconds,
                feedback,
                damping_hz,
                mix,
                f32::from(u8::from(ping_pong)),
            ]);
        });
    }

    fn resonance_monitor(&self) -> Option<Arc<ResonanceMonitor>> {
        Some(self.telemetry.monitor())
    }

    fn tail_frames(&self) -> usize {
        self.tail_frames_at_bpm(self.bpm)
    }

    fn tail_frames_with_context(&self, context: &TailContext) -> usize {
        // A slower tempo lengthens every synced choice; free time ignores tempo entirely.
        let bpm = if context.min_bpm.is_finite() && context.min_bpm > 0.0 {
            context.min_bpm
        } else {
            self.bpm
        };
        self.tail_frames_at_bpm(bpm)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::telemetry::watch;

    const SR: f64 = 48_000.0;

    fn context(frames: usize) -> ProcessContext {
        ProcessContext::realtime(SR, frames, 0, 120.0, true)
    }

    /// A fully wet, feedback-free delay of `time_ms`, ready to process.
    fn dry_tap(time_ms: f32) -> Delay {
        let mut plugin = Delay::new();
        plugin.set_param_by_key("time_ms", time_ms);
        plugin.set_param_by_key("feedback", 0.0);
        plugin.set_param_by_key("mix", 1.0);
        plugin.prepare(&PrepareContext::new(SR, 8_192, 2));
        plugin
    }

    fn impulse(frames: usize) -> AudioBuffer {
        let mut buffer = AudioBuffer::stereo(frames, SR);
        buffer.channel_mut(0)[0] = 1.0;
        buffer.channel_mut(1)[0] = 1.0;
        buffer
    }

    #[test]
    fn an_impulse_reappears_at_the_requested_sample() {
        for time_ms in [1.0f32, 10.0, 33.0, 120.0] {
            let expected = (time_ms * SR as f32 / 1_000.0).round() as usize;
            let mut plugin = dry_tap(time_ms);
            let mut buffer = impulse(8_192);
            plugin.process(&mut buffer, &context(8_192));

            let channel = buffer.channel(0);
            assert!(
                (channel[expected] - 1.0).abs() < 1e-6,
                "{time_ms} ms: sample {expected} was {}",
                channel[expected]
            );
            assert_eq!(channel[expected - 1], 0.0);
            assert_eq!(channel[expected + 1], 0.0);
        }
    }

    #[test]
    fn a_fractional_delay_peaks_at_the_rounded_sample() {
        // 10.3 ms is 494.4 samples at 48 kHz; the energy splits over 494 and 495.
        let mut plugin = dry_tap(10.3);
        let mut buffer = impulse(2_048);
        plugin.process(&mut buffer, &context(2_048));

        let channel = buffer.channel(0);
        let peak_index = channel
            .iter()
            .enumerate()
            .max_by(|a, b| a.1.abs().partial_cmp(&b.1.abs()).unwrap())
            .map(|(index, _)| index)
            .unwrap();
        assert_eq!(peak_index, 494);
        assert!((channel[494] - 0.6).abs() < 1e-3, "got {}", channel[494]);
        assert!((channel[495] - 0.4).abs() < 1e-3, "got {}", channel[495]);
    }

    #[test]
    fn feedback_repeats_decay_by_the_feedback_amount() {
        let mut plugin = Delay::new();
        plugin.set_param_by_key("time_ms", 10.0);
        plugin.set_param_by_key("feedback", 0.5);
        plugin.set_param_by_key("mix", 1.0);
        // The damping filter sits in the feedback path; open it right up so the repeats are
        // scaled by the feedback amount alone.
        plugin.set_param_by_key("damping_hz", 20_000.0);
        plugin.prepare(&PrepareContext::new(SR, 8_192, 2));

        let mut buffer = impulse(4_096);
        plugin.process(&mut buffer, &context(4_096));
        let channel = buffer.channel(0);
        // First repeat is untouched by damping; later ones are only checked for decay.
        assert!((channel[480] - 1.0).abs() < 1e-6);
        let second: f32 = channel[955..=965].iter().map(|s| s.abs()).sum();
        assert!(
            (second - 0.5).abs() < 0.05,
            "second repeat summed to {second}"
        );
    }

    #[test]
    fn ping_pong_sends_the_first_repeat_to_the_other_side() {
        let mut plugin = Delay::new();
        plugin.set_param_by_key("time_ms", 10.0);
        plugin.set_param_by_key("feedback", 0.9);
        plugin.set_param_by_key("mix", 1.0);
        plugin.set_param_by_key("damping_hz", 20_000.0);
        plugin.set_param_by_key("ping_pong", 1.0);
        plugin.prepare(&PrepareContext::new(SR, 8_192, 2));

        let mut buffer = AudioBuffer::stereo(4_096, SR);
        buffer.channel_mut(0)[0] = 1.0;
        plugin.process(&mut buffer, &context(4_096));

        // The input is summed to mono into the left line, so a hard-left impulse comes back at
        // half its level on the left; tap two crosses to the right at the feedback's level.
        assert!((buffer.channel(0)[480] - 0.5).abs() < 1e-6);
        assert!(buffer.channel(1)[480].abs() < 1e-6);
        let crossed: f32 = buffer.channel(1)[955..=965].iter().map(|s| s.abs()).sum();
        assert!(
            (0.4..0.5).contains(&crossed),
            "right channel repeat summed to {crossed}"
        );
        let stayed: f32 = buffer.channel(0)[955..=965].iter().map(|s| s.abs()).sum();
        assert!(stayed < 1e-3, "left channel at tap two summed to {stayed}");
    }

    #[test]
    fn ping_pong_alternates_a_centred_source() {
        // The case that matters: most tracks are centred, and a ping-pong that fed each side its
        // own input repeated them identically on both, which is no ping-pong at all.
        let mut plugin = Delay::new();
        plugin.set_param_by_key("time_ms", 10.0);
        plugin.set_param_by_key("feedback", 0.7);
        plugin.set_param_by_key("mix", 1.0);
        plugin.set_param_by_key("damping_hz", 20_000.0);
        plugin.set_param_by_key("ping_pong", 1.0);
        plugin.prepare(&PrepareContext::new(SR, 8_192, 2));

        let mut buffer = AudioBuffer::stereo(4_096, SR);
        buffer.channel_mut(0)[0] = 1.0;
        buffer.channel_mut(1)[0] = 1.0;
        plugin.process(&mut buffer, &context(4_096));

        let tap = |channel: usize, number: usize| -> f32 {
            let at = 480 * number;
            buffer.channel(channel)[at - 5..=at + 5]
                .iter()
                .map(|s| s.abs())
                .sum()
        };
        assert!(
            (tap(0, 1) - 1.0).abs() < 1e-5,
            "first repeat left: {}",
            tap(0, 1)
        );
        assert!(tap(1, 1) < 1e-5, "and not right: {}", tap(1, 1));
        assert!(
            (0.6..0.75).contains(&tap(1, 2)),
            "second right: {}",
            tap(1, 2)
        );
        assert!(tap(0, 2) < 1e-3, "and not left: {}", tap(0, 2));
        assert!(
            (0.4..0.55).contains(&tap(0, 3)),
            "third left: {}",
            tap(0, 3)
        );
        assert!(tap(1, 3) < 1e-3, "and not right: {}", tap(1, 3));
    }

    #[test]
    fn ping_pong_still_delays_channels_beyond_the_stereo_pair() {
        let mut plugin = Delay::new();
        plugin.set_param_by_key("time_ms", 10.0);
        plugin.set_param_by_key("feedback", 0.0);
        plugin.set_param_by_key("mix", 1.0);
        plugin.set_param_by_key("ping_pong", 1.0);
        plugin.prepare(&PrepareContext::new(SR, 2_048, 4));

        let mut buffer = AudioBuffer::new(4, 2_048, SR);
        for channel in buffer.channels_mut() {
            channel[0] = 1.0;
        }
        plugin.process(&mut buffer, &context(2_048));
        // The pair ping-pongs, so its first repeat is on the left alone; the rest are plain.
        for (channel, expected) in [(0, 1.0), (1, 0.0), (2, 1.0), (3, 1.0)] {
            assert!(
                (buffer.channel(channel)[480] - expected).abs() < 1e-6,
                "channel {channel} was {}",
                buffer.channel(channel)[480]
            );
        }
    }

    #[test]
    fn the_sync_menu_spells_the_common_notes() {
        // Position by position: free, then whole to sixteenth with the dots and the triplet.
        let expected = [
            None,
            Some(4.0),
            Some(3.0),
            Some(2.0),
            Some(1.5),
            Some(1.0),
            Some(0.75),
            Some(0.5),
            Some(1.0 / 3.0),
            Some(0.25),
        ];
        assert_eq!(expected.len(), SYNC_CHOICES.len());
        for (choice, beats) in expected.iter().enumerate() {
            assert_eq!(sync_beats(choice), *beats, "choice {choice}");
        }
        // Off the end of the menu is the free knob, not a panic and not a whole note.
        assert_eq!(sync_beats(SYNC_CHOICES.len()), None);
    }

    #[test]
    fn a_synced_delay_takes_its_time_from_the_tempo() {
        let eighth = SYNC_CHOICES.iter().position(|c| c == "1/8").unwrap() as f32;
        for (bpm, expected) in [(120.0, 12_000usize), (100.0, 14_400)] {
            // An eighth is half a beat: 250 ms at 120 bpm, 300 ms at 100.
            let mut plugin = dry_tap(350.0);
            plugin.set_param_by_key("sync", eighth);
            plugin.prepare(&PrepareContext::new(SR, 20_000, 2));

            let mut buffer = impulse(20_000);
            plugin.process(
                &mut buffer,
                &ProcessContext::realtime(SR, 20_000, 0, bpm, true),
            );
            let channel = buffer.channel(0);
            assert!(
                (channel[expected] - 1.0).abs() < 1e-6,
                "{bpm} bpm: sample {expected} was {}",
                channel[expected]
            );
            // The time knob said 350 ms; synced, nobody listened to it.
            assert_eq!(channel[16_800], 0.0);
        }
    }

    #[test]
    fn a_tempo_too_slow_for_the_line_is_clamped_to_it() {
        // A whole note at 10 bpm is 24 s; the delay lines hold two. The repeat arrives at the
        // line's end rather than reading past it or wrapping round.
        let whole = SYNC_CHOICES.iter().position(|c| c == "1/1").unwrap() as f32;
        let mut plugin = dry_tap(350.0);
        plugin.set_param_by_key("sync", whole);
        plugin.prepare(&PrepareContext::new(SR, 8_192, 2));

        let frames = 98_304;
        let mut buffer = impulse(frames);
        plugin.process(
            &mut buffer,
            &ProcessContext::realtime(SR, frames, 0, 10.0, true),
        );
        let expected = (2.0 * SR) as usize;
        assert!(
            (buffer.channel(0)[expected] - 1.0).abs() < 1e-6,
            "sample {expected} was {}",
            buffer.channel(0)[expected]
        );
    }

    #[test]
    fn a_synced_tail_follows_the_tempo_it_last_heard() {
        let quarter = SYNC_CHOICES.iter().position(|c| c == "1/4").unwrap() as f32;
        let mut plugin = Delay::new();
        plugin.set_param_by_key("sync", quarter);
        plugin.set_param_by_key("feedback", 0.0);
        plugin.prepare(&PrepareContext::new(SR, 512, 2));
        // Nothing processed yet: the default 120 bpm answers, one beat being 500 ms.
        assert_eq!(plugin.tail_frames(), 24_000);

        let mut buffer = AudioBuffer::stereo(512, SR);
        plugin.process(
            &mut buffer,
            &ProcessContext::realtime(SR, 512, 0, 60.0, true),
        );
        assert_eq!(plugin.tail_frames(), 48_000);
    }

    #[test]
    fn planning_a_tempo_dependent_tail_does_not_retime_or_advance_the_delay() {
        let mut plugin = dry_tap(350.0);
        plugin.set_param_by_key("sync", 5.0);
        plugin.prepare(&PrepareContext::new(SR, 48_001, 2));
        assert_eq!(
            plugin.tail_frames_with_context(&TailContext {
                min_bpm: 60.0,
                max_bpm: 180.0,
            }),
            48_000
        );
        assert_eq!(
            plugin.tail_frames(),
            24_000,
            "planning must not set the live tempo"
        );

        let mut buffer = impulse(48_001);
        plugin.process(&mut buffer, &context(48_001));
        assert!((buffer.channel(0)[24_000] - 1.0).abs() < 1e-6);
        assert_eq!(buffer.channel(0)[48_000], 0.0);

        plugin.set_param_by_key("sync", 0.0);
        plugin.set_param_by_key("time_ms", 500.0);
        assert_eq!(
            plugin.tail_frames_with_context(&TailContext {
                min_bpm: 10.0,
                max_bpm: 999.0,
            }),
            24_000,
            "free time ignores the planned tempos"
        );
    }

    #[test]
    fn tail_scales_with_time_and_feedback() {
        let mut plugin = Delay::new();
        plugin.set_param_by_key("time_ms", 500.0);
        plugin.set_param_by_key("feedback", 0.0);
        plugin.prepare(&PrepareContext::new(SR, 512, 2));
        // One repeat of 500 ms is 24 000 frames.
        assert_eq!(plugin.tail_frames(), 24_000);

        plugin.set_param_by_key("feedback", 0.5);
        // ln(0.001)/ln(0.5) is 9.9658 repeats, so 239 179 frames give or take rounding.
        let tail = plugin.tail_frames();
        assert!((239_100..=239_260).contains(&tail), "tail was {tail}");

        plugin.set_param_by_key("feedback", 0.95);
        assert_eq!(plugin.tail_frames(), (10.0 * SR) as usize);
    }

    #[test]
    fn silence_stays_silent_and_a_signal_stays_finite() {
        let mut plugin = Delay::new();
        plugin.set_param_by_key("feedback", 0.95);
        plugin.prepare(&PrepareContext::new(SR, 4_096, 2));
        let mut buffer = AudioBuffer::stereo(4_096, SR);
        plugin.process(&mut buffer, &context(4_096));
        assert_eq!(buffer.peak(), 0.0);

        let step = std::f32::consts::TAU * 220.0 / SR as f32;
        for channel in buffer.channels_mut() {
            for (n, sample) in channel.iter_mut().enumerate() {
                *sample = (step * n as f32).sin() * 0.8;
            }
        }
        for _ in 0..40 {
            plugin.process(&mut buffer, &context(4_096));
            assert!(buffer.channel(0).iter().all(|s| s.is_finite()));
        }
    }

    #[test]
    fn a_non_finite_sample_does_not_stick_in_the_feedback_path() {
        // The damp state recirculates even at feedback zero — `0.0 * NaN` is still NaN — so one
        // bad sample used to fill the whole ring for good and the wet path fell silent until
        // reset, with the feedback knob powerless to bring it back.
        let mut plugin = dry_tap(10.0);
        let mut buffer = impulse(2_048);
        buffer.channel_mut(0)[0] = f32::NAN;
        buffer.channel_mut(1)[0] = f32::INFINITY;
        plugin.process(&mut buffer, &context(2_048));

        // A fresh impulse afterwards has to come back exactly as a dry tap returns one.
        let mut buffer = impulse(2_048);
        plugin.process(&mut buffer, &context(2_048));
        let channel = buffer.channel(0);
        assert!(channel.iter().all(|s| s.is_finite()));
        assert!(
            (channel[480] - 1.0).abs() < 1e-6,
            "the echo never came back: {}",
            channel[480]
        );
    }

    #[test]
    fn the_taps_are_where_the_echoes_come_out_and_how_loud() {
        for ping_pong in [false, true] {
            let mut plugin = Delay::new();
            plugin.set_param_by_key("time_ms", 100.0);
            plugin.set_param_by_key("feedback", 0.5);
            plugin.set_param_by_key("damping_hz", 20_000.0);
            plugin.set_param_by_key("mix", 1.0);
            plugin.set_param_by_key("ping_pong", f32::from(u8::from(ping_pong)));
            plugin.prepare(&PrepareContext::new(SR, 48_000, 2));
            // Twenty milliseconds held at one, so that the middle of an echo has no edge in it.
            let mut buffer = AudioBuffer::stereo(48_000, SR);
            for channel in buffer.channels_mut() {
                channel[..960].fill(1.0);
            }
            plugin.process(&mut buffer, &context(48_000));

            for (side, (points, len)) in echo_taps(0.1, 0.5, ping_pong).iter().enumerate() {
                let mut expected = vec![0.0; 9];
                for [seconds, level] in &points[..*len] {
                    expected[(seconds * 10.0).round() as usize - 1] = *level;
                }
                for (repeat, level) in expected.into_iter().enumerate() {
                    let heard = buffer.channel(side)[(repeat + 1) * 4_800 + 480];
                    assert!(
                        (heard - level).abs() < 0.005,
                        "ping-pong {ping_pong}, side {side}, repeat {repeat}: {heard}, not {level}"
                    );
                }
            }
        }
    }

    #[test]
    fn a_click_is_seen_travelling_along_the_line() {
        let mut plugin = dry_tap(100.0);
        let monitor = watch(&plugin);
        let mut places = Vec::new();
        for block in 0..3 {
            let mut buffer = AudioBuffer::stereo(1_600, SR);
            if block == 0 {
                buffer.channel_mut(1)[..100].fill(1.0);
            }
            plugin.process(&mut buffer, &context(1_600));
            let frame = monitor.read().unwrap();
            let (left, right) = frame.response.split_at(RESONANCE_RESPONSE / 2);
            assert!(left.iter().all(|level| *level == 0.0), "it is on the right");
            places.push(right.iter().position(|level| *level == 1.0).unwrap());
            assert_eq!(frame.values[0], 0.1);
        }
        // A step of the outline is a hundred samples of the line, and a block sixteen of them.
        assert_eq!(places, [15, 31, 47]);
    }

    #[test]
    fn a_synced_time_goes_by_the_tempo_and_a_free_one_does_not() {
        assert_eq!(delay_time_ms(350.0, 0.0, 90.0), 350.0);
        assert_eq!(delay_time_ms(350.0, 5.0, 120.0), 500.0);
        assert_eq!(delay_time_ms(350.0, 6.0, 120.0), 375.0);
        // Four beats at thirty are eight seconds, which is more than the line holds.
        assert_eq!(delay_time_ms(350.0, 1.0, 30.0), MAX_TIME_MS);
    }
}
