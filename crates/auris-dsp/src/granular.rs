//! `auris.fx.granular` — a cloud of tiny pitched grains around the sound, and a micro-stutter.
//!
//! The effect keeps the last couple of seconds of its input in a ring and plays short windowed
//! pieces of it back: transposed, reversed, scattered in time and across the stereo field. Two of
//! its [modes](GranularMode) spawn those pieces as an overlapping cloud; the third plays them end
//! to end as a buffer repeat locked to the tempo.
//!
//! # Causality
//!
//! A grain transposed up reads faster than the ring is written, so one that starts too close to
//! the write head runs into it part way through and plays whatever the ring held a lap ago. Its
//! delay behind the write head changes by a constant amount each frame, `1 - ratio` forwards and
//! `1 + ratio` backwards, so the whole trajectory is known before the grain starts.
//! `start_delay` solves it once per grain, and no grain is ever checked, faded or cut short while
//! it plays.
//!
//! # Aliasing
//!
//! Reading at four times the speed multiplies every frequency by four, and what lands above
//! Nyquist folds back as inharmonic hash. The ring is therefore kept in several copies, each
//! low-passed an octave below the last, and a grain reads the brightest one its ratio allows.
//!
//! # Determinism
//!
//! The spawn clock and the random generator advance per frame and per grain, never per block, and
//! both restart from the same place in `prepare` and `reset`. A render is therefore the same
//! whatever block size it is cut into, and the same every time it is made.
//!
//! # Watched
//!
//! It publishes [`ResonanceKind::Grains`]. A grain's loudness is negative when it is being played
//! backwards, and its pan runs from -1 on the left to 1. The response is not in decibels but how
//! loud the recording is, from the newest of it to the oldest it keeps. The values are the length
//! of a grain in seconds, how many start in a second, how many seconds the recording is, the mode,
//! how many grains are sounding, the spray in seconds, the pitch in semitones, and the shimmer.

use std::borrow::Cow;
use std::sync::Arc;

use auris_core::AudioBuffer;
use auris_core::param::{ParamDescriptor, ParamId, ParamUnit, ParamValueCurve};
use auris_core::plugin::{
    Effect, Parameterized, PluginCategory, PluginDescriptor, PrepareContext, ProcessContext,
    TailContext,
};
use auris_core::resonance::{ResonanceKind, ResonanceMonitor};

use crate::bank::ParamBank;
use crate::biquad::{Biquad, BiquadCoefficients};
use crate::smooth::SmoothedValue;
use crate::telemetry::{Telemetry, outline};
use crate::{MILLISECONDS_PER_SECOND, settled};

const P_MODE: u32 = 0;
const P_GRAIN_MS: u32 = 1;
const P_DENSITY: u32 = 2;
const P_PITCH: u32 = 3;
const P_SHIMMER: u32 = 4;
const P_SPRAY: u32 = 5;
const P_REVERSE: u32 = 6;
const P_FEEDBACK: u32 = 7;
const P_DAMPING_HZ: u32 = 8;
const P_SYNC: u32 = 9;
const P_WIDTH: u32 = 10;
const P_MIX: u32 = 11;

/// Labels for the mode parameter, in value order.
static MODE_CHOICES: [Cow<'static, str>; 3] = [
    Cow::Borrowed("Petal Cloud"),
    Cow::Borrowed("Crystal Shimmer"),
    Cow::Borrowed("Micro Glitch"),
];

/// Labels for the sync parameter, in value order. `T` is a triplet.
static SYNC_CHOICES: [Cow<'static, str>; 8] = [
    Cow::Borrowed("Free"),
    Cow::Borrowed("1/4"),
    Cow::Borrowed("1/8"),
    Cow::Borrowed("1/8T"),
    Cow::Borrowed("1/16"),
    Cow::Borrowed("1/16T"),
    Cow::Borrowed("1/32"),
    Cow::Borrowed("1/64"),
];

/// The trigger period under each entry of [`SYNC_CHOICES`], in quarter-note beats.
///
/// `None` is the `Free` position, where the tempo has no say.
fn sync_beats(choice: usize) -> Option<f64> {
    match choice {
        1 => Some(1.0),
        2 => Some(0.5),
        3 => Some(1.0 / 3.0),
        4 => Some(0.25),
        5 => Some(1.0 / 6.0),
        6 => Some(0.125),
        7 => Some(0.0625),
        _ => None,
    }
}

/// Longest grain the size knob offers.
const MAX_GRAIN_MS: f32 = 250.0;
/// Furthest back the spray knob scatters a read.
const MAX_SPRAY_MS: f32 = 600.0;

/// How far behind the write head a grain may read, in seconds.
///
/// Covers the hungriest cloud grain: a quarter second played backwards at [`MAX_SEMITONES`]
/// crosses `0.25 * (1 + 8)` = 2.25 s of recording. A grain that also asks for spray gives up the
/// part that does not fit.
const CAPTURE_SECONDS: f64 = 2.5;

/// Sample rates the buffers are sized for; anything outside is a host error, not a format.
const MIN_SAMPLE_RATE: f64 = 8_000.0;
const MAX_SAMPLE_RATE: f64 = 384_000.0;

/// Grains that can sound at once: the densest cloud of the longest grains overlaps sixteen, and
/// the rest absorbs the jitter and the grains still ringing after a mode change.
const MAX_GRAINS: usize = 24;

/// Closest a read may start to the write head, in frames beyond what the grain will consume.
const GUARD_FRAMES: f64 = 4.0;
/// Closest a read may ever be: the interpolator takes one neighbour newer than the sample asked
/// for, and the newest sample in the ring is one frame old.
const MIN_READ_DELAY: f64 = 2.0;

/// Highest total transposition, the pitch knob and a shimmer interval together.
const MAX_SEMITONES: f32 = 36.0;

/// Low-passed copies of the capture ring, the first of them unfiltered.
const OCTAVE_LEVELS: usize = 4;
/// Highest read ratio the unfiltered copy serves. Slightly above one, so a unison grain keeps its
/// top octave and a semitone of transposition only folds what is already past hearing.
const FULL_BAND_RATIO: f64 = 1.1;
/// Corner of the first filtered copy, as a fraction of the sample rate. A ratio of two needs
/// everything above a quarter of the rate gone; the corner sits a little under that.
const FIRST_LEVEL_CORNER: f64 = 0.2;

/// Raised-cosine edge at each end of a grain, as a fraction of its length. One half is a Hann
/// window; less leaves a flat top, a Tukey window, which keeps more of a plucked attack.
const PETAL_EDGE: f64 = 0.35;
const CRYSTAL_EDGE: f64 = 0.5;
/// Crossfade between two repeats of a glitched slice, in seconds.
const GLITCH_EDGE_SECONDS: f64 = 0.003;

/// How far a free-running spawn wanders from its regular place, as a fraction of the period.
const SPAWN_JITTER: f64 = 0.35;

/// Shortest trigger period, in seconds. Only an absurd tempo gets here.
const MIN_PERIOD_SECONDS: f64 = 0.002;

/// Spray below which unison grains are treated as copies of one another; see `cloud_level`.
const COHERENT_SPRAY_SECONDS: f64 = 0.010;

/// How many times a captured slice is played, drawn at random per slice.
const REPEAT_CHOICES: [u32; 8] = [2, 2, 2, 3, 3, 4, 4, 8];
const MAX_REPEATS: f64 = 8.0;

/// Level taper of a shimmer grain, in decibels per semitone above the base pitch.
const SHIMMER_TAPER_DB: f32 = -0.15;

/// Corner and lift of the airy shelf the crystal mode adds on its way out of the effect.
const AIR_CORNER_HZ: f32 = 3_500.0;
const AIR_AMOUNT: f32 = 0.6;

/// Corner of the DC blocker in the feedback path.
const DC_CORNER_HZ: f32 = 20.0;

/// Largest sample taken into the ring, about +36 dBFS. A finite but absurd sample from a broken
/// plugin upstream would otherwise overflow the filters it is about to pass through.
const CAPTURE_LIMIT: f32 = 64.0;

/// Ramp time for the mix, feedback and air amounts.
const SMOOTHING_SECONDS: f32 = 0.020;

/// Longest tail the plugin will ask the offline renderer to keep rendering, in seconds.
const MAX_TAIL_SECONDS: f64 = 6.0;

const RNG_SEED: u32 = 0x9E37_79B9;

/// What the grains are arranged into.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum GranularMode {
    /// Overlapping grains scattered around the sound.
    PetalCloud,
    /// Mostly harmonic, softly windowed grains that bloom through the feedback path.
    CrystalShimmer,
    /// A short slice repeated end to end in time.
    MicroGlitch,
}

impl GranularMode {
    /// Maps the parameter's numeric value onto a mode, falling back to [`Self::PetalCloud`].
    pub fn from_value(value: f32) -> Self {
        match value.round() as i32 {
            1 => GranularMode::CrystalShimmer,
            2 => GranularMode::MicroGlitch,
            _ => GranularMode::PetalCloud,
        }
    }

    /// The intervals a shimmer grain may add to the base pitch, each with the cumulative
    /// probability it is drawn under.
    fn intervals(self) -> [(f32, f32); 3] {
        match self {
            GranularMode::CrystalShimmer => [(0.45, 12.0), (0.75, 19.0), (1.0, 24.0)],
            _ => [(0.5, 12.0), (0.8, 7.0), (1.0, 24.0)],
        }
    }

    /// How likely a grain is to be harmonic at a given setting of the shimmer knob. The crystal
    /// mode leans towards it while still leaving both ends of the knob meaning none and all.
    fn harmonic_probability(self, shimmer: f32) -> f32 {
        match self {
            GranularMode::CrystalShimmer => shimmer.sqrt(),
            _ => shimmer,
        }
    }

    /// Gain of one trip round the feedback loop, always below one. The crystal mode recirculates
    /// more for the same knob, which is what makes a chord bloom.
    fn loop_gain(self, feedback: f32) -> f32 {
        match self {
            GranularMode::CrystalShimmer => feedback.powf(0.7),
            _ => feedback,
        }
    }
}

/// The pitches a cloud's grains are played at, each as `[semitones, share of the grains]`, with
/// the parameters as the effect has them: its own pitch, and then the shimmer's intervals over it.
pub fn grain_pitches(mode: f32, pitch: f32, shimmer: f32) -> [[f32; 2]; 4] {
    let mode = GranularMode::from_value(mode);
    let harmonic = mode.harmonic_probability(shimmer);
    let mut below = 0.0;
    let mut pitches = [[pitch, 1.0 - harmonic]; 4];
    for (place, (upto, interval)) in pitches[1..].iter_mut().zip(mode.intervals()) {
        *place = [
            (pitch + interval).min(MAX_SEMITONES),
            harmonic * (upto - below),
        ];
        below = upto;
    }
    pitches
}

/// How many grains are started in a second, with the parameters as the effect has them: as many
/// as the density says when nothing else does, and otherwise one to a division of the beat, or
/// one straight after the other.
pub fn grain_rate(mode: f32, grain_ms: f32, density: f32, sync: f32, bpm: f64) -> f32 {
    let period = match sync_beats(sync.round() as usize) {
        Some(beats) => beats * 60.0 / bpm,
        None if GranularMode::from_value(mode) == GranularMode::MicroGlitch => {
            f64::from(grain_ms / MILLISECONDS_PER_SECOND)
        }
        None => f64::from(density).recip(),
    };
    period.max(MIN_PERIOD_SECONDS).recip() as f32
}

/// How a grain moves through the recording.
#[derive(Copy, Clone, Debug)]
struct Motion {
    /// Read speed, one being the speed it was recorded at.
    ratio: f64,
    reverse: bool,
}

impl Motion {
    /// Frames the delay behind the write head grows by each frame; negative when it closes in.
    fn delay_step(self) -> f64 {
        if self.reverse {
            1.0 + self.ratio
        } else {
            1.0 - self.ratio
        }
    }
}

/// How long a grain is, where it wants to start and how loud it is, in frames.
struct Shape {
    length: f64,
    edge: f64,
    wanted_delay: f64,
    level: f64,
}

/// Where a grain of `length` frames has to start so that it stays inside the ring for all of
/// its life: as near `wanted` frames behind the write head as that allows.
///
/// The delay is linear in time, so its extremes are at the grain's two ends and keeping those
/// inside `MIN_READ_DELAY..=capacity` keeps everything between them inside as well. `length` must
/// already fit, which `fitting_length` sees to.
fn start_delay(wanted: f64, step: f64, length: f64, capacity: f64) -> f64 {
    let closes_by = (-step * length).max(0.0);
    let grows_by = (step * length).max(0.0);
    wanted
        .min(capacity - grows_by)
        .max(closes_by + GUARD_FRAMES)
}

/// The longest grain up to `length` frames that can cross the ring at `step` without leaving it.
fn fitting_length(length: f64, step: f64, capacity: f64) -> f64 {
    if step == 0.0 {
        return length;
    }
    length.min((capacity - GUARD_FRAMES) / step.abs())
}

/// Which low-passed copy of the ring a grain at `ratio` reads.
fn octave_level(ratio: f64) -> usize {
    if ratio <= FULL_BAND_RATIO {
        return 0;
    }
    (ratio.log2() - 1.0e-6)
        .ceil()
        .clamp(1.0, (OCTAVE_LEVELS - 1) as f64) as usize
}

/// Level of one cloud grain, holding the cloud's loudness steady as grains pile up.
///
/// Grains reading different moments add in power. Unison grains with no spray all read the same
/// moment and add in amplitude, which would leave a dense cloud ten decibels hotter than the
/// sound it was made from, so `coherence` moves the correction from one law to the other.
fn cloud_level(overlap: f64, edge: f64, coherence: f64) -> f64 {
    // Mean and mean square of a raised-cosine-edged window with `edge` of its length per side.
    let mean = 1.0 - edge;
    let mean_square = 1.0 - 1.25 * edge;
    let in_power = (overlap * mean_square).max(1.0).sqrt();
    let in_amplitude = (overlap * mean).max(1.0);
    1.0 / (in_power + (in_amplitude - in_power) * coherence)
}

/// Smoothing factor of a one-pole low-pass, as `y += a * (x - y)`.
fn low_pass_factor(corner_hz: f32, sample_rate: f64) -> f32 {
    (1.0 - (-std::f32::consts::TAU * corner_hz / sample_rate as f32).exp()).clamp(0.0, 1.0)
}

/// A one-pole low-pass whose state cannot latch a non-finite value or grind into denormals.
#[derive(Copy, Clone, Default)]
struct OnePole {
    state: f32,
}

impl OnePole {
    #[inline]
    fn next(&mut self, input: f32, factor: f32) -> f32 {
        self.state = settled(self.state + factor * (input - self.state));
        self.state
    }
}

/// One channel's recording and the filters its wet signal passes through.
struct Channel {
    /// The same recording at falling bandwidths, all the same power-of-two length.
    rings: [Vec<f32>; OCTAVE_LEVELS],
    /// Two sections in series for every filtered copy.
    band_limits: [[Biquad; 2]; OCTAVE_LEVELS - 1],
    damping: OnePole,
    air: OnePole,
    dc: OnePole,
    /// Grains summed so far this frame, and the window weight they were summed with.
    sum: f32,
    weight: f32,
}

impl Channel {
    fn new(length: usize, sample_rate: f64) -> Self {
        // The two Q values that make a pair of sections a fourth-order Butterworth.
        const SECTION_Q: [f32; 2] = [0.541_196_1, 1.306_563];
        Self {
            rings: std::array::from_fn(|_| vec![0.0; length]),
            band_limits: std::array::from_fn(|level| {
                let corner = sample_rate * FIRST_LEVEL_CORNER / (1u32 << level) as f64;
                SECTION_Q.map(|q| {
                    Biquad::new(BiquadCoefficients::lowpass(sample_rate, corner as f32, q))
                })
            }),
            damping: OnePole::default(),
            air: OnePole::default(),
            dc: OnePole::default(),
            sum: 0.0,
            weight: 0.0,
        }
    }

    fn reset(&mut self) {
        for ring in &mut self.rings {
            ring.fill(0.0);
        }
        for section in self.band_limits.iter_mut().flatten() {
            section.reset();
        }
        self.damping = OnePole::default();
        self.air = OnePole::default();
        self.dc = OnePole::default();
        self.sum = 0.0;
        self.weight = 0.0;
    }

    #[inline]
    fn capture(&mut self, index: usize, sample: f32) {
        self.rings[0][index] = sample;
        for (sections, ring) in self.band_limits.iter_mut().zip(&mut self.rings[1..]) {
            ring[index] = sections
                .iter_mut()
                .fold(sample, |value, section| section.process_sample(value));
        }
    }

    /// The recording `whole + fraction` frames before `head`, the slot about to be written.
    ///
    /// Four-point Hermite rather than linear: a grain drifts through every fraction, and linear
    /// interpolation would make its top octave flutter as it does.
    #[inline]
    fn read(&self, level: usize, head: usize, whole: usize, fraction: f32) -> f32 {
        let ring = &self.rings[level];
        let mask = ring.len() - 1;
        let at = |delay: usize| ring[head.wrapping_sub(delay) & mask];
        let (newer, here, next, older) = (at(whole - 1), at(whole), at(whole + 1), at(whole + 2));
        let c1 = 0.5 * (next - newer);
        let c2 = newer - 2.5 * here + 2.0 * next - 0.5 * older;
        let c3 = 0.5 * (older - newer) + 1.5 * (here - next);
        ((c3 * fraction + c2) * fraction + c1) * fraction + here
    }
}

/// One sounding piece of the recording.
#[derive(Copy, Clone, Default)]
struct Grain {
    age: u32,
    length: u32,
    /// Frames of raised-cosine edge at either end.
    edge: u32,
    start_delay: f64,
    step: f64,
    octave_level: usize,
    level: f32,
    /// Balance on the first two channels; any others play the grain at its own level.
    balance: [f32; 2],
    /// Whether this is a slice of the glitch, which the next slice crossfades out.
    slice: bool,
}

impl Grain {
    #[inline]
    fn window(&self) -> f32 {
        let from_edge = self.age.min(self.length - self.age);
        if from_edge >= self.edge {
            return 1.0;
        }
        let position = from_edge as f32 / self.edge as f32;
        0.5 - 0.5 * (std::f32::consts::PI * position).cos()
    }

    /// Ends the grain after one more edge, without a step in its window wherever it is.
    fn release(&mut self) {
        self.length = self.length.min(self.age + self.edge);
    }

    /// Frames behind the write head it is reading.
    #[inline]
    fn delay(&self) -> f64 {
        self.start_delay + self.step * f64::from(self.age)
    }

    /// How fast it is being read, and whether backwards: [`Motion::delay_step`] the other way
    /// round. No grain is read forwards slowly enough for the two to be confused.
    fn motion(&self) -> Motion {
        let reverse = self.step > 1.0;
        Motion {
            ratio: if reverse {
                self.step - 1.0
            } else {
                1.0 - self.step
            },
            reverse,
        }
    }

    /// Where it is between the sides, from -1 to 1.
    fn pan(&self) -> f32 {
        // The balance is the square root of one less the pan and of one more.
        let [left, right] = self.balance.map(|side| side * side);
        0.5 * (right - left)
    }
}

/// The random numbers behind one trigger.
///
/// All drawn every time, used or not, so that turning one knob does not reshuffle what the
/// others had chosen.
struct Dice {
    jitter: f32,
    spray: f32,
    harmonic: f32,
    interval: f32,
    reverse: f32,
    pan: f32,
    repeats: f32,
}

/// A xorshift generator: deterministic, allocation-free and a few instructions a draw.
struct Rng(u32);

impl Rng {
    /// The next number in `0..1`.
    fn unit(&mut self) -> f32 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 17;
        self.0 ^= self.0 << 5;
        // The top 24 bits are exactly an `f32` mantissa, so the result never rounds up to one.
        (self.0 >> 8) as f32 / (1u32 << 24) as f32
    }

    fn roll(&mut self) -> Dice {
        Dice {
            jitter: self.unit(),
            spray: self.unit(),
            harmonic: self.unit(),
            interval: self.unit(),
            reverse: self.unit(),
            pan: self.unit(),
            repeats: self.unit(),
        }
    }
}

/// The parameters as one block uses them, in frames.
#[derive(Copy, Clone)]
struct Settings {
    mode: GranularMode,
    /// Trigger period in beats while it is locked to the tempo.
    beats: Option<f64>,
    period: f64,
    grain: f64,
    spray: f64,
    pitch: f32,
    /// Probability that a grain takes one of the mode's intervals.
    harmonic: f32,
    reverse: f32,
    width: f32,
}

/// A granular cloud, crystalline shimmer and tempo-locked micro-stutter.
pub struct GranularCloud {
    params: ParamBank,
    sample_rate: f64,
    /// Furthest back a grain may read, in frames.
    capacity: f64,
    channels: Vec<Channel>,
    /// Frames captured since the last reset; its low bits are the ring's write position.
    captured: u64,
    grains: [Grain; MAX_GRAINS],
    /// The first this many of `grains` are sounding.
    active: usize,
    rng: Rng,
    /// Periods since the last trigger, and how many it takes to make the next.
    phase: f64,
    threshold: f64,
    /// Frame at which the glitch's current slice begins, and how often it is still to be played.
    slice_start: i64,
    repeats_left: u32,
    mix: SmoothedValue,
    feedback: SmoothedValue,
    air: SmoothedValue,
    /// Tempo of the last processed block, for [`Effect::tail_frames`] between blocks.
    bpm: f64,
    /// Where the transport will be if the next block follows this one, and the division the
    /// clock was last aligned to: when either is wrong, the clock is put back on the grid.
    expected_playhead: Option<u64>,
    aligned_beats: Option<f64>,
    telemetry: Telemetry,
}

impl Default for GranularCloud {
    fn default() -> Self {
        Self::new()
    }
}

impl GranularCloud {
    /// A new granular cloud at its default settings.
    pub fn new() -> Self {
        let descriptors = vec![
            ParamDescriptor::new(P_MODE, "mode", "Mode", 0.0, 0.0, 0.0)
                .with_choices(&MODE_CHOICES)
                .with_description("Petal Cloud scatters overlapping grains around the sound, Crystal Shimmer blooms in octaves and fifths, Micro Glitch repeats short slices rhythmically."),
            ParamDescriptor::new(P_GRAIN_MS, "grain_ms", "Grain Size", 8.0, MAX_GRAIN_MS, 65.0)
                .with_unit(ParamUnit::Milliseconds)
                .with_curve(ParamValueCurve::Logarithmic)
                .with_description("Length of each grain; short is sparkling and textural, long is smooth. Sets the slice length in Micro Glitch when Sync is Free."),
            ParamDescriptor::hertz(P_DENSITY, "density", "Density", 2.0, 64.0, 18.0)
                .with_description("Grains started per second in the two cloud modes when Sync is Free; higher values overlap into a continuous texture."),
            ParamDescriptor::new(P_PITCH, "pitch", "Pitch", -12.0, 24.0, 12.0)
                .with_unit(ParamUnit::Semitones)
                .with_steps(37)
                .with_description("Transposition of every grain in whole semitones, without changing the timing."),
            ParamDescriptor::percent(P_SHIMMER, "shimmer", "Shimmer", 0.45)
                .with_description("How many grains jump a further octave, fifth or two octaves above Pitch."),
            ParamDescriptor::new(P_SPRAY, "spray", "Time Spray", 0.0, MAX_SPRAY_MS, 120.0)
                .with_unit(ParamUnit::Milliseconds)
                .with_description("How far back in the recent sound grains are randomly picked from; in Micro Glitch it moves back by whole slices to stay in time."),
            ParamDescriptor::percent(P_REVERSE, "reverse", "Reverse", 0.25)
                .with_description("Probability that a grain plays backwards."),
            ParamDescriptor::new(P_FEEDBACK, "feedback", "Feedback", 0.0, 0.85, 0.25)
                .with_unit(ParamUnit::Percent)
                .with_description("Amount of the grains recorded again and granulated in turn; with a raised Pitch each pass climbs higher."),
            ParamDescriptor::hertz(P_DAMPING_HZ, "damping_hz", "Damping", 400.0, 20_000.0, 9_000.0)
                .with_description("Low-pass cutoff on the grains and their feedback; lower values make a darker cloud that fades sooner."),
            ParamDescriptor::new(P_SYNC, "sync", "Sync", 0.0, 0.0, 0.0)
                .with_choices(&SYNC_CHOICES)
                .with_description("Locks grain triggers, and the slice length in Micro Glitch, to a note division of the song tempo; Free uses Density or Grain Size."),
            ParamDescriptor::percent(P_WIDTH, "width", "Stereo Width", 0.85)
                .with_description("How far grains scatter between left and right; 0% leaves the stereo image as it was."),
            ParamDescriptor::percent(P_MIX, "mix", "Mix", 0.35)
                .with_description("Dry/wet balance; set to 100% when using the effect on a dedicated return bus."),
        ];
        let sample_rate = 48_000.0;
        let smoother = SmoothedValue::new(0.0, SMOOTHING_SECONDS, sample_rate as f32);
        let mut plugin = Self {
            params: ParamBank::new(descriptors),
            sample_rate,
            capacity: CAPTURE_SECONDS * sample_rate,
            channels: Vec::new(),
            captured: 0,
            grains: [Grain::default(); MAX_GRAINS],
            active: 0,
            rng: Rng(RNG_SEED),
            phase: 0.0,
            threshold: 0.0,
            slice_start: 0,
            repeats_left: 0,
            mix: smoother,
            feedback: smoother,
            air: smoother,
            bpm: 120.0,
            expected_playhead: None,
            aligned_beats: None,
            telemetry: Telemetry::new(ResonanceKind::Grains),
        };
        plugin.rewind();
        plugin
    }

    /// The mode currently selected.
    pub fn mode(&self) -> GranularMode {
        GranularMode::from_value(self.params.at(P_MODE))
    }

    /// Everything but the recording itself, back to where a fresh render starts.
    fn rewind(&mut self) {
        self.captured = 0;
        self.active = 0;
        self.rng = Rng(RNG_SEED);
        // Due at once: the first trigger is on the first frame.
        self.phase = 1.0;
        self.threshold = 1.0;
        self.slice_start = 0;
        self.repeats_left = 0;
        self.expected_playhead = None;
        self.aligned_beats = None;
        self.telemetry.reset();
        self.mix.snap_to(self.params.at(P_MIX));
        self.feedback.snap_to(self.loop_gain());
        self.air.snap_to(self.air_amount());
    }

    fn loop_gain(&self) -> f32 {
        self.mode().loop_gain(self.params.at(P_FEEDBACK))
    }

    fn air_amount(&self) -> f32 {
        if self.mode() == GranularMode::CrystalShimmer {
            AIR_AMOUNT
        } else {
            0.0
        }
    }

    fn frames_in_ms(&self, milliseconds: f32) -> f64 {
        f64::from(milliseconds) * self.sample_rate / f64::from(MILLISECONDS_PER_SECOND)
    }

    fn settings_at_bpm(&self, bpm: f64) -> Settings {
        let mode = self.mode();
        let grain = self.frames_in_ms(self.params.at(P_GRAIN_MS));
        let beats = sync_beats(self.params.at(P_SYNC).round() as usize);
        let period = match beats {
            Some(beats) => beats * 60.0 / bpm * self.sample_rate,
            None if mode == GranularMode::MicroGlitch => grain,
            None => self.sample_rate / f64::from(self.params.at(P_DENSITY)),
        };
        Settings {
            mode,
            beats,
            period: period.max(MIN_PERIOD_SECONDS * self.sample_rate),
            grain,
            spray: self.frames_in_ms(self.params.at(P_SPRAY)),
            pitch: self.params.at(P_PITCH),
            harmonic: mode.harmonic_probability(self.params.at(P_SHIMMER)),
            reverse: self.params.at(P_REVERSE),
            width: self.params.at(P_WIDTH),
        }
    }

    /// Puts a tempo-locked clock on the song's grid whenever the transport starts, jumps or the
    /// division changes; between those it runs on by itself and follows the tempo.
    ///
    /// The block knows its position in frames and the tempo now, not its position in beats, so
    /// after a tempo change earlier in the song the grid is the one the current tempo implies.
    fn align_to_transport(&mut self, settings: &Settings, ctx: &ProcessContext, frames: usize) {
        if !ctx.is_playing {
            self.expected_playhead = None;
            return;
        }
        let moved = self.expected_playhead != Some(ctx.playhead_samples);
        self.expected_playhead = Some(ctx.playhead_samples.saturating_add(frames as u64));
        if (moved || self.aligned_beats != settings.beats) && settings.beats.is_some() {
            let phase = (ctx.playhead_samples as f64 / settings.period).fract();
            // Within half a frame of the line on either side is on it, and due now.
            let half_frame = 0.5 / settings.period;
            self.phase = if phase < half_frame || phase > 1.0 - half_frame {
                1.0
            } else {
                phase
            };
            self.threshold = 1.0;
        }
        self.aligned_beats = settings.beats;
    }

    /// Advances the spawn clock by one frame, starting a grain when it comes round.
    #[inline]
    fn tick(&mut self, settings: &Settings) {
        // The tolerance absorbs the rounding of a period added up from thousands of frames.
        if self.phase >= self.threshold - 1.0e-9 {
            self.phase = (self.phase - self.threshold).max(0.0);
            let dice = self.rng.roll();
            let locked = settings.beats.is_some() || settings.mode == GranularMode::MicroGlitch;
            self.threshold = if locked {
                1.0
            } else {
                1.0 + SPAWN_JITTER * (2.0 * f64::from(dice.jitter) - 1.0)
            };
            self.trigger(settings, &dice);
        }
        self.phase += 1.0 / settings.period;
    }

    fn trigger(&mut self, settings: &Settings, dice: &Dice) {
        let interval = if dice.harmonic < settings.harmonic {
            settings
                .mode
                .intervals()
                .iter()
                .find(|(cumulative, _)| dice.interval < *cumulative)
                .map_or(0.0, |(_, semitones)| *semitones)
        } else {
            0.0
        };
        let semitones = (settings.pitch + interval).min(MAX_SEMITONES);
        let ratio = f64::from(semitones / 12.0).exp2();
        let reverse = dice.reverse < settings.reverse;
        let motion = Motion { ratio, reverse };

        let slice = settings.mode == GranularMode::MicroGlitch;
        let shape = if slice {
            self.slice(settings, dice, motion)
        } else {
            self.petal(settings, dice, motion)
        };

        if slice {
            for grain in &mut self.grains[..self.active] {
                if grain.slice {
                    grain.release();
                }
            }
        }
        // A full pool drops the newcomer: cutting a sounding grain to make room would click.
        let Some(free) = self.grains.get_mut(self.active) else {
            return;
        };
        self.active += 1;

        let pan = (2.0 * dice.pan - 1.0) * settings.width;
        let taper = auris_core::param::db_to_gain(interval * SHIMMER_TAPER_DB);
        *free = Grain {
            age: 0,
            length: shape.length as u32,
            edge: shape.edge as u32,
            start_delay: start_delay(
                shape.wanted_delay,
                motion.delay_step(),
                shape.length,
                self.capacity,
            ),
            step: motion.delay_step(),
            octave_level: octave_level(ratio),
            level: shape.level as f32 * taper,
            // Equal power, and exactly one on both sides in the middle.
            balance: [(1.0 - pan).sqrt(), (1.0 + pan).sqrt()],
            slice,
        };
    }

    /// A grain of the cloud.
    fn petal(&self, settings: &Settings, dice: &Dice, motion: Motion) -> Shape {
        let step = motion.delay_step();
        let edge_fraction = match settings.mode {
            GranularMode::CrystalShimmer => CRYSTAL_EDGE,
            _ => PETAL_EDGE,
        };
        let length = fitting_length(settings.grain, step, self.capacity).floor();
        let edge = (length * edge_fraction).floor().max(1.0);
        // Spray is on top of the head start a fast grain needs, not instead of it.
        let nearest = (-step * length).max(0.0) + GUARD_FRAMES;
        let wanted_delay = nearest + settings.spray * f64::from(dice.spray);
        let coherence = if step == 0.0 {
            (1.0 - settings.spray / (COHERENT_SPRAY_SECONDS * self.sample_rate)).max(0.0)
        } else {
            0.0
        };
        Shape {
            length,
            edge,
            wanted_delay,
            level: cloud_level(length / settings.period, edge_fraction, coherence),
        }
    }

    /// One repeat of the glitch, choosing a new slice when the current one has been played out
    /// or has scrolled too far back to reach.
    fn slice(&mut self, settings: &Settings, dice: &Dice, motion: Motion) -> Shape {
        let step = motion.delay_step();
        let span = settings.period.min(self.capacity);
        let edge = (GLITCH_EDGE_SECONDS * self.sample_rate)
            .min(span * 0.25)
            .floor()
            .max(1.0);
        // One edge longer than the period, so that each repeat fades out under the next.
        let length = fitting_length((span + edge).ceil(), step, self.capacity).floor();
        let edge = edge.min((length * 0.5).floor()).max(1.0);

        let now = self.captured as i64;
        let grows_by = (step * length).max(0.0);
        let too_far = (now - self.slice_start) as f64 + grows_by > self.capacity;
        if self.repeats_left == 0 || too_far {
            // Whole slices back, so that what is picked up was itself on the grid.
            let slices = (settings.spray / span).floor() + 1.0;
            let back = (f64::from(dice.spray) * slices).floor() + 1.0;
            let reach = (back * span + GUARD_FRAMES).min(self.capacity);
            self.slice_start = now - reach.round() as i64;
            let choice = (dice.repeats * REPEAT_CHOICES.len() as f32) as usize;
            self.repeats_left = REPEAT_CHOICES[choice.min(REPEAT_CHOICES.len() - 1)];
        }
        self.repeats_left -= 1;

        let from_start = (now - self.slice_start) as f64;
        // Backwards it starts from the end of the same material.
        let wanted_delay = if motion.reverse {
            from_start - motion.ratio * span
        } else {
            from_start
        };
        Shape {
            length,
            edge,
            wanted_delay,
            level: 1.0,
        }
    }

    /// Sums every sounding grain into the channels' accumulators and ages them one frame.
    #[inline]
    fn render_grains(&mut self, channels: usize) {
        let head = self.captured as usize;
        let longest = self.capacity + 1.0;
        let channels = &mut self.channels[..channels];
        let mono = channels.len() == 1;
        let mut index = 0;
        while index < self.active {
            let grain = &mut self.grains[index];
            let delay = grain.delay();
            debug_assert!(
                (MIN_READ_DELAY..=longest).contains(&delay),
                "a grain left the recording, {delay} frames back"
            );
            let delay = delay.clamp(MIN_READ_DELAY, longest);
            let whole = delay as usize;
            let fraction = (delay - whole as f64) as f32;
            let weight = grain.window() * grain.level;
            for (position, channel) in channels.iter_mut().enumerate() {
                let balance = if mono {
                    1.0
                } else {
                    grain.balance.get(position).copied().unwrap_or(1.0)
                };
                let weight = weight * balance;
                channel.sum += weight * channel.read(grain.octave_level, head, whole, fraction);
                channel.weight += weight;
            }
            grain.age += 1;
            if grain.age >= grain.length {
                self.active -= 1;
                self.grains[index] = self.grains[self.active];
            } else {
                index += 1;
            }
        }
    }

    fn tail_frames_at_bpm(&self, bpm: f64) -> usize {
        let settings = self.settings_at_bpm(bpm);
        let highest = if settings.harmonic > 0.0 {
            settings.pitch + 24.0
        } else {
            settings.pitch
        };
        let ratio = f64::from(highest.min(MAX_SEMITONES) / 12.0).exp2();
        // How long after a sound the last grain that can still reach it has finished. The oldest
        // moment a grain touches is its start delay plus what it reads backwards, and it may
        // start any time until that moment has scrolled out of the ring.
        let (length, reach) = if settings.mode == GranularMode::MicroGlitch {
            let span = settings.period.min(self.capacity);
            (span, settings.spray + (MAX_REPEATS + 2.0 + ratio) * span)
        } else {
            (
                settings.grain,
                settings.spray + (1.0 + ratio) * settings.grain,
            )
        };
        let pass = reach.min(self.capacity) + length;
        let gain = f64::from(self.loop_gain());
        // Trips round the loop until 60 dB down, plus the one that needs no feedback.
        let passes = if gain > 1.0e-4 {
            1.0 + 0.001f64.ln() / gain.ln()
        } else {
            1.0
        };
        (pass * passes)
            .min(MAX_TAIL_SECONDS * self.sample_rate)
            .ceil() as usize
    }
}

impl Parameterized for GranularCloud {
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

impl Effect for GranularCloud {
    fn descriptor(&self) -> PluginDescriptor {
        PluginDescriptor::effect(
            "auris.fx.granular",
            "Granular Cloud",
            "Pitched micro-grain clouds, crystalline shimmer and tempo-synced micro-stutter",
            PluginCategory::Delay,
        )
    }

    fn prepare(&mut self, ctx: &PrepareContext) {
        self.sample_rate = if ctx.sample_rate.is_finite() {
            ctx.sample_rate.clamp(MIN_SAMPLE_RATE, MAX_SAMPLE_RATE)
        } else {
            MIN_SAMPLE_RATE
        };
        self.capacity = (CAPTURE_SECONDS * self.sample_rate).floor();
        // Beyond the furthest read: the interpolator's two older neighbours, and rounding.
        let length = (self.capacity as usize + 8).next_power_of_two();
        self.channels.clear();
        self.channels.resize_with(ctx.channel_count.max(1), || {
            Channel::new(length, self.sample_rate)
        });
        for smoother in [&mut self.mix, &mut self.feedback, &mut self.air] {
            smoother.set_time(SMOOTHING_SECONDS, self.sample_rate as f32);
        }
        self.telemetry.prepare(self.sample_rate as f32);
        self.rewind();
    }

    fn reset(&mut self) {
        for channel in &mut self.channels {
            channel.reset();
        }
        self.rewind();
    }

    fn process(&mut self, buffer: &mut AudioBuffer, ctx: &ProcessContext) {
        let frames = buffer.frame_count();
        let channels = buffer.channel_count().min(self.channels.len());
        if frames == 0 || channels == 0 {
            return;
        }
        let view = self.telemetry.open(buffer);
        if ctx.bpm.is_finite() && ctx.bpm > 0.0 {
            self.bpm = ctx.bpm;
        }
        let settings = self.settings_at_bpm(self.bpm);
        self.align_to_transport(&settings, ctx, frames);

        self.mix.set_target(self.params.at(P_MIX));
        self.feedback.set_target(self.loop_gain());
        self.air.set_target(self.air_amount());
        let damping = low_pass_factor(self.params.at(P_DAMPING_HZ), self.sample_rate);
        let air_split = low_pass_factor(AIR_CORNER_HZ, self.sample_rate);
        let dc_split = low_pass_factor(DC_CORNER_HZ, self.sample_rate);

        for frame in 0..frames {
            let mix = self.mix.next_value();
            let feedback = self.feedback.next_value();
            let air = self.air.next_value();

            self.tick(&settings);
            // Read before write: every grain sees only frames that have already gone by.
            self.render_grains(channels);

            let head = self.captured as usize;
            for (channel, samples) in self.channels[..channels]
                .iter_mut()
                .zip(buffer.channels_mut())
            {
                let sample = &mut samples[frame];
                let dry = settled(*sample);
                let grains = channel.damping.next(channel.sum, damping);
                // Averaged rather than summed on the way back in. Overlapping grains add up to
                // more than the recording they came from, and that surplus on top of a loop gain
                // near one is a loop that grows.
                let returned = grains / channel.weight.max(1.0);
                channel.sum = 0.0;
                channel.weight = 0.0;

                let returned = returned - channel.dc.next(returned, dc_split);
                let captured = dry + (returned * feedback).tanh();
                let index = head & (channel.rings[0].len() - 1);
                channel.capture(
                    index,
                    settled(captured.clamp(-CAPTURE_LIMIT, CAPTURE_LIMIT)),
                );

                let wet = grains + air * (grains - channel.air.next(grains, air_split));
                *sample = dry * (1.0 - mix) + wet * mix;
            }
            self.captured += 1;
        }

        let rate = self.sample_rate;
        self.telemetry.close(buffer, view, |frame, _| {
            let sounding = &self.grains[..self.active];
            for ((grain, place), heard) in
                sounding.iter().zip(&mut frame.curve).zip(&mut frame.trace)
            {
                let Motion { ratio, reverse } = grain.motion();
                let loudness = grain.window() * grain.level;
                *place = [(grain.delay() / rate) as f32, 12.0 * ratio.log2() as f32];
                *heard = [if reverse { -loudness } else { loudness }, grain.pan()];
            }
            frame.curve_len = sounding.len();
            frame.trace_len = sounding.len();
            // The louder of the first two sides, wherever along the recording it is.
            let sides = &self.channels[..channels.min(2)];
            let head = self.captured as usize;
            outline(self.capacity as usize, &mut frame.response, |ago| {
                sides.iter().fold(0.0, |loudest, side| {
                    let ring = &side.rings[0];
                    ring[head.wrapping_sub(ago + 1) & (ring.len() - 1)]
                        .abs()
                        .max(loudest)
                })
            });
            frame.values = [
                (settings.grain / rate) as f32,
                (rate / settings.period) as f32,
                (self.capacity / rate) as f32,
                self.params.at(P_MODE),
                sounding.len() as f32,
                (settings.spray / rate) as f32,
                settings.pitch,
                self.params.at(P_SHIMMER),
            ];
        });
    }

    fn resonance_monitor(&self) -> Option<Arc<ResonanceMonitor>> {
        Some(self.telemetry.monitor())
    }

    fn tail_frames(&self) -> usize {
        self.tail_frames_at_bpm(self.bpm)
    }

    fn tail_frames_with_context(&self, context: &TailContext) -> usize {
        // A slower tempo lengthens every division; free time ignores it.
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

    /// An effect with every random choice switched off and only the grains to be heard: unison,
    /// forwards, no spray, no spread, no feedback, no damping to speak of.
    fn plain(mode: f32, overrides: &[(&str, f32)]) -> GranularCloud {
        let mut plugin = GranularCloud::new();
        let base = [
            ("mode", mode),
            ("pitch", 0.0),
            ("shimmer", 0.0),
            ("spray", 0.0),
            ("reverse", 0.0),
            ("feedback", 0.0),
            ("damping_hz", 20_000.0),
            ("width", 0.0),
            ("mix", 1.0),
        ];
        for (key, value) in base.iter().chain(overrides) {
            assert!(plugin.set_param_by_key(key, *value), "no parameter {key}");
        }
        plugin.prepare(&PrepareContext::new(SR, 4_096, 2));
        plugin
    }

    /// The default settings in `mode`, with some changed.
    fn stock(mode: f32, overrides: &[(&str, f32)]) -> GranularCloud {
        let mut plugin = GranularCloud::new();
        plugin.set_param_by_key("mode", mode);
        for (key, value) in overrides {
            assert!(plugin.set_param_by_key(key, *value), "no parameter {key}");
        }
        plugin.prepare(&PrepareContext::new(SR, 4_096, 2));
        plugin
    }

    /// Runs `input` through both channels in blocks of `block`, with the transport rolling.
    fn run_in_blocks(
        plugin: &mut GranularCloud,
        input: &[f32],
        block: usize,
        bpm: f64,
    ) -> [Vec<f32>; 2] {
        let mut output = [Vec::new(), Vec::new()];
        let mut start = 0;
        while start < input.len() {
            let frames = block.min(input.len() - start);
            let mut buffer = AudioBuffer::stereo(frames, SR);
            for channel in buffer.channels_mut() {
                channel.copy_from_slice(&input[start..start + frames]);
            }
            let ctx = ProcessContext::realtime(SR, frames, start as u64, bpm, true);
            plugin.process(&mut buffer, &ctx);
            for (collected, channel) in output.iter_mut().zip(buffer.channels()) {
                collected.extend_from_slice(channel);
            }
            start += frames;
        }
        output
    }

    fn run(plugin: &mut GranularCloud, input: &[f32]) -> [Vec<f32>; 2] {
        run_in_blocks(plugin, input, 512, 120.0)
    }

    fn sine(hz: f64, frames: usize) -> Vec<f32> {
        (0..frames)
            .map(|n| (std::f64::consts::TAU * hz * n as f64 / SR).sin() as f32 * 0.5)
            .collect()
    }

    fn noise(frames: usize) -> Vec<f32> {
        let mut rng = Rng(0x1234_5678);
        (0..frames).map(|_| rng.unit() - 0.5).collect()
    }

    fn peak(samples: &[f32]) -> f32 {
        samples.iter().fold(0.0, |high, s| high.max(s.abs()))
    }

    fn rms(samples: &[f32]) -> f32 {
        (samples.iter().map(|s| s * s).sum::<f32>() / samples.len() as f32).sqrt()
    }

    /// Mean power within a few hertz of `hz`: grains restart the phase of what they carry, so a
    /// single correlation over the whole signal would cancel.
    fn power_at(samples: &[f32], hz: f64) -> f64 {
        let windows = samples.as_chunks::<4_800>().0.iter();
        let count = windows.len() as f64;
        windows
            .map(|window| {
                let (mut re, mut im) = (0.0f64, 0.0f64);
                for (n, sample) in window.iter().enumerate() {
                    let (sin, cos) = (std::f64::consts::TAU * hz * n as f64 / SR).sin_cos();
                    re += f64::from(*sample) * cos;
                    im += f64::from(*sample) * sin;
                }
                (re * re + im * im) / (window.len() as f64).powi(2)
            })
            .sum::<f64>()
            / count
    }

    /// The strongest partial among candidates a semitone apart around `hz`.
    fn strongest(samples: &[f32], hz: f64) -> f64 {
        (-24..=48)
            .map(|step| hz * 2f64.powf(f64::from(step) / 12.0))
            .max_by(|a, b| power_at(samples, *a).total_cmp(&power_at(samples, *b)))
            .unwrap()
    }

    #[test]
    fn the_parameters_are_the_published_ones() {
        let plugin = GranularCloud::new();
        let summary: Vec<(&str, f32, f32, f32)> = plugin
            .parameters()
            .iter()
            .map(|p| (p.key.as_ref(), p.min, p.max, p.default))
            .collect();
        assert_eq!(
            summary,
            [
                ("mode", 0.0, 2.0, 0.0),
                ("grain_ms", 8.0, 250.0, 65.0),
                ("density", 2.0, 64.0, 18.0),
                ("pitch", -12.0, 24.0, 12.0),
                ("shimmer", 0.0, 1.0, 0.45),
                ("spray", 0.0, 600.0, 120.0),
                ("reverse", 0.0, 1.0, 0.25),
                ("feedback", 0.0, 0.85, 0.25),
                ("damping_hz", 400.0, 20_000.0, 9_000.0),
                ("sync", 0.0, 7.0, 0.0),
                ("width", 0.0, 1.0, 0.85),
                ("mix", 0.0, 1.0, 0.35),
            ]
        );
        for parameter in plugin.parameters() {
            assert!(!parameter.description.is_empty(), "{}", parameter.key);
        }
    }

    #[test]
    fn no_grain_can_leave_the_recording() {
        // The trajectory is a straight line, so its two ends are its extremes. Swept over every
        // ratio, direction, length and rate there is, with requests from absurdly near to
        // absurdly far.
        for rate in [MIN_SAMPLE_RATE, 44_100.0, SR, MAX_SAMPLE_RATE] {
            let capacity = (CAPTURE_SECONDS * rate).floor();
            for semitones in -12..=MAX_SEMITONES as i32 {
                for reverse in [false, true] {
                    let motion = Motion {
                        ratio: (f64::from(semitones) / 12.0).exp2(),
                        reverse,
                    };
                    let step = motion.delay_step();
                    for seconds in [0.002, 0.008, 0.065, 0.25, 1.0, 10.0] {
                        let length = fitting_length(seconds * rate, step, capacity).floor();
                        assert!(length >= 1.0);
                        if seconds <= f64::from(MAX_GRAIN_MS) / 1_000.0 {
                            assert_eq!(length, (seconds * rate).floor(), "a cloud grain was cut");
                        }
                        for wanted in [-1.0e9, 0.0, 1_000.0, 0.6 * rate, 1.0e9] {
                            let first = start_delay(wanted, step, length, capacity);
                            let last = first + step * length;
                            for delay in [first, last] {
                                assert!(
                                    (GUARD_FRAMES - 1.0e-6..=capacity + 1.0e-6).contains(&delay),
                                    "{semitones} st, reverse {reverse}, {seconds} s at {rate}: \
                                     {delay} of {capacity}"
                                );
                            }
                        }
                    }
                }
            }
        }
    }

    #[test]
    fn a_fast_grain_with_no_spray_never_overtakes_the_write_head() {
        // Two octaves up reads four frames for every one written. A grain that ran into the
        // write head would jump to what the ring held a lap ago, a step no 1.76 kHz tone makes.
        // (`render_grains` also asserts every delay it reads at, in a debug build.)
        for grain_ms in [8.0, 65.0, 250.0] {
            let mut plugin = plain(0.0, &[("pitch", 24.0), ("grain_ms", grain_ms)]);
            let output = run(&mut plugin, &sine(440.0, 96_000));
            let settled = &output[0][48_000..];
            if grain_ms > 60.0 {
                assert!((strongest(settled, 440.0) - 1_760.0).abs() < 1.0);
            }
            let slope = settled
                .windows(2)
                .fold(0.0f32, |high, pair| high.max((pair[1] - pair[0]).abs()));
            let steepest = std::f32::consts::TAU * 1_760.0 / SR as f32 * peak(settled);
            assert!(
                slope < steepest * 1.15,
                "{grain_ms} ms: a step of {slope}, the tone itself moves {steepest}"
            );
        }
    }

    #[test]
    fn every_extreme_setting_reads_inside_the_ring() {
        // Drives the assertion in `render_grains` through the whole effect, where the clocks and
        // the slice bookkeeping feed it as well.
        for mode in [0.0, 1.0, 2.0] {
            for pitch in [-12.0, 0.0, 24.0] {
                for reverse in [0.0, 1.0] {
                    for sync in [0.0, 1.0, 7.0] {
                        let mut plugin = stock(
                            mode,
                            &[
                                ("pitch", pitch),
                                ("reverse", reverse),
                                ("sync", sync),
                                ("shimmer", 1.0),
                                ("spray", 600.0),
                                ("grain_ms", 250.0),
                                ("density", 64.0),
                                ("feedback", 0.85),
                            ],
                        );
                        for bpm in [20.0, 999.0] {
                            let output =
                                run_in_blocks(&mut plugin, &sine(220.0, 60_000), 4_096, bpm);
                            assert!(output.iter().flatten().all(|s| s.is_finite()));
                            assert!(peak(&output[0]) < 8.0);
                        }
                    }
                }
            }
        }
    }

    #[test]
    fn the_pitch_knob_moves_the_cloud_by_the_interval_asked_for() {
        for semitones in [-12.0, 0.0, 7.0, 12.0] {
            let mut plugin = plain(0.0, &[("pitch", semitones), ("grain_ms", 120.0)]);
            let output = run(&mut plugin, &sine(440.0, 96_000));
            let expected = 440.0 * 2f64.powf(f64::from(semitones) / 12.0);
            let found = strongest(&output[0][24_000..], 440.0);
            assert!(
                (found - expected).abs() < 1.0,
                "{semitones} st gave {found}"
            );
        }
    }

    #[test]
    fn shimmer_adds_the_harmonic_intervals() {
        let twelfth = 440.0 * 2f64.powf(19.0 / 12.0);
        let powers = |shimmer: f32| {
            let mut plugin = plain(1.0, &[("shimmer", shimmer), ("grain_ms", 200.0)]);
            let output = run(&mut plugin, &sine(440.0, 240_000));
            [440.0, 880.0, twelfth, 1_760.0].map(|hz| power_at(&output[0][24_000..], hz))
        };
        let none = powers(0.0);
        let all = powers(1.0);
        for harmonic in 1..4 {
            assert!(
                none[harmonic] < none[0] * 1.0e-3,
                "harmonics without shimmer"
            );
            assert!(
                all[harmonic] > all[0] * 10.0,
                "interval {harmonic} is missing: {all:?}"
            );
        }
    }

    #[test]
    fn a_grain_two_octaves_up_does_not_fold_the_top_of_the_band() {
        // Four times 10 kHz is 40 kHz, which would fold to a plainly audible 8 kHz.
        let mut plugin = plain(0.0, &[("pitch", 24.0), ("density", 40.0)]);
        let folded = run(&mut plugin, &sine(10_000.0, 48_000));
        let mut plugin = plain(0.0, &[("pitch", 24.0), ("density", 40.0)]);
        let kept = run(&mut plugin, &sine(1_000.0, 48_000));
        let ratio = rms(&folded[0][24_000..]) / rms(&kept[0][24_000..]);
        assert!(ratio < 0.05, "the alias is only {ratio} down");
    }

    #[test]
    fn a_reverse_grain_is_the_recording_backwards() {
        let input = noise(96_000);
        // Smoothed, so that the damping filter leaves the waveform recognisable.
        let input: Vec<f32> = input
            .windows(32)
            .map(|w| w.iter().sum::<f32>() / 8.0)
            .collect();
        let mut plugin = plain(2.0, &[("reverse", 1.0), ("sync", 4.0)]);
        let output = run(&mut plugin, &input);

        // A sixteenth at 120 BPM is 6000 frames. Inside each one the output is some stretch of
        // the input read backwards: find the stretch, then ask how alike they are.
        let period = 6_000;
        for repeat in 8..12 {
            let heard = &output[0][repeat * period + 500..(repeat + 1) * period - 500];
            let best = (0..repeat * period - heard.len())
                .map(|start| {
                    let source = &input[start..start + heard.len()];
                    let (mut dot, mut a, mut b) = (0.0f32, 0.0f32, 0.0f32);
                    // A coarse look at every place; only the right one stands out.
                    for (x, y) in heard.iter().zip(source.iter().rev()).step_by(7) {
                        dot += x * y;
                        a += x * x;
                        b += y * y;
                    }
                    dot / (a * b).sqrt().max(1.0e-9)
                })
                .fold(0.0f32, f32::max);
            assert!(best > 0.97, "repeat {repeat} correlates only {best}");
        }
    }

    #[test]
    fn the_sync_menu_spells_the_common_notes() {
        assert_eq!(sync_beats(0), None);
        assert_eq!(sync_beats(8), None);
        for (choice, label) in SYNC_CHOICES.iter().enumerate().skip(1) {
            let triplet = label.ends_with('T');
            let division: f64 = label
                .trim_start_matches("1/")
                .trim_end_matches('T')
                .parse()
                .unwrap();
            let beats = 4.0 / division * if triplet { 2.0 / 3.0 } else { 1.0 };
            assert!((sync_beats(choice).unwrap() - beats).abs() < 1.0e-12);
        }
    }

    /// Of the pairs of neighbouring periods, how many are the same audio twice.
    fn repeated_periods(output: &[f32], period: usize) -> (usize, usize) {
        // Clear of the crossfade, which mixes in whatever the last period was.
        let edge = 200;
        let periods: Vec<&[f32]> = output.chunks_exact(period).skip(2).collect();
        let same = periods
            .windows(2)
            .filter(|pair| {
                pair[0][edge..]
                    .iter()
                    .zip(&pair[1][edge..])
                    .all(|(a, b)| (a - b).abs() < 1.0e-4)
            })
            .count();
        (same, periods.len() - 1)
    }

    #[test]
    fn the_glitch_repeats_its_slice_on_the_tempo_grid() {
        // Noise never repeats by itself, so a match a period apart is the effect's doing.
        let input = noise(240_000);
        for (sync, bpm, period) in [
            (4.0, 120.0, 6_000),
            (6.0, 150.0, 2_400),
            (3.0, 100.0, 9_600),
        ] {
            let mut plugin = plain(2.0, &[("sync", sync)]);
            let output = run_in_blocks(&mut plugin, &input, 512, bpm);
            let (same, pairs) = repeated_periods(&output[0], period);
            // Every slice plays at least twice, and not for ever.
            assert!(same * 2 >= pairs - 1, "{same} of {pairs} repeated");
            assert!(same < pairs, "the slice was never renewed");
            assert!(rms(&output[0][period * 2..]) > 0.2, "the stutter has holes");
        }
        // Free, the grain size is the period: 50 ms is 2400 frames.
        let mut plugin = plain(2.0, &[("grain_ms", 50.0)]);
        let output = run(&mut plugin, &input);
        let (same, pairs) = repeated_periods(&output[0], 2_400);
        assert!(same * 2 >= pairs - 1 && same < pairs);
    }

    #[test]
    fn a_glitch_started_mid_song_lands_on_the_grid() {
        // The transport starts 1000 frames short of a sixteenth, with the effect having idled
        // for an arbitrary while: the first repeat has to come in on the line all the same.
        let mut plugin = plain(2.0, &[("sync", 4.0)]);
        let mut idle = AudioBuffer::stereo(777, SR);
        plugin.process(
            &mut idle,
            &ProcessContext::realtime(SR, 777, 0, 120.0, false),
        );
        let start = 6_000 * 9 - 1_000;
        let mut buffer = AudioBuffer::stereo(4_000, SR);
        for channel in buffer.channels_mut() {
            channel.fill(0.5);
        }
        plugin.process(
            &mut buffer,
            &ProcessContext::realtime(SR, 4_000, start, 120.0, true),
        );
        // The slice it takes reaches back over the silence into the last 1000 frames, which it
        // plays at its end; what matters is that the clock came round at frame 1000.
        assert!(plugin.active >= 1);
        assert_eq!(plugin.grains[plugin.active - 1].age, 3_000);
    }

    #[test]
    fn slices_and_grains_join_without_a_click() {
        let hz = 110.0;
        let tone = std::f32::consts::TAU * hz as f32 / SR as f32 * 0.5;
        // The steepest a full-scale jump may be made by a raised cosine of the glitch's edge.
        let edge = std::f32::consts::PI * 0.5 / (GLITCH_EDGE_SECONDS * SR) as f32;
        for (mode, overrides) in [
            (0.0, vec![("grain_ms", 8.0), ("density", 40.0)]),
            (1.0, vec![("grain_ms", 30.0)]),
            (2.0, vec![("sync", 7.0)]),
            (2.0, vec![("sync", 5.0), ("reverse", 0.5), ("spray", 300.0)]),
        ] {
            let mut plugin = plain(mode, &overrides);
            let mut output = run(&mut plugin, &sine(hz, 96_000))[0].clone();
            // And across a mode change with grains still sounding.
            plugin.set_param_by_key("mode", 2.0 - mode);
            output.extend_from_slice(&run(&mut plugin, &sine(hz, 48_000))[0]);
            let slope = output
                .windows(2)
                .fold(0.0f32, |high, pair| high.max((pair[1] - pair[0]).abs()));
            assert!(
                slope < 2.0 * (tone + edge),
                "{overrides:?}: a step of {slope} against {}",
                2.0 * (tone + edge)
            );
        }
    }

    #[test]
    fn a_dense_unison_cloud_is_as_loud_as_what_it_was_made_from() {
        let input = sine(330.0, 96_000);
        for (grain_ms, spray) in [(250.0, 0.0), (250.0, 600.0), (60.0, 0.0)] {
            let mut plugin = plain(
                0.0,
                &[("grain_ms", grain_ms), ("spray", spray), ("density", 64.0)],
            );
            let output = run(&mut plugin, &input);
            let ratio = rms(&output[0][48_000..]) / rms(&input[48_000..]);
            assert!(
                (0.5..1.6).contains(&ratio),
                "{grain_ms} ms with {spray} ms of spray came out {ratio} as loud"
            );
        }
    }

    #[test]
    fn width_spreads_a_mono_source_and_zero_leaves_it_mono() {
        let input = sine(440.0, 48_000);
        for mode in [0.0, 1.0, 2.0] {
            let [left, right] = run(&mut stock(mode, &[("width", 0.0)]), &input);
            assert_eq!(left, right, "mode {mode} is not mono at zero width");
            let [left, right] = run(&mut stock(mode, &[("width", 1.0)]), &input);
            let side: Vec<f32> = left.iter().zip(&right).map(|(l, r)| l - r).collect();
            assert!(rms(&side) > 0.02, "mode {mode} never left the middle");
        }
    }

    #[test]
    fn the_output_does_not_depend_on_the_block_size() {
        let mut input = sine(330.0, 30_000);
        input.extend(noise(18_000));
        for mode in [0.0, 1.0, 2.0] {
            for sync in [0.0, 5.0] {
                let settings = [("sync", sync), ("feedback", 0.6)];
                let whole = run_in_blocks(&mut stock(mode, &settings), &input, input.len(), 133.0);
                for block in [1, 17, 512] {
                    let split = run_in_blocks(&mut stock(mode, &settings), &input, block, 133.0);
                    let difference = whole
                        .iter()
                        .flatten()
                        .zip(split.iter().flatten())
                        .fold(0.0f32, |high, (a, b)| high.max((a - b).abs()));
                    assert!(
                        difference < 1.0e-6,
                        "mode {mode}, sync {sync}, blocks of {block}: {difference}"
                    );
                }
            }
        }
    }

    #[test]
    fn a_reset_effect_repeats_itself_exactly() {
        let input = noise(48_000);
        for mode in [0.0, 1.0, 2.0] {
            let mut plugin = stock(mode, &[("feedback", 0.8)]);
            let first = run(&mut plugin, &input);
            assert!(peak(&first[0]) > 0.1);
            plugin.reset();
            assert_eq!(first, run(&mut plugin, &input), "mode {mode}");
        }
    }

    #[test]
    fn silence_in_is_exactly_silence_out() {
        for mode in [0.0, 1.0, 2.0] {
            let mut plugin = stock(mode, &[("feedback", 0.85), ("mix", 1.0)]);
            let output = run(&mut plugin, &vec![0.0; 48_000]);
            assert!(output.iter().flatten().all(|s| *s == 0.0));
        }
    }

    #[test]
    fn full_feedback_stays_bounded_and_dies_away_without_an_offset() {
        // Four seconds of a tone on a steady offset, the offset being what a loop without a
        // blocker would keep; then silence.
        let mut input: Vec<f32> = sine(220.0, 192_000).iter().map(|s| s + 0.4).collect();
        input.resize(192_000 + 48_000 * 30, 0.0);
        for mode in [0.0, 1.0, 2.0] {
            // Unison grains with no spray are the worst case: every one of them reinforces.
            for (pitch, shimmer, spray) in [(0.0, 0.0, 0.0), (12.0, 1.0, 120.0)] {
                let mut plugin = stock(
                    mode,
                    &[
                        ("pitch", pitch),
                        ("shimmer", shimmer),
                        ("spray", spray),
                        ("grain_ms", 250.0),
                        ("density", 64.0),
                        ("feedback", 0.85),
                        ("damping_hz", 20_000.0),
                        ("mix", 1.0),
                    ],
                );
                let output = run_in_blocks(&mut plugin, &input, 4_096, 120.0);
                assert!(peak(&output[0]) < 8.0, "peaked at {}", peak(&output[0]));
                let end = &output[0][output[0].len() - 48_000..];
                assert!(
                    peak(end) < 1.0e-3,
                    "mode {mode}, pitch {pitch} still sounds at {}",
                    peak(end)
                );
            }
        }
    }

    #[test]
    fn feedback_lengthens_the_bloom() {
        let mut input = sine(440.0, 24_000);
        input.resize(120_000, 0.0);
        for mode in [0.0, 1.0] {
            let tail = |feedback: f32| {
                let mut plugin = stock(mode, &[("feedback", feedback), ("mix", 1.0)]);
                rms(&run(&mut plugin, &input)[0][60_000..])
            };
            let (none, some) = (tail(0.0), tail(0.85));
            assert!(
                some > none * 4.0 + 1.0e-4,
                "mode {mode}: {none} grew only to {some}"
            );
        }
    }

    #[test]
    fn a_non_finite_sample_does_not_stick() {
        for mode in [0.0, 1.0, 2.0] {
            let mut plugin = stock(mode, &[("feedback", 0.85)]);
            let mut input = sine(440.0, 24_000);
            input[1_000] = f32::NAN;
            input[2_000] = f32::INFINITY;
            input[3_000] = f32::NEG_INFINITY;
            input[4_000] = f32::MAX;
            let output = run(&mut plugin, &input);
            for (n, sample) in output.iter().flatten().enumerate() {
                assert!(sample.is_finite(), "mode {mode}: sample {n} is {sample}");
            }
            let after = run(&mut plugin, &sine(440.0, 192_000));
            let level = rms(&after[0][144_000..]);
            assert!(
                (0.1..1.5).contains(&level),
                "mode {mode} came back at {level}"
            );
        }
    }

    #[test]
    fn a_dry_mix_leaves_the_signal_alone() {
        let input = noise(9_600);
        let output = run(&mut stock(0.0, &[("mix", 0.0)]), &input);
        assert_eq!(output[0], input);
    }

    #[test]
    fn every_supported_rate_and_layout_renders() {
        for rate in [8_000.0, 44_100.0, 192_000.0, 384_000.0] {
            for channels in [1, 2, 6] {
                let mut plugin = GranularCloud::new();
                plugin.set_param_by_key("mix", 1.0);
                plugin.prepare(&PrepareContext::new(rate, 4_096, channels));
                let mut heard = 0.0f32;
                for block in 0..(rate as usize / 4_096 + 1) {
                    let mut buffer = AudioBuffer::new(channels, 4_096, rate);
                    for samples in buffer.channels_mut() {
                        for (n, sample) in samples.iter_mut().enumerate() {
                            let t = (block * 4_096 + n) as f64 / rate;
                            *sample = (std::f64::consts::TAU * 220.0 * t).sin() as f32 * 0.5;
                        }
                    }
                    let start = (block * 4_096) as u64;
                    plugin.process(
                        &mut buffer,
                        &ProcessContext::realtime(rate, 4_096, start, 120.0, true),
                    );
                    assert!(buffer.channels().iter().flatten().all(|s| s.is_finite()));
                    heard = buffer
                        .channels()
                        .iter()
                        .fold(heard, |low, samples| low.max(peak(samples)));
                }
                assert!(heard > 0.1, "{channels} channels at {rate} stayed silent");
            }
        }
    }

    #[test]
    fn the_tail_covers_what_is_still_sounding() {
        for mode in [0.0, 1.0, 2.0] {
            for feedback in [0.0, 0.25] {
                let mut plugin = stock(mode, &[("feedback", feedback), ("mix", 1.0)]);
                let tail = plugin.tail_frames();
                assert!(tail > 4_800 && tail <= 6 * SR as usize);
                let mut input = sine(440.0, 24_000);
                input.resize(24_000 + tail + 24_000, 0.0);
                let output = run(&mut plugin, &input);
                let after = peak(&output[0][24_000 + tail..]);
                assert!(
                    after < 2.0e-3,
                    "mode {mode}, feedback {feedback}: {after} after {tail} frames"
                );
            }
        }
    }

    #[test]
    fn the_tail_is_planned_from_the_slowest_tempo_and_stays_bounded() {
        let plugin = plain(2.0, &[("sync", 6.0)]);
        let at = |min_bpm: f64, max_bpm: f64| {
            plugin.tail_frames_with_context(&TailContext { min_bpm, max_bpm })
        };
        assert!(at(60.0, 120.0) > at(120.0, 120.0));
        assert_eq!(at(60.0, 120.0), at(60.0, 60.0));
        assert_eq!(at(120.0, 120.0), plugin.tail_frames());
        assert_eq!(at(f64::NAN, 0.0), plugin.tail_frames());

        let long = stock(2.0, &[("sync", 1.0), ("feedback", 0.85), ("spray", 600.0)]);
        assert_eq!(long.tail_frames(), 6 * SR as usize);
    }

    #[test]
    fn the_grains_it_shows_are_the_ones_sounding() {
        for (reverse, pitch) in [(0.0, 12.0), (1.0, 7.0), (0.0, -12.0), (1.0, 0.0)] {
            let mut plugin = plain(
                0.0,
                &[
                    ("pitch", pitch),
                    ("reverse", reverse),
                    ("grain_ms", 100.0),
                    ("density", 40.0),
                    ("spray", 300.0),
                    ("width", 0.5),
                ],
            );
            let monitor = watch(&plugin);
            run(&mut plugin, &noise(48_000));
            let frame = monitor.read().unwrap();
            // A tenth of a second each and forty a second: four at once, and one for the jitter.
            assert!((3..=5).contains(&frame.curve_len), "{}", frame.curve_len);
            assert_eq!(frame.trace_len, frame.curve_len);
            assert_eq!(frame.values[4], frame.curve_len as f32);
            for [behind, semitones] in &frame.curve[..frame.curve_len] {
                assert!(
                    (semitones - pitch).abs() < 1.0e-3,
                    "{semitones} is not {pitch}"
                );
                assert!(
                    *behind > 0.0 && *behind < 0.3 + 0.1 * 3.0 + 0.01,
                    "{behind} s"
                );
            }
            for [loudness, pan] in &frame.trace[..frame.trace_len] {
                assert!(loudness.abs() <= 1.0 && pan.abs() <= 0.5 + 1.0e-6);
                assert!(*loudness == 0.0 || (*loudness < 0.0) == (reverse == 1.0));
            }
            let [grain, density, recording, ..] = frame.values;
            assert!((grain - 0.1).abs() < 1.0e-6 && (density - 40.0).abs() < 1.0e-3);
            assert_eq!(recording, CAPTURE_SECONDS as f32);
        }
    }

    #[test]
    fn the_rate_given_is_the_one_grains_are_started_at() {
        for mode in 0..MODE_CHOICES.len() {
            for sync in 0..SYNC_CHOICES.len() {
                for bpm in [40.0, 120.0, 300.0] {
                    let (mode, sync) = (mode as f32, sync as f32);
                    let plugin = stock(
                        mode,
                        &[("grain_ms", 40.0), ("density", 30.0), ("sync", sync)],
                    );
                    let played = SR / plugin.settings_at_bpm(bpm).period;
                    let given = f64::from(grain_rate(mode, 40.0, 30.0, sync, bpm));
                    assert!(
                        (given - played).abs() < 1.0e-4 * played,
                        "mode {mode}, sync {sync} at {bpm}: {given}, not {played}"
                    );
                }
            }
        }
    }

    #[test]
    fn the_pitches_listed_are_the_ones_grains_are_played_at() {
        for mode in 0..MODE_CHOICES.len() {
            let mode = mode as f32;
            let mut plugin = stock(mode, &[("pitch", 5.0), ("shimmer", 0.6)]);
            let settings = plugin.settings_at_bpm(120.0);
            let listed = grain_pitches(mode, 5.0, 0.6);
            let shares: f32 = listed.iter().map(|[_, share]| share).sum();
            assert!((shares - 1.0).abs() < 1.0e-6);

            let mut played = [0.0; 4];
            const GRAINS: usize = 20_000;
            for _ in 0..GRAINS {
                plugin.active = 0;
                let dice = plugin.rng.roll();
                plugin.trigger(&settings, &dice);
                let semitones = 12.0 * plugin.grains[0].motion().ratio.log2() as f32;
                let place = listed
                    .iter()
                    .position(|[listed, _]| (listed - semitones).abs() < 1.0e-3)
                    .unwrap_or_else(|| panic!("{semitones} is not on the list"));
                played[place] += 1.0 / GRAINS as f32;
            }
            for ([semitones, share], played) in listed.into_iter().zip(played) {
                assert!(
                    (share - played).abs() < 0.015,
                    "mode {mode}: {played} of the grains at {semitones}, not {share}"
                );
            }
        }
    }

    #[test]
    fn the_recording_is_outlined_from_its_newest_end() {
        let mut plugin = plain(0.0, &[]);
        let monitor = watch(&plugin);
        let mut input = noise(24_000);
        input.extend([0.0; 24_000]);
        // In one block, for the frame to be of its end.
        run_in_blocks(&mut plugin, &input, input.len(), 120.0);
        let frame = monitor.read().unwrap();
        // Two and a half seconds over the points: half a second of nothing, half of noise.
        let half_a_second = frame.response.len() / 5;
        let (quiet, rest) = frame.response.split_at(half_a_second);
        let (loud, older) = rest.split_at(half_a_second);
        assert!(quiet.iter().all(|level| *level == 0.0));
        assert!(loud[1..].iter().all(|level| *level > 0.3));
        assert!(older[2..].iter().all(|level| *level == 0.0));
    }
}
