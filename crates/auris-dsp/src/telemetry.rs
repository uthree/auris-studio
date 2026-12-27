//! Watching an effect work: its levels, its last few seconds, and when to say so.
//!
//! [`Telemetry`] is the writing half of an effect's
//! [`ResonanceMonitor`], and it keeps the promise every effect's
//! [`resonance_monitor`](auris_core::Effect::resonance_monitor) makes. Nobody looking costs one
//! relaxed load a block and measures nothing. Somebody looking costs a frame published about
//! thirty times a second out of fixed-size arrays: no allocation, no lock, no waiting, and not a
//! sample of the audio changed.
//!
//! An effect brackets its block with it:
//!
//! ```ignore
//! let view = self.telemetry.open(buffer);
//! let watching = self.telemetry.watching();
//! for frame in 0..frames {
//!     // ... the effect's own work ...
//!     if watching {
//!         self.telemetry.record([level_db, gain_db, 0.0, 0.0]);
//!     }
//! }
//! self.telemetry.close(buffer, view, |frame, history| {
//!     frame.trace_len = history.write([0, 1], &mut frame.trace);
//!     frame.values[0] = threshold_db;
//! });
//! ```

use std::sync::Arc;

use auris_core::AudioBuffer;
use auris_core::param::gain_to_db;
use auris_core::resonance::{
    RESONANCE_CURVE, RESONANCE_HISTORY_SECONDS, RESONANCE_RESPONSE, ResonanceCapture,
    ResonanceFrame, ResonanceKind, ResonanceMonitor,
};

/// One of a frame's two free curves, whole: `[x, y]` points in the units of whatever wrote it.
pub type TelemetryCurve = [[f32; 2]; RESONANCE_CURVE];

/// A frame's response, whole: a reading for every frequency of
/// [`response_hz`](auris_core::resonance::response_hz).
pub type TelemetryResponse = [f32; RESONANCE_RESPONSE];

/// Frames published a second while an effect is watched, which is about what a display redraws.
const FRAMES_PER_SECOND: f32 = 30.0;

/// How long a level meter takes to fall to about a third of a peak, in seconds.
const METER_FALL_SECONDS: f32 = 0.15;

/// Readings a history keeps side by side.
const LANES: usize = 4;

/// The quietest level a level curve or a history of levels goes down to, in dBFS.
///
/// Under a gate's lowest threshold, so that a closed gate can be drawn, and well above the
/// -120 dB that stands for silence, so that silence does not flatten everything else.
pub(crate) const LOW_DB: f32 = -84.0;
/// The loudest level a level curve goes up to, in dBFS.
const HIGH_DB: f32 = 12.0;

/// A level as a history keeps it: in dBFS, and never below [`LOW_DB`].
#[inline]
pub(crate) fn level_db(level: f32) -> f32 {
    gain_to_db(level).max(LOW_DB)
}

/// A curve asked for point by point, by how far along it each is, from zero to one.
pub(crate) fn curve(mut point: impl FnMut(f32) -> [f32; 2]) -> TelemetryCurve {
    std::array::from_fn(|index| point(index as f32 / (RESONANCE_CURVE - 1) as f32))
}

/// What comes out against what goes in, both in dBFS, for a gain that depends only on the level.
pub(crate) fn level_curve(out_db: impl Fn(f32) -> f32) -> TelemetryCurve {
    curve(|along| {
        let level = LOW_DB + (HIGH_DB - LOW_DB) * along;
        [level, out_db(level).max(LOW_DB)]
    })
}

/// Every how many samples of a block of `frames` one is taken, for a cloud of points that has
/// to fit a curve.
pub(crate) fn stride(frames: usize) -> usize {
    frames.div_ceil(RESONANCE_CURVE).max(1)
}

/// Writes samples spread over a block down as one of the two numbers of each point, and answers
/// how many there are.
///
/// The channels are taken in turn, so that a sound on one side only is still seen.
pub(crate) fn scatter(buffer: &AudioBuffer, axis: usize, into: &mut TelemetryCurve) -> usize {
    let (frames, channels) = (buffer.frame_count(), buffer.channel_count());
    if channels == 0 {
        return 0;
    }
    let taken = (0..frames).step_by(stride(frames));
    let len = taken.len();
    for (index, (point, frame)) in into.iter_mut().zip(taken).enumerate() {
        point[axis] = crate::settled(buffer.channel(index % channels)[frame]);
    }
    len
}

/// How many samples [`outline`] looks at for each of its steps, at most.
const LOOKS: usize = 16;

/// How loud a recording of `frames` samples is along its length, in as many steps as `into` has.
///
/// `at` is asked for a sample by how far into the recording it is. This is a look rather than a
/// measurement: a line can be seconds long and is drawn from the audio thread, so a step is the
/// loudest of a handful of the samples in it and not of all of them.
pub(crate) fn outline(frames: usize, into: &mut [f32], at: impl Fn(usize) -> f32) {
    let steps = into.len();
    for (step, level) in into.iter_mut().enumerate() {
        let from = frames * step / steps;
        let to = (frames * (step + 1) / steps).max(from + 1);
        *level = (from..to)
            .step_by((to - from).div_ceil(LOOKS))
            .map(|frame| crate::settled(at(frame)).abs())
            .fold(0.0, f32::max);
    }
}

/// The writing half of an effect's live observation.
///
/// A clone is watched by nobody and remembers nothing, like the [`ResonanceCapture`] in it.
#[derive(Clone, Debug)]
pub(crate) struct Telemetry {
    capture: ResonanceCapture,
    kind: ResonanceKind,
    sample_rate: f32,
    /// Whether the block being processed has somebody looking.
    watching: bool,
    /// Frames processed since the last publication.
    since: usize,
    input: f32,
    output: f32,
    history: History,
}

impl Telemetry {
    /// Telemetry for an effect whose frames are of `kind`, and keep no history.
    pub(crate) fn new(kind: ResonanceKind) -> Self {
        Self::with_history(kind, [0.0; LANES])
    }

    /// Telemetry for an effect that also [records](Self::record) readings, each of which is at
    /// `rest` when nothing is happening.
    pub(crate) fn with_history(kind: ResonanceKind, rest: [f32; LANES]) -> Self {
        let mut telemetry = Self {
            capture: ResonanceCapture::default(),
            kind,
            sample_rate: 0.0,
            watching: false,
            since: 0,
            input: 0.0,
            output: 0.0,
            history: History::new(rest),
        };
        telemetry.prepare(48_000.0);
        telemetry
    }

    /// The reading half, for the session.
    pub(crate) fn monitor(&self) -> Arc<ResonanceMonitor> {
        self.capture.monitor()
    }

    /// Takes on a sample rate and starts again.
    pub(crate) fn prepare(&mut self, sample_rate: f32) {
        self.sample_rate = if sample_rate.is_finite() && sample_rate > 0.0 {
            sample_rate
        } else {
            48_000.0
        };
        let step = self.sample_rate * RESONANCE_HISTORY_SECONDS / (RESONANCE_CURVE - 1) as f32;
        self.history.step = (step as usize).max(1);
        self.reset();
    }

    /// Forgets the levels and the history, and publishes after the very next block.
    pub(crate) fn reset(&mut self) {
        self.input = 0.0;
        self.output = 0.0;
        self.since = self.interval();
        self.history.clear();
    }

    fn interval(&self) -> usize {
        (self.sample_rate / FRAMES_PER_SECOND) as usize
    }

    /// Takes in a block about to be processed.
    ///
    /// The answer is a frame when this block is to be published, for the effect to put down
    /// anything it can only see before the audio is overwritten, and to hand to
    /// [`Self::close`]. Most blocks answer nothing.
    pub(crate) fn open(&mut self, buffer: &AudioBuffer) -> Option<ResonanceFrame> {
        if !self.capture.is_watched() {
            self.watching = false;
            return None;
        }
        if !self.watching {
            // Whatever was kept from the last time somebody looked is not the last few seconds.
            self.watching = true;
            self.reset();
        }
        let frames = buffer.frame_count();
        let fall = (-(frames as f32) / (self.sample_rate * METER_FALL_SECONDS)).exp();
        self.output *= fall;
        self.input = held(self.input * fall, buffer);
        self.since = self.since.saturating_add(frames);
        if self.since < self.interval() {
            return None;
        }
        self.since = 0;
        Some(ResonanceFrame {
            kind: self.kind,
            ..ResonanceFrame::default()
        })
    }

    /// Whether anybody is looking at the block that was opened last, and so whether anything
    /// should be [recorded](Self::record).
    #[inline]
    pub(crate) fn watching(&self) -> bool {
        self.watching
    }

    /// Adds one sample's readings to the history.
    #[inline]
    pub(crate) fn record(&mut self, readings: [f32; LANES]) {
        self.history.record(readings);
    }

    /// Takes in the block once processed and, when `view` is a frame to publish, publishes it
    /// after `fill` has written what the effect has to say.
    pub(crate) fn close(
        &mut self,
        buffer: &AudioBuffer,
        view: Option<ResonanceFrame>,
        fill: impl FnOnce(&mut ResonanceFrame, &History),
    ) {
        if !self.watching {
            return;
        }
        self.output = held(self.output, buffer);
        if let Some(mut frame) = view {
            frame.input = self.input;
            frame.output = self.output;
            fill(&mut frame, &self.history);
            self.capture.publish(&frame);
        }
    }
}

/// The larger of a falling level and a block's peak, which counts for nothing when it is not a
/// number.
fn held(level: f32, buffer: &AudioBuffer) -> f32 {
    let peak = buffer.peak();
    if peak.is_finite() {
        level.max(peak)
    } else {
        level
    }
}

/// The last [`RESONANCE_HISTORY_SECONDS`] of a few readings taken a sample at a time.
///
/// A row stands for some fifteen hundred samples, and keeps of each reading the one furthest
/// from rest: an attack shorter than a row is what somebody watching a compressor is looking
/// for, and an average would lose it.
#[derive(Clone, Debug)]
pub(crate) struct History {
    /// A ring of rows; `next` is where the coming one goes and so, once full, the oldest.
    rows: [[f32; LANES]; RESONANCE_CURVE],
    next: usize,
    len: usize,
    /// Samples to a row.
    step: usize,
    /// The row being gathered, and how many samples it has had.
    held: [f32; LANES],
    taken: usize,
    rest: [f32; LANES],
}

impl History {
    fn new(rest: [f32; LANES]) -> Self {
        Self {
            rows: [rest; RESONANCE_CURVE],
            next: 0,
            len: 0,
            step: 1,
            held: rest,
            taken: 0,
            rest,
        }
    }

    fn clear(&mut self) {
        self.next = 0;
        self.len = 0;
        self.held = self.rest;
        self.taken = 0;
    }

    #[inline]
    fn record(&mut self, readings: [f32; LANES]) {
        for ((held, reading), rest) in self.held.iter_mut().zip(readings).zip(self.rest) {
            // A broken sample is not a reading: an infinity would hold its row for good, and a
            // plot cannot place it. The comparison answers no to a NaN by itself.
            if reading.abs() < f32::INFINITY && (reading - rest).abs() > (*held - rest).abs() {
                *held = reading;
            }
        }
        self.taken += 1;
        if self.taken >= self.step {
            self.rows[self.next] = self.held;
            self.next = (self.next + 1) % RESONANCE_CURVE;
            self.len = (self.len + 1).min(RESONANCE_CURVE);
            self.held = self.rest;
            self.taken = 0;
        }
    }

    /// The readings now: the newest row, or the one being gathered before there is any.
    pub(crate) fn now(&self) -> [f32; LANES] {
        if self.len == 0 {
            self.held
        } else {
            self.rows[(self.next + RESONANCE_CURVE - 1) % RESONANCE_CURVE]
        }
    }

    /// Writes two of the readings out as points, oldest first, and answers how many there are.
    pub(crate) fn write(&self, lanes: [usize; 2], into: &mut TelemetryCurve) -> usize {
        let oldest = (self.next + RESONANCE_CURVE - self.len) % RESONANCE_CURVE;
        for (offset, point) in into.iter_mut().take(self.len).enumerate() {
            let row = &self.rows[(oldest + offset) % RESONANCE_CURVE];
            *point = lanes.map(|lane| row[lane]);
        }
        self.len
    }
}

/// Watches an effect as a window would, for the tests of what each of them publishes.
#[cfg(test)]
pub(crate) fn watch(effect: &impl auris_core::Effect) -> Arc<ResonanceMonitor> {
    let monitor = effect
        .resonance_monitor()
        .expect("an effect with something to show");
    monitor.watch(true);
    monitor
}

#[cfg(test)]
mod tests {
    use super::*;
    use auris_core::resonance::history_seconds;

    const SR: f32 = 48_000.0;

    fn buffer(frames: usize, amplitude: f32) -> AudioBuffer {
        AudioBuffer::from_planar(vec![vec![amplitude; frames]; 2], f64::from(SR)).unwrap()
    }

    fn watched() -> (Telemetry, Arc<ResonanceMonitor>) {
        let telemetry = Telemetry::with_history(ResonanceKind::Dynamics, [LOW_DB, 0.0, 0.0, 0.0]);
        let monitor = telemetry.monitor();
        monitor.watch(true);
        (telemetry, monitor)
    }

    #[test]
    fn an_unwatched_effect_measures_nothing() {
        let mut telemetry = Telemetry::new(ResonanceKind::Dynamics);
        let monitor = telemetry.monitor();
        for _ in 0..100 {
            let view = telemetry.open(&buffer(512, 1.0));
            assert!(view.is_none());
            assert!(!telemetry.watching());
            telemetry.close(&buffer(512, 1.0), view, |_, _| panic!("nobody is looking"));
        }
        assert_eq!((telemetry.input, telemetry.output), (0.0, 0.0));
        assert_eq!(monitor.published(), 0);
    }

    #[test]
    fn a_watched_effect_answers_at_once_and_then_at_a_displays_rate() {
        for block in [64_usize, 512, 4_096] {
            let (mut telemetry, monitor) = watched();
            let audio = buffer(block, 0.5);
            for index in 0..48_000_usize.div_ceil(block) {
                let view = telemetry.open(&audio);
                telemetry.close(&audio, view, |frame, _| frame.values[0] = 7.0);
                if index == 0 {
                    assert_eq!(monitor.published(), 1, "the first block, not a frame later");
                }
            }
            // Thirty a second, or once a block when a block is longer than that.
            let expected = (48_000 / 1_600_usize.next_multiple_of(block)) as i64;
            let published = i64::from(monitor.published());
            assert!(
                (published - expected).abs() <= 1,
                "{published} frames of {block}, not {expected}"
            );
            let frame = monitor.read().unwrap();
            assert_eq!(frame.kind, ResonanceKind::Dynamics);
            assert_eq!((frame.input, frame.output), (0.5, 0.5));
            assert_eq!(frame.values[0], 7.0);
        }
    }

    #[test]
    fn the_levels_fall_at_the_same_pace_whatever_the_block() {
        let fallen = |block: usize| {
            let (mut telemetry, _monitor) = watched();
            let loud = buffer(block, 1.0);
            let view = telemetry.open(&loud);
            telemetry.close(&loud, view, |_, _| {});
            let quiet = buffer(block, 0.0);
            for _ in 0..4_800 / block {
                let view = telemetry.open(&quiet);
                telemetry.close(&quiet, view, |_, _| {});
            }
            (telemetry.input, telemetry.output)
        };
        let (input, output) = fallen(64);
        let (wide_input, wide_output) = fallen(2_400);
        assert!((input - (-0.1_f32 / METER_FALL_SECONDS).exp()).abs() < 1.0e-3);
        assert!((input - wide_input).abs() < 1.0e-3, "{input} {wide_input}");
        assert!((output - wide_output).abs() < 1.0e-3);
    }

    #[test]
    fn a_history_keeps_what_was_furthest_from_rest_and_when() {
        let (mut telemetry, _monitor) = watched();
        let step = telemetry.history.step;
        // Four seconds in all, with one sample of twelve decibels of reduction in the middle.
        for index in 0..step * RESONANCE_CURVE {
            let gain = if index == step * 64 { -12.0 } else { -0.5 };
            telemetry.record([-20.0, gain, f32::NAN, f32::INFINITY]);
        }
        let mut trace = [[0.0; 2]; RESONANCE_CURVE];
        let len = telemetry.history.write([0, 1], &mut trace);
        assert_eq!(len, RESONANCE_CURVE);
        assert_eq!(telemetry.history.now(), [-20.0, -0.5, 0.0, 0.0]);
        let deepest = (0..len)
            .min_by(|a, b| trace[*a][1].total_cmp(&trace[*b][1]))
            .unwrap();
        assert_eq!(trace[deepest], [-20.0, -12.0]);
        assert_eq!(deepest, 64);
        // Sixty-three rows of the hundred and twenty-seven between the ends ago.
        assert!((history_seconds(deepest, len) + 63.0 / 127.0 * 4.0).abs() < 1.0e-4);
        // A row a hundredth of the way on pushes the oldest out and keeps the order.
        for _ in 0..step {
            telemetry.record([-3.0, 0.0, 0.0, 0.0]);
        }
        let len = telemetry.history.write([0, 1], &mut trace);
        assert_eq!(len, RESONANCE_CURVE);
        assert_eq!(trace[63][1], -12.0);
        assert_eq!(trace[len - 1], [-3.0, 0.0]);
        // Nothing that is not a number is ever kept.
        telemetry.history.write([2, 3], &mut trace);
        assert!(trace.iter().flatten().all(|value| value.is_finite()));
    }

    #[test]
    fn a_window_opened_again_does_not_show_the_last_time_it_was_open() {
        let (mut telemetry, monitor) = watched();
        let audio = buffer(4_800, 1.0);
        for _ in 0..4 {
            let view = telemetry.open(&audio);
            for _ in 0..4_800 {
                telemetry.record([0.0, -6.0, 0.0, 0.0]);
            }
            telemetry.close(&audio, view, |_, _| {});
        }
        assert!(telemetry.history.len > 0);
        monitor.watch(false);
        telemetry.open(&audio);
        monitor.watch(true);
        let quiet = buffer(64, 0.0);
        let view = telemetry.open(&quiet);
        assert!(view.is_some());
        assert_eq!(telemetry.history.len, 0);
        assert_eq!(telemetry.input, 0.0);
    }

    #[test]
    fn a_level_that_is_not_a_number_does_not_stay_on_the_meter() {
        let (mut telemetry, monitor) = watched();
        let broken = buffer(4_800, f32::INFINITY);
        let view = telemetry.open(&broken);
        telemetry.close(&broken, view, |_, _| {});
        let frame = monitor.read().unwrap();
        assert_eq!((frame.input, frame.output), (0.0, 0.0));
    }

    #[test]
    fn a_level_curve_runs_from_silence_to_over_full_scale() {
        let straight = level_curve(|level| level);
        assert_eq!(straight[0], [LOW_DB, LOW_DB]);
        assert_eq!(straight[RESONANCE_CURVE - 1], [HIGH_DB, HIGH_DB]);
        assert!(straight.windows(2).all(|pair| pair[0][0] < pair[1][0]));
        assert!(level_curve(|_| -300.0).iter().all(|[_, y]| *y == LOW_DB));
        assert_eq!(level_db(0.0), LOW_DB);
        assert_eq!(level_db(1.0), 0.0);
    }

    #[test]
    fn an_outline_puts_a_sound_where_it_is_and_looks_at_a_bounded_number_of_samples() {
        let looks = std::cell::Cell::new(0);
        let mut steps = [0.0; 32];
        // A burst over the second quarter of two seconds.
        outline(96_000, &mut steps, |frame| {
            looks.set(looks.get() + 1);
            if (24_000..48_000).contains(&frame) {
                -0.5
            } else {
                0.0
            }
        });
        assert!(steps[..8].iter().all(|level| *level == 0.0));
        assert!(steps[8..16].iter().all(|level| *level == 0.5));
        assert!(steps[16..].iter().all(|level| *level == 0.0));
        assert!(looks.get() <= 32 * LOOKS);
        // A recording shorter than the outline is stretched over it, and one with something
        // in it that is not a number is quiet there.
        outline(4, &mut steps, |frame| {
            [1.0, f32::NAN, 0.25, f32::INFINITY][frame]
        });
        assert_eq!(
            [steps[0], steps[8], steps[16], steps[31]],
            [1.0, 0.0, 0.25, 0.0]
        );
    }

    #[test]
    fn a_cloud_of_points_always_fits() {
        for frames in [0_usize, 1, 127, 128, 129, 480, 4_096] {
            assert!(frames.div_ceil(stride(frames)) <= RESONANCE_CURVE);
            let mut points = [[0.0; 2]; RESONANCE_CURVE];
            let len = scatter(&buffer(frames, 0.5), 1, &mut points);
            assert_eq!(len, frames.div_ceil(stride(frames)));
            assert!(points[..len].iter().all(|point| *point == [0.0, 0.5]));
        }
        // A sound on the right alone is half of the points rather than none of them.
        let mut right = buffer(64, 0.0);
        right.channel_mut(1).fill(0.25);
        let mut points = [[0.0; 2]; RESONANCE_CURVE];
        let len = scatter(&right, 0, &mut points);
        let heard = points[..len].iter().filter(|[x, _]| *x == 0.25).count();
        assert_eq!((len, heard), (64, 32));
    }
}
