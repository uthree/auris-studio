//! Organic and foley percussion as one sample-free instrument: water, wood, stone, leaves and
//! glass in place of a drum kit.
//!
//! Every pad is built from the mechanics of the thing it names, and from four kinds of part:
//!
//! * **Bubbles** — a drop that closes a pocket of air under water leaves a spherical cavity that
//!   breathes at its Minnaert resonance, about `3.26 / radius` hertz. It is one damped sinusoid
//!   whose pitch *rises* as the cavity closes, and nothing else in the kit sounds like it.
//! * **Modes** — a bank of decaying rotors, one per resonance of a log, a bamboo tube, a stone,
//!   a splinter or a glass rod. A rotor is excited by adding to its state, so a blow, a bounce,
//!   a fracture or a second strike all start from zero displacement and never click.
//! * **Impulses** — what a single blow cannot say: the handful of fibres a twig breaks along, a
//!   marble's bounce, the catch that follows an escapement's release. Each is scheduled when the
//!   hit is built and lands on its own sample.
//! * **Collisions** — Cook's PhISEM: a gesture pumps the kinetic energy of whatever is loose, the
//!   energy leaks away exponentially, and each sample a seed, a leaf facet or a pebble meets its
//!   neighbour with a fixed probability. A collision is a grain of noise through the shell's
//!   resonances, and for leaves and a rainstick an impulse into a rotor as well.
//!
//! The random choices of a hit come from a generator seeded by the hit's number and key, and
//! every piece of state advances once per sample, so a groove renders the same samples at any
//! block size.

use std::f32::consts::{PI, TAU};

use auris_core::motion::{
    MOTION_MODES, MOTION_POINTS, MotionFrame, MotionGeometry, MotionVoice, TOUCH_CONTROLLER,
};
use auris_core::param::db_to_gain;
use auris_core::{
    AudioBuffer, Instrument, NoteEvent, ParamDescriptor, ParamId, ParamUnit, Parameterized,
    PluginCategory, PluginDescriptor, PrepareContext, ProcessContext,
};
use auris_dsp::adsr::SILENCE_LEVEL;
use auris_dsp::{Adsr, Biquad, BiquadCoefficients};

use crate::observe::{Observer, recent_voices};
use crate::params::{ParamBank, finite_or};
use crate::render::{SegmentRenderer, render_segments};
use crate::voice::VoiceAllocator;

const VOICE_COUNT: usize = 24;
/// Rotors one hit may ring on: twelve glass rods, each a beating pair.
const MODES: usize = 24;
/// Noise resonances one hit may drive: a gourd's, a leaf's or a bed of gravel's.
const BANDS: usize = 3;
/// Impulses one hit may schedule: a twig's fractures, a branch's crackles.
const PULSES: usize = 8;
/// Bubbles one drop may leave: the cavity itself and the ripples that close after it.
const BUBBLES: usize = 3;
/// Frames mixed at a time before the room, on the stack.
const CHUNK: usize = 64;
const PAD_COUNT: usize = 18;

const P_HARDNESS: u32 = 0;
const P_WATER_CHIRP: u32 = 1;
const P_FOLIAGE_DECAY: u32 = 2;
const P_GLASS_TONE: u32 = 3;
const P_TUNE: u32 = 4;
const P_DECAY: u32 = 5;
const P_INTIMATE_AIR: u32 = 6;
const P_WIDTH: u32 = 7;
const P_LEVEL: u32 = 8;

/// The hardness the contact times below are written for.
const HARDNESS_REFERENCE: f32 = 0.55;
/// Octaves the contact time moves across the whole hardness range.
const HARDNESS_OCTAVES: f32 = 1.5;
/// How far velocity moves the effective hardness, around a velocity of 0.75.
const VELOCITY_HARDNESS: f32 = 0.5;
/// The glass tone the glass pads' balances are written for.
const GLASS_REFERENCE: f32 = 0.6;
/// No resonance is asked to turn faster than this share of the sample rate.
const NYQUIST_GUARD: f32 = 0.42;
/// A bubble's rising pitch is held a little further inside than a fixed mode needs to be.
const BUBBLE_GUARD: f32 = 0.40;
/// How far a bubble's pitch rises at full water chirp, as a share of where it starts.
const WATER_SWEEP: f32 = 0.9;
/// The time constant of a bubble's rise in pitch, in time constants of its decay.
const SWEEP_TIME: f32 = 1.0;
/// Where a frontend's touch lands when it has not said.
const DEFAULT_TOUCH: f32 = 0.45;

/// Modes of a hollow log's wall against the first: orthotropic wood, stiffer along the grain.
const LOG_RATIOS: [f32; 3] = [1.0, 1.48, 1.9];
/// Modes of a slit bamboo cylinder against the first.
const BAMBOO_RATIOS: [f32; 3] = [1.0, 2.52, 4.18];
/// Spheroidal modes of a river stone against the first.
const STONE_RATIOS: [f32; 4] = [1.0, 1.52, 2.14, 2.83];
/// Modes of a glass sphere against the first.
const MARBLE_RATIOS: [f32; 5] = [1.0, 1.39, 1.86, 2.54, 3.615];
/// A contact as short as a marble's still rings nothing above this, at the written tuning.
const MARBLE_TOP: f32 = 9_400.0;
/// Modes of a small crystal cup against the first.
const CUP_RATIOS: [f32; 3] = [1.0, 2.38, 3.91];
/// A twig's splinters span this much in pitch, from the longest fibre to the shortest.
const TWIG_SPAN: f32 = 3.94;

/// Per-sample amplitude factor of a fall of 30 dB in `seconds`.
fn t30_loss(seconds: f32, rate: f32) -> f32 {
    (-1.5 * std::f32::consts::LN_10 / (seconds.max(1e-4) * rate)).exp()
}

/// Per-sample factor of a fall to 1/e in `seconds`.
fn time_constant(seconds: f32, rate: f32) -> f32 {
    (-1.0 / (seconds.max(1e-5) * rate)).exp()
}

/// How much of a mode at `hz` a contact whose spectrum turns over at `corner` excites.
fn contact(hz: f32, corner: f32) -> f32 {
    1.0 / (1.0 + (hz / corner.max(1.0)).powi(2))
}

/// A point of the golden-ratio sequence in `0.0..1.0`: evenly scattered, never periodic.
fn golden(index: usize) -> f32 {
    (index as f32 * 0.618_034).fract()
}

/// A point of the quadratic golden sequence in `0.0..1.0`.
///
/// Neighbouring points of the plain golden sequence are only ever two or three distances apart
/// (the three-distance theorem), so a row of rods tuned by it clumps into repeated intervals.
/// The quadratic term breaks that up: no two neighbours of this one stand the same way.
///
/// The two constants sum to one, so the first point lands on a whole number that rounding may
/// leave a hair under: a fraction that close to one is the zero it stands for.
fn scatter(index: usize) -> f32 {
    let index = index as f32;
    let point = (index * index * 0.381_966 + index * 0.618_034).fract();
    if point > 0.999_99 { 0.0 } else { point }
}

/// How fast a Minnaert bubble at `hz` loses its ring, in nepers a second: the thermal and the
/// radiation damping of van den Doel's fit, which is why a small bubble is a pop and a large
/// one a note.
fn minnaert_damping(hz: f32) -> f32 {
    0.043 * hz + 0.0014 * hz.max(0.0).powf(1.5)
}

/// What a blow away from where the instrument puts it does to mode `index`: towards the edge
/// the lowest mode weakens and the upper ones take over.
fn placed(index: usize, place: f32) -> f32 {
    let offset = place - DEFAULT_TOUCH;
    if index == 0 {
        1.0 - 0.6 * offset
    } else {
        1.0 + offset
    }
}

/// What seeds the random choices of the `strike`th hit since the last reset, played on `key`.
fn hit_seed(strike: u32, key: u8) -> u32 {
    strike.wrapping_mul(0x9e37_79b9) ^ u32::from(key).wrapping_mul(0x85eb_ca6b)
}

/// The xorshift generator each hit carries.
#[derive(Clone, Copy, Debug)]
struct Rng(u32);

impl Rng {
    fn step(&mut self) -> u32 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 17;
        self.0 ^= self.0 << 5;
        self.0
    }

    /// Uniform in `0.0..1.0`.
    fn uniform(&mut self) -> f32 {
        (self.step() >> 8) as f32 / 16_777_216.0
    }

    /// Uniform in `-1.0..1.0`.
    fn bipolar(&mut self) -> f32 {
        (self.step() >> 8) as f32 / 8_388_608.0 - 1.0
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Pad {
    WaterDropLow,
    WaterDropHigh,
    BubblePop,
    LogThud,
    BambooKnock,
    PebbleTap,
    FingerSnap,
    TwigSnap,
    BranchCrack,
    SeedPod,
    LeavesRustle,
    GravelStep,
    Rainstick,
    MarbleClick,
    GlassChimes,
    CrystalBell,
    ClockworkTick,
    ShutterClick,
}

impl Pad {
    /// The pad a key plays and the frequency it is tuned to, or `None` for a key outside the
    /// kit. General MIDI's percussion keys play what stands in for the drum they name: a log for
    /// the kick, a finger snap for the snare, seeds and leaves for the hats, water for the toms,
    /// glass for the cymbals.
    fn at_key(key: u8) -> Option<(Self, f32)> {
        Some(match key {
            35 => (Self::LogThud, 52.0),
            36 => (Self::LogThud, 60.0),
            37 => (Self::TwigSnap, 1_900.0),
            38 => (Self::FingerSnap, 2_050.0),
            39 => (Self::TwigSnap, 1_400.0),
            40 => (Self::FingerSnap, 2_350.0),
            41 => (Self::WaterDropLow, 440.0),
            42 => (Self::SeedPod, 4_400.0),
            43 => (Self::WaterDropLow, 495.0),
            44 => (Self::SeedPod, 3_500.0),
            45 => (Self::WaterDropLow, 560.0),
            46 => (Self::LeavesRustle, 1_800.0),
            47 => (Self::WaterDropLow, 660.0),
            48 => (Self::WaterDropHigh, 880.0),
            49 => (Self::GlassChimes, 2_100.0),
            50 => (Self::WaterDropHigh, 1_050.0),
            51 => (Self::MarbleClick, 2_600.0),
            52 => (Self::BranchCrack, 260.0),
            53 => (Self::MarbleClick, 3_250.0),
            54 => (Self::ClockworkTick, 2_900.0),
            55 => (Self::CrystalBell, 1_245.0),
            56 => (Self::ShutterClick, 1_150.0),
            57 => (Self::GlassChimes, 2_500.0),
            58 => (Self::BranchCrack, 320.0),
            59 => (Self::MarbleClick, 2_900.0),
            60 => (Self::BambooKnock, 860.0),
            61 => (Self::BambooKnock, 690.0),
            62 => (Self::PebbleTap, 1_340.0),
            63 => (Self::PebbleTap, 950.0),
            64 => (Self::BambooKnock, 560.0),
            65 => (Self::PebbleTap, 1_180.0),
            66 => (Self::PebbleTap, 1_050.0),
            67 => (Self::CrystalBell, 2_093.0),
            68 => (Self::CrystalBell, 1_568.0),
            69 => (Self::Rainstick, 540.0),
            70 => (Self::GravelStep, 1_100.0),
            71 => (Self::BubblePop, 2_350.0),
            72 => (Self::BubblePop, 2_050.0),
            73 => (Self::ShutterClick, 1_450.0),
            74 => (Self::LeavesRustle, 2_300.0),
            75 => (Self::ClockworkTick, 3_400.0),
            76 => (Self::BubblePop, 1_850.0),
            77 => (Self::BubblePop, 1_480.0),
            78 => (Self::WaterDropHigh, 1_320.0),
            79 => (Self::WaterDropHigh, 1_175.0),
            80 => (Self::CrystalBell, 1_661.0),
            81 => (Self::GlassChimes, 2_900.0),
            82 => (Self::GravelStep, 900.0),
            83 => (Self::Rainstick, 470.0),
            84 => (Self::GlassChimes, 3_300.0),
            _ => return None,
        })
    }

    fn body(self) -> Body {
        match self {
            Self::WaterDropLow | Self::WaterDropHigh | Self::BubblePop => Body::Cavity,
            Self::LogThud
            | Self::PebbleTap
            | Self::FingerSnap
            | Self::SeedPod
            | Self::MarbleClick
            | Self::CrystalBell
            | Self::ClockworkTick
            | Self::ShutterClick => Body::Shell,
            Self::BambooKnock
            | Self::TwigSnap
            | Self::BranchCrack
            | Self::LeavesRustle
            | Self::GravelStep
            | Self::Rainstick
            | Self::GlassChimes => Body::Bar,
        }
    }

    /// Where the pad lies in front of the listener, from -1 on the left to 1 on the right: the
    /// log and the snapping hand in the middle, seeds to the right and leaves to the left, the
    /// water spread low to high like a row of toms, and the small things scattered around them.
    fn pan(self, key: u8, tone: f32) -> f32 {
        match self {
            Self::LogThud | Self::FingerSnap | Self::GlassChimes | Self::Rainstick => 0.0,
            Self::SeedPod => 0.3,
            Self::LeavesRustle => -0.3,
            Self::TwigSnap => {
                if key == 37 {
                    0.18
                } else {
                    -0.22
                }
            }
            Self::BranchCrack => -0.12,
            Self::WaterDropLow | Self::WaterDropHigh => {
                (0.6 * (tone / 700.0).log2()).clamp(-0.5, 0.5)
            }
            Self::BubblePop => match key {
                76 => 0.42,
                77 => -0.42,
                71 => 0.25,
                _ => -0.25,
            },
            Self::BambooKnock => match key {
                60 => -0.35,
                61 => -0.2,
                _ => 0.38,
            },
            Self::PebbleTap => match key {
                62 => 0.24,
                63 => 0.36,
                65 => -0.45,
                _ => -0.38,
            },
            Self::GravelStep => {
                if key == 70 {
                    0.4
                } else {
                    -0.15
                }
            }
            Self::MarbleClick => match key {
                51 => 0.3,
                53 => 0.22,
                _ => -0.3,
            },
            Self::CrystalBell => (0.5 * (tone / 2_400.0).log2()).clamp(-0.5, 0.5),
            Self::ClockworkTick => {
                if key == 54 {
                    -0.28
                } else {
                    0.55
                }
            }
            Self::ShutterClick => {
                if key == 56 {
                    0.15
                } else {
                    0.32
                }
            }
        }
    }

    /// The pad's level against the others at one velocity.
    fn trim(self) -> f32 {
        match self {
            Self::WaterDropLow => 0.85,
            Self::WaterDropHigh => 0.80,
            Self::BubblePop => 0.90,
            Self::LogThud => 0.80,
            Self::BambooKnock => 0.65,
            Self::PebbleTap => 0.50,
            Self::FingerSnap => 0.62,
            Self::TwigSnap => 0.50,
            Self::BranchCrack => 0.40,
            Self::SeedPod => 0.80,
            Self::LeavesRustle => 0.50,
            Self::GravelStep => 0.70,
            Self::Rainstick => 0.26,
            Self::MarbleClick => 0.26,
            Self::GlassChimes => 0.09,
            Self::CrystalBell => 0.17,
            Self::ClockworkTick => 0.42,
            Self::ShutterClick => 0.42,
        }
    }

    /// Seconds in which what `ringing` still holds falls another 30 dB once this pad is struck
    /// at `velocity`, or `None` when the strike leaves it alone.
    ///
    /// A hand closing on a seed pod stops the leaves it was rustling, the way a closed hat stops
    /// an open one, and a second blow on anything that is still moving takes part of that motion
    /// away before it adds its own.
    fn absorbs(self, key: u8, velocity: f32, ringing: &Strike) -> Option<f32> {
        match (self, ringing.pad) {
            (Self::SeedPod, Self::LeavesRustle) => Some(0.02),
            _ if ringing.key != key => None,
            (Self::LogThud, _) => Some(0.06),
            (Self::BambooKnock | Self::LeavesRustle, _) => Some(0.04),
            (Self::Rainstick, _) => Some(0.1),
            (Self::CrystalBell | Self::GlassChimes, _) => Some(0.16 - 0.06 * velocity),
            _ => None,
        }
    }
}

/// What kind of body a hit shows a display.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Body {
    /// A bubble: a closed wall whose first mode is the whole cavity breathing.
    Cavity,
    /// A solid closed shell — a log, a stone, a cup, a casing: its wall bends, it does not
    /// breathe.
    Shell,
    /// A free bar: bamboo, a twig, a glass rod.
    Bar,
}

impl Body {
    fn geometry(self) -> MotionGeometry {
        match self {
            Self::Cavity | Self::Shell => MotionGeometry::Shell,
            Self::Bar => MotionGeometry::Bar,
        }
    }
}

/// What continues to excite a hit after it is struck.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Exciter {
    /// Nothing but the impulses that were scheduled when the hit was built.
    Blow,
    /// Loose grains against a shell and against each other.
    Shake,
    /// A hand drawn along a row of rods, and the rods against each other afterwards.
    Cascade,
}

/// One strike as its builders see it: the gesture and the controls it was made under.
#[derive(Clone, Copy, Debug)]
struct Blow {
    rate: f32,
    velocity: f32,
    /// Hardness of what strikes, after velocity.
    hardness: f32,
    /// 1.0 on a pad's first, third, fifth hit and -1.0 between: the hand going out and back.
    hand: f32,
    /// Where on the body a frontend touched, from the middle out.
    touch: Option<f32>,
    water_chirp: f32,
    foliage_decay: f32,
    glass_tone: f32,
    /// Frequency ratio of the tuning.
    tune: f32,
    decay: f32,
}

impl Blow {
    /// How long a contact that lasts `reference` seconds at the reference hardness lasts under
    /// this blow: harder things part sooner.
    fn contact_seconds(&self, reference: f32) -> f32 {
        reference * ((HARDNESS_REFERENCE - self.hardness) * HARDNESS_OCTAVES).exp2()
    }

    /// Where the spectrum of such a contact turns over: a half-sine pulse of `t` seconds has
    /// lost three decibels by about `0.6 / t` hertz.
    fn corner(&self, reference: f32) -> f32 {
        0.6 / self.contact_seconds(reference)
    }

    /// White noise of a fixed variance spreads thinner per hertz at a higher rate.
    fn density(&self) -> f32 {
        (self.rate / 48_000.0).sqrt()
    }

    /// How far the glass tone tilts a resonance at `ratio` times the one it is written around.
    fn glass_tilt(&self, ratio: f32) -> f32 {
        ratio
            .max(1e-3)
            .powf(1.4 * (self.glass_tone - GLASS_REFERENCE))
    }
}

/// One Minnaert bubble: a damped sinusoid whose pitch rises as the cavity closes.
#[derive(Clone, Copy, Debug, Default)]
struct Bubble {
    /// The sample the cavity pinches off on.
    at: u32,
    /// Radians a sample at the pitch it starts from.
    step: f32,
    /// How far the pitch rises, as a share of where it starts.
    depth: f32,
    /// Radians a sample it is never asked to exceed.
    ceiling: f32,
    /// What is left of the rise: `exp(-t / tau)`.
    settle: f32,
    settle_loss: f32,
    phase: f32,
    level: f32,
    loss: f32,
    /// What is left of the fraction of a millisecond the wall takes to start moving.
    rise: f32,
    rise_loss: f32,
    /// How much of the bubble is heard to the right rather than the left.
    lean: f32,
    out: f32,
}

impl Bubble {
    /// Radians this sample turns: `f0 * (1 + depth * (1 - exp(-t / tau)))`, under the ceiling.
    fn turn(&self) -> f32 {
        (self.step * (1.0 + self.depth * (1.0 - self.settle))).min(self.ceiling)
    }

    fn next(&mut self) -> f32 {
        self.settle *= self.settle_loss;
        self.phase += self.turn();
        if self.phase >= TAU {
            self.phase -= TAU;
        }
        self.level *= self.loss;
        self.rise *= self.rise_loss;
        self.out = self.phase.sin() * self.level * (1.0 - self.rise);
        self.out
    }
}

/// Everything one hit is made of. Building one fills arrays and allocates nothing.
#[derive(Clone, Debug)]
struct Strike {
    pad: Pad,
    key: u8,
    body: Body,
    /// Attack and steal ramps only; the hit's own losses decide how long it rings.
    amplitude: Adsr,
    velocity: f32,
    /// Velocity times the pad's trim.
    level: f32,
    pan: f32,
    contact: f32,

    /// Rotors in use, and how many of them make one displayed mode.
    count: usize,
    group: usize,
    re: [f32; MODES],
    im: [f32; MODES],
    /// One sample's rotation with the mode's loss folded in.
    cos: [f32; MODES],
    sin: [f32; MODES],
    /// Extra radians a sample at full glide: the mode's own angle where compliance bends it.
    bend: [f32; MODES],
    gain: [f32; MODES],
    /// How much of the mode is heard to the right rather than the left.
    lean: [f32; MODES],
    /// Weight of the fast first stage of the mode's decay; negative makes it bloom instead.
    prompt: [f32; MODES],
    /// What a unit impulse gives the mode.
    weight: [f32; MODES],
    bends: bool,
    glide: f32,
    glide_loss: f32,
    prompt_level: f32,
    prompt_loss: f32,

    bubbles: usize,
    bubble: [Bubble; BUBBLES],

    rng: Rng,
    bands: usize,
    filters: [Biquad; BANDS],
    band_gain: [f32; BANDS],
    band_lean: [f32; BANDS],
    band_out: [f32; BANDS],
    /// A high-pass ahead of the resonances, where the noise has no business below them.
    shaper: Biquad,
    shaped: bool,
    /// A high-pass after the rotors, for what is in front and what is to the right: a body too
    /// thin to move any air below its own resonances.
    husk: [Biquad; 2],
    husked: bool,

    exciter: Exciter,
    /// Samples since the blow.
    clock: u32,
    /// Kinetic energy of whatever is loose, what a sample of gesture adds to it and how many
    /// samples the gesture lasts.
    energy: f32,
    energy_loss: f32,
    pump: f32,
    gesture: u32,
    /// Level of the noise the collisions and the impulses make, and what one collision adds.
    grain: f32,
    grain_loss: f32,
    grain_gain: f32,
    /// Chance of a collision in one sample.
    collide: f32,
    /// What a collision gives the rotor it lands on.
    jingle: f32,
    /// The first rotor collisions land on, how many places there are to land, and how many
    /// rotors each place is.
    first: usize,
    targets: usize,
    stride: usize,

    /// The contact itself: a windowed burst of noise.
    click: Biquad,
    click_gain: f32,
    click_width: u32,

    /// Rods still to be swept, the next one, which way, and when.
    sweep_left: u32,
    sweep_rod: i32,
    sweep_step: i32,
    sweep_next: u32,
    sweep_interval: f32,

    /// Scheduled impulses in time order: when, how hard, how much noise, and the first rotor
    /// each reaches.
    pulse_count: usize,
    pulse_next: usize,
    pulse_at: [u32; PULSES],
    pulse_gain: [f32; PULSES],
    pulse_noise: [f32; PULSES],
    pulse_from: [usize; PULSES],
    /// How unevenly one impulse spreads over the rotors: no two fractures split the same fibres.
    uneven: f32,

    /// Samples before the slowest loss starts to count, then that loss: once it is 80 dB down
    /// the hit is over.
    hold: u32,
    tail: f32,
    tail_loss: f32,
    /// What a choke or a second blow has left of the hit, and how fast it is still taking.
    fade: f32,
    fade_loss: f32,
}

impl Strike {
    fn silent(rate: f32) -> Self {
        let mut amplitude = Adsr::new();
        amplitude.set_sample_rate(rate);
        amplitude.set_adsr(0.00025, 0.0, 1.0, 0.002);
        Self {
            pad: Pad::LogThud,
            key: 0,
            body: Body::Shell,
            amplitude,
            velocity: 0.0,
            level: 0.0,
            pan: 0.0,
            contact: DEFAULT_TOUCH,
            count: 0,
            group: 1,
            re: [0.0; MODES],
            im: [0.0; MODES],
            cos: [0.0; MODES],
            sin: [0.0; MODES],
            bend: [0.0; MODES],
            gain: [0.0; MODES],
            lean: [0.0; MODES],
            prompt: [0.0; MODES],
            weight: [0.0; MODES],
            bends: false,
            glide: 0.0,
            glide_loss: 0.0,
            prompt_level: 0.0,
            prompt_loss: 0.0,
            bubbles: 0,
            bubble: [Bubble::default(); BUBBLES],
            rng: Rng(1),
            bands: 0,
            filters: [Biquad::default(); BANDS],
            band_gain: [0.0; BANDS],
            band_lean: [0.0; BANDS],
            band_out: [0.0; BANDS],
            shaper: Biquad::default(),
            shaped: false,
            husk: [Biquad::default(); 2],
            husked: false,
            exciter: Exciter::Blow,
            clock: 0,
            energy: 0.0,
            energy_loss: 0.0,
            pump: 0.0,
            gesture: 0,
            grain: 0.0,
            grain_loss: 0.0,
            grain_gain: 0.0,
            collide: 0.0,
            jingle: 0.0,
            first: 0,
            targets: 0,
            stride: 1,
            click: Biquad::default(),
            click_gain: 0.0,
            click_width: 0,
            sweep_left: 0,
            sweep_rod: 0,
            sweep_step: 1,
            sweep_next: 0,
            sweep_interval: 0.0,
            pulse_count: 0,
            pulse_next: 0,
            pulse_at: [u32::MAX; PULSES],
            pulse_gain: [0.0; PULSES],
            pulse_noise: [0.0; PULSES],
            pulse_from: [0; PULSES],
            uneven: 0.0,
            hold: 0,
            tail: 1.0,
            tail_loss: 0.0,
            fade: 1.0,
            fade_loss: 1.0,
        }
    }

    /// The hit `pad` makes when struck as `blow` describes.
    fn struck(pad: Pad, key: u8, tone: f32, blow: &Blow, seed: u32) -> Self {
        let mut hit = Self::silent(blow.rate);
        hit.pad = pad;
        hit.key = key;
        hit.body = pad.body();
        hit.rng = Rng(seed | 1);
        hit.velocity = blow.velocity;
        hit.level = blow.velocity * pad.trim();
        hit.pan = pad.pan(key, tone);
        match pad {
            Pad::WaterDropLow | Pad::WaterDropHigh | Pad::BubblePop => hit.water(blow, tone),
            Pad::LogThud => hit.log_thud(blow, tone),
            Pad::BambooKnock => hit.bamboo_knock(blow, tone),
            Pad::PebbleTap => hit.pebble_tap(blow, tone),
            Pad::FingerSnap => hit.finger_snap(blow, tone),
            Pad::TwigSnap => hit.twig_snap(blow, tone),
            Pad::BranchCrack => hit.branch_crack(blow, tone),
            Pad::SeedPod => hit.seed_pod(blow, tone),
            Pad::LeavesRustle => hit.leaves_rustle(blow, tone),
            Pad::GravelStep => hit.gravel_step(blow, tone),
            Pad::Rainstick => hit.rainstick(blow, tone),
            Pad::MarbleClick => hit.marble_click(blow, tone),
            Pad::GlassChimes => hit.glass_chimes(blow, tone),
            Pad::CrystalBell => hit.crystal_bell(blow, tone),
            Pad::ClockworkTick | Pad::ShutterClick => hit.mechanism(blow, tone),
        }
        hit.amplitude.trigger();
        hit
    }

    /// Adds a rotor at `hz` that falls 30 dB in `t30` seconds, struck with `strike`, and returns
    /// its slot. A mode the sample rate cannot carry keeps its slot and stays silent, so the
    /// slots of a pair or a rod are the same at every rate.
    fn mode(&mut self, rate: f32, hz: f32, t30: f32, strike: f32) -> usize {
        let slot = self.count.min(MODES - 1);
        self.count = (self.count + 1).min(MODES);
        let audible = hz.is_finite() && hz > 0.0 && hz < rate * NYQUIST_GUARD;
        if audible {
            let angle = TAU * hz / rate;
            let loss = t30_loss(t30, rate);
            self.cos[slot] = angle.cos() * loss;
            self.sin[slot] = angle.sin() * loss;
            self.re[slot] = strike;
            self.weight[slot] = strike;
            self.gain[slot] = 1.0;
        } else {
            self.cos[slot] = 0.0;
            self.sin[slot] = 0.0;
            self.re[slot] = 0.0;
            self.weight[slot] = 0.0;
            self.gain[slot] = 0.0;
        }
        self.im[slot] = 0.0;
        self.bend[slot] = 0.0;
        self.lean[slot] = 0.0;
        self.prompt[slot] = 0.0;
        slot
    }

    /// A mode whose pitch the blow raises while the body gives under it: a wall that is stiffer
    /// the further it is pushed.
    fn tense_mode(&mut self, rate: f32, hz: f32, t30: f32, strike: f32) -> usize {
        let slot = self.mode(rate, hz, t30, strike);
        if self.gain[slot] > 0.0 {
            self.bend[slot] = TAU * hz / rate;
            self.bends = true;
        }
        slot
    }

    /// A beating pair either side of `hz`, `split` hertz apart, and the slot of its first half.
    /// `depth` is the second half against the first: how far the beat swings.
    fn pair(
        &mut self,
        rate: f32,
        (hz, split): (f32, f32),
        t30: f32,
        strike: f32,
        depth: f32,
    ) -> usize {
        let slot = self.mode(rate, hz - split * 0.5, t30, strike);
        self.mode(rate, hz + split * 0.5, t30 * 0.92, strike * depth);
        slot
    }

    /// Leaves every rotor at rest: nothing rings until the first scheduled impulse.
    fn rest(&mut self) {
        self.re = [0.0; MODES];
    }

    /// Schedules an impulse `seconds` after the blow. It gives every rotor from `from` up its
    /// weight times `gain`, and the noise `noise` times `gain`.
    fn pulse(&mut self, rate: f32, seconds: f32, gain: f32, noise: f32, from: usize) {
        let Some(slot) = (self.pulse_count < PULSES).then_some(self.pulse_count) else {
            return;
        };
        self.pulse_count += 1;
        let at = (seconds.max(0.0) * rate) as u32;
        // Kept in time order, so the next one to fire is always the next one in the list.
        let floor = if slot > 0 { self.pulse_at[slot - 1] } else { 0 };
        self.pulse_at[slot] = at.max(floor);
        self.pulse_gain[slot] = gain;
        self.pulse_noise[slot] = noise;
        self.pulse_from[slot] = from;
    }

    /// Seconds after the blow at which the last scheduled impulse lands.
    fn last_pulse(&self, rate: f32) -> f32 {
        match self.pulse_count.checked_sub(1) {
            Some(last) => self.pulse_at[last.min(PULSES - 1)] as f32 / rate,
            None => 0.0,
        }
    }

    /// Adds a bubble that pinches off `at` seconds after the blow, starts at `hz`, rises by
    /// `depth` of that and loses `damping` nepers a second.
    fn add_bubble(
        &mut self,
        rate: f32,
        at: f32,
        (hz, depth, damping): (f32, f32, f32),
        gain: f32,
        lean: f32,
    ) {
        let Some(slot) = (self.bubbles < BUBBLES).then_some(self.bubbles) else {
            return;
        };
        if !(hz.is_finite() && hz > 0.0) {
            return;
        }
        self.bubbles += 1;
        let ceiling = TAU * BUBBLE_GUARD;
        let damping = damping.max(1.0);
        self.bubble[slot] = Bubble {
            at: (at.max(0.0) * rate) as u32,
            step: (TAU * hz / rate).min(ceiling),
            depth: depth.max(0.0),
            ceiling,
            settle: 1.0,
            settle_loss: time_constant(SWEEP_TIME / damping, rate),
            phase: 0.0,
            level: gain,
            loss: (-damping / rate).exp(),
            rise: 1.0,
            rise_loss: time_constant(0.0003, rate),
            lean,
            out: 0.0,
        };
    }

    /// Keeps the hit's noise above `hz`: a shell or a leaf has no low end of its own, and a
    /// resonance alone lets too much of it through.
    fn thin_below(&mut self, blow: &Blow, hz: f32) {
        if hz > 0.0 && hz < blow.rate * NYQUIST_GUARD {
            self.shaper = Biquad::new(BiquadCoefficients::highpass(
                f64::from(blow.rate),
                hz,
                std::f32::consts::FRAC_1_SQRT_2,
            ));
            self.shaped = true;
        }
    }

    /// Keeps what the rotors radiate above `hz`. A rotor's swing is as large far below its
    /// resonance as it is slow, and a leaf is too thin a thing to be heard down there.
    fn thin_body(&mut self, blow: &Blow, hz: f32) {
        if hz > 0.0 && hz < blow.rate * NYQUIST_GUARD {
            let coefficients = BiquadCoefficients::highpass(
                f64::from(blow.rate),
                hz,
                std::f32::consts::FRAC_1_SQRT_2,
            );
            self.husk = [Biquad::new(coefficients); 2];
            self.husked = true;
        }
    }

    /// Starts the pitch `amount` above where it settles, falling back in about `seconds`.
    fn bend_from(&mut self, rate: f32, amount: f32, seconds: f32) {
        self.glide = amount;
        self.glide_loss = time_constant(seconds, rate);
    }

    /// Lets the first stage of the decay, or the bloom, pass in `t30` seconds.
    fn prompt_over(&mut self, rate: f32, t30: f32) {
        self.prompt_level = 1.0;
        self.prompt_loss = t30_loss(t30, rate);
    }

    /// Adds a resonance the hit's noise is heard through. One the rate cannot carry is brought
    /// down to what it can, so a rustle is still a rustle on a slow device.
    fn band(&mut self, blow: &Blow, hz: f32, q: f32, gain: f32, lean: f32) {
        let Some(slot) = (self.bands < BANDS).then_some(self.bands) else {
            return;
        };
        self.bands += 1;
        let hz = hz.min(blow.rate * BUBBLE_GUARD);
        if hz > 0.0 {
            self.filters[slot] =
                Biquad::new(BiquadCoefficients::bandpass(f64::from(blow.rate), hz, q));
            self.band_gain[slot] = gain * blow.density();
            self.band_lean[slot] = lean;
        }
    }

    /// The contact's own noise: `seconds` of it around `hz`.
    fn beater(&mut self, blow: &Blow, hz: f32, q: f32, seconds: f32, gain: f32) {
        let hz = hz.min(blow.rate * BUBBLE_GUARD);
        if hz > 0.0 {
            self.click = Biquad::new(BiquadCoefficients::bandpass(f64::from(blow.rate), hz, q));
            self.click_gain = gain * blow.density();
            self.click_width = (seconds * blow.rate).max(1.0) as u32;
        }
    }

    /// The hit ends once a loss of 30 dB in `t30` seconds, counted from `hold` seconds in, has
    /// reached 80 dB.
    fn ring(&mut self, rate: f32, t30: f32, hold: f32) {
        self.tail = 1.0;
        self.tail_loss = t30_loss(t30, rate);
        self.hold = (hold.max(0.0) * rate) as u32;
    }

    /// A gesture of `seconds` whose energy leaks away with a time constant of `system` seconds,
    /// and whose loose parts collide `per_second` times a second.
    fn shake(&mut self, rate: f32, seconds: f32, system: f32, per_second: f32) {
        let gesture = (seconds * rate).max(1.0);
        let leak = (system * rate).max(1.0);
        self.exciter = Exciter::Shake;
        self.gesture = gesture as u32;
        self.energy_loss = time_constant(system, rate);
        // A raised cosine of this height pumps the energy to about one, whichever of the
        // gesture and the leak is the longer.
        self.pump = (gesture + 2.0 * leak) / (leak * gesture);
        self.collide = (per_second / rate).min(1.0);
    }

    /// A drop meeting still water: the cavity it closes, the smaller ones that close after it
    /// and the slap of the surface.
    fn water(&mut self, blow: &Blow, tone: f32) {
        let rate = blow.rate;
        // How far the pitch reaches, how much sooner than a free bubble it dies, the ripples
        // that follow and how soon, and where the slap of the surface lies.
        let (reach, damp, ripples, gap, splash) = match self.pad {
            Pad::WaterDropLow => (1.0, 1.0, 2, 1.0, 2_600.0),
            Pad::WaterDropHigh => (0.9, 1.0, 2, 0.8, 3_600.0),
            // A bubble bursting at the surface: the wall is gone almost as it starts to move.
            _ => (1.25, 1.7, 1, 0.6, 5_200.0),
        };
        let hz = tone * blow.tune;
        let depth = WATER_SWEEP * blow.water_chirp * reach;
        // A cleaner cavity rings longer as well as rising further.
        let sharpness = 0.55 + 0.82 * blow.water_chirp;
        let damping = minnaert_damping(hz) * damp / sharpness;
        self.add_bubble(rate, 0.0, (hz, depth, damping), 1.0, 0.0);
        let (mut at, mut slowest) = (0.0_f32, damping);
        for ripple in 0..ripples {
            at += (0.016 + 0.02 * self.rng.uniform()) * gap;
            let small = hz * (1.6 + 0.7 * self.rng.uniform());
            let fades = minnaert_damping(small) * damp / sharpness;
            let gain = 0.2 + 0.12 * self.rng.uniform();
            let lean = if ripple % 2 == 0 { 0.35 } else { -0.35 };
            self.add_bubble(rate, at, (small, depth * 0.8, fades), gain, lean);
            slowest = slowest.min(fades);
        }
        self.beater(
            blow,
            splash,
            0.8,
            0.0015,
            0.45 * (0.4 + 1.2 * blow.hardness),
        );
        self.contact = 0.5;
        // exp(-d t) is 30 dB down once d t is 3.45.
        self.ring(rate, 3.45 / slowest.max(1.0), at);
    }

    /// A soft mallet on a hollow fallen log: the wall's low modes, giving a little under the
    /// blow, and the air inside answering through the open end.
    fn log_thud(&mut self, blow: &Blow, tone: f32) {
        // Signed: across the log from the mallet, each mode moves the wall the other way from
        // the one below it, so the first instant of the blow is not all of them stacked.
        const GAIN: [f32; 3] = [1.0, -0.55, 0.3];
        const T30: [f32; 3] = [0.34, 0.23, 0.16];
        const LEAN: [f32; 3] = [0.0, 0.06, -0.06];
        // The knock of the bark itself, above the wall.
        const BARK: [(f32, f32, f32); 2] = [(3.9, 0.30, 0.05), (6.8, 0.16, 0.03)];
        let rate = blow.rate;
        let corner = blow.corner(0.0035);
        let place = blow.touch.unwrap_or(DEFAULT_TOUCH);
        let hz = tone * blow.tune;
        for index in 0..LOG_RATIOS.len() {
            let mode = hz * LOG_RATIOS[index];
            let slot = self.tense_mode(
                rate,
                mode,
                T30[index] * blow.decay,
                GAIN[index] * contact(mode, corner) * placed(index, place),
            );
            self.lean[slot] = LEAN[index];
        }
        // The Helmholtz resonance of the hollow: air has no wall to stiffen, so it does not
        // bend, and it takes a few hundredths of a second to join in.
        let port = hz * 1.22;
        let slot = self.mode(
            rate,
            port,
            0.24 * blow.decay,
            0.5 * contact(port, corner) * placed(0, place),
        );
        self.prompt[slot] = -0.6;
        for (ratio, gain, t30) in BARK {
            let mode = hz * ratio;
            self.mode(
                rate,
                mode,
                t30 * blow.decay,
                gain * contact(mode, corner) * 3.0 * placed(1, place),
            );
        }
        self.bend_from(rate, 0.06 * blow.velocity * blow.velocity, 0.035);
        self.prompt_over(rate, 0.04);
        self.beater(blow, 170.0, 0.7, 0.006, 0.2 * (0.4 + 1.2 * blow.hardness));
        self.contact = place;
        self.ring(rate, T30[0] * blow.decay, 0.0);
    }

    /// A stick on a slit length of bamboo: the cylinder's modes over the air in the tube.
    fn bamboo_knock(&mut self, blow: &Blow, tone: f32) {
        const GAIN: [f32; 3] = [1.0, 0.5, 0.25];
        const T30: [f32; 3] = [0.11, 0.06, 0.035];
        const LEAN: [f32; 3] = [0.0, 0.12, -0.12];
        let rate = blow.rate;
        let corner = blow.corner(0.0005);
        let place = blow.touch.unwrap_or(DEFAULT_TOUCH);
        let hz = tone * blow.tune;
        for index in 0..BAMBOO_RATIOS.len() {
            let mode = hz * BAMBOO_RATIOS[index];
            let slot = self.mode(
                rate,
                mode,
                T30[index] * blow.decay,
                GAIN[index] * contact(mode, corner) * placed(index, place),
            );
            self.lean[slot] = LEAN[index];
        }
        // The tube's own air, through the slit: 540 Hz in the 860 Hz cane, lower in a longer one.
        let air = 540.0 * (tone / 860.0).sqrt() * blow.tune;
        let slot = self.mode(rate, air, 0.075 * blow.decay, 0.7 * contact(air, corner));
        self.prompt[slot] = -0.4;
        self.prompt_over(rate, 0.012);
        self.beater(
            blow,
            3_200.0,
            0.9,
            0.0006,
            0.25 * (0.4 + 1.2 * blow.hardness),
        );
        self.contact = place;
        self.ring(rate, 0.11 * blow.decay, 0.0);
    }

    /// Two smooth river stones meeting: a Hertzian contact a quarter of a millisecond long, and
    /// both stones' heavily damped spheroidal modes.
    fn pebble_tap(&mut self, blow: &Blow, tone: f32) {
        const GAIN: [f32; 4] = [1.0, 0.8, 0.55, 0.35];
        const T30: [f32; 4] = [0.022, 0.017, 0.013, 0.010];
        const LEAN: [f32; 4] = [0.0, 0.1, -0.1, 0.06];
        let rate = blow.rate;
        let corner = blow.corner(0.00025);
        for index in 0..STONE_RATIOS.len() {
            let mode = tone * STONE_RATIOS[index];
            let slot = self.mode(rate, mode, T30[index], GAIN[index] * contact(mode, corner));
            self.lean[slot] = LEAN[index];
        }
        // The stone in the other hand: smaller, a minor third up, and held tighter.
        for index in 0..STONE_RATIOS.len() - 1 {
            let mode = tone * 1.19 * STONE_RATIOS[index];
            let slot = self.mode(
                rate,
                mode,
                T30[index] * 0.8,
                0.55 * GAIN[index] * contact(mode, corner),
            );
            self.lean[slot] = -LEAN[index];
        }
        self.beater(
            blow,
            5_000.0,
            0.8,
            blow.contact_seconds(0.00025),
            0.3 * (0.4 + 1.2 * blow.hardness),
        );
        self.contact = 0.5;
        self.ring(rate, T30[0], 0.0);
    }

    /// A finger snap: the middle finger slips off the thumb, and a millisecond or two later
    /// lands on the ball of the thumb — a thump of flesh, and the hollow the ring finger and the
    /// little finger make against the palm answering as a Helmholtz resonator.
    fn finger_snap(&mut self, blow: &Blow, tone: f32) {
        const FLESH: [(f32, f32, f32); 3] = [
            (310.0, 0.9, 0.014),
            (470.0, 0.7, 0.011),
            (640.0, 0.45, 0.009),
        ];
        let rate = blow.rate;
        let corner = blow.corner(0.0003);
        for (hz, gain, t30) in FLESH {
            // Flesh is struck by flesh: the thump does not harden with the finger.
            self.mode(rate, hz, t30, gain * 0.5);
        }
        // The cavity, and the little that leaks an octave above it.
        self.mode(rate, tone, 0.026, 1.3 * contact(tone, corner) * 2.0);
        let upper = tone * 1.93;
        let slot = self.mode(rate, upper, 0.008, 0.5 * contact(upper, corner) * 2.0);
        self.lean[slot] = -0.1;
        self.rest();
        // Skin sliding on skin before it lets go.
        self.beater(blow, 4_800.0, 0.8, 0.0012, 0.08);
        let lands = 0.001 + 0.001 * self.rng.uniform();
        self.pulse(rate, lands, 1.0, 1.0, 0);
        self.uneven = 0.15;
        self.band(blow, 480.0, 0.8, 0.5, -0.06);
        self.band(blow, tone, 2.5, 1.2 * (0.4 + 1.2 * blow.hardness), 0.06);
        self.grain_loss = time_constant(0.0012, rate);
        self.contact = 0.6;
        self.ring(rate, 0.026, lands);
    }

    /// A dry twig breaking: not one crack but a handful of fibres letting go one after another,
    /// each ringing the stiff splinters it leaves.
    fn twig_snap(&mut self, blow: &Blow, tone: f32) {
        const SPLINTERS: usize = 6;
        let rate = blow.rate;
        let length = blow.foliage_decay;
        let corner = blow.corner(0.00012);
        for index in 0..SPLINTERS {
            let along = match index {
                0 => 0.0,
                index if index == SPLINTERS - 1 => 1.0,
                index => (index as f32 + 0.6 * (scatter(index + 2) - 0.5)) / (SPLINTERS - 1) as f32,
            };
            let hz = tone * TWIG_SPAN.powf(along);
            let slot = self.mode(
                rate,
                hz,
                (0.012 - 0.006 * along) * length,
                (1.0 - 0.5 * along) * contact(hz, corner) * 1.5,
            );
            self.lean[slot] = if index % 2 == 0 { 0.22 } else { -0.22 };
        }
        self.rest();
        self.uneven = 0.7;
        let count = 4 + (self.rng.step() >> 8) as usize % 4;
        let span = ((4.5 + 4.5 * self.rng.uniform()) * length).clamp(3.0, 14.0) * 0.001;
        for index in 0..count {
            // The first fibres go close together and the last hang on: the gaps grow.
            let along = match index {
                0 => 0.0,
                index if index == count - 1 => 1.0,
                index => ((index as f32 + 0.5 * (self.rng.uniform() - 0.5)) / (count - 1) as f32)
                    .powf(1.5),
            };
            // A first fibre, then the break itself, then what was left hanging.
            let gain = match index {
                0 => 0.5,
                1 => 1.0,
                index => 0.8_f32.powi(index as i32 - 1) * (0.6 + 0.4 * self.rng.uniform()),
            };
            self.pulse(rate, span * along, gain, 0.5, 0);
        }
        self.band(blow, tone * 1.8, 1.2, 1.0, 0.15);
        self.band(blow, 6_500.0, 1.0, 0.8, -0.15);
        self.thin_below(blow, tone * 0.7);
        self.grain_loss = time_constant(0.0004, rate);
        self.contact = 0.5;
        self.ring(rate, 0.012 * length + 0.01, span);
    }

    /// A branch giving way: the same fibres, a bark that answers lower and longer, and the
    /// crackle of what is still tearing a tenth of a second afterwards.
    fn branch_crack(&mut self, blow: &Blow, tone: f32) {
        const BARK: [(f32, f32, f32); 3] = [(1.0, 0.8, 0.07), (1.9, 0.6, 0.05), (3.05, 0.4, 0.035)];
        const SPLINTERS: usize = 5;
        let rate = blow.rate;
        let length = blow.foliage_decay;
        let corner = blow.corner(0.0002);
        for (ratio, gain, t30) in BARK {
            let hz = tone * ratio;
            self.mode(rate, hz, t30 * blow.decay, gain);
        }
        let scale = tone / 320.0;
        for index in 0..SPLINTERS {
            let along = (index as f32 + 0.5 * (scatter(index + 3) - 0.5)) / (SPLINTERS - 1) as f32;
            let hz = 1_100.0 * scale * (4_200.0_f32 / 1_100.0).powf(along.clamp(0.0, 1.0));
            let slot = self.mode(
                rate,
                hz,
                (0.014 - 0.006 * along) * length,
                (0.9 - 0.4 * along) * contact(hz, corner) * 1.5,
            );
            self.lean[slot] = if index % 2 == 0 { -0.25 } else { 0.25 };
        }
        self.rest();
        self.uneven = 0.6;
        // Fibres start to go, the branch breaks, and a last one follows it.
        self.pulse(rate, 0.0, 0.6, 0.5, BARK.len());
        let breaks = 0.0022 + 0.0018 * self.rng.uniform();
        self.pulse(rate, breaks, 1.0, 0.8, 0);
        let follows = breaks + 0.004 + 0.003 * self.rng.uniform();
        self.pulse(rate, follows, 0.5, 0.5, BARK.len());
        // What is left tears on its own time.
        let mut at = 0.018 * length;
        for crackle in 0..4 {
            at += (0.012 + 0.018 * self.rng.uniform()) * length;
            let gain = [0.34, 0.26, 0.2, 0.14][crackle] * (0.6 + 0.4 * self.rng.uniform());
            self.pulse(rate, at, gain, 1.2, BARK.len());
        }
        self.band(blow, 900.0 * scale, 0.9, 0.7, 0.0);
        self.band(blow, 2_800.0 * scale, 1.1, 1.0, 0.2);
        self.band(blow, 5_500.0, 1.0, 0.7, -0.2);
        self.grain_loss = time_constant(0.0008, rate);
        self.contact = 0.5;
        let last = self.last_pulse(rate);
        self.ring(rate, (0.07 * blow.decay).max(0.014 * length + 0.01), last);
    }

    /// A tap on a dried seed pod: the small gourd of its shell, and the seeds inside thrown
    /// once against it.
    fn seed_pod(&mut self, blow: &Blow, tone: f32) {
        let rate = blow.rate;
        let closed = self.key == 42;
        let (gesture, system) = if closed {
            (0.005, 0.0045)
        } else {
            (0.009, 0.006)
        };
        // A harder tap is a quicker one, and the finger going out is the quicker of the two.
        let seconds = gesture
            * (1.25 - 0.45 * blow.velocity)
            * (1.0 - 0.08 * blow.hand)
            * (0.75 + 0.25 * blow.foliage_decay);
        let system = system * blow.foliage_decay;
        self.shake(rate, seconds, system, 5_000.0);
        let grain = 0.0005;
        self.grain_loss = time_constant(grain, rate);
        self.grain_gain = 1.0 / (5_000.0 * grain);
        // The shell under the fingertip.
        let shell = tone * 0.42;
        let corner = blow.corner(0.0004);
        self.mode(rate, shell, 0.012, 0.35 * contact(shell, corner));
        self.thin_below(blow, tone * 0.5);
        self.band(blow, tone, 2.4, 1.0, -0.12);
        // The outward stroke throws the seeds at the far, brighter end of the pod.
        self.band(blow, tone * 1.85, 2.2, 0.8 * (1.0 + 0.12 * blow.hand), 0.14);
        self.band(blow, tone * 0.62, 1.6, 0.35, 0.0);
        self.level *= 1.0 + 0.05 * blow.hand;
        self.contact = 0.5 + 0.3 * blow.hand;
        self.ring(rate, 3.45 * system + 0.004, seconds);
    }

    /// A handful of dry leaves closed in the hand: facets meeting facets, each a crinkle of the
    /// blade it belongs to.
    fn leaves_rustle(&mut self, blow: &Blow, tone: f32) {
        const FACETS: usize = 8;
        let rate = blow.rate;
        let seconds = 0.08
            * (1.25 - 0.45 * blow.velocity)
            * (1.0 - 0.08 * blow.hand)
            * (0.75 + 0.25 * blow.foliage_decay);
        let system = 0.04 * blow.foliage_decay;
        self.shake(rate, seconds, system, 700.0);
        // Sparse and brittle: each collision is heard as itself.
        let grain = 0.00025;
        self.grain_loss = time_constant(grain, rate);
        self.grain_gain = 1.0 / (700.0 * grain) * 0.35;
        self.first = 0;
        self.targets = FACETS;
        self.stride = 1;
        self.jingle = 0.5;
        for facet in 0..FACETS {
            let along = ((facet as f32 + 0.8 * (scatter(facet + 1) - 0.5)) / (FACETS - 1) as f32)
                .clamp(0.0, 1.0);
            let hz = tone * (11_000.0 / tone).powf(along);
            let slot = self.mode(rate, hz, 0.009 - 0.005 * along, 0.0);
            self.weight[slot] = 1.0;
            self.gain[slot] *= 0.6;
            self.lean[slot] = (scatter(facet + 5) - 0.5) * 1.2;
        }
        self.thin_below(blow, tone);
        self.thin_body(blow, tone);
        self.band(blow, 2_400.0, 1.4, 1.0, -0.2);
        self.band(blow, 5_200.0, 1.6, 0.9, 0.22);
        self.band(blow, 9_000.0, 1.3, 0.6, -0.1);
        self.level *= 1.0 + 0.05 * blow.hand;
        self.contact = 0.5 + 0.3 * blow.hand;
        self.ring(rate, 3.45 * system + 0.01, seconds);
    }

    /// A step on gravel: a bed of stones crushed against each other under the foot's weight.
    fn gravel_step(&mut self, blow: &Blow, tone: f32) {
        let rate = blow.rate;
        // A step, or the sole dragged after it.
        let gesture = if self.key == 70 { 0.045 } else { 0.085 };
        let seconds = gesture * (1.25 - 0.45 * blow.velocity) * (1.0 - 0.08 * blow.hand);
        let system = 0.018;
        self.shake(rate, seconds, system, 2_800.0);
        let grain = 0.0015;
        self.grain_loss = time_constant(grain, rate);
        self.grain_gain = 1.0 / (2_800.0 * grain);
        // The ground under the heel.
        let corner = blow.corner(0.002);
        self.mode(rate, 150.0, 0.03, 0.25 * contact(150.0, corner));
        self.thin_below(blow, 600.0);
        self.band(blow, tone, 1.3, 1.0, -0.15);
        self.band(blow, tone * 2.4, 1.5, 0.9, 0.18);
        self.band(
            blow,
            tone * 4.9,
            1.4,
            0.6 * (0.4 + 1.2 * blow.hardness),
            -0.08,
        );
        self.contact = 0.5;
        self.ring(rate, 3.45 * system + 0.01, seconds);
    }

    /// A rainstick turned over: seeds falling from pin to pin down a length of bamboo, for as
    /// long as there are seeds above the pins.
    fn rainstick(&mut self, blow: &Blow, tone: f32) {
        const PINS: usize = 5;
        const TUBE_T30: [f32; 3] = [0.05, 0.035, 0.025];
        let rate = blow.rate;
        let turn = if self.key == 69 { 0.85 } else { 1.5 };
        let seconds = turn * blow.foliage_decay * (1.1 - 0.15 * blow.velocity);
        let system = 0.1 * blow.foliage_decay;
        self.shake(rate, seconds, system, 320.0);
        let grain = 0.0006;
        self.grain_loss = time_constant(grain, rate);
        self.grain_gain = 1.0 / (320.0 * grain) * 0.25;
        self.first = 0;
        self.targets = BAMBOO_RATIOS.len() + PINS;
        self.stride = 1;
        self.jingle = 0.6;
        for index in 0..BAMBOO_RATIOS.len() {
            let slot = self.mode(rate, tone * BAMBOO_RATIOS[index], TUBE_T30[index], 0.0);
            self.weight[slot] = 1.0;
            self.gain[slot] *= 0.3;
            self.lean[slot] = [0.0, 0.3, -0.3][index];
        }
        for pin in 0..PINS {
            let along = (pin as f32 + 0.6 * (scatter(pin + 2) - 0.5)) / (PINS - 1) as f32;
            let hz = 2_400.0 * (7_000.0_f32 / 2_400.0).powf(along.clamp(0.0, 1.0));
            let slot = self.mode(rate, hz, 0.01 - 0.004 * along, 0.0);
            self.weight[slot] = 1.0;
            self.gain[slot] *= 0.5;
            // The seeds travel the length of the stick, and the pins lie along it.
            self.lean[slot] = (scatter(pin + 7) - 0.5) * 1.6;
        }
        self.thin_below(blow, 1_600.0);
        self.band(blow, 3_200.0, 1.2, 1.0, -0.3);
        self.band(blow, 5_800.0, 1.4, 0.9, 0.3);
        self.band(blow, 8_600.0, 1.2, 0.5, 0.0);
        self.contact = 0.5 + 0.3 * blow.hand;
        self.ring(rate, 3.45 * system + 0.05, seconds);
    }

    /// Two glass marbles: an elastic contact shorter than a fifth of a millisecond, the sphere's
    /// own modes, and the bounce that follows.
    fn marble_click(&mut self, blow: &Blow, tone: f32) {
        const GAIN: [f32; 5] = [1.0, 0.85, 0.7, 0.5, 0.35];
        const T30: [f32; 5] = [0.085, 0.07, 0.055, 0.045, 0.035];
        const LEAN: [f32; 5] = [0.0, 0.15, -0.15, 0.1, -0.1];
        let rate = blow.rate;
        let corner = blow.corner(0.0001);
        for index in 0..MARBLE_RATIOS.len() {
            let ratio = MARBLE_RATIOS[index];
            if tone * ratio > MARBLE_TOP {
                break;
            }
            let hz = tone * ratio * blow.tune;
            let slot = self.mode(
                rate,
                hz,
                T30[index] * blow.decay,
                GAIN[index] * blow.glass_tilt(ratio / 1.86) * contact(hz, corner) * 2.0,
            );
            self.lean[slot] = LEAN[index];
        }
        self.rest();
        self.uneven = 0.25;
        self.pulse(rate, 0.0, 1.0, 1.0, 0);
        // It comes back off the other marble with a third of its speed, and again with a third
        // of that: each flight is shorter in proportion.
        let flight = (0.03 + 0.014 * self.rng.uniform()) * (1.2 - 0.3 * blow.velocity);
        self.pulse(rate, flight, 0.3, 0.3, 0);
        self.pulse(rate, flight * 1.55, 0.1, 0.1, 0);
        self.band(blow, 7_000.0, 0.8, 0.6 * (0.4 + 1.2 * blow.hardness), 0.0);
        self.grain_loss = time_constant(blow.contact_seconds(0.0001), rate);
        self.contact = 0.5;
        let last = self.last_pulse(rate);
        self.ring(rate, T30[0] * blow.decay, last);
    }

    /// Thin borosilicate rods hung in a row: a finger drawn along them, and the rods knocking
    /// each other after it has passed.
    fn glass_chimes(&mut self, blow: &Blow, tone: f32) {
        let rate = blow.rate;
        let rods = match self.key {
            49 => 12,
            81 => 10,
            _ => 11,
        };
        self.exciter = Exciter::Cascade;
        self.group = 2;
        self.first = 0;
        self.targets = rods;
        self.stride = 2;
        let top = (tone * 4.5).min(11_000.0);
        let shimmer = 0.4 + blow.glass_tone;
        for rod in 0..rods {
            // Hung in no order of pitch: the sweep is a scatter of notes, not a scale. Counted
            // from one, because the sequence's first two points are the same point.
            let hz = tone * (top / tone).powf(scatter(rod + 1)) * blow.tune;
            let split = (0.8 + 2.6 * golden(rod + 5)) * shimmer;
            let t30 = 1.5 * (tone / hz.max(1.0) * blow.tune).sqrt() * blow.decay;
            let slot = self.pair(rate, (hz, split), t30, 0.0, 1.0);
            let pickup = blow.glass_tilt(hz / (4_500.0 * blow.tune));
            // Nor in any order across the stage.
            let lean = (scatter(rod + 13) - 0.5) * 1.8;
            for half in slot..(slot + 2).min(MODES) {
                self.gain[half] *= pickup;
                self.lean[half] = lean;
            }
            if slot + 1 < MODES {
                self.gain[slot + 1] *= 0.55;
            }
        }
        // The hand comes back the other way on the next stroke, and a harder one is quicker.
        let sweep = 0.38 * (1.25 - 0.4 * blow.velocity);
        self.sweep_left = rods as u32;
        (self.sweep_rod, self.sweep_step) = if blow.hand > 0.0 {
            (rods as i32 - 1, -1)
        } else {
            (0, 1)
        };
        self.sweep_interval = sweep * rate / rods as f32;
        self.energy = 1.0;
        self.energy_loss = time_constant(0.4, rate);
        self.collide = (20.0 / rate).min(1.0);
        self.jingle = 0.3;
        self.contact = 0.5;
        self.ring(rate, 1.5 * blow.decay, sweep);
    }

    /// A small crystal cup touched with a fingernail: three modes, each a pair the cup's
    /// unevenness has split, turning slowly against each other.
    fn crystal_bell(&mut self, blow: &Blow, tone: f32) {
        const GAIN: [f32; 3] = [1.0, 0.45, 0.22];
        const T30: [f32; 3] = [1.1, 0.6, 0.35];
        let rate = blow.rate;
        let corner = blow.corner(0.00035);
        let place = blow.touch.unwrap_or(DEFAULT_TOUCH);
        // A smaller cup rings for less time.
        let ring = (1_245.0 / tone).powf(0.3) * blow.decay;
        let warble = 0.5 + blow.glass_tone / GLASS_REFERENCE * 0.5;
        self.group = 2;
        for index in 0..CUP_RATIOS.len() {
            let ratio = CUP_RATIOS[index];
            let hz = tone * ratio * blow.tune;
            let split = (0.9 + 1.4 * golden(index + 1)) * warble;
            let strike = GAIN[index]
                * blow.glass_tilt(ratio)
                * contact(hz, corner)
                * placed(index, place)
                * 1.5;
            let slot = self.pair(rate, (hz, split), T30[index] * ring, strike, 0.6);
            for half in slot..(slot + 2).min(MODES) {
                // The tick of the nail, strongest in the upper modes.
                self.prompt[half] = 0.4 + 0.3 * index as f32;
                self.lean[half] = if half % 2 == 0 { 0.2 } else { -0.2 };
            }
        }
        self.prompt_over(rate, 0.03);
        self.beater(
            blow,
            4_000.0,
            0.9,
            0.0003,
            0.15 * (0.4 + 1.2 * blow.hardness),
        );
        self.contact = place;
        self.ring(rate, T30[0] * ring, 0.0);
    }

    /// A small mechanism in a small case: a spring lets a pawl go, and the pawl is caught again
    /// some eleven to eighteen milliseconds later — an escapement's tick, or a shutter's.
    fn mechanism(&mut self, blow: &Blow, tone: f32) {
        let rate = blow.rate;
        let clockwork = self.pad == Pad::ClockworkTick;
        let corner = blow.corner(0.00015);
        // The case's own modes as ratio, gain and seconds; one more thing that rings in it;
        // when the catch lands and how far that wanders; the noise of the parts themselves.
        let (case, extra, catch, wander, noise) = if clockwork {
            // Thin brass over a wooden back.
            (
                [(1.0, 1.0, 0.022), (1.62, 0.7, 0.016), (2.45, 0.45, 0.011)],
                (640.0 * tone / 2_900.0, 0.5, 0.010),
                if self.key == 54 { 0.012 } else { 0.0155 },
                0.0015,
                0.6,
            )
        } else {
            // A moulded body, and the spring that drives it left ringing.
            (
                [(1.0, 1.0, 0.012), (1.71, 0.75, 0.010), (2.9, 0.5, 0.008)],
                (5_200.0, 0.2, 0.03),
                if self.key == 56 { 0.0115 } else { 0.016 },
                0.0018,
                0.9,
            )
        };
        for (index, (ratio, gain, t30)) in case.into_iter().enumerate() {
            let hz = tone * ratio;
            let slot = self.mode(rate, hz, t30, gain * contact(hz, corner) * 1.5);
            self.lean[slot] = [0.0, 0.14, -0.14][index];
        }
        let (hz, gain, t30) = extra;
        self.mode(rate, hz, t30, gain);
        self.rest();
        // The release and the catch do not strike the case in the same place.
        self.uneven = 0.5;
        self.pulse(rate, 0.0, if clockwork { 0.7 } else { 0.85 }, noise, 0);
        let lands = (catch + wander * self.rng.uniform()).clamp(0.011, 0.018);
        self.pulse(rate, lands, 1.0, noise, 0);
        if clockwork {
            self.band(blow, 5_500.0, 1.0, 0.7 * (0.4 + 1.2 * blow.hardness), 0.1);
            self.band(blow, tone, 3.0, 0.5, -0.1);
            self.grain_loss = time_constant(0.00015, rate);
        } else {
            self.band(blow, 2_400.0, 0.9, 0.8 * (0.4 + 1.2 * blow.hardness), 0.1);
            self.band(blow, tone * 0.5, 1.0, 0.5, -0.1);
            self.grain_loss = time_constant(0.0005, rate);
        }
        self.contact = 0.5;
        self.ring(rate, case[0].2.max(t30), lands);
    }

    /// Takes away what the hit still holds: another 30 dB every `t30` seconds from here on.
    ///
    /// The loss is an exponential on everything the hit puts out, so it cannot click, and
    /// anything that was still feeding the hit stops.
    fn dampen(&mut self, t30: f32, rate: f32) {
        let factor = t30_loss(t30, rate);
        self.fade_loss *= factor;
        self.tail_loss *= factor;
        self.energy_loss *= factor;
        self.gesture = self.gesture.min(self.clock);
        self.pulse_count = self.pulse_next.min(self.pulse_count);
        self.sweep_left = 0;
        self.hold = 0;
    }

    /// Zeroes whatever has fallen far below hearing. A mode, a bubble or a grain that died long
    /// before the hit did must not idle among the denormals for the rest of it: arithmetic on
    /// those is many times slower, and a kit of ringing glass would pay for it on every voice.
    fn flush(&mut self) {
        const FLOOR: f32 = 1e-18;
        for slot in 0..self.count {
            if self.re[slot].abs() + self.im[slot].abs() < FLOOR {
                self.re[slot] = 0.0;
                self.im[slot] = 0.0;
            }
        }
        for bubble in &mut self.bubble {
            for value in [&mut bubble.level, &mut bubble.rise, &mut bubble.settle] {
                if value.abs() < FLOOR {
                    *value = 0.0;
                }
            }
        }
        for value in [
            &mut self.grain,
            &mut self.fade,
            &mut self.energy,
            &mut self.glide,
            &mut self.prompt_level,
        ] {
            if value.abs() < FLOOR {
                *value = 0.0;
            }
        }
    }

    /// One sample of what the gesture adds to the loose parts' energy and what leaks from it.
    fn pump_energy(&mut self) {
        if self.clock < self.gesture {
            let phase = (self.clock as f32 + 0.5) / self.gesture as f32;
            self.energy += self.pump * (0.5 - 0.5 * (TAU * phase).cos());
        }
        self.energy *= self.energy_loss;
    }

    /// Gives place `target` an impulse of `force`: one rotor, or both halves of a pair.
    fn knock(&mut self, target: usize, force: f32) {
        let slot = self.first + self.stride * target;
        if slot < MODES {
            self.re[slot] += force;
        }
        if self.stride > 1 && slot + 1 < MODES {
            self.re[slot + 1] += force * 0.85;
        }
    }

    /// The next sample as what is heard from in front and what is heard more on the right.
    fn next(&mut self) -> (f32, f32) {
        if !self.amplitude.is_active() {
            return (0.0, 0.0);
        }
        let white = self.rng.bipolar();
        while self.pulse_next < self.pulse_count.min(PULSES) {
            let pulse = self.pulse_next;
            if self.clock < self.pulse_at[pulse] {
                break;
            }
            self.pulse_next += 1;
            let gain = self.pulse_gain[pulse];
            for slot in self.pulse_from[pulse].min(MODES)..self.count {
                let share = 1.0 - self.uneven * self.rng.uniform();
                self.re[slot] += gain * self.weight[slot] * share;
            }
            self.grain += gain * self.pulse_noise[pulse];
        }
        match self.exciter {
            Exciter::Blow => {}
            Exciter::Shake => {
                self.pump_energy();
                if self.rng.uniform() < self.collide {
                    let force = self.energy * (0.4 + 0.6 * self.rng.uniform());
                    self.grain += force * self.grain_gain;
                    if self.targets > 0 {
                        let target = (self.rng.step() >> 8) as usize % self.targets;
                        self.knock(target, force * self.jingle);
                    }
                }
            }
            Exciter::Cascade => {
                if self.sweep_left > 0 && self.clock >= self.sweep_next {
                    let force = 0.55 + 0.45 * self.rng.uniform();
                    self.knock(self.sweep_rod.max(0) as usize, force);
                    self.sweep_rod += self.sweep_step;
                    self.sweep_left -= 1;
                    let wait = self.sweep_interval * (0.6 + 0.8 * self.rng.uniform());
                    self.sweep_next = self.clock.saturating_add(wait as u32);
                }
                self.energy *= self.energy_loss;
                if self.rng.uniform() < self.collide * self.energy {
                    // Only rods the hand has already set swinging can meet.
                    let swinging = self.targets.saturating_sub(self.sweep_left as usize);
                    if swinging > 0 {
                        let among = (self.rng.step() >> 8) as usize % swinging;
                        let rod = if self.sweep_step < 0 {
                            self.targets - 1 - among
                        } else {
                            among
                        };
                        let force = self.jingle * self.energy.sqrt() * self.rng.uniform();
                        self.knock(rod, force);
                    }
                }
            }
        }
        self.grain *= self.grain_loss;
        let mut drive = self.grain * white;

        let mut click = 0.0;
        if self.click_gain > 0.0 {
            let window = if self.clock < self.click_width {
                (PI * (self.clock as f32 + 0.5) / self.click_width as f32)
                    .sin()
                    .powi(2)
            } else {
                0.0
            };
            // Kept running after the window so the filter rings down rather than stops.
            click = self.click.process_sample(white * self.click_gain * window);
        }

        self.prompt_level *= self.prompt_loss;
        let (mut body, mut side) = (0.0_f32, 0.0_f32);
        if self.bends {
            self.glide *= self.glide_loss;
            for slot in 0..self.count {
                // The extra turn is small enough for the first terms of its cosine and sine.
                let extra = self.bend[slot] * self.glide;
                let (turn, cross) = (1.0 - 0.5 * extra * extra, extra);
                let cos = self.cos[slot] * turn - self.sin[slot] * cross;
                let sin = self.sin[slot] * turn + self.cos[slot] * cross;
                let re = self.re[slot] * cos - self.im[slot] * sin;
                let im = self.re[slot] * sin + self.im[slot] * cos;
                self.re[slot] = re;
                self.im[slot] = im;
                let out = im * self.gain[slot] * (1.0 + self.prompt[slot] * self.prompt_level);
                body += out;
                side += out * self.lean[slot];
            }
        } else {
            for slot in 0..self.count {
                let re = self.re[slot] * self.cos[slot] - self.im[slot] * self.sin[slot];
                let im = self.re[slot] * self.sin[slot] + self.im[slot] * self.cos[slot];
                self.re[slot] = re;
                self.im[slot] = im;
                let out = im * self.gain[slot] * (1.0 + self.prompt[slot] * self.prompt_level);
                body += out;
                side += out * self.lean[slot];
            }
        }
        if self.husked {
            body = self.husk[0].process_sample(body);
            side = self.husk[1].process_sample(side);
        }
        for bubble in self.bubble.iter_mut().take(self.bubbles) {
            if self.clock >= bubble.at {
                let out = bubble.next();
                body += out;
                side += out * bubble.lean;
            }
        }
        if self.clock & 63 == 63 {
            self.flush();
        }

        if self.shaped {
            drive = self.shaper.process_sample(drive);
        }
        let mut field = 0.0;
        for band in 0..self.bands {
            let out = self.filters[band].process_sample(drive * self.band_gain[band]);
            self.band_out[band] = out;
            field += out;
            side += out * self.band_lean[band];
        }

        if self.hold > 0 {
            self.hold -= 1;
        } else {
            self.tail *= self.tail_loss;
            // Once: a ramp restarted every sample shrinks geometrically and never reaches zero.
            if self.tail < SILENCE_LEVEL && !self.amplitude.is_releasing() {
                self.amplitude.kill();
            }
        }
        self.clock = self.clock.saturating_add(1);
        self.fade *= self.fade_loss;
        let envelope = self.amplitude.process() * self.level * self.fade;
        ((body + field + click) * envelope, side * envelope)
    }

    /// Writes the hit's live state into one voice of a motion frame.
    fn observe(&self, shapes: &[Shapes], voice: &mut MotionVoice) {
        let level = self.amplitude.level() * self.velocity * self.fade;
        voice.geometry = Some(self.body.geometry());
        voice.pitch = f32::from(self.key);
        voice.level = level;
        voice.contact = self.contact;
        voice.excitation = (self.energy + self.grain).min(4.0) * level;
        let Some(shape) = shapes.get(self.body as usize) else {
            return;
        };
        let mut show = |mode: usize, swing: f32, magnitude: f32| {
            let Some(shape) = shape.get(mode) else {
                return;
            };
            for (point, weight) in voice.points.iter_mut().zip(shape) {
                *point += weight * swing;
            }
            voice.modes[mode] = voice.modes[mode].max(magnitude);
        };
        if self.bubbles > 0 {
            // The cavity itself breathes; each ripple after it is a smaller lobe of the wall.
            for (index, bubble) in self.bubble.iter().enumerate().take(self.bubbles) {
                show(index, bubble.out * level, bubble.level * level);
            }
        } else if self.count > 0 {
            for slot in 0..self.count {
                let gain = self.gain[slot] * level;
                show(
                    slot / self.group.max(1),
                    self.im[slot] * gain,
                    self.re[slot].hypot(self.im[slot]) * gain,
                );
            }
        }
        if self.count == 0 || self.exciter == Exciter::Shake {
            // What the grains drive, where there is no body of its own to show or beside it.
            for (band, out) in self.band_out.iter().enumerate().take(self.bands) {
                let swing = out * level;
                show(MOTION_MODES - 1 - band, swing, swing.abs());
            }
        }
    }
}

/// The shapes of the first modes of one body, on the points a motion frame carries.
type Shapes = [[f32; MOTION_POINTS]; MOTION_MODES];

/// Mode shapes of a bubble's wall, a solid shell's wall and a free bar, in the order of
/// [`Body`].
fn mode_shapes() -> Vec<Shapes> {
    let mut shapes = vec![[[0.0_f32; MOTION_POINTS]; MOTION_MODES]; 3];
    for point in 0..MOTION_POINTS {
        let along = (point as f64 + 0.5) / MOTION_POINTS as f64;
        let angle = std::f64::consts::TAU * along;
        for mode in 0..MOTION_MODES {
            // A bubble's first mode is the whole wall moving out and in together; the ones
            // above it, and all of a solid shell's, bend the wall into lobes.
            shapes[Body::Cavity as usize][mode][point] = if mode == 0 {
                1.0
            } else {
                ((mode + 1) as f64 * angle).cos() as f32
            };
            shapes[Body::Shell as usize][mode][point] = ((mode + 2) as f64 * angle).cos() as f32;
            // A free bar swings at both ends, with one more node for each mode.
            let phase = (mode + 2) as f64 * std::f64::consts::PI * (along - 0.5);
            shapes[Body::Bar as usize][mode][point] = if mode % 2 == 0 {
                phase.cos()
            } else {
                phase.sin()
            } as f32;
        }
    }
    shapes
}

/// The first reflections of a small wooden room heard from a microphone a hand's width away:
/// when each arrives in milliseconds, how strong it is, and how much later it reaches the right
/// ear than the left.
///
/// The two ears hear the same boards a fraction of a millisecond apart. That is a difference
/// only where a wavelength is short: the log comes back from the middle and stays where it lies,
/// and it is the seeds, the leaves and the glass that the room spreads.
const AIR_TAPS: [(f32, f32, f32); 6] = [
    (2.9, 0.46, 0.19),
    (5.3, -0.38, -0.27),
    (8.7, 0.33, 0.31),
    (12.1, 0.26, -0.22),
    (16.9, -0.21, 0.34),
    (22.3, 0.15, -0.29),
];
const AIR_SECONDS: f32 = 0.03;
/// Below this the room's two recursive states are flushed to zero.
const AIR_FLOOR: f32 = 1e-20;

/// The close air around the kit: what the pads send forward, dulled by the wood, smeared by one
/// all-pass and returned to each ear at its own times.
#[derive(Clone, Debug, Default)]
struct CloseAir {
    line: Vec<f32>,
    at: usize,
    left: [usize; AIR_TAPS.len()],
    right: [usize; AIR_TAPS.len()],
    diffuser: Vec<f32>,
    diffuser_at: usize,
    lowpass: f32,
    coefficient: f32,
    /// Samples of an all-sound-off still to pass: the room fades over the first half and is
    /// emptied at the end.
    mute: u32,
    mute_frames: u32,
}

impl CloseAir {
    fn prepare(&mut self, rate: f32) {
        let length = (AIR_SECONDS * rate) as usize + 2;
        let tap = |ms: f32| ((ms * 0.001 * rate) as usize).clamp(1, length - 1);
        self.line = vec![0.0; length];
        self.left = AIR_TAPS.map(|(ms, _, skew)| tap(ms - skew * 0.5));
        self.right = AIR_TAPS.map(|(ms, _, skew)| tap(ms + skew * 0.5));
        self.diffuser = vec![0.0; ((0.0017 * rate) as usize).max(1)];
        self.coefficient = 1.0 - (-TAU * 5_000.0 / rate).exp();
        self.mute_frames = (0.004 * rate).ceil() as u32;
        self.at = 0;
        self.diffuser_at = 0;
        self.clear();
    }

    fn clear(&mut self) {
        self.line.fill(0.0);
        self.diffuser.fill(0.0);
        self.lowpass = 0.0;
        self.mute = 0;
    }

    /// Fades what the room still holds and empties it, for an all-sound-off.
    fn silence(&mut self) {
        self.mute = self.mute_frames;
    }

    /// Takes one sample of the kit and returns the reflections' middle and side.
    fn process(&mut self, input: f32) -> (f32, f32) {
        let length = self.line.len();
        if length == 0 || self.diffuser.is_empty() {
            return (0.0, 0.0);
        }
        let input = if self.mute > 0 || !input.is_finite() {
            0.0
        } else {
            input
        };
        self.lowpass += self.coefficient * (input - self.lowpass);
        if self.lowpass.abs() < AIR_FLOOR {
            self.lowpass = 0.0;
        }
        let delayed = self.diffuser[self.diffuser_at];
        let fed = self.lowpass + 0.5 * delayed;
        self.diffuser[self.diffuser_at] = if fed.abs() < AIR_FLOOR { 0.0 } else { fed };
        self.diffuser_at = (self.diffuser_at + 1) % self.diffuser.len();
        self.line[self.at] = delayed - 0.5 * fed;
        let (mut left, mut right) = (0.0_f32, 0.0_f32);
        for (index, (_, gain, _)) in AIR_TAPS.into_iter().enumerate() {
            let read = |delay: usize| {
                let from = self.at + length - delay;
                self.line[if from >= length { from - length } else { from }]
            };
            left += read(self.left[index]) * gain;
            right += read(self.right[index]) * gain;
        }
        self.at = (self.at + 1) % length;
        let mut fade = 1.0;
        if self.mute > 0 {
            let half = (self.mute_frames / 2).max(1);
            fade = self.mute.saturating_sub(half) as f32 / half as f32;
            self.mute -= 1;
            if self.mute == 0 {
                self.clear();
            }
        }
        ((left + right) * 0.5 * fade, (right - left) * 0.5 * fade)
    }
}

#[derive(Clone, Debug)]
struct Voice {
    current: Strike,
    /// A stolen hit keeps its state through the envelope's de-click ramp.
    retiring: Strike,
}

/// A sample-free kit of organic and foley percussion: water, wood, stone, leaves and glass.
///
/// General MIDI's percussion keys from 35 to 84 choose the pads, and each stands in for the
/// drum that key names: a mallet on a hollow log for the kick, a finger snap for the snare, a
/// seed pod and a handful of dry leaves for the closed and the open hat, water drops for the
/// toms and a cascade of glass rods for the crash. Around them lie bubbles, bamboo, river
/// pebbles, twigs and branches, gravel, a rainstick, marbles, a crystal cup and two small
/// mechanisms. Keys outside that range are silent. A seed pod chokes the leaves, and a second
/// blow on anything still ringing takes part of that ring away.
///
/// Hits ring through note-off. Starting one fills a fixed set of arrays; processing, choking,
/// stealing and reset allocate nothing and take no locks.
#[derive(Clone, Debug)]
pub struct BotanicalKit {
    params: ParamBank,
    voices: Vec<Voice>,
    allocator: VoiceAllocator,
    air: CloseAir,
    shapes: Vec<Shapes>,
    /// Hits since the last reset, which seeds each one's random choices.
    strike: u32,
    /// Hits on each pad since the last reset: the hand goes out on one and back on the next.
    hits: [u32; PAD_COUNT],
    gain: f32,
    rate: f32,
    observer: Observer,
    /// Where on the body a frontend touched, from the middle out, waiting for its strike.
    touch: Option<f32>,
}

impl Default for BotanicalKit {
    fn default() -> Self {
        Self::new()
    }
}

impl BotanicalKit {
    /// Stable plugin id stored in project files.
    pub const ID: &'static str = "auris.synth.botanical_kit";

    /// A kit at its default balance, trimmed to the level reference.
    pub fn new() -> Self {
        let params = ParamBank::new(vec![
            ParamDescriptor::percent(P_HARDNESS, "hardness", "Hardness", 0.55),
            ParamDescriptor::percent(P_WATER_CHIRP, "water_chirp", "Water Chirp", 0.55),
            ParamDescriptor::new(
                P_FOLIAGE_DECAY,
                "foliage_decay",
                "Foliage Decay",
                0.25,
                2.0,
                1.0,
            )
            .with_unit(ParamUnit::Percent),
            ParamDescriptor::percent(P_GLASS_TONE, "glass_tone", "Glass Tone", GLASS_REFERENCE),
            ParamDescriptor::new(P_TUNE, "tune", "Tune", -6.0, 6.0, 0.0)
                .with_unit(ParamUnit::Semitones),
            ParamDescriptor::new(P_DECAY, "decay", "Resonance Decay", 0.25, 2.0, 1.0)
                .with_unit(ParamUnit::Percent),
            ParamDescriptor::percent(P_INTIMATE_AIR, "intimate_air", "Close Air", 0.20),
            ParamDescriptor::percent(P_WIDTH, "width", "Stereo Width", 0.85),
            ParamDescriptor::decibels(P_LEVEL, "level", "Level", -60.0, 6.0, DEFAULT_LEVEL),
        ]);
        let gain = db_to_gain(params.at(P_LEVEL));
        Self {
            params,
            voices: Vec::new(),
            allocator: VoiceAllocator::new(),
            air: CloseAir::default(),
            shapes: Vec::new(),
            strike: 0,
            hits: [0; PAD_COUNT],
            gain,
            rate: 48_000.0,
            observer: Observer::default(),
            touch: None,
        }
    }

    fn note_on(&mut self, key: u8, velocity: f32) {
        let velocity = finite_or(velocity, 0.0).clamp(0.0, 1.0);
        // A touch belongs to the strike it was sent ahead of, whether or not that one sounds.
        let touch = self
            .touch
            .take()
            .map(|at| finite_or(at, DEFAULT_TOUCH).clamp(0.0, 0.95));
        if velocity <= 0.0 || self.voices.is_empty() {
            return;
        }
        let Some((pad, tone)) = Pad::at_key(key) else {
            return;
        };
        for voice in &mut self.voices {
            let ringing = &mut voice.current;
            if !ringing.amplitude.is_active() {
                continue;
            }
            if let Some(t30) = pad.absorbs(key, velocity, ringing) {
                ringing.dampen(t30, self.rate);
            }
        }
        let Some(assignment) = self.allocator.note_on(key, velocity) else {
            return;
        };
        let Some(voice) = self.voices.get_mut(assignment.index) else {
            return;
        };
        self.strike = self.strike.wrapping_add(1);
        let seed = hit_seed(self.strike, key);
        let count = &mut self.hits[pad as usize];
        *count = count.wrapping_add(1);
        let blow = Blow {
            rate: self.rate,
            velocity,
            // A harder blow flattens the mallet, the fingertip or the stone for less time.
            hardness: (self.params.at(P_HARDNESS) + VELOCITY_HARDNESS * (velocity - 0.75))
                .clamp(0.0, 1.0),
            hand: if *count % 2 == 1 { 1.0 } else { -1.0 },
            touch,
            water_chirp: self.params.at(P_WATER_CHIRP),
            foliage_decay: self.params.at(P_FOLIAGE_DECAY),
            glass_tone: self.params.at(P_GLASS_TONE),
            tune: (self.params.at(P_TUNE) / 12.0).exp2(),
            decay: self.params.at(P_DECAY),
        };
        std::mem::swap(&mut voice.current, &mut voice.retiring);
        voice.retiring.amplitude.kill();
        voice.current = Strike::struck(pad, key, tone, &blow, seed);
    }

    fn publish_motion(&mut self) {
        let mut frame = MotionFrame {
            geometry: MotionGeometry::Shell,
            expression: 1.0,
            ..Default::default()
        };
        let sounding = |index: usize| {
            self.voices
                .get(index)
                .is_some_and(|voice| voice.current.amplitude.is_active())
        };
        frame.active = (0..self.voices.len())
            .filter(|index| sounding(*index))
            .count();
        let selected = recent_voices(&self.allocator, sounding);
        for (observed, index) in frame.voices.iter_mut().zip(selected) {
            let Some(voice) = index.and_then(|index| self.voices.get(index)) else {
                break;
            };
            voice.current.observe(&self.shapes, observed);
        }
        self.observer.publish(&frame);
    }
}

/// The level at which the kit's reference beat reads the pack's reference loudness.
const DEFAULT_LEVEL: f32 = -5.0;

impl Parameterized for BotanicalKit {
    fn parameters(&self) -> &[ParamDescriptor] {
        self.params.descriptors()
    }

    fn param(&self, id: ParamId) -> f32 {
        self.params.get(id)
    }

    fn set_param(&mut self, id: ParamId, value: f32) {
        if self.params.set(id, value) {
            self.gain = db_to_gain(self.params.at(P_LEVEL));
        }
    }
}

impl SegmentRenderer for BotanicalKit {
    fn handle_event(&mut self, event: &NoteEvent) {
        match *event {
            NoteEvent::NoteOn { key, velocity, .. } => self.note_on(key, velocity),
            NoteEvent::NoteOff { key, .. } => {
                self.allocator.note_off(key);
            }
            NoteEvent::AllNotesOff { .. } => {
                self.allocator.release_all();
            }
            NoteEvent::AllSoundOff { .. } => {
                self.allocator.release_all();
                self.air.silence();
                for voice in &mut self.voices {
                    voice.current.amplitude.kill();
                    voice.retiring.amplitude.kill();
                }
            }
            NoteEvent::Controller {
                number: TOUCH_CONTROLLER,
                value,
                ..
            } => self.touch = Some(value),
            NoteEvent::PitchBend { .. } | NoteEvent::Controller { .. } => {}
        }
    }

    fn render_segment(&mut self, out: &mut AudioBuffer, start: usize, end: usize) {
        let channels = out.channel_count();
        if channels == 0 || end > out.frame_count() {
            return;
        }
        let air = self.params.at(P_INTIMATE_AIR);
        let width = self.params.at(P_WIDTH);
        let mut from = start;
        while from < end {
            let frames = (end - from).min(CHUNK);
            // The kit from in front, and what of it is heard more on the right: each hit's
            // place and each mode's lean.
            let mut mid = [0.0_f32; CHUNK];
            let mut side = [0.0_f32; CHUNK];
            for (index, voice) in self.voices.iter_mut().enumerate() {
                if !voice.current.amplitude.is_active() && !voice.retiring.amplitude.is_active() {
                    continue;
                }
                for frame in 0..frames {
                    let (front, right) = voice.current.next();
                    let (old_front, old_right) = voice.retiring.next();
                    mid[frame] += front + old_front;
                    side[frame] += right
                        + front * voice.current.pan
                        + old_right
                        + old_front * voice.retiring.pan;
                }
                self.allocator.set_level(
                    index,
                    voice.current.amplitude.level() * voice.current.velocity * voice.current.fade,
                );
                if voice.current.amplitude.is_finished() && voice.retiring.amplitude.is_finished() {
                    self.allocator.retire(index);
                }
            }
            let out_channels = out.channels_mut();
            for frame in 0..frames {
                let (wet_mid, wet_side) = self.air.process(mid[frame]);
                // Width scales everything that differs between the ears, so none of it is left
                // at zero and the downmix is the same kit at any width.
                let front = (mid[frame] + air * wet_mid) * self.gain;
                let right = (side[frame] + air * wet_side) * width * self.gain;
                let at = from + frame;
                if channels == 1 {
                    out_channels[0][at] = front;
                } else {
                    out_channels[0][at] = front - right;
                    out_channels[1][at] = front + right;
                    for extra in &mut out_channels[2..] {
                        extra[at] = front;
                    }
                }
            }
            from += frames;
        }
    }
}

impl Instrument for BotanicalKit {
    fn descriptor(&self) -> PluginDescriptor {
        PluginDescriptor::instrument(
            Self::ID,
            "Physical Botanical Kit",
            "Water drops, logs, bamboo, twigs, seeds, leaves, pebbles and glass from their mechanics",
            PluginCategory::Drum,
        )
    }

    fn prepare(&mut self, ctx: &PrepareContext) {
        let rate = crate::sample_rate_f32(ctx.sample_rate).clamp(8_000.0, 192_000.0);
        self.rate = rate;
        self.voices = (0..VOICE_COUNT)
            .map(|_| Voice {
                current: Strike::silent(rate),
                retiring: Strike::silent(rate),
            })
            .collect();
        self.allocator.prepare(VOICE_COUNT);
        self.air.prepare(rate);
        self.shapes = mode_shapes();
        self.strike = 0;
        self.hits = [0; PAD_COUNT];
        self.touch = None;
        self.observer.reset(MotionGeometry::Shell);
    }

    fn reset(&mut self) {
        for voice in &mut self.voices {
            voice.current.amplitude.silence();
            voice.retiring.amplitude.silence();
        }
        self.allocator.clear();
        self.air.clear();
        self.strike = 0;
        self.hits = [0; PAD_COUNT];
        self.touch = None;
        self.observer.reset(MotionGeometry::Shell);
    }

    fn process(&mut self, events: &[NoteEvent], out: &mut AudioBuffer, ctx: &ProcessContext) {
        let frames = ctx.block_frames.min(out.frame_count());
        render_segments(self, events, out, frames);
        if self.observer.due(frames, self.rate) {
            self.publish_motion();
        }
    }

    fn active_voices(&self) -> usize {
        self.allocator.active_count()
    }

    fn motion_monitor(&self) -> Option<std::sync::Arc<auris_core::motion::MotionMonitor>> {
        Some(self.observer.monitor())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::{Rig, band_amplitude, max_step, peak, rms, zero_crossing_hz};

    const RATE: f64 = 48_000.0;
    /// The level the absolute amplitudes below were measured at, whatever the default becomes.
    const MEASURED_LEVEL: f32 = -6.0;
    /// Every key that plays a pad.
    /// The first and the last key that play a pad; every key between them plays one.
    const FIRST_KEY: u8 = 35;
    const LAST_KEY: u8 = 84;
    const KEYS: std::ops::RangeInclusive<u8> = FIRST_KEY..=LAST_KEY;
    const WATER_KEYS: [u8; 12] = [41, 43, 45, 47, 48, 50, 71, 72, 76, 77, 78, 79];
    const CONTROLS: [&str; 9] = [
        "hardness",
        "water_chirp",
        "foliage_decay",
        "glass_tone",
        "tune",
        "decay",
        "intimate_air",
        "width",
        "level",
    ];

    fn hit(frame: u32, key: u8) -> NoteEvent {
        NoteEvent::note_on(frame, key, 1.0)
    }

    fn rig(block: usize) -> Rig {
        let mut rig = Rig::new(Box::new(BotanicalKit::new()), RATE, block, 2);
        rig.set_param("level", MEASURED_LEVEL);
        rig
    }

    fn rig_with(pairs: &[(&str, f32)]) -> Rig {
        let mut rig = rig(256);
        for &(key, value) in pairs {
            rig.set_param(key, value);
        }
        rig
    }

    /// One second of one hit, as the downmix.
    fn sound(key: u8) -> Vec<f32> {
        rig(512).render(48_000, &[hit(0, key)])
    }

    /// One second of one hit with nothing but the pad itself: no room around it.
    fn dry(key: u8, pairs: &[(&str, f32)]) -> Vec<f32> {
        let mut rig = rig_with(pairs);
        rig.set_param("intimate_air", 0.0);
        rig.render(48_000, &[hit(0, key)])
    }

    fn ms(milliseconds: f64) -> usize {
        (RATE * milliseconds / 1_000.0) as usize
    }

    fn band(audio: &[f32], hz: f64) -> f64 {
        band_amplitude(audio, RATE, hz)
    }

    /// The strongest whole hertz in `range`.
    fn strongest(audio: &[f32], range: std::ops::Range<u32>) -> u32 {
        range
            .max_by(|a, b| band(audio, f64::from(*a)).total_cmp(&band(audio, f64::from(*b))))
            .unwrap()
    }

    /// Milliseconds until the hit has fallen 30 dB below its loudest for good.
    fn length_ms(audio: &[f32]) -> f64 {
        let floor = peak(audio) * 10.0_f32.powf(-1.5);
        let last = audio.iter().rposition(|s| s.abs() > floor).unwrap_or(0);
        last as f64 * 1_000.0 / RATE
    }

    /// Where a sound sits, from -1 hard left to 1 hard right: how much of its mid is in its side.
    fn placement(left: &[f32], right: &[f32]) -> f64 {
        let (mut along, mut power) = (0.0_f64, 0.0_f64);
        for (l, r) in left.iter().zip(right) {
            let (mid, side) = (f64::from(l + r), f64::from(r - l));
            along += mid * side;
            power += mid * mid;
        }
        along / power.max(1.0e-30)
    }

    /// A first blow at `velocity` under the default controls, as the kit itself makes it.
    fn blow(velocity: f32) -> Blow {
        Blow {
            rate: RATE as f32,
            velocity,
            hardness: (HARDNESS_REFERENCE + VELOCITY_HARDNESS * (velocity - 0.75)).clamp(0.0, 1.0),
            hand: 1.0,
            touch: None,
            water_chirp: 0.55,
            foliage_decay: 1.0,
            glass_tone: GLASS_REFERENCE,
            tune: 1.0,
            decay: 1.0,
        }
    }

    fn struck_as(key: u8, blow: &Blow, seed: u32) -> Strike {
        let (pad, tone) = Pad::at_key(key).unwrap();
        Strike::struck(pad, key, tone, blow, seed)
    }

    /// The hit a freshly reset kit makes of `key` at full velocity: what [`sound`] renders.
    fn struck(key: u8) -> Strike {
        struck_as(key, &blow(1.0), hit_seed(1, key))
    }

    /// Whether the next sample lands a scheduled impulse that moves the rotors: the hit against
    /// itself with that impulse taken away.
    fn next_rings(strike: &mut Strike) -> bool {
        let mut without = strike.clone();
        without.pulse_count = without.pulse_next;
        let fired = strike.pulse_next;
        strike.next();
        without.next();
        strike.pulse_next > fired
            && (0..strike.count).any(|slot| (strike.re[slot] - without.re[slot]).abs() > 1e-4)
    }

    /// The strongest single whole hertz in `range`: for a tone, where a band would be too wide.
    fn sharpest(audio: &[f32], range: std::ops::Range<u32>) -> u32 {
        use crate::test_support::goertzel;
        range
            .max_by(|a, b| {
                goertzel(audio, RATE, f64::from(*a)).total_cmp(&goertzel(
                    audio,
                    RATE,
                    f64::from(*b),
                ))
            })
            .unwrap()
    }

    /// The frequency a rotor turns at, at the rate it was built for.
    fn rotor_hz_at(strike: &Strike, slot: usize, rate: f32) -> f32 {
        strike.sin[slot].atan2(strike.cos[slot]) * rate / TAU
    }

    fn rotor_hz(strike: &Strike, slot: usize) -> f32 {
        rotor_hz_at(strike, slot, RATE as f32)
    }

    /// What all of a hit's rotors hold between them.
    fn rotor_energy(strike: &Strike) -> f32 {
        (0..strike.count)
            .map(|slot| strike.re[slot].powi(2) + strike.im[slot].powi(2))
            .sum()
    }

    /// The frequency a bubble is turning at right now.
    fn bubble_hz(bubble: &Bubble) -> f32 {
        bubble.turn() * RATE as f32 / TAU
    }

    #[test]
    fn the_kit_describes_itself_and_its_controls() {
        let kit = BotanicalKit::new();
        let descriptor = kit.descriptor();
        assert_eq!(descriptor.id, "auris.synth.botanical_kit");
        assert_eq!(descriptor.name, "Physical Botanical Kit");
        assert_eq!(descriptor.category, PluginCategory::Drum);
        let expected: [(&str, &str, f32, f32, f32); 9] = [
            ("hardness", "Hardness", 0.0, 1.0, 0.55),
            ("water_chirp", "Water Chirp", 0.0, 1.0, 0.55),
            ("foliage_decay", "Foliage Decay", 0.25, 2.0, 1.0),
            ("glass_tone", "Glass Tone", 0.0, 1.0, 0.60),
            ("tune", "Tune", -6.0, 6.0, 0.0),
            ("decay", "Resonance Decay", 0.25, 2.0, 1.0),
            ("intimate_air", "Close Air", 0.0, 1.0, 0.20),
            ("width", "Stereo Width", 0.0, 1.0, 0.85),
            ("level", "Level", -60.0, 6.0, DEFAULT_LEVEL),
        ];
        assert_eq!(kit.parameters().len(), expected.len());
        for (index, (descriptor, (key, name, min, max, default))) in
            kit.parameters().iter().zip(expected).enumerate()
        {
            assert_eq!(descriptor.id.index(), index, "id of `{key}`");
            assert_eq!(descriptor.key, key);
            assert_eq!(descriptor.name, name);
            assert_eq!((descriptor.min, descriptor.max), (min, max), "{key}");
            assert_eq!(descriptor.default, default, "{key}");
            assert_eq!(kit.param(descriptor.id), default, "{key}");
        }
        let keys: Vec<String> = kit.parameters().iter().map(|p| p.key.to_string()).collect();
        assert_eq!(CONTROLS.map(|key| key.to_string()).to_vec(), keys);
    }

    #[test]
    fn the_authored_map_plays_a_botanical_groove() {
        use auris_core::DrumRole;
        let map = crate::authored_drum_map(BotanicalKit::ID).unwrap();
        let expected = [
            (DrumRole::Kick, 36, Pad::LogThud),
            (DrumRole::Snare, 38, Pad::FingerSnap),
            (DrumRole::ClosedHat, 42, Pad::SeedPod),
            (DrumRole::OpenHat, 46, Pad::LeavesRustle),
            (DrumRole::Crash, 49, Pad::GlassChimes),
            (DrumRole::Tom, 47, Pad::WaterDropLow),
        ];
        for (role, key, pad) in expected {
            assert_eq!(map.voices[&role], key, "{role:?}");
            assert_eq!(Pad::at_key(key).unwrap().0, pad, "{role:?}");
        }
        assert!(crate::is_drum_kit(BotanicalKit::ID));
        // The level reference plays its beat from those keys, not General MIDI's by default.
        let beat = crate::level_reference::beat(BotanicalKit::ID);
        let mut played: Vec<u8> = beat
            .iter()
            .filter_map(|event| match event {
                NoteEvent::NoteOn { key, .. } => Some(*key),
                _ => None,
            })
            .collect();
        played.sort_unstable();
        played.dedup();
        assert_eq!(played, [36, 38, 42]);
    }

    #[test]
    fn the_reference_beat_sits_at_the_reference_loudness() {
        use crate::level_reference::{REFERENCE_LUFS, beat, render};
        use auris_dsp::loudness::integrated_lufs;
        let mut kit = BotanicalKit::new();
        let rendered = render(&mut kit, &beat(BotanicalKit::ID));
        let lufs = integrated_lufs(&rendered).unwrap();
        let peak_db = 20.0
            * (0..2)
                .map(|channel| peak(rendered.channel(channel)))
                .fold(0.0_f32, f32::max)
                .log10();
        assert!(
            (lufs - REFERENCE_LUFS).abs() < 0.25,
            "{lufs} LUFS, peak {peak_db} dBFS"
        );
        assert!(peak_db < -2.0, "{lufs} LUFS, peak {peak_db} dBFS");
    }

    #[test]
    fn every_mapped_key_has_an_audible_attack_and_a_finite_one_shot_tail() {
        // The glass rods ring longest: the lowest takes 1.5 s to fall 30 dB, and the hit ends
        // when that is 80 dB down.
        let frames = 8 * 48_000;
        for key in KEYS {
            let mut rig = rig(512);
            let audio = rig.render(frames, &[hit(0, key)]);
            // A rainstick takes most of a second to get going; everything else is there at once.
            let attack = peak(&audio[..72_000]);
            assert!(attack > 0.05, "key {key} is too quiet: {attack}");
            assert!(attack < 1.0, "key {key} is too loud: {attack}");
            assert!(audio.iter().all(|sample| sample.is_finite()), "key {key}");
            // A one-shot: louder in its first two seconds than in its last half.
            assert!(
                rms(&audio[..96_000]) > rms(&audio[frames - 24_000..]) * 1_000.0,
                "key {key} does not decay"
            );
            assert!(
                peak(&audio[frames - 48_000..]) < 1e-7,
                "key {key} did not end"
            );
            assert_eq!(
                rig.instrument.active_voices(),
                0,
                "key {key} kept its voice"
            );
        }
    }

    #[test]
    fn eighteen_pads_fill_the_map_and_the_keys_outside_it_are_silent() {
        let mut pads: Vec<Pad> = Vec::new();
        for key in 0..=127_u8 {
            match Pad::at_key(key) {
                Some((pad, tone)) => {
                    assert!(KEYS.contains(&key), "key {key} plays outside the map");
                    assert!(tone.is_finite() && tone > 20.0, "key {key}: {tone}");
                    assert!((pad as usize) < PAD_COUNT);
                    if !pads.contains(&pad) {
                        pads.push(pad);
                    }
                }
                None => assert!(!KEYS.contains(&key), "key {key} has no pad"),
            }
        }
        assert_eq!(pads.len(), PAD_COUNT);
        assert_eq!(PAD_COUNT, 18);
        for key in [0, 12, 34, 85, 96, 127] {
            let mut rig = rig(512);
            let audio = rig.render(4_800, &[hit(0, key)]);
            assert_eq!(peak(&audio), 0.0, "key {key}");
            assert_eq!(rig.instrument.active_voices(), 0, "key {key}");
        }
        // Zero velocity is a note-off in all but name.
        let mut rig = rig(512);
        let audio = rig.render(512, &[NoteEvent::note_on(0, 36, 0.0)]);
        assert_eq!(peak(&audio), 0.0);
        assert_eq!(rig.instrument.active_voices(), 0);
        // The water is tuned upwards like a row of toms.
        let tone = |key| Pad::at_key(key).unwrap().1;
        for pair in [41, 43, 45, 47, 48, 50].windows(2) {
            assert!(tone(pair[0]) < tone(pair[1]), "{pair:?}");
        }
    }

    #[test]
    fn a_water_drop_is_a_bubble_whose_pitch_rises() {
        // The cavity alone, as the hit holds it: f(t) = f0 * (1 + sweep * (1 - exp(-t / tau))).
        let mut drop = struck(47);
        let first = drop.bubble[0];
        let f0 = first.step * RATE as f32 / TAU;
        assert!((f0 - 660.0).abs() < 0.5, "{f0}");
        let sweep = WATER_SWEEP * 0.55;
        let damping = minnaert_damping(660.0) / (0.55 + 0.82 * 0.55);
        let tau = SWEEP_TIME / damping;
        let mut previous = bubble_hz(&first);
        for sample in 1..=1_920_u32 {
            drop.next();
            let now = bubble_hz(&drop.bubble[0]);
            assert!(now >= previous, "the pitch fell at sample {sample}");
            previous = now;
            let t = sample as f32 / RATE as f32;
            let expected = f0 * (1.0 + sweep * (1.0 - (-t / tau).exp()));
            assert!(
                (now - expected).abs() < 0.5,
                "sample {sample}: {now} against {expected}"
            );
        }
        // Forty milliseconds in it has risen most of the way, and never past where it settles.
        assert!(previous > f0 * (1.0 + 0.8 * sweep), "{previous}");
        assert!(previous < f0 * (1.0 + sweep), "{previous}");

        // And as it is heard: later cycles are shorter than earlier ones. The ripples that follow
        // the cavity arrive after these windows.
        for (key, early, late) in [
            (45_u8, (1.0, 7.0), (9.0, 15.5)),
            (47, (1.0, 7.0), (9.0, 15.5)),
            (48, (0.5, 5.0), (7.0, 12.5)),
            (50, (0.5, 5.0), (7.0, 12.5)),
        ] {
            let audio = dry(key, &[("hardness", 0.0)]);
            let tone = f64::from(Pad::at_key(key).unwrap().1);
            let early = zero_crossing_hz(&audio[ms(early.0)..ms(early.1)], RATE);
            let late = zero_crossing_hz(&audio[ms(late.0)..ms(late.1)], RATE);
            assert!(late > early * 1.05, "key {key}: {early} Hz then {late} Hz");
            assert!(
                early > tone && late < tone * 1.5,
                "key {key}: {early} {late}"
            );
        }
        // Every key that plays water does it.
        for key in WATER_KEYS {
            let mut drop = struck(key);
            let starts = bubble_hz(&drop.bubble[0]);
            for _ in 0..960 {
                drop.next();
            }
            assert!(
                bubble_hz(&drop.bubble[0]) > starts * 1.2,
                "key {key}: {starts} to {}",
                bubble_hz(&drop.bubble[0])
            );
        }
    }

    #[test]
    fn a_drop_slaps_the_surface_and_leaves_ripples_behind_it() {
        // Smaller cavities close after the first one: higher, quieter, and a while later.
        for seed in 1..60_u32 {
            let drop = struck_as(47, &blow(1.0), seed.wrapping_mul(0x9e37_79b9));
            assert_eq!(drop.bubbles, 3);
            let main = drop.bubble[0];
            assert_eq!(main.at, 0);
            let mut previous = 0;
            for ripple in &drop.bubble[1..] {
                assert!(ripple.at as f64 >= RATE * 0.016, "{}", ripple.at);
                assert!(ripple.at as f64 <= RATE * 0.072);
                assert!(ripple.at > previous);
                previous = ripple.at;
                assert!(ripple.step > main.step * 1.59 && ripple.step < main.step * 2.31);
                assert!(ripple.level < 0.33 && ripple.level > 0.19);
                // A smaller bubble is a shorter one.
                assert!(ripple.loss < main.loss);
            }
            let pop = struck_as(76, &blow(1.0), seed.wrapping_mul(0x9e37_79b9));
            assert_eq!(pop.bubbles, 2);
        }
        // The cavity is a pure tone: far more of it at the bubble's pitch than anywhere else.
        let low = dry(47, &[("hardness", 0.0)]);
        let window = &low[..ms(15.0)];
        assert!(band(window, 760.0) > band(window, 250.0) * 8.0);
        assert!(band(window, 760.0) > band(window, 3_000.0) * 15.0);
        // The slap of the surface is the hardness's, and all that hardness changes: a tiny
        // burst of noise around 2.6 kHz, gone in a few milliseconds.
        let soft = dry(47, &[("hardness", 0.0)]);
        let hard = dry(47, &[("hardness", 1.0)]);
        let splash: Vec<f32> = hard.iter().zip(&soft).map(|(a, b)| a - b).collect();
        let slap = rms(&splash[..ms(3.0)]);
        assert!(slap > rms(&soft[..ms(3.0)]) * 0.02, "{slap}");
        assert!(slap < rms(&soft[..ms(3.0)]) * 0.5, "{slap}");
        assert!(rms(&splash[ms(8.0)..]) < slap * 1e-3);
        assert!(band(&splash[..ms(4.0)], 2_600.0) > band(&splash[..ms(4.0)], 600.0) * 2.0);
        // A bubble bursting is over in a fraction of the time a drop rings.
        assert!(
            length_ms(&dry(76, &[])) < 30.0,
            "{}",
            length_ms(&dry(76, &[]))
        );
        assert!(
            length_ms(&dry(45, &[])) > 60.0,
            "{}",
            length_ms(&dry(45, &[]))
        );
        // Larger cavities ring longer: Minnaert's damping grows faster than the pitch does.
        assert!(minnaert_damping(1_050.0) / 1_050.0 > minnaert_damping(560.0) / 560.0);
        assert!(length_ms(&dry(45, &[])) > length_ms(&dry(50, &[])) * 1.3);
    }

    #[test]
    fn water_chirp_sets_how_far_the_pitch_rises_and_how_long_the_cavity_rings() {
        let pitches = |chirp: f32| {
            let audio = dry(50, &[("water_chirp", chirp), ("hardness", 0.0)]);
            (
                zero_crossing_hz(&audio[ms(0.5)..ms(5.0)], RATE),
                zero_crossing_hz(&audio[ms(7.0)..ms(12.5)], RATE),
            )
        };
        // With none, a plain damped sinusoid at the Minnaert pitch.
        let (early, late) = pitches(0.0);
        assert!((early - 1_050.0).abs() < 8.0, "{early}");
        assert!((late - 1_050.0).abs() < 8.0, "{late}");
        let rise = |chirp: f32| {
            let (early, late) = pitches(chirp);
            late / early
        };
        assert!(rise(0.55) > 1.05, "{}", rise(0.55));
        assert!(
            rise(1.0) > rise(0.55) + 0.03,
            "{} {}",
            rise(0.55),
            rise(1.0)
        );
        // A cleaner cavity keeps its ring.
        let ring = |chirp: f32| {
            let mut bell = struck_as(
                50,
                &Blow {
                    water_chirp: chirp,
                    ..blow(1.0)
                },
                7,
            );
            for _ in 0..ms(20.0) {
                bell.next();
            }
            bell.bubble[0].level
        };
        assert!(ring(1.0) > ring(0.55) * 1.5, "{} {}", ring(0.55), ring(1.0));
        assert!(ring(0.55) > ring(0.0) * 1.5, "{} {}", ring(0.0), ring(0.55));
    }

    #[test]
    fn no_resonance_is_asked_to_turn_faster_than_the_rate_can_carry() {
        for rate in [
            8_000.0_f32,
            11_025.0,
            22_050.0,
            44_100.0,
            48_000.0,
            96_000.0,
            192_000.0,
        ] {
            let pushed = Blow {
                rate,
                water_chirp: 1.0,
                glass_tone: 1.0,
                tune: 2.0_f32.powf(0.5),
                hardness: 1.0,
                ..blow(1.0)
            };
            for key in KEYS {
                let mut hit = struck_as(key, &pushed, 99);
                for slot in 0..hit.count {
                    let hz = rotor_hz_at(&hit, slot, rate);
                    assert!(
                        hit.gain[slot] == 0.0 || (hz > 0.0 && hz < rate * NYQUIST_GUARD),
                        "key {key} at {rate} Hz: a mode at {hz} Hz"
                    );
                }
                for _ in 0..2_000 {
                    let (front, right) = hit.next();
                    assert!(front.is_finite() && right.is_finite());
                    for bubble in &hit.bubble[..hit.bubbles] {
                        let hz = bubble.turn() * rate / TAU;
                        assert!(
                            hz <= rate * BUBBLE_GUARD * 1.000_01 && hz < rate * 0.42,
                            "key {key} at {rate} Hz: a bubble at {hz} Hz"
                        );
                    }
                }
            }
        }
        // At a rate that can carry it, the tuning is the tuning.
        let tuned = struck_as(
            47,
            &Blow {
                tune: 2.0_f32.powf(0.5),
                ..blow(1.0)
            },
            3,
        );
        assert!((bubble_hz(&tuned.bubble[0]) / 660.0 - 2.0_f32.sqrt()).abs() < 1e-3);
    }

    #[test]
    fn a_seed_pod_chokes_the_leaves_without_a_click() {
        let after = |audio: &[f32]| rms(&audio[ms(120.0)..ms(200.0)]);
        let open = rig(512).render(24_000, &[hit(0, 46)]);
        assert!(after(&open) > 0.002, "{}", after(&open));
        for pod in [42, 44] {
            let choked = rig(512).render(24_000, &[hit(0, 46), hit(2_400, pod)]);
            // By 70 ms after the hand closes, the pod's own tick is over too.
            assert!(
                after(&choked) < after(&open) * 0.02,
                "key {pod}: open {} choked {}",
                after(&open),
                after(&choked)
            );
        }
        // Nothing else stops them, and a pod stops nothing else.
        let snapped = rig(512).render(24_000, &[hit(0, 46), hit(2_400, 38)]);
        assert!(after(&snapped) > after(&open) * 0.9);
        let bell = rig(512).render(24_000, &[hit(0, 55)]);
        let bell_and_pod = rig(512).render(24_000, &[hit(0, 55), hit(2_400, 42)]);
        assert!(after(&bell_and_pod) > after(&bell) * 0.9);

        // The rustle shrinks as an exponential: no sample steps further than it already did.
        let mut leaves = struck(46);
        let mut before = Vec::new();
        for _ in 0..4_800 {
            before.push(leaves.next().0);
        }
        leaves.dampen(0.02, RATE as f32);
        let mut closing = vec![*before.last().unwrap()];
        for _ in 0..4_800 {
            closing.push(leaves.next().0);
        }
        assert!(rms(&before[2_400..]) > 0.01);
        assert!(
            max_step(&closing) <= max_step(&before) * 1.05,
            "{} then {}",
            max_step(&before),
            max_step(&closing)
        );
        // 30 dB every 20 ms: 60 ms on there is nothing left to hear, and the hit lets go.
        assert!(rms(&closing[2_880..]) < rms(&before[2_880..]) * 1e-3);
        assert!(!leaves.amplitude.is_active());
        // The loss is the same factor every sample, which is what cannot click.
        let mut choked = struck(46);
        for _ in 0..2_400 {
            choked.next();
        }
        choked.dampen(0.02, RATE as f32);
        let mut fade = choked.fade;
        for _ in 0..480 {
            choked.next();
            let ratio = choked.fade / fade;
            assert!(
                (ratio - t30_loss(0.02, RATE as f32)).abs() < 1e-6,
                "{ratio}"
            );
            fade = choked.fade;
        }
    }

    #[test]
    fn a_twig_snaps_as_a_cluster_of_uneven_fractures() {
        let mut counts = [0_u32; 8];
        for seed in 1..400_u32 {
            for (key, length) in [(37_u8, 1.0), (39, 1.0), (37, 0.25), (39, 2.0)] {
                let twig = struck_as(
                    key,
                    &Blow {
                        foliage_decay: length,
                        ..blow(1.0)
                    },
                    seed.wrapping_mul(0x9e37_79b9),
                );
                let count = twig.pulse_count;
                assert!((4..=7).contains(&count), "{count} fractures");
                counts[count] += 1;
                let times = &twig.pulse_at[..count];
                assert_eq!(times[0], 0);
                assert!(times.windows(2).all(|pair| pair[1] > pair[0]), "{times:?}");
                // Spread over three to fourteen milliseconds, whatever the foliage decay.
                let span = f64::from(times[count - 1]) / RATE;
                assert!((0.003 - 1e-4..=0.014 + 1e-4).contains(&span), "{span}");
                // Unevenly: the gaps grow as the last fibres hang on.
                let gaps: Vec<u32> = times.windows(2).map(|pair| pair[1] - pair[0]).collect();
                let (widest, narrowest) = (
                    *gaps.iter().max().unwrap() as f64,
                    *gaps.iter().min().unwrap() as f64,
                );
                assert!(widest > narrowest * 1.3, "{gaps:?}");
                // The break itself is the second fibre to go, and the loudest.
                let gains = &twig.pulse_gain[..count];
                assert!(gains.iter().all(|gain| *gain <= gains[1]), "{gains:?}");
                assert!(gains[2..].iter().all(|gain| *gain > 0.1), "{gains:?}");
            }
        }
        assert!(counts[4..].iter().all(|seen| *seen > 100), "{counts:?}");

        // Each fracture is shorter than a millisecond, and rings stiff splinters.
        for hardness in [0.0, 0.55, 1.0] {
            let seconds = Blow {
                hardness,
                ..blow(1.0)
            }
            .contact_seconds(0.00012);
            assert!(seconds < 0.001, "{seconds}");
        }
        for (key, lowest, highest) in [(37_u8, 1_900.0, 7_500.0), (39, 1_400.0, 5_600.0)] {
            let twig = struck(key);
            assert_eq!(twig.count, 6);
            for slot in 0..twig.count {
                let hz = rotor_hz(&twig, slot);
                assert!(
                    (lowest - 1.0..=highest).contains(&hz) && (1_399.0..=7_500.0).contains(&hz),
                    "key {key}: {hz}"
                );
            }
            assert!((rotor_hz(&twig, 0) - lowest).abs() < 1.0);
        }

        // Nothing rings before the first fibre goes, and every one after it strikes the
        // splinters again.
        let mut twig = struck(37);
        assert_eq!(rotor_energy(&twig), 0.0);
        let mut strikes = 0;
        for _ in 0..ms(20.0) {
            if next_rings(&mut twig) {
                strikes += 1;
            }
        }
        assert_eq!(strikes, twig.pulse_count);
        // As it is heard: several separate bursts inside the first hundredth of a second, not
        // one blow dying away.
        let audio = dry(37, &[]);
        let windows: Vec<f32> = audio[..ms(16.0)].chunks(12).map(rms).collect();
        let loudest = windows.iter().fold(0.0_f32, |a, b| a.max(*b));
        let bursts = (1..windows.len() - 1)
            .filter(|&at| {
                windows[at] > loudest * 0.12
                    && windows[at] > windows[at - 1] * 1.15
                    && windows[at] >= windows[at + 1]
            })
            .count();
        assert!(bursts >= 3, "{bursts} bursts in {windows:?}");
        // And over before a tenth of a second is.
        assert!(length_ms(&audio) < 40.0, "{}", length_ms(&audio));
        assert!(rms(&audio[ms(100.0)..ms(150.0)]) < rms(&audio[..ms(15.0)]) * 1e-3);
    }

    #[test]
    fn a_branch_cracks_deeper_than_a_twig_and_crackles_afterwards() {
        for seed in 1..100_u32 {
            let branch = struck_as(58, &blow(1.0), seed.wrapping_mul(0x9e37_79b9));
            assert_eq!(branch.pulse_count, 7);
            let times: Vec<f64> = branch.pulse_at[..7]
                .iter()
                .map(|at| f64::from(*at) / RATE)
                .collect();
            // Fibres, the break and one more inside a hundredth of a second...
            assert!(times[1] > 0.002 && times[1] < 0.0041, "{times:?}");
            assert!(
                times[2] > times[1] + 0.0039 && times[2] < 0.012,
                "{times:?}"
            );
            // ...then four crackles on their own time, each weaker than the break.
            assert!(times[3] > 0.029 && times[6] < 0.14, "{times:?}");
            assert!(times.windows(2).all(|pair| pair[1] > pair[0]), "{times:?}");
            assert!(branch.pulse_gain[3..7].iter().all(|gain| *gain < 0.35));
            // Only the break itself moves the bark.
            assert_eq!(branch.pulse_from[1], 0);
            assert!(branch.pulse_from[3..7].iter().all(|from| *from == 3));
        }
        let branch = struck(58);
        for (slot, expected) in [320.0, 608.0, 976.0].into_iter().enumerate() {
            assert!((rotor_hz(&branch, slot) - expected).abs() < 1.0);
        }
        let (twig, branch, big) = (dry(37, &[]), dry(58, &[]), dry(52, &[]));
        let depth =
            |audio: &[f32]| band(&audio[..ms(60.0)], 320.0) / band(&audio[..ms(60.0)], 3_000.0);
        assert!(
            depth(&branch) > depth(&twig) * 10.0,
            "twig {} branch {}",
            depth(&twig),
            depth(&branch)
        );
        assert!(strongest(&big[..ms(80.0)], 150..450) < strongest(&branch[..ms(80.0)], 150..450));
        // The twig is long over while the branch is still tearing.
        let late = |audio: &[f32]| rms(&audio[ms(40.0)..ms(120.0)]) / rms(&audio[..ms(20.0)]);
        assert!(late(&branch) > 0.03, "{}", late(&branch));
        assert!(late(&twig) < 0.003, "{}", late(&twig));
    }

    #[test]
    fn the_log_thud_is_a_low_anchor_that_gives_under_the_blow() {
        for (key, tone) in [(35_u8, 52.0_f32), (36, 60.0)] {
            let log = struck(key);
            // The wall's three modes and the air in the hollow, all between 52 and 115 Hz.
            for slot in 0..4 {
                let hz = rotor_hz(&log, slot);
                assert!((52.0 - 0.1..=115.0).contains(&hz), "key {key}: {hz}");
            }
            for (slot, ratio) in LOG_RATIOS.into_iter().enumerate() {
                assert!((rotor_hz(&log, slot) / tone - ratio).abs() < 0.01);
                // The wall stiffens under the mallet...
                assert!(log.bend[slot] > 0.0);
            }
            // ...and the air does not, and takes a moment to answer.
            assert!((rotor_hz(&log, 3) / tone - 1.22).abs() < 0.01);
            assert_eq!(log.bend[3], 0.0);
            assert!(log.prompt[3] < 0.0);
            assert!(log.bends);
        }
        // A subtle fall: six percent at the hardest blow, gone in a few hundredths of a second.
        let mut hard = struck(36);
        assert!((hard.glide - 0.06).abs() < 1e-6);
        let soft = struck_as(36, &blow(0.4), 5);
        assert!(soft.glide < hard.glide * 0.2);
        let fundamental = |strike: &Strike| {
            let extra = strike.bend[0] * strike.glide;
            (
                rotor_hz(strike, 0) + extra * RATE as f32 / TAU,
                strike.glide,
            )
        };
        let (starts, _) = fundamental(&hard);
        for _ in 0..ms(120.0) {
            hard.next();
        }
        let (settles, glide) = fundamental(&hard);
        assert!(
            (starts / settles - 1.06).abs() < 0.005,
            "{starts} to {settles}"
        );
        assert!(
            (settles - 60.0).abs() < 0.3 && glide < 0.003,
            "{settles} {glide}"
        );

        // As it is heard: nearly all of it under 130 Hz, and still there a quarter second on.
        let audio = dry(36, &[]);
        let body = &audio[ms(30.0)..ms(330.0)];
        assert!(
            (52..=115).contains(&strongest(body, 30..400)),
            "{}",
            strongest(body, 30..400)
        );
        assert!(band(body, 62.0) > band(body, 1_000.0) * 100.0);
        assert!(band(body, 62.0) > band(body, 240.0) * 3.0);
        assert!(rms(&audio[ms(200.0)..ms(300.0)]) > rms(&audio[..ms(100.0)]) * 0.1);
        assert!(length_ms(&audio) > 250.0 && length_ms(&audio) < 700.0);
        // The bark's knock is what a small speaker hears of it.
        assert!(band(&audio[..ms(40.0)], 234.0) > band(&audio[ms(150.0)..ms(190.0)], 234.0) * 10.0);
        // The lower log is the lower key.
        let low = dry(35, &[]);
        assert!(
            strongest(&low[ms(30.0)..ms(330.0)], 30..200) < strongest(body, 30..200),
            "{} {}",
            strongest(&low[ms(30.0)..ms(330.0)], 30..200),
            strongest(body, 30..200)
        );
    }

    #[test]
    fn bamboo_rings_on_slit_cylinder_modes_over_the_air_in_the_tube() {
        let bamboo = struck(60);
        assert_eq!(bamboo.count, 4);
        for (slot, ratio) in BAMBOO_RATIOS.into_iter().enumerate() {
            let measured = rotor_hz(&bamboo, slot) / 860.0;
            assert!((measured - ratio).abs() < 0.005, "mode {slot}: {measured}");
        }
        assert_eq!(BAMBOO_RATIOS, [1.0, 2.52, 4.18]);
        assert!((rotor_hz(&bamboo, 3) - 540.0).abs() < 0.5);
        // A longer cane holds more air, and that sits lower.
        let longer = struck(61);
        assert!(rotor_hz(&longer, 3) < 500.0 && rotor_hz(&longer, 3) > 440.0);

        let audio = dry(60, &[]);
        let knock = &audio[..ms(80.0)];
        assert!(
            sharpest(knock, 400..700).abs_diff(540) < 12,
            "{}",
            sharpest(knock, 400..700)
        );
        assert!(
            sharpest(knock, 700..1_200).abs_diff(860) < 12,
            "{}",
            sharpest(knock, 700..1_200)
        );
        assert!(sharpest(knock, 1_800..2_600).abs_diff(2_167) < 25);
        assert!(band(knock, 860.0) > band(knock, 1_400.0) * 4.0);
        assert!(band(knock, 540.0) > band(knock, 300.0) * 4.0);
        // The air takes a moment to answer the wall, and is the lowest thing in the knock.
        assert!(bamboo.prompt[3] < 0.0 && bamboo.prompt[0] == 0.0);
        assert!(sharpest(knock, 200..2_600) >= 528);
        // Dry wood: over in a fifth of a second.
        assert!(
            length_ms(&audio) > 40.0 && length_ms(&audio) < 200.0,
            "{}",
            length_ms(&audio)
        );
        // The three canes are three sizes.
        let pitch = |key: u8| sharpest(&dry(key, &[])[..ms(80.0)], 520..1_000);
        assert!(
            pitch(64) < pitch(61) && pitch(61) < pitch(60),
            "{} {} {}",
            pitch(64),
            pitch(61),
            pitch(60)
        );
    }

    #[test]
    fn river_pebbles_meet_briefly_and_ring_only_as_long_as_stone_does() {
        for key in [62_u8, 63, 65, 66] {
            let pebble = struck(key);
            assert_eq!(pebble.count, 7);
            for slot in 0..pebble.count {
                let hz = rotor_hz(&pebble, slot);
                assert!((949.0..=3_800.0).contains(&hz), "key {key}: {hz}");
            }
            // No scheduled impulses: one contact, and both stones ring from it.
            assert_eq!(pebble.pulse_count, 0);
            assert!(rotor_energy(&pebble) > 0.5);
        }
        // About a quarter of a millisecond, shorter when the stones are thrown harder.
        let at = |hardness: f32| {
            Blow {
                hardness,
                ..blow(1.0)
            }
            .contact_seconds(0.00025)
        };
        assert!((at(HARDNESS_REFERENCE) - 0.00025).abs() < 1e-9);
        assert!(at(1.0) < 0.00017 && at(0.0) > 0.0004 && at(0.0) < 0.00046);
        let audio = dry(62, &[]);
        let tap = &audio[..ms(25.0)];
        // Two stones a minor third apart: the loudest of it lies at one of them.
        let loudest = sharpest(tap, 900..2_000);
        assert!(
            loudest.abs_diff(1_340) < 40 || loudest.abs_diff(1_595) < 40,
            "{loudest}"
        );
        assert!(band(tap, 1_340.0) > band(tap, 400.0) * 8.0);
        assert!(band(tap, 2_037.0) > band(tap, 6_500.0) * 3.0);
        // Heavily damped: thirty decibels down inside three hundredths of a second.
        assert!(length_ms(&audio) < 30.0, "{}", length_ms(&audio));
        assert!(rms(&audio[ms(60.0)..ms(100.0)]) < rms(&audio[..ms(10.0)]) * 1e-3);
        // The larger stone is the lower key.
        assert!(sharpest(&dry(63, &[])[..ms(25.0)], 800..1_250) < sharpest(tap, 1_150..1_500));
    }

    #[test]
    fn a_finger_snap_lands_a_moment_after_the_slip_and_the_palm_answers() {
        for seed in 1..200_u32 {
            for key in [38_u8, 40] {
                let snap = struck_as(key, &blow(1.0), seed.wrapping_mul(0x9e37_79b9));
                assert_eq!(snap.pulse_count, 1);
                let lands = f64::from(snap.pulse_at[0]) / RATE;
                assert!((0.001 - 3e-5..=0.002).contains(&lands), "{lands}");
                // Nothing rings until the finger lands.
                assert_eq!(rotor_energy(&snap), 0.0);
            }
        }
        for (key, cavity) in [(38_u8, 2_050_u32), (40, 2_350)] {
            let snap = struck(key);
            // Flesh between 250 and 700 Hz, and the hollow of the palm between 2.0 and 2.4 kHz.
            for slot in 0..3 {
                assert!((250.0..=700.0).contains(&rotor_hz(&snap, slot)));
            }
            let hollow = rotor_hz(&snap, 3);
            assert!((2_000.0..=2_400.0).contains(&hollow), "{hollow}");
            let audio = dry(key, &[]);
            let lands = snap.pulse_at[0] as usize;
            // Before it lands there is only skin sliding on skin.
            let slip = rms(&audio[..lands.saturating_sub(4)]);
            let crack = rms(&audio[lands + 8..lands + 8 + ms(3.0)]);
            assert!(
                slip > 0.0 && slip < crack * 0.1,
                "key {key}: {slip} then {crack}"
            );
            let heard = &audio[..ms(40.0)];
            assert!(
                strongest(heard, 1_500..3_200).abs_diff(cavity) < 40,
                "key {key}: {}",
                strongest(heard, 1_500..3_200)
            );
            assert!(band(heard, f64::from(cavity)) > band(heard, 1_200.0) * 3.0);
            assert!(band(heard, f64::from(cavity)) > band(heard, 7_000.0) * 5.0);
            // The thump is there under it, and is not the loudest thing.
            assert!(band(heard, 450.0) > band(heard, 1_100.0) * 1.3, "key {key}");
            assert!(band(heard, 450.0) < band(heard, f64::from(cavity)));
            assert!(length_ms(&audio) < 45.0, "{}", length_ms(&audio));
            assert!(rms(&audio[ms(120.0)..ms(160.0)]) < rms(heard) * 1e-3);
        }
    }

    #[test]
    fn a_seed_pod_is_a_short_dense_cloud_of_grains_in_a_gourd() {
        // The grains themselves: a cloud of separate collisions, each from the energy the tap
        // raised and that leaks away afterwards.
        let mut pod = struck(42);
        let (mut collisions, mut previous, mut peak_at, mut most) = (0, 0.0, 0, 0.0);
        for sample in 0..ms(40.0) {
            pod.next();
            if pod.grain > previous {
                collisions += 1;
            }
            previous = pod.grain;
            if pod.energy > most {
                most = pod.energy;
                peak_at = sample;
            }
        }
        assert!(collisions > 25, "{collisions} collisions");
        assert!((0.5..1.5).contains(&most), "{most}");
        assert!(peak_at > ms(1.5) && peak_at < ms(6.0), "{peak_at}");
        assert!(pod.energy < most * 1e-3);
        // Five thousand a second: denser than anything else that is shaken here.
        let rate = |key: u8| struck(key).collide * RATE as f32;
        assert!((rate(42) - 5_000.0).abs() < 1.0);
        assert!(rate(42) > rate(70) * 1.5 && rate(70) > rate(46) * 3.0 && rate(46) > rate(69));

        for (key, tone) in [(42_u8, 4_400.0), (44, 3_500.0)] {
            let audio = dry(key, &[]);
            let length = length_ms(&audio);
            assert!((15.0..=35.0).contains(&length), "key {key}: {length} ms");
            let tick = &audio[..ms(35.0)];
            assert!(
                band(tick, tone) > band(tick, 600.0) * 8.0,
                "key {key}: {} {}",
                band(tick, tone),
                band(tick, 600.0)
            );
            assert!(
                band(tick, tone * 1.85) > band(tick, 600.0) * 4.0,
                "key {key}: {} {}",
                band(tick, tone * 1.85),
                band(tick, 600.0)
            );
            assert!(rms(&audio[ms(80.0)..ms(120.0)]) < rms(tick) * 1e-3);
        }
        // The closed tap is the shorter and the crisper of the two.
        assert!(length_ms(&dry(42, &[])) < length_ms(&dry(44, &[])));
        // The shell under the fingertip is the one thing in it with a pitch.
        let pod = struck(42);
        assert_eq!(pod.count, 1);
        assert!((rotor_hz(&pod, 0) - 1_848.0).abs() < 1.0);
    }

    #[test]
    fn dry_leaves_rustle_for_a_fraction_of_a_second_in_brittle_crinkles() {
        for velocity in [0.4, 0.8, 1.0] {
            let mut rig = rig(256);
            rig.set_param("intimate_air", 0.0);
            let audio = rig.render(48_000, &[NoteEvent::note_on(0, 46, velocity)]);
            let length = length_ms(&audio);
            assert!(
                (120.0..=320.0).contains(&length),
                "velocity {velocity}: {length} ms"
            );
        }
        let leaves = struck(46);
        assert_eq!(leaves.count, 8);
        for slot in 0..leaves.count {
            let hz = rotor_hz(&leaves, slot);
            assert!((1_799.0..=11_001.0).contains(&hz), "{hz}");
            // A facet is at rest until another meets it.
            assert_eq!(leaves.re[slot], 0.0);
        }
        // Sparse enough to be heard one at a time, and each lands on a facet.
        let mut leaves = struck(46);
        let (mut collisions, mut previous, mut rang) = (0, 0.0, 0);
        let mut energy = rotor_energy(&leaves);
        for _ in 0..ms(250.0) {
            leaves.next();
            if leaves.grain > previous {
                collisions += 1;
                if rotor_energy(&leaves) > energy {
                    rang += 1;
                }
            }
            previous = leaves.grain;
            energy = rotor_energy(&leaves);
        }
        assert!((50..300).contains(&collisions), "{collisions} collisions");
        assert!(rang * 10 >= collisions * 8, "{rang} of {collisions}");

        let audio = dry(46, &[]);
        let rustle = &audio[..ms(250.0)];
        let floor = band(rustle, 600.0);
        for hz in [2_400.0, 5_200.0, 9_000.0] {
            let margin = 10.0;
            assert!(
                band(rustle, hz) > floor * margin,
                "{hz}: {} over {floor}",
                band(rustle, hz)
            );
        }
        // The hand takes a moment to close: louder a few hundredths in than at the start.
        assert!(rms(&audio[ms(25.0)..ms(60.0)]) > rms(&audio[..ms(4.0)]) * 2.0);
        // Crinkles, not a hiss: the level jumps from one millisecond to the next.
        let windows: Vec<f32> = audio[ms(20.0)..ms(120.0)].chunks(48).map(rms).collect();
        let mean = windows.iter().sum::<f32>() / windows.len() as f32;
        let jumps = windows
            .iter()
            .filter(|w| **w > mean * 1.6 || **w < mean * 0.5)
            .count();
        assert!(jumps * 4 > windows.len(), "{jumps} of {}", windows.len());
    }

    #[test]
    fn gravel_crunches_under_a_step_and_a_rainstick_trickles_for_seconds() {
        for (key, tone) in [(70_u8, 1_100.0), (82, 900.0)] {
            let audio = dry(key, &[]);
            let crunch = &audio[..ms(150.0)];
            for hz in [tone, tone * 2.4, tone * 4.9] {
                assert!((800.0..=6_500.0).contains(&hz));
                assert!(
                    band(crunch, hz) > band(crunch, 350.0) * 3.0,
                    "key {key}: {hz}: {} {}",
                    band(crunch, hz),
                    band(crunch, 350.0)
                );
                assert!(
                    band(crunch, hz) > band(crunch, 14_000.0) * 3.0,
                    "key {key}: {hz}: {} {}",
                    band(crunch, hz),
                    band(crunch, 14_000.0)
                );
            }
            assert!(
                length_ms(&audio) > 50.0 && length_ms(&audio) < 220.0,
                "key {key}"
            );
            // Dense: thousands of stones a second.
            assert!((struck(key).collide * RATE as f32 - 2_800.0).abs() < 1.0);
        }
        // The dragged sole lasts longer than the step.
        assert!(length_ms(&dry(82, &[])) > length_ms(&dry(70, &[])) * 1.2);

        // A rainstick: seeds for as long as the stick is turned, swelling and thinning out.
        let mut rig = rig(512);
        rig.set_param("intimate_air", 0.0);
        let rain = rig.render(4 * 48_000, &[hit(0, 69)]);
        let level = |from: f64, to: f64| rms(&rain[ms(from)..ms(to)]);
        assert!(level(0.0, 40.0) < level(300.0, 600.0) * 0.3);
        assert!(level(600.0, 750.0) > level(300.0, 600.0) * 0.3);
        assert!(level(1_600.0, 2_000.0) < level(300.0, 600.0) * 0.01);
        assert!(
            length_ms(&rain) > 700.0 && length_ms(&rain) < 1_300.0,
            "{}",
            length_ms(&rain)
        );
        let mut long = rig_with(&[("intimate_air", 0.0)]);
        let long = long.render(4 * 48_000, &[hit(0, 83)]);
        assert!(length_ms(&long) > length_ms(&rain) * 1.4);
        // Seeds on pins, in a bamboo tube that answers them.
        let stick = struck(69);
        assert_eq!((stick.count, stick.targets), (8, 8));
        for (slot, ratio) in BAMBOO_RATIOS.into_iter().enumerate() {
            assert!((rotor_hz(&stick, slot) / 540.0 - ratio).abs() < 0.005);
        }
        for slot in 3..8 {
            assert!((2_399.0..=7_001.0).contains(&rotor_hz(&stick, slot)));
        }
        let trickle = &rain[ms(200.0)..ms(700.0)];
        assert!(band(trickle, 540.0) > band(trickle, 250.0) * 3.0);
        assert!(band(trickle, 3_200.0) > band(trickle, 250.0) * 3.0);
        // Gentle: a few hundred seeds a second, where gravel is thousands.
        assert!((stick.collide * RATE as f32 - 320.0).abs() < 1.0);
    }

    #[test]
    fn a_glass_marble_clicks_and_then_bounces() {
        for (key, modes) in [(51_u8, 5), (53, 4), (59, 4)] {
            let marble = struck(key);
            assert_eq!(marble.count, modes, "key {key}");
            for slot in 0..marble.count {
                let hz = rotor_hz(&marble, slot);
                assert!((2_599.0..=9_401.0).contains(&hz), "key {key}: {hz}");
            }
            // At rest until the marbles meet, and they meet three times.
            assert_eq!(rotor_energy(&marble), 0.0);
            assert_eq!(marble.pulse_count, 3);
            assert_eq!(marble.pulse_gain[..3], [1.0, 0.3, 0.1]);
        }
        let marble = struck(51);
        assert!((rotor_hz(&marble, 0) - 2_600.0).abs() < 1.0);
        assert!((rotor_hz(&marble, 4) - 9_399.0).abs() < 2.0);
        // An elastic contact shorter than 0.18 ms however soft the throw.
        for hardness in [0.0, 0.25, 0.55, 1.0] {
            let seconds = Blow {
                hardness,
                ..blow(1.0)
            }
            .contact_seconds(0.0001);
            assert!(seconds < 0.000_18, "{hardness}: {seconds}");
        }
        // Each flight is shorter than the last in the same proportion.
        for seed in 1..100_u32 {
            let marble = struck_as(51, &blow(1.0), seed.wrapping_mul(0x9e37_79b9));
            let first = f64::from(marble.pulse_at[1]) / RATE;
            let second = f64::from(marble.pulse_at[2]) / RATE;
            assert!((0.026..0.041).contains(&first), "{first}");
            assert!(((second - first) / first - 0.55).abs() < 0.01);
        }
        // A softer throw is a longer flight.
        let flight = |velocity: f32| struck_as(51, &blow(velocity), 9).pulse_at[1];
        assert!(flight(0.3) > flight(1.0));

        let mut marble = struck(51);
        let bounce = marble.pulse_at[1] as usize;
        let again = marble.pulse_at[2] as usize;
        let mut meetings = Vec::new();
        for sample in 0..ms(90.0) {
            if next_rings(&mut marble) {
                meetings.push(sample);
            }
        }
        assert_eq!(meetings, [0, bounce, again]);
        let audio = dry(51, &[]);
        // High-Q glass: still ringing where a pebble is long gone.
        let click = &audio[..bounce - 48];
        assert!(strongest(click, 2_000..3_200).abs_diff(2_600) < 30);
        assert!(band(click, 2_600.0) > band(click, 1_000.0) * 20.0);
        assert!(rms(&audio[bounce - 480..bounce - 48]) > rms(&audio[..480]) * 0.1);
        assert!(
            length_ms(&audio) > 60.0 && length_ms(&audio) < 220.0,
            "{}",
            length_ms(&audio)
        );
        // The bounce is heard: louder just after it than just before.
        assert!(
            rms(&audio[bounce + 24..bounce + 264]) > rms(&audio[bounce - 264..bounce - 24]) * 1.1,
            "{} then {}",
            rms(&audio[bounce - 264..bounce - 24]),
            rms(&audio[bounce + 24..bounce + 264])
        );
    }

    #[test]
    fn glass_rods_are_scattered_by_the_quadratic_golden_sequence() {
        // The sequence itself.
        for index in 2..40_usize {
            let i = index as f64;
            let exact = (i * i * 0.381_966 + i * 0.618_034).fract();
            assert!((f64::from(scatter(index)) - exact).abs() < 2e-4, "{index}");
        }
        assert_eq!(scatter(0), 0.0);
        assert_eq!(scatter(1), 0.0);
        let gaps = |points: &mut Vec<f32>| {
            points.sort_by(f32::total_cmp);
            let mut gaps: Vec<f32> = points.windows(2).map(|pair| pair[1] - pair[0]).collect();
            gaps.sort_by(f32::total_cmp);
            gaps.dedup_by(|a, b| (*a - *b).abs() < 1e-3);
            gaps
        };
        // Twelve points of the golden sequence stand only three distances apart; twelve of
        // this one stand a different distance from every neighbour.
        let plain = gaps(&mut (1..=12).map(golden).collect());
        let scattered = gaps(&mut (1..=12).map(scatter).collect());
        assert!(plain.len() <= 3, "{plain:?}");
        assert!(scattered.len() >= 10, "{scattered:?}");
        assert!(scattered[0] > 0.01, "two rods at one pitch: {scattered:?}");

        for (key, rods, tone) in [
            (49_u8, 12, 2_100.0_f32),
            (57, 11, 2_500.0),
            (81, 10, 2_900.0),
            (84, 11, 3_300.0),
        ] {
            let chimes = struck(key);
            assert!((10..=12).contains(&rods));
            assert_eq!(chimes.targets, rods, "key {key}");
            assert_eq!(chimes.count, 2 * rods, "key {key}");
            let top = (tone * 4.5).min(11_000.0);
            let mut pitches = Vec::new();
            for rod in 0..rods {
                let (low, high) = (rotor_hz(&chimes, 2 * rod), rotor_hz(&chimes, 2 * rod + 1));
                let hz = 0.5 * (low + high);
                let expected = tone * (top / tone).powf(scatter(rod + 1));
                assert!(
                    (hz / expected - 1.0).abs() < 1e-3,
                    "key {key} rod {rod}: {hz}"
                );
                // Each rod is a pair a few hertz apart: the shimmer.
                assert!(high - low > 0.5 && high - low < 4.0, "{}", high - low);
                // And hangs somewhere of its own across the stage.
                assert!((chimes.lean[2 * rod] - (scatter(rod + 13) - 0.5) * 1.8).abs() < 1e-6);
                // At rest until the finger reaches it.
                assert_eq!(chimes.re[2 * rod], 0.0);
                pitches.push(hz);
            }
            // The sweep is a scatter of notes, not a scale.
            let rising = pitches.windows(2).filter(|pair| pair[1] > pair[0]).count();
            assert!(
                rising > 2 && rising < rods - 3,
                "key {key}: {rising} rising steps"
            );
            let leans: Vec<f32> = (0..rods).map(|rod| chimes.lean[2 * rod]).collect();
            assert!(leans.iter().any(|lean| *lean < -0.4) && leans.iter().any(|lean| *lean > 0.4));
        }

        // The finger reaches every rod once, in about a third of a second, and comes back the
        // other way on the next stroke.
        let sweep = |hand: f32| {
            let mut chimes = struck_as(49, &Blow { hand, ..blow(1.0) }, 21);
            let mut order = Vec::new();
            for sample in 0..ms(600.0) {
                let (left, rod) = (chimes.sweep_left, chimes.sweep_rod);
                chimes.next();
                if chimes.sweep_left < left {
                    order.push((rod, sample));
                }
            }
            order
        };
        let (out, back) = (sweep(1.0), sweep(-1.0));
        assert_eq!(out.len(), 12);
        assert_eq!(
            out.iter().map(|(rod, _)| *rod).collect::<Vec<_>>(),
            (0..12).rev().collect::<Vec<_>>()
        );
        assert_eq!(
            back.iter().map(|(rod, _)| *rod).collect::<Vec<_>>(),
            (0..12).collect::<Vec<_>>()
        );
        let last = out[11].1 as f64 / RATE;
        assert!((0.2..0.45).contains(&last), "{last}");

        // As it is heard: a shimmer for seconds, across the whole stage.
        let (left, right) = rig(256).render_stereo(96_000, &[hit(0, 49)]);
        let side: Vec<f32> = left.iter().zip(&right).map(|(l, r)| r - l).collect();
        let mid: Vec<f32> = left.iter().zip(&right).map(|(l, r)| r + l).collect();
        assert!(rms(&side) > rms(&mid) * 0.2, "{} {}", rms(&side), rms(&mid));
        assert!(rms(&mid[48_000..72_000]) > rms(&mid[..24_000]) * 0.05);
        assert!(band(&mid[..48_000], 4_000.0) > band(&mid[..48_000], 800.0) * 10.0);
    }

    #[test]
    fn a_crystal_cup_rings_on_three_modes_that_warble_slowly() {
        assert_eq!(CUP_RATIOS, [1.0, 2.38, 3.91]);
        for (key, tone) in [(55_u8, 1_245.0_f32), (80, 1_661.0)] {
            let cup = struck(key);
            assert_eq!(cup.count, 6);
            for (mode, ratio) in CUP_RATIOS.into_iter().enumerate() {
                let (low, high) = (rotor_hz(&cup, 2 * mode), rotor_hz(&cup, 2 * mode + 1));
                assert!(
                    (0.5 * (low + high) / tone - ratio).abs() < 0.002,
                    "key {key} mode {mode}"
                );
                // A slow warble: the two halves a hertz or two apart.
                assert!(high - low > 0.8 && high - low < 2.5, "{}", high - low);
            }
            // Touched gently: nearly all of the blow goes into the lowest mode.
            assert!(cup.weight[0] > cup.weight[2] * 3.0 && cup.weight[2] > cup.weight[4] * 2.0);
        }
        let audio = rig_with(&[("intimate_air", 0.0)]).render(96_000, &[hit(0, 55)]);
        let ring = &audio[ms(50.0)..ms(550.0)];
        assert!(
            sharpest(ring, 1_100..1_400).abs_diff(1_245) < 4,
            "{}",
            sharpest(ring, 1_100..1_400)
        );
        assert!(band(ring, 1_245.0) > band(ring, 2_963.0) * 2.0);
        assert!(band(ring, 2_963.0) > band(ring, 2_000.0) * 5.0);
        assert!(band(ring, 4_868.0) > band(ring, 4_000.0) * 3.0);
        assert!(rms(&audio[ms(500.0)..ms(700.0)]) > rms(&audio[..ms(100.0)]) * 0.05);
        // The warble: the fundamental does not fall at one steady rate.
        let steps: Vec<f64> = audio[ms(100.0)..ms(1_300.0)]
            .chunks(ms(100.0))
            .map(|chunk| band(chunk, 1_245.0))
            .collect();
        let falls: Vec<f64> = steps.windows(2).map(|pair| pair[1] / pair[0]).collect();
        let (fastest, slowest) = (
            falls.iter().copied().fold(f64::INFINITY, f64::min),
            falls.iter().copied().fold(0.0, f64::max),
        );
        assert!(slowest > fastest * 1.2, "{falls:?}");
        // The smaller cup is the higher and the shorter.
        let small = rig_with(&[("intimate_air", 0.0)]).render(96_000, &[hit(0, 80)]);
        assert!(sharpest(&small[ms(50.0)..ms(550.0)], 1_400..1_900).abs_diff(1_661) < 4);
        assert!(length_ms(&small) < length_ms(&audio));
    }

    #[test]
    fn a_small_mechanism_lets_go_and_is_caught_a_moment_later() {
        for seed in 1..200_u32 {
            for (key, earliest, latest) in [
                (54_u8, 0.012, 0.0135),
                (75, 0.0155, 0.017),
                (56, 0.0115, 0.0133),
                (73, 0.016, 0.0178),
            ] {
                let tick = struck_as(key, &blow(1.0), seed.wrapping_mul(0x9e37_79b9));
                assert_eq!(tick.pulse_count, 2, "key {key}");
                assert_eq!(tick.pulse_at[0], 0);
                let catch = f64::from(tick.pulse_at[1]) / RATE;
                assert!((0.011..=0.018).contains(&catch), "key {key}: {catch}");
                assert!(
                    (earliest - 3e-5..=latest).contains(&catch),
                    "key {key}: {catch}"
                );
                // The catch is the harder of the two.
                assert!(tick.pulse_gain[1] > tick.pulse_gain[0]);
                assert_eq!(rotor_energy(&tick), 0.0);
            }
        }
        for key in [54_u8, 75, 56, 73] {
            let tick = struck(key);
            let catch = tick.pulse_at[1] as usize;
            let audio = dry(key, &[]);
            let release = rms(&audio[..ms(3.0)]);
            let between = rms(&audio[catch - ms(3.0)..catch - 12]);
            let caught = rms(&audio[catch + 4..catch + 4 + ms(3.0)]);
            assert!(
                release > between * 2.0,
                "key {key}: {release} then {between}"
            );
            assert!(caught > between * 3.0, "key {key}: {between} then {caught}");
            assert!(length_ms(&audio) < 70.0, "key {key}: {}", length_ms(&audio));
            assert!(rms(&audio[ms(150.0)..ms(200.0)]) < release * 1e-3);
        }
        // Thin brass over wood for the clockwork; a duller moulded case for the shutter.
        let clock = struck(54);
        for (slot, expected) in [2_900.0, 4_698.0, 7_105.0, 640.0].into_iter().enumerate() {
            assert!(
                (rotor_hz(&clock, slot) - expected).abs() < 1.5,
                "{}",
                rotor_hz(&clock, slot)
            );
        }
        let shutter = struck(56);
        for (slot, expected) in [1_150.0, 1_966.5, 3_335.0, 5_200.0].into_iter().enumerate() {
            assert!((rotor_hz(&shutter, slot) - expected).abs() < 1.5);
        }
        let (clock, shutter) = (dry(54, &[]), dry(56, &[]));
        let bright =
            |audio: &[f32]| band(&audio[..ms(40.0)], 4_698.0) / band(&audio[..ms(40.0)], 1_150.0);
        assert!(
            bright(&clock) > bright(&shutter) * 5.0,
            "{} {}",
            bright(&clock),
            bright(&shutter)
        );
    }

    #[test]
    fn timing_reset_and_block_sizes_do_not_change_a_groove() {
        let events = [
            hit(101, 36),
            hit(101, 42),
            hit(333, 46),
            hit(1_000, 49),
            hit(3_201, 38),
            hit(3_300, 70),
            hit(4_000, 47),
            hit(5_119, 42),
            hit(6_000, 51),
            hit(7_000, 60),
            hit(7_500, 62),
            hit(8_000, 37),
            hit(8_100, 69),
            hit(9_000, 58),
            hit(9_001, 55),
            hit(9_600, 54),
            hit(10_000, 76),
            hit(10_400, 56),
        ];
        let expected = rig(512).render_stereo(24_000, &events);
        assert_eq!(peak(&expected.0[..101]), 0.0);
        assert_eq!(peak(&expected.1[..101]), 0.0);
        assert!(peak(&expected.0[101..]) > 0.1);
        for block in [1, 64, 127] {
            let rendered = rig(block).render_stereo(24_000, &events);
            assert!(
                expected == rendered,
                "the groove changed at {block}-frame blocks"
            );
        }
        let mut again = rig(512);
        again.render(1_000, &[hit(0, 49), hit(10, 42), hit(20, 47)]);
        again.instrument.reset();
        assert!(expected == again.render_stereo(24_000, &events));
        // No two hits are the same hit, but the same hits are always the same.
        let twice = rig(512).render(9_600, &[hit(0, 37), hit(4_800, 37)]);
        assert!(twice[..4_800] != twice[4_800..]);
    }

    #[test]
    fn note_off_keeps_a_hit_but_all_sound_off_fades_it() {
        let expected = sound(49);
        let released = rig(512).render(
            48_000,
            &[
                hit(0, 49),
                NoteEvent::NoteOff {
                    frame: 100,
                    key: 49,
                },
                NoteEvent::AllNotesOff { frame: 200 },
            ],
        );
        assert_eq!(expected, released);
        let mut rig = rig(512);
        let stopped = rig.render(
            48_000,
            &[
                hit(0, 55),
                hit(0, 36),
                hit(0, 46),
                NoteEvent::AllSoundOff { frame: 4_800 },
            ],
        );
        assert!(peak(&stopped[..4_800]) > 0.1);
        // The voices take two milliseconds and the room four; nothing steps on the way.
        assert!(max_step(&stopped[4_700..5_100]) < 0.2);
        assert_eq!(peak(&stopped[4_800 + ms(4.5)..]), 0.0);
        assert_eq!(rig.instrument.active_voices(), 0);
        // And the kit plays on afterwards as if nothing had happened.
        rig.instrument.reset();
        assert_eq!(rig.render(48_000, &[hit(0, 49)]), expected);
    }

    #[test]
    fn dense_rolls_chokes_voice_steals_and_reset_allocate_nothing() {
        let mut kit = BotanicalKit::new();
        kit.prepare(&PrepareContext::new(48_000.0, 512, 2));
        kit.set_param_by_key("hardness", 0.9);
        kit.set_param_by_key("water_chirp", 0.9);
        kit.set_param_by_key("foliage_decay", 1.7);
        kit.set_param_by_key("glass_tone", 0.2);
        kit.set_param_by_key("tune", 4.0);
        kit.set_param_by_key("decay", 1.8);
        kit.set_param_by_key("intimate_air", 0.9);
        kit.motion_monitor().unwrap().watch(true);
        let mut output = AudioBuffer::stereo(512, 48_000.0);
        let context = ProcessContext::realtime(48_000.0, 512, 0, 120.0, true);
        const ROLL: [u8; 18] = [
            36, 38, 42, 46, 49, 47, 50, 76, 60, 62, 37, 58, 70, 69, 51, 55, 54, 56,
        ];
        let events: [NoteEvent; 108] =
            std::array::from_fn(|index| hit(index as u32 * 4, ROLL[index % ROLL.len()]));
        let allocations = crate::test_support::count_allocations(|| {
            kit.process(&events, &mut output, &context);
            for _ in 0..8 {
                kit.process(&[], &mut output, &context);
            }
            kit.process(
                &[
                    NoteEvent::Controller {
                        frame: 0,
                        number: TOUCH_CONTROLLER,
                        value: 0.7,
                    },
                    hit(1, 36),
                    hit(2, 46),
                    hit(3, 42),
                    hit(4, 12),
                    NoteEvent::AllSoundOff { frame: 300 },
                ],
                &mut output,
                &context,
            );
            kit.reset();
        });
        assert_eq!(allocations, 0);
        assert!(output.channel(0).iter().all(|sample| sample.is_finite()));
        assert_eq!(kit.active_voices(), 0);
    }

    #[test]
    fn more_hits_than_voices_steal_without_a_click_or_a_lost_note() {
        let mut rig = rig(256);
        // Forty cups and rods in a tenth of a second: sixteen more than there are voices.
        let events: Vec<NoteEvent> = (0..40)
            .map(|index| NoteEvent::note_on(index * 120, [55, 80, 67, 68][index as usize % 4], 0.6))
            .collect();
        let mut audio = rig.render(4_800, &events);
        assert_eq!(rig.instrument.active_voices(), VOICE_COUNT);
        audio.extend(rig.render(24_000, &[]));
        // What the later blows absorbed has rung out; the last of each cup has not.
        assert_eq!(rig.instrument.active_voices(), 4);
        assert!(audio.iter().all(|sample| sample.is_finite()));
        assert!(peak(&audio) < 4.0, "{}", peak(&audio));
        assert!(rms(&audio[12_000..]) > 0.01);
    }

    #[test]
    fn a_second_blow_takes_part_of_the_ring_away() {
        let single = rig(256).render(96_000, &[hit(0, 55)]);
        let eight: Vec<NoteEvent> = (0..8).map(|index| hit(index * 6_000, 55)).collect();
        let repeated = rig(256).render(96_000, &eight);
        // Eight rings an eighth of a second apart would stand well above one.
        let ratio = rms(&repeated[48_000..72_000]) / rms(&single[6_000..30_000]);
        assert!(ratio < 1.25, "the ring piled up: {ratio}");
        assert!(ratio > 0.6, "the last blow lost its own ring: {ratio}");
        // A snap has nothing left to take by the time the next one lands, and loses nothing.
        let (pad, _) = Pad::at_key(38).unwrap();
        assert_eq!(pad.absorbs(38, 1.0, &struck(38)), None);
        assert_eq!(Pad::LogThud.absorbs(36, 1.0, &struck(35)), None);
        assert!(Pad::LogThud.absorbs(36, 1.0, &struck(36)).is_some());
    }

    #[test]
    fn extreme_controls_rates_and_repeated_preparation_remain_finite() {
        for rate in [
            8_000.0,
            11_025.0,
            22_050.0,
            44_100.0,
            96_000.0,
            192_000.0,
            f64::MAX,
        ] {
            let mut kit = BotanicalKit::new();
            kit.prepare(&PrepareContext::new(rate, 256, 2));
            let monitor = kit.motion_monitor().unwrap();
            monitor.watch(true);
            let mut out = AudioBuffer::stereo(256, 48_000.0);
            let context = ProcessContext::realtime(rate, 256, 0, 120.0, true);
            for value in [
                -10.0,
                0.0,
                1.0,
                12.0,
                f32::NAN,
                f32::INFINITY,
                -f32::INFINITY,
            ] {
                for key in CONTROLS {
                    kit.set_param_by_key(key, value);
                }
                for id in kit.parameters().iter().map(|p| p.id).collect::<Vec<_>>() {
                    assert!(kit.param(id).is_finite());
                }
                for key in KEYS {
                    let events = [
                        NoteEvent::Controller {
                            frame: 0,
                            number: TOUCH_CONTROLLER,
                            value,
                        },
                        NoteEvent::note_on(0, key, 1.0),
                        NoteEvent::note_on(7, key, f32::NAN),
                        NoteEvent::note_on(9, 127, 5.0),
                    ];
                    kit.process(&events, &mut out, &context);
                    for channel in 0..2 {
                        assert!(
                            out.channel(channel).iter().all(|value| value.is_finite()),
                            "{rate} Hz, controls at {value}, key {key}"
                        );
                    }
                }
                let frame = monitor.read().unwrap();
                assert!(frame.voices.iter().all(|voice| {
                    voice.points.iter().all(|value| value.is_finite())
                        && voice.modes.iter().all(|value| value.is_finite())
                        && voice.excitation.is_finite()
                }));
            }
            kit.prepare(&PrepareContext::new(rate, 256, 2));
            assert_eq!(monitor.read().unwrap().active, 0);
            assert_eq!(kit.active_voices(), 0);
        }
        // Every pad still sounds at the slowest rate and at the fastest.
        for rate in [8_000.0, 192_000.0] {
            for key in KEYS {
                let mut rig = Rig::new(Box::new(BotanicalKit::new()), rate, 256, 2);
                let audio = rig.render((rate * 1.5) as usize, &[hit(0, key)]);
                assert!(audio.iter().all(|sample| sample.is_finite()));
                assert!(
                    peak(&audio) > 0.01,
                    "key {key} is silent at {rate} Hz: {}",
                    peak(&audio)
                );
                assert!(
                    peak(&audio) < 2.0,
                    "key {key} at {rate} Hz: {}",
                    peak(&audio)
                );
            }
        }
    }

    #[test]
    fn the_pads_lie_across_the_stage_and_zero_width_is_exactly_mono() {
        let seat = |key: u8| {
            let (left, right) = rig(256).render_stereo(24_000, &[hit(0, key)]);
            placement(&left, &right)
        };
        // The log and the snapping hand dead centre, seeds to the right, leaves to the left.
        for key in [35, 36, 38, 40] {
            assert!(seat(key).abs() < 0.05, "key {key} sits at {}", seat(key));
        }
        assert!((0.15..0.4).contains(&seat(42)), "seed pod at {}", seat(42));
        assert!((-0.4..-0.15).contains(&seat(46)), "leaves at {}", seat(46));
        // The water runs low to high from left to right, like a row of toms.
        let water = [41, 45, 47, 48, 50].map(seat);
        assert!(water.windows(2).all(|pair| pair[0] < pair[1]), "{water:?}");
        assert!(water[0] < -0.2 && water[4] > 0.2, "{water:?}");
        // The small things are scattered around them.
        let seats = [60, 64, 62, 65, 54, 75, 76, 77].map(seat);
        assert!(seats[0] < -0.2 && seats[1] > 0.2, "{seats:?}");
        assert!(seats[2] > 0.1 && seats[3] < -0.25, "{seats:?}");
        assert!(seats[4] < -0.15 && seats[5] > 0.35, "{seats:?}");
        assert!(seats[6] > 0.25 && seats[7] < -0.25, "{seats:?}");

        let groove = [
            hit(0, 36),
            hit(0, 42),
            hit(2_000, 46),
            hit(4_000, 38),
            hit(5_000, 49),
            hit(6_000, 47),
            hit(7_000, 55),
            hit(8_000, 60),
            hit(9_000, 69),
        ];
        let (left, right) = rig_with(&[("width", 0.0)]).render_stereo(24_000, &groove);
        assert!(left == right, "zero width is not mono");
        assert!(peak(&left) > 0.1);
        // The downmix is that same centred kit at any width, and so is a mono bus.
        for width in [0.5, 0.85, 1.0] {
            let (wide_left, wide_right) =
                rig_with(&[("width", width)]).render_stereo(24_000, &groove);
            assert!(wide_left != wide_right, "no stereo image at {width}");
            let error: Vec<f32> = wide_left
                .iter()
                .zip(&wide_right)
                .zip(&left)
                .map(|((l, r), centred)| (l + r) * 0.5 - centred)
                .collect();
            assert!(
                peak(&error) <= peak(&left) * 1.0e-5,
                "width {width} coloured the downmix by {}",
                peak(&error)
            );
        }
        let mut mono = Rig::new(Box::new(BotanicalKit::new()), RATE, 256, 1);
        mono.set_param("level", MEASURED_LEVEL);
        let mono = mono.render(24_000, &groove);
        let error: Vec<f32> = mono.iter().zip(&left).map(|(a, b)| a - b).collect();
        assert!(peak(&error) <= peak(&left) * 1.0e-5);
        // A surround bus carries the downmix past its first pair; the rig checks each channel.
        let mut surround = Rig::new(Box::new(BotanicalKit::new()), RATE, 256, 4);
        assert!(peak(&surround.render(4_096, &groove)) > 0.0);
        // Twice the width is twice the side, and nothing else.
        let side_share = |width: f32| {
            let (left, right) = rig_with(&[("width", width)]).render_stereo(24_000, &groove);
            let side: Vec<f32> = left.iter().zip(&right).map(|(l, r)| r - l).collect();
            rms(&side)
        };
        assert!((side_share(1.0) / side_share(0.5) - 2.0).abs() < 1e-3);
    }

    #[test]
    fn close_air_returns_the_first_boards_and_nothing_later() {
        let dry = rig_with(&[("intimate_air", 0.0)]).render_stereo(24_000, &[hit(0, 62)]);
        let wet = rig_with(&[("intimate_air", 1.0)]).render_stereo(24_000, &[hit(0, 62)]);
        let difference = |side: (&[f32], &[f32])| -> Vec<f32> {
            side.0.iter().zip(side.1).map(|(a, b)| a - b).collect()
        };
        let left = difference((&wet.0, &dry.0));
        let right = difference((&wet.1, &dry.1));
        // Nothing before the first board, which is under three milliseconds away.
        assert!(
            peak(&left[..ms(2.6)]) < 1e-6 && peak(&right[..ms(2.6)]) < 1e-6,
            "{} {}",
            peak(&left[..ms(2.6)]),
            peak(&right[..ms(2.6)])
        );
        assert!(rms(&left[ms(2.8)..ms(40.0)]) > rms(&dry.0[..ms(40.0)]) * 0.1);
        // The two ears hear the boards at different moments.
        assert!(left != right);
        // A close room, not a hall: gone a tenth of a second after the stones are.
        assert!(
            peak(&left[ms(150.0)..]) < 1e-6,
            "{}",
            peak(&left[ms(150.0)..])
        );
        // The default is a little of it.
        let default = rig(256).render_stereo(24_000, &[hit(0, 62)]);
        let some = difference((&default.0, &dry.0));
        let ratio = rms(&some) / rms(&left);
        assert!((ratio - 0.20).abs() < 0.01, "{ratio}");
        // What the room adds is width where wavelengths are short and none where they are
        // long: the log's reflections come back from the middle, and it stays where it lies.
        let spread = |key: u8| {
            let (left, right) = rig_with(&[("intimate_air", 1.0), ("width", 1.0)])
                .render_stereo(24_000, &[hit(0, key)]);
            let (dry_left, dry_right) = rig_with(&[("intimate_air", 0.0), ("width", 1.0)])
                .render_stereo(24_000, &[hit(0, key)]);
            let wet_side: Vec<f32> = (0..left.len())
                .map(|n| (right[n] - dry_right[n]) - (left[n] - dry_left[n]))
                .collect();
            let wet_mid: Vec<f32> = (0..left.len())
                .map(|n| (right[n] - dry_right[n]) + (left[n] - dry_left[n]))
                .collect();
            rms(&wet_side) / rms(&wet_mid)
        };
        let (log, pod) = (spread(36), spread(42));
        assert!(log < 0.1, "the room spread the log by {log}");
        assert!(pod > 0.4, "the room left the seed pod narrow: {pod}");
        let seat = |air: f32| {
            let (left, right) =
                rig_with(&[("intimate_air", air)]).render_stereo(24_000, &[hit(0, 45)]);
            placement(&left, &right)
        };
        // What comes back comes back from the middle: it draws a pad in, never out or across.
        assert!(
            seat(1.0) < 0.0 && seat(1.0).abs() <= seat(0.0).abs() && seat(1.0).abs() > 0.02,
            "the room moved the water from {} to {}",
            seat(0.0),
            seat(1.0)
        );
    }

    #[test]
    fn controls_reach_the_pads_they_name_and_no_others() {
        let render =
            |key: u8, pairs: &[(&str, f32)]| rig_with(pairs).render(48_000, &[hit(0, key)]);
        let plain: Vec<(u8, Vec<f32>)> = KEYS.map(|key| (key, render(key, &[]))).collect();
        let base = |key: u8| &plain[usize::from(key - FIRST_KEY)].1;
        // Which pads a control leaves exactly as they were.
        let untouched = |control: &str, value: f32, reaches: &[Pad]| {
            for key in KEYS {
                let (pad, _) = Pad::at_key(key).unwrap();
                let changed = render(key, &[(control, value)]) != *base(key);
                assert_eq!(
                    changed,
                    reaches.contains(&pad),
                    "`{control}` and key {key} ({pad:?})"
                );
            }
        };
        const WATER: [Pad; 3] = [Pad::WaterDropLow, Pad::WaterDropHigh, Pad::BubblePop];
        const GLASS: [Pad; 3] = [Pad::MarbleClick, Pad::GlassChimes, Pad::CrystalBell];
        untouched("water_chirp", 0.9, &WATER);
        untouched(
            "foliage_decay",
            1.6,
            &[
                Pad::SeedPod,
                Pad::LeavesRustle,
                Pad::Rainstick,
                Pad::TwigSnap,
                Pad::BranchCrack,
            ],
        );
        untouched("glass_tone", 0.9, &GLASS);
        untouched(
            "tune",
            5.0,
            &[
                Pad::WaterDropLow,
                Pad::WaterDropHigh,
                Pad::BubblePop,
                Pad::LogThud,
                Pad::BambooKnock,
                Pad::MarbleClick,
                Pad::GlassChimes,
                Pad::CrystalBell,
            ],
        );
        untouched(
            "decay",
            1.7,
            &[
                Pad::LogThud,
                Pad::BambooKnock,
                Pad::BranchCrack,
                Pad::MarbleClick,
                Pad::GlassChimes,
                Pad::CrystalBell,
            ],
        );

        // Tune moves water, wood and glass by the interval it names.
        let interval = 2.0_f64.powf(5.0 / 12.0);
        let still = |key: u8, tune: f32| {
            let audio = dry(
                key,
                &[("water_chirp", 0.0), ("hardness", 0.0), ("tune", tune)],
            );
            zero_crossing_hz(&audio[ms(1.0)..ms(12.0)], RATE)
        };
        assert!((still(47, 5.0) / still(47, 0.0) - interval).abs() < 0.01);
        for (key, range, to) in [(60_u8, 700..1_300_u32, 80.0), (55, 1_100..1_800, 400.0)] {
            let pitch = |tune: f32| {
                let audio = render(key, &[("tune", tune)]);
                f64::from(sharpest(&audio[..ms(to)], range.clone()))
            };
            let ratio = pitch(5.0) / pitch(0.0);
            assert!((ratio - interval).abs() < 0.02, "key {key}: {ratio}");
        }
        let tuned = |key: u8| {
            let hit = struck_as(
                key,
                &Blow {
                    tune: interval as f32,
                    ..blow(1.0)
                },
                2,
            );
            f64::from(rotor_hz(&hit, 0)) / f64::from(rotor_hz(&struck(key), 0))
        };
        for key in [36_u8, 51, 49] {
            assert!(
                (tuned(key) - interval).abs() < 1e-3,
                "key {key}: {}",
                tuned(key)
            );
        }
        assert!(still(47, -6.0) < still(47, 0.0) * 0.72);

        // Resonance decay is how long wood and glass ring.
        for (key, from, to) in [
            (36_u8, 250.0, 500.0),
            (60, 60.0, 160.0),
            (55, 600.0, 900.0),
            (51, 70.0, 120.0),
        ] {
            let tail = |decay: f32| rms(&render(key, &[("decay", decay)])[ms(from)..ms(to)]);
            assert!(
                tail(2.0) > tail(1.0) * 1.8,
                "key {key}: {} {}",
                tail(1.0),
                tail(2.0)
            );
            assert!(
                tail(0.4) < tail(1.0) * 0.5,
                "key {key}: {} {}",
                tail(0.4),
                tail(1.0)
            );
        }

        // Foliage decay is how long leaves, seeds and rain stay in the air.
        for key in [46_u8, 42, 69] {
            let length = |foliage: f32| {
                let mut rig = rig_with(&[("foliage_decay", foliage), ("intimate_air", 0.0)]);
                length_ms(&rig.render(6 * 48_000, &[hit(0, key)]))
            };
            let (short, usual, long) = (length(0.25), length(1.0), length(2.0));
            assert!(short < usual * 0.75, "key {key}: {short} {usual}");
            assert!(long > usual * 1.4, "key {key}: {usual} {long}");
        }

        // Glass tone moves the glass up the spectrum and quickens its shimmer.
        for (key, low, high) in [
            (51_u8, 2_600.0, 9_399.0),
            (55, 1_245.0, 4_868.0),
            (49, 2_600.0, 6_300.0),
        ] {
            let share = |tone: f32| {
                let audio = render(key, &[("glass_tone", tone)]);
                band(&audio[..ms(400.0)], high) / band(&audio[..ms(400.0)], low)
            };
            assert!(
                share(1.0) > share(0.6) * 1.3,
                "key {key}: {} {}",
                share(0.6),
                share(1.0)
            );
            assert!(
                share(0.0) < share(0.6) * 0.75,
                "key {key}: {} {}",
                share(0.0),
                share(0.6)
            );
        }
        let split = |tone: f32, key: u8| {
            let hit = struck_as(
                key,
                &Blow {
                    glass_tone: tone,
                    ..blow(1.0)
                },
                4,
            );
            rotor_hz(&hit, 1) - rotor_hz(&hit, 0)
        };
        assert!(split(1.0, 55) > split(0.0, 55) * 2.0);
        assert!(split(1.0, 49) > split(0.0, 49) * 2.0);

        // Hardness is the contact's: the same modes, more of the upper ones.
        for (key, low_hz, high_hz) in [
            (36_u8, 60.0, 234.0),
            (60, 860.0, 3_595.0),
            (62, 1_340.0, 3_792.0),
            (55, 1_245.0, 4_868.0),
        ] {
            let share = |hardness: f32| {
                let audio = render(key, &[("hardness", hardness)]);
                band(&audio[..ms(80.0)], high_hz) / band(&audio[..ms(80.0)], low_hz)
            };
            assert!(
                share(0.95) > share(0.1) * 1.5,
                "key {key}: {} then {}",
                share(0.1),
                share(0.95)
            );
        }
        // So is velocity: a harder blow is brighter as well as louder.
        let touch = |velocity: f32| {
            let audio = rig(256).render(48_000, &[NoteEvent::note_on(0, 36, velocity)]);
            (
                rms(&audio[..ms(100.0)]),
                band(&audio[..ms(80.0)], 234.0) / band(&audio[..ms(80.0)], 60.0),
            )
        };
        let (soft, hard) = (touch(0.3), touch(1.0));
        assert!(hard.0 > soft.0 * 2.5 && hard.1 > soft.1 * 1.2);

        // Level is a plain gain.
        let quiet = render(36, &[("level", MEASURED_LEVEL - 6.0)]);
        assert!((rms(&quiet) / rms(base(36)) - 0.501).abs() < 0.005);
    }

    #[test]
    fn a_touch_places_the_next_strike_and_only_that_one() {
        let touched = |at: f32| {
            rig(256).render(
                24_000,
                &[
                    NoteEvent::Controller {
                        frame: 0,
                        number: TOUCH_CONTROLLER,
                        value: at,
                    },
                    hit(0, 60),
                    hit(12_000, 60),
                ],
            )
        };
        let (centre, edge) = (touched(0.0), touched(0.9));
        let share =
            |audio: &[f32]| band(&audio[..ms(60.0)], 2_167.0) / band(&audio[..ms(60.0)], 860.0);
        assert!(
            share(&edge) > share(&centre) * 1.8,
            "{} {}",
            share(&centre),
            share(&edge)
        );
        // The second strike is back where the instrument puts it.
        let plain = rig(256).render(24_000, &[hit(0, 36), hit(12_000, 60)]);
        let second = |audio: &[f32]| share(&audio[12_000..]);
        assert!((second(&edge) / second(&plain) - 1.0).abs() < 0.2);
        // A touch sent ahead of a key that plays nothing is spent on it.
        let spent = rig(256).render(
            24_000,
            &[
                NoteEvent::Controller {
                    frame: 0,
                    number: TOUCH_CONTROLLER,
                    value: 0.9,
                },
                hit(0, 12),
                hit(0, 36),
                hit(12_000, 60),
            ],
        );
        assert_eq!(spent, plain);
    }

    #[test]
    fn mechanical_observation_shows_each_body_and_never_changes_audio() {
        let mut watched = rig(256);
        let mut plain = rig(256);
        let monitor = watched.instrument.motion_monitor().unwrap();
        monitor.watch(true);
        let events = [hit(0, 36), hit(100, 47), hit(200, 60), hit(300, 46)];
        assert_eq!(watched.render(2_000, &events), plain.render(2_000, &events));
        let frame = monitor.read().unwrap();
        assert_eq!(frame.geometry, MotionGeometry::Shell);
        assert_eq!(frame.active, 4);
        // Newest strike first: leaves, bamboo, water, log.
        assert_eq!(
            frame.voices.map(|voice| voice.pitch),
            [46.0, 60.0, 47.0, 36.0]
        );
        assert_eq!(
            frame.voices.map(|voice| voice.geometry),
            [
                Some(MotionGeometry::Bar),
                Some(MotionGeometry::Bar),
                Some(MotionGeometry::Shell),
                Some(MotionGeometry::Shell),
            ]
        );
        for voice in &frame.voices {
            assert!(voice.level > 0.0);
            assert!(
                voice.points.iter().any(|value| value.abs() > 1e-6),
                "key {} shows nothing",
                voice.pitch
            );
            assert!(voice.modes.iter().any(|value| *value > 1e-6));
            assert!(voice.points.iter().all(|value| value.is_finite()));
        }
        // A bubble breathes: every point of its wall moves the same way at once.
        let water = &frame.voices[2];
        assert!(water.modes[0] > 0.0);
        // Every pad says what kind of body it is.
        for key in KEYS {
            let (pad, _) = Pad::at_key(key).unwrap();
            let expected = match pad {
                Pad::BambooKnock
                | Pad::TwigSnap
                | Pad::BranchCrack
                | Pad::LeavesRustle
                | Pad::GravelStep
                | Pad::Rainstick
                | Pad::GlassChimes => MotionGeometry::Bar,
                _ => MotionGeometry::Shell,
            };
            assert_eq!(struck(key).body.geometry(), expected, "key {key}");
        }
        monitor.watch(false);
        watched.render(2_000, &[]);
        assert_eq!(monitor.read(), Some(frame));
        watched.instrument.reset();
        let reset = monitor.read().unwrap();
        assert_eq!(reset.active, 0);
        assert_eq!(reset.geometry, MotionGeometry::Shell);
        assert!(reset.voices.iter().all(|voice| voice.points == [0.0; 64]));
    }

    #[test]
    fn nothing_idles_among_the_denormals_while_a_hit_rings_on() {
        // A cup rings for seconds after the tick of the nail, a drop long after its wall began
        // to move, a marble long after the contact: what has died is zero, not nearly zero.
        let settled = |value: f32| value == 0.0 || value.is_normal();
        let long = Blow {
            decay: 2.0,
            foliage_decay: 2.0,
            water_chirp: 1.0,
            hardness: 1.0,
            ..blow(1.0)
        };
        for key in KEYS {
            let mut hit = struck_as(key, &long, hit_seed(1, key));
            let mut sample = 0_u32;
            while hit.amplitude.is_active() {
                let (front, right) = hit.next();
                sample += 1;
                assert!(sample < 20 * 48_000, "key {key} never ends");
                assert!(settled(front) && settled(right), "key {key} at {sample}");
                let state = [hit.grain, hit.fade, hit.energy, hit.glide, hit.prompt_level];
                assert!(
                    state.into_iter().all(settled),
                    "key {key} at {sample}: {state:?}"
                );
                for slot in 0..hit.count {
                    assert!(settled(hit.re[slot]) && settled(hit.im[slot]), "key {key}");
                }
                for bubble in &hit.bubble[..hit.bubbles] {
                    assert!(
                        settled(bubble.level) && settled(bubble.rise) && settled(bubble.settle),
                        "key {key} at {sample}: {bubble:?}"
                    );
                }
            }
        }
    }

    #[test]
    fn mode_shapes_are_the_bodies_they_claim_to_be() {
        let shapes = mode_shapes();
        assert_eq!(shapes.len(), 3);
        assert!(
            shapes
                .iter()
                .flatten()
                .flatten()
                .all(|value| value.is_finite() && value.abs() <= 1.0)
        );
        // A bubble's first mode is the whole wall breathing.
        assert!(
            shapes[Body::Cavity as usize][0]
                .iter()
                .all(|value| *value == 1.0)
        );
        // A solid shell cannot breathe: its first mode bends the wall into four lobes that
        // cancel around it.
        let shell = &shapes[Body::Shell as usize][0];
        let crossings = (0..MOTION_POINTS)
            .filter(|&at| shell[at] * shell[(at + 1) % MOTION_POINTS] < 0.0)
            .count();
        assert_eq!(crossings, 4);
        assert!(shell.iter().sum::<f32>().abs() < 1e-3);
        // A free bar swings at both ends, and its second mode in opposite directions there.
        let bar = &shapes[Body::Bar as usize];
        assert!(bar[0][0] * bar[0][63] > 0.5);
        assert!(bar[1][0] * bar[1][63] < -0.5);
    }
}
