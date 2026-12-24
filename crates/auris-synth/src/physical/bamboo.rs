//! Bamboo winds: a shakuhachi, a dizi with its paper membrane, and a raft of stopped pipes.
//!
//! All three are the same event — a ribbon of breath crossing a hole and being pushed to one
//! side of an edge and the other by the air it sets sloshing — on three different tubes.
//!
//! The *shakuhachi* is a thick root-end tube, open at both ends and blown across an obliquely
//! cut rim. Nothing holds the lips to it, so the player's head is part of the instrument: a nod
//! shades the hole and flattens the note, and a note begun with one rises into its pitch. Its
//! nodes are not quite cleared and its root end flares, so its higher modes stand a little wide
//! of a harmonic series.
//!
//! The *dizi* is a thinner flute, open at both ends too, with one more hole than it needs. Over
//! it is stretched the *dimo*, the inner skin of a reed, and the pressure inside the bore drives
//! it. Pulled further it grows stiffer, as any stretched skin does, and the stiffening folds the
//! bore's plain wave into the shimmer at two to six kilohertz that is the sound of the thing.
//!
//! The *pan flute* is stopped at the bottom. A wave comes back from a plug the way up it went
//! and only the mouth turns it over, so it takes two round trips to repeat: the pipe is half as
//! long for its note as an open one, and sounds the odd harmonics and next to none of the even.
//!
//! So the model is the flutes' two delays and a saturating curve, with the sign and the length
//! of the round trip the pipe's own. What the filters in the loop delay a wave by is known
//! exactly and taken off the pipe; what the curve pulls the note by is not, and the player
//! hears it and takes it out.

use std::f32::consts::{PI, TAU};

use auris_core::motion::{MOTION_SCOPE, MotionVoice};
use auris_core::{ParamDescriptor, ParamUnit, ParamValueCurve};
use auris_dsp::{Biquad, BiquadCoefficients, DcBlocker};

use super::keywork::{Fingers, Mechanism};
use super::waveguide::{Decimator, Ear, Line, Noise, lowpass_delay, lowpass_gain, lowpass_pole};
use super::{Declick, Engine, Mute, Note, Performance, Quality, TICK, harmonics, hertz};
use crate::ParamBank;
use crate::lungs::{self, Lungs};

const P_PRESSURE: u32 = 0;
const P_JET: u32 = 1;
const P_NOISE: u32 = 2;
const P_MEMBRANE: u32 = 3;
const P_NOD: u32 = 4;
const P_ATTACK: u32 = 5;
const P_RELEASE: u32 = 6;
const P_VIBRATO: u32 = 7;
const P_LEGATO: u32 = 8;
const P_TECHNIQUE: u32 = 9;
const P_INSTRUMENT: u32 = 10;
const P_BREATHING: u32 = 11;
const P_LUNGS: u32 = 12;
const P_KEY_NOISE: u32 = 13;

/// The instruments, in parameter-value order.
const INSTRUMENTS: &[std::borrow::Cow<'static, str>] = &[
    std::borrow::Cow::Borrowed("Shakuhachi"),
    std::borrow::Cow::Borrowed("Dizi"),
    std::borrow::Cow::Borrowed("Pan Flute"),
];

/// The ways of blowing, in parameter-value order.
const TECHNIQUES: &[std::borrow::Cow<'static, str>] = &[
    std::borrow::Cow::Borrowed("Normal"),
    std::borrow::Cow::Borrowed("Mura-iki"),
    std::borrow::Cow::Borrowed("Flutter"),
];

/// Which tube is being blown.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum Instrument {
    #[default]
    Shakuhachi,
    Dizi,
    PanFlute,
}

/// How it is being blown.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum Technique {
    /// A singing tone.
    #[default]
    Normal,
    /// *Mura-iki*, uneven breath: a blast of wind that the note comes out of.
    MuraIki,
    /// The tongue rolled against the breath.
    Flutter,
}

/// What sets one tube and its jet apart from another's.
#[derive(Clone, Copy, Debug)]
struct Bamboo {
    /// Whether the far end is plugged: the wave comes back once per half period, turned over.
    stopped: bool,
    /// Where the edge sits in the jet before the Embouchure control moves it, and how far the
    /// control does: how strong the even harmonics are.
    offset: f32,
    offset_reach: f32,
    /// Where the open end and the holes stop sending the wave back, at 600 Hz, and the power of
    /// the note it moves by.
    corner_hz: f32,
    corner_law: f32,
    /// How far the higher modes stand from a harmonic series: the round trip's extra delay at
    /// low frequencies, as a share of it.
    dispersion: f32,
    /// Where the jet stops following what steers it, as a multiple of the note.
    jet_corner: f32,
    /// How far over what the pipe needs to sound the jet is driven at no breath, and what a
    /// full breath adds as its square.
    over: f32,
    over_law: f32,
    /// How rough the jet is inside the pipe, and how much of its air is heard outside it.
    rough: f32,
    air: f32,
    /// The band the air outside is heard in.
    air_low: f32,
    air_high: f32,
    /// The broad resonance of the tube's walls and mouth, and its decibels at the softest and
    /// the hardest breath.
    body_hz: f32,
    body_q: f32,
    body_soft: f32,
    body_loud: f32,
    /// Decibels the hole favours the octave by at the softest and the hardest breath: a rim's
    /// obliquity and a wide window let more of it out than of the note.
    octave_soft: f32,
    octave_loud: f32,
    /// How deep a nod bends the start of a note, against the shakuhachi's.
    nod: f32,
    /// Cents the settled note stands off the length the filters alone would give it, which the
    /// player already knows: what the ear starts from.
    pull: f32,
    /// The middle of the instrument's range, where its level is measured from.
    register_hz: f32,
    /// Gain that brings each technique to the same loudness.
    level: [f32; 3],
    /// Litres a second in the jet at a full breath.
    litres: f32,
}

impl Bamboo {
    const fn of(instrument: Instrument) -> Self {
        match instrument {
            Instrument::Shakuhachi => Self {
                stopped: false,
                offset: 0.35,
                offset_reach: 0.65,
                corner_hz: 3_000.0,
                corner_law: 0.28,
                dispersion: 0.035,
                jet_corner: 1.98,
                over: 1.05,
                over_law: 0.78,
                rough: 1.15,
                air: 0.48,
                air_low: 1_500.0,
                air_high: 5_600.0,
                body_hz: 1_050.0,
                body_q: 0.7,
                body_soft: 0.0,
                body_loud: 2.5,
                octave_soft: 0.5,
                octave_loud: 2.5,
                nod: 1.0,
                pull: 1.0,
                register_hz: 392.0,
                level: [1.215, 1.168, 2.144],
                litres: 0.9,
            },
            Instrument::Dizi => Self {
                stopped: false,
                offset: 0.28,
                offset_reach: 0.44,
                corner_hz: 4_600.0,
                corner_law: 0.32,
                dispersion: 0.012,
                jet_corner: 2.20,
                over: 1.05,
                over_law: 1.28,
                rough: 0.80,
                air: 0.45,
                air_low: 2_500.0,
                air_high: 8_000.0,
                body_hz: 2_600.0,
                body_q: 0.8,
                body_soft: 0.0,
                body_loud: 4.0,
                octave_soft: 0.8,
                octave_loud: 5.6,
                nod: 0.75,
                pull: 1.5,
                register_hz: 587.0,
                level: [0.553, 0.546, 0.965],
                litres: 0.7,
            },
            Instrument::PanFlute => Self {
                stopped: true,
                offset: 0.10,
                offset_reach: 0.35,
                corner_hz: 4_200.0,
                corner_law: 0.35,
                dispersion: 0.012,
                jet_corner: 2.1,
                over: 1.05,
                over_law: 0.80,
                rough: 1.3,
                air: 1.2,
                air_low: 1_700.0,
                air_high: 7_000.0,
                body_hz: 800.0,
                body_q: 0.7,
                body_soft: 0.0,
                body_loud: 2.0,
                octave_soft: 0.0,
                octave_loud: 0.0,
                nod: 0.80,
                pull: 8.5,
                register_hz: 523.0,
                level: [0.697, 0.622, 1.208],
                litres: 0.8,
            },
        }
    }
}

impl Default for Bamboo {
    fn default() -> Self {
        Self::of(Instrument::Shakuhachi)
    }
}

/// Lowest note the pipe is long enough for.
const LOWEST_HZ: f32 = 20.0;
/// Scale of bore pressure in the picture a frontend draws.
const DISPLAY: f32 = 0.03;
/// Scale of what the instrument radiates.
const DRIVE: f32 = 8.0;
/// The internal rate the radiation and the noise are scaled at; at any other they are brought
/// to the level they have here.
const REFERENCE_RATE: f32 = 96_000.0;
/// How far a soft breath's wave, which falls away as the square of the breath once the jet is
/// barely over what the pipe needs, is brought back up toward falling with it; and the breath
/// it is measured from. The lips lean closer to the edge the softer they blow.
const EASED: f32 = 0.65;
const MIDDLING: f32 = 0.45;
/// The power of the note its level is brought down by. The air at the mouth is heard as fast as
/// it changes, which would have the top of the range six decibels an octave over the bottom;
/// this leaves it one and a half.
const REGISTER_LAW: f32 = 0.75;
/// How much of the returning wave the open mouth sends straight back down the pipe.
const MOUTH: f32 = 0.55;
/// What a round trip of the pipe keeps, before the far end takes its share.
const WALL: f32 = 0.93;
/// How much of the wave a note will settle to the tongue's release rings the pipe with, how
/// much of the breath is behind it by then, and the attack at which both are: a note swelled
/// into is hardly tongued at all.
const SEED: f32 = 0.6;
const POISED: f32 = 0.35;
const SEED_ATTACK: f32 = 0.04;
/// How much sooner than the breath reaches its height the pipe is heard at its own.
const ONSET: f32 = 0.3;
/// The seconds a player takes to let the breath go, and how much harder they blow until then.
const CHIFF_SECONDS: f32 = 0.03;
const CHIFF: f32 = 0.5;

/// How much of a period's measured error the player takes out at once, and the most they move
/// the note by, in cents.
const TRIM_GAIN: f32 = 0.10;
const TRIM_LIMIT: f32 = 80.0;
/// How wide the ear's resonator is, as a share of the note.
const EAR_WIDTH: f32 = 0.12;
/// Periods a new note sounds before the ear trusts what it hears.
const EAR_WAITS: f32 = 7.0;
/// Periods after a nod is over that its resonator still remembers it.
const EAR_NODS: f32 = 4.0;

/// The shallowest and the deepest nod, in cents, and the seconds each takes to rise out of.
const NOD_LEAST: f32 = 15.0;
const NOD_MOST: f32 = 35.0;
const NOD_QUICKEST: f32 = 0.035;
const NOD_SLOWEST: f32 = 0.070;
/// How much of the Vibrato control's semitones the pitch sways; the rest is heard as breath.
const SWAY: f32 = 0.35;

/// How much a rolled tongue takes away at each roll: of the breath, and of how far over what
/// the pipe needs to sound the jet is driven. Little of the second, or the pipe would stop.
const FLUTTER: f32 = 0.5;
const FLUTTER_UNDER: f32 = 0.05;
/// How much of what leaves the mouth of the pipe the tongue takes at each roll. A long pipe
/// rings on through a roll, and it is this that is heard of the tongue on a low note.
const FLUTTER_HEARD: f32 = 0.5;

/// Seconds a mura-iki blast takes to blow itself out, how loud it is outside the pipe and in,
/// and how much rougher the breath that goes on under the note is.
const BLAST_SECONDS: f32 = 0.085;
const BLAST: f32 = 1.5;
const BLAST_INSIDE: f32 = 5.0;
const GUSTY: f32 = 2.2;
/// Seconds the breath takes to cross a pan pipe's rim, and how loud that is.
const RIM_SECONDS: f32 = 0.018;
const RIM: f32 = 1.1;

/// The breath noise control's default, against which a breath drawn in is heard.
const DEFAULT_NOISE: f32 = 0.22;
/// How loud a breath drawn in is at the default breath noise.
const INHALE_LEVEL: f32 = 0.012;
/// How loud a fingertip closing its hole is at the Finger Noise control's top.
const KEY_LEVEL: f32 = 0.045;
const KEY_NOISE: f32 = 0.20;
/// A fingertip on a hole in a bamboo tube: a soft pat, the tube answering under it.
const FINGERTIPS: Mechanism = Mechanism {
    hz: 1_150.0,
    ring: 0.011,
    tick: 0.65,
};
/// The raft of pipes moved along the lip: lower and duller than a fingertip.
const RAFT: Mechanism = Mechanism {
    hz: 700.0,
    ring: 0.014,
    tick: 0.8,
};

/// Where the dimo rings against the note, and the hertz it is kept between.
const DIMO_RATIO: f32 = 3.2;
const DIMO_LOWEST: f32 = 1_400.0;
const DIMO_HIGHEST: f32 = 5_200.0;
/// The dimo's damping, as a fraction of critical, and how much stiffer it is a unit from rest.
const DIMO_DAMPING: f32 = 0.09;
const DIMO_STIFFENING: f32 = 1.0;
/// Where along the pipe the membrane sits, from the mouth.
const DIMO_PLACE: f32 = 0.36;
/// How hard the bore drives it, how loud it is, and how much of its motion the bore feels.
const DIMO_DRIVE: f32 = 3.2;
const DIMO_LEVEL: f32 = 1.1;
const DIMO_REACTION: f32 = 0.03;

pub(super) fn descriptors() -> Vec<ParamDescriptor> {
    vec![
        ParamDescriptor::percent(P_PRESSURE, "pressure", "Breath Pressure", 0.55),
        ParamDescriptor::percent(P_JET, "jet_shape", "Embouchure", 0.45),
        ParamDescriptor::percent(P_NOISE, "breath_noise", "Breath Noise", DEFAULT_NOISE),
        ParamDescriptor::percent(P_MEMBRANE, "membrane", "Dimo & Buzz", 0.50),
        ParamDescriptor::percent(P_NOD, "head_nod", "Meri Scoop", 0.30),
        ParamDescriptor::new(P_ATTACK, "attack", "Attack", 0.005, 0.4, 0.04)
            .with_unit(ParamUnit::Seconds)
            .with_curve(ParamValueCurve::Logarithmic),
        ParamDescriptor::new(P_RELEASE, "release", "Release", 0.01, 0.5, 0.08)
            .with_unit(ParamUnit::Seconds)
            .with_curve(ParamValueCurve::Logarithmic),
        ParamDescriptor::new(P_VIBRATO, "vibrato", "Vibrato", 0.0, 0.6, 0.12)
            .with_unit(ParamUnit::Semitones),
        ParamDescriptor::toggle(P_LEGATO, "legato", "Legato", false),
        ParamDescriptor::new(P_TECHNIQUE, "technique", "Technique", 0.0, 2.0, 0.0)
            .with_choices(TECHNIQUES),
        ParamDescriptor::new(P_INSTRUMENT, "instrument", "Instrument", 0.0, 2.0, 0.0)
            .with_choices(INSTRUMENTS),
        lungs::breathing(P_BREATHING, false),
        lungs::capacity(P_LUNGS),
        ParamDescriptor::percent(P_KEY_NOISE, "key_noise", "Finger Noise", KEY_NOISE),
    ]
}

/// The dimo: a skin over a hole in the bore, which rings, and stiffens the further it is pushed.
///
/// `a'' + 2ζω a' + ω²(a + βa³) = ω² p`, stepped so that the energy of the skin,
/// `½a'² + ω²(½a² + ¼βa⁴)` in the scheme's own terms, changes only by what the bore puts in and
/// the damping takes out. The stiffness is averaged over the steps either side and its cubic
/// part taken with the square of the step between them, which makes each step one division and
/// leaves nothing — no push, no pitch — that can run it away.
#[derive(Clone, Copy, Debug, Default)]
struct Dimo {
    now: f32,
    before: f32,
}

/// The dimo's constants for one control tick.
#[derive(Clone, Copy, Debug, Default)]
struct Skin {
    /// Half the square of the angle it turns in a sample, warped so that it rings in tune.
    stiffness: f32,
    damping: f32,
    /// Brings its movement between two samples to the size of its displacement.
    speed: f32,
}

impl Skin {
    fn tuned(hz: f32, rate: f32) -> Self {
        let turn = TAU * hz.min(rate * 0.2) / rate;
        Self {
            stiffness: 1.0 / turn.cos() - 1.0,
            damping: DIMO_DAMPING * turn,
            speed: 0.5 / turn.sin(),
        }
    }
}

impl Dimo {
    /// Pushes the skin with `pressure`, and returns how fast it moves, as the displacement a
    /// sine of that speed at its own pitch would have.
    #[inline]
    fn push(&mut self, skin: Skin, pressure: f32) -> f32 {
        let hold = skin.stiffness * (1.0 + DIMO_STIFFENING * self.now * self.now);
        let next = (2.0 * self.now - self.before * (1.0 - skin.damping + hold)
            + 2.0 * skin.stiffness * pressure)
            / (1.0 + skin.damping + hold);
        let speed = (next - self.before) * skin.speed;
        self.before = self.now;
        self.now = next;
        speed
    }
}

/// Samples by which an all-pass section with `coefficient` delays a sinusoid turning `turn`
/// radians a sample: its phase lag there over the frequency.
fn allpass_delay(coefficient: f32, turn: f32) -> f32 {
    let turn = turn.max(1.0e-4);
    let (sine, cosine) = turn.sin_cos();
    1.0 - 2.0 * (coefficient * sine).atan2(1.0 + coefficient * cosine) / turn
}

/// Seconds a nod of `depth`, from none to the deepest, takes to rise out of; none for none.
fn nod_seconds(depth: f32) -> f32 {
    if depth <= 0.0 {
        return 0.0;
    }
    NOD_QUICKEST + (NOD_SLOWEST - NOD_QUICKEST) * depth.min(1.0)
}

/// Cents a nod holds a note under its pitch `seconds` after it began: a smooth rise that is
/// over, exactly, a few hundredths of a second in.
fn nod(depth: f32, seconds: f32) -> f32 {
    if depth <= 0.0 {
        return 0.0;
    }
    let lasts = nod_seconds(depth);
    let depth = depth.min(1.0);
    // The last of the control's travel fades it out, so that none is reached without a step.
    let cents = (NOD_LEAST + (NOD_MOST - NOD_LEAST) * depth) * (depth / 0.05).min(1.0);
    let risen = (seconds / lasts).clamp(0.0, 1.0);
    -cents * (0.5 + 0.5 * (PI * risen).cos())
}

#[derive(Clone, Copy, Debug, Default)]
struct Settings {
    pressure: f32,
    jet: f32,
    noise: f32,
    membrane: f32,
    nod: f32,
    attack: f32,
    release: f32,
    /// Semitones of the vibrato control.
    vibrato: f32,
    technique: Technique,
    instrument: Instrument,
    bamboo: Bamboo,
    /// Litres a chest holds that a player can use, when they have to breathe.
    lungs: Option<f32>,
    key_noise: f32,
}

/// What a voice needs for one control tick.
#[derive(Clone, Copy, Debug, Default)]
struct Wind {
    /// How much air the jet carries, which is the most it can put into the pipe.
    breath: f32,
    ramp: f32,
    /// Where the edge sits in the jet, off its centre, and what that alone lets in.
    offset: f32,
    rest: f32,
    /// How strongly the returning wave deflects the jet.
    gain: f32,
    /// Roughness of the jet, and the pole of each stage of its smoothing.
    noise: f32,
    smooth: f32,
    /// How much of the way the jet moves each sample toward what steers it.
    sway: f32,
    /// How far the tongue leaves the mouth of the pipe open, and how fast, a host sample, the
    /// note comes away from it.
    open: f32,
    onset: f32,
    /// Pole of the far end's low-pass, and what the round trip keeps, with its sign.
    pole: f32,
    reflection: f32,
    /// The all-pass that spreads the pipe's modes.
    spread: f32,
    /// How far the skin is driven, how loud it is heard and how much the bore feels it.
    skin: Skin,
    drive: f32,
    buzz: f32,
    reaction: f32,
    /// Air heard outside the pipe: with the breath, in puffs as the jet crosses the edge, and
    /// at the start of a note whatever the breath is by then.
    air: f32,
    grit: f32,
    burst: f32,
    air_hp: f32,
    air_lp: f32,
    /// Brings the change between two samples to what it is at the reference rate.
    slope: f32,
    loudness: f32,
}

#[derive(Clone, Debug)]
struct Voice {
    /// The wave on its way along the pipe and back.
    pipe: Line,
    /// The jet on its way across the hole.
    jet: Line,
    low: f32,
    /// The all-pass section's last input and output.
    mode: [f32; 2],
    breath: f32,
    /// The last sample put into the pipe, for the radiated difference.
    last: f32,
    hiss: [f32; 2],
    air_hp: f32,
    air_prev: f32,
    air_lp: f32,
    /// The jet as the edge meets it: what crossed the hole, less its fastest wobbles.
    swing: f32,
    /// How far the note has come away from the tongue.
    onset: f32,
    dimo: Dimo,
    ear: Ear,
    /// Cents the pipe is played under the note, and the note as the ear's resonator lags it.
    trim: f32,
    aim: f32,
    /// Control ticks since the pitch last jumped, for how soon the ear is trusted.
    settled: usize,
    pipe_delay: f32,
    pipe_step: f32,
    jet_delay: f32,
    jet_step: f32,
    oversampling: usize,
    decimator: Decimator,
    blocker: DcBlocker,
    body: Biquad,
    octave: Biquad,
    loudness: f32,
    /// What was sounding here when the voice was taken for this note.
    declick: Declick,
    heard: f32,
    key: f32,
    /// The key a slurred line is sounding, which portamento slides toward a new one.
    slid: f32,
    pitch: f32,
    velocity: f32,
    sounding: bool,
    held: bool,
    pan: f32,
    pan_now: f32,
    mute: Mute,
    wind: Wind,
    vibrato: f32,
    vibrato_rate: f32,
    drift: f32,
    noise: Noise,
    /// Control ticks since the note was last started, by its key or after a breath.
    spoke: usize,
    /// What the jet carried, summed over the internal samples since the last control tick.
    blown: f32,
    /// The share of the breath asked for that the player's chest keeps up.
    support: f32,
    agility: f32,
    level: f32,
}

impl Default for Voice {
    fn default() -> Self {
        Self {
            pipe: Line::default(),
            jet: Line::default(),
            low: 0.0,
            mode: [0.0; 2],
            breath: 0.0,
            last: 0.0,
            hiss: [0.0; 2],
            air_hp: 0.0,
            air_prev: 0.0,
            air_lp: 0.0,
            swing: 0.0,
            onset: 0.0,
            dimo: Dimo::default(),
            ear: Ear::default(),
            trim: 0.0,
            aim: 440.0,
            settled: 0,
            pipe_delay: 0.0,
            pipe_step: 0.0,
            jet_delay: 0.0,
            jet_step: 0.0,
            oversampling: 1,
            decimator: Decimator::default(),
            blocker: DcBlocker::default(),
            body: Biquad::default(),
            octave: Biquad::default(),
            loudness: 0.0,
            declick: Declick::default(),
            heard: 0.0,
            key: 69.0,
            slid: 69.0,
            pitch: 69.0,
            velocity: 0.0,
            sounding: false,
            held: false,
            pan: 0.0,
            pan_now: 0.0,
            mute: Mute::default(),
            wind: Wind::default(),
            vibrato: 0.0,
            vibrato_rate: 5.0,
            drift: 0.0,
            noise: Noise::default(),
            spoke: 0,
            blown: 0.0,
            support: 1.0,
            agility: 0.0,
            level: 0.0,
        }
    }
}

impl Voice {
    fn clear(&mut self) {
        self.pipe.clear();
        self.jet.clear();
        self.low = 0.0;
        self.mode = [0.0; 2];
        self.breath = 0.0;
        self.last = 0.0;
        self.hiss = [0.0; 2];
        self.air_hp = 0.0;
        self.air_prev = 0.0;
        self.air_lp = 0.0;
        self.swing = 0.0;
        self.onset = 0.0;
        self.dimo = Dimo::default();
        self.ear.clear();
        self.trim = 0.0;
        self.settled = 0;
        self.pipe_delay = 0.0;
        self.jet_delay = 0.0;
        self.drift = 0.0;
        self.body.reset();
        self.octave.reset();
        self.decimator.reset();
    }

    /// Lets the breath at the lips go: `poised` of it already there, and a wave in the pipe and
    /// the jet `strength` of the one the note will settle to.
    ///
    /// A pipe left to find its own note from a hiss may take a dozen periods over it, or find
    /// the twelfth first; a tongue starts it at the note fingered.
    fn tongue(&mut self, period: f32, returned: f32, poised: f32, strength: f32) {
        self.breath = self.breath.max(poised * self.wind.breath);
        self.onset = 0.0;
        let height = strength * self.wind.breath;
        let turn = TAU / period.max(4.0);
        let samples = (period.ceil() as usize + 4).min(self.pipe.reach() as usize);
        for back in (1..=samples).rev() {
            let wave = -height * (turn * back as f32).sin();
            self.pipe.write(wave);
            self.jet.write(returned * wave);
            self.last = wave;
        }
    }

    /// One internal sample. Returns what leaves the instrument.
    #[inline]
    fn step(&mut self) -> f32 {
        let wind = self.wind;
        self.pipe_delay += self.pipe_step;
        self.jet_delay += self.jet_step;
        let back = self.pipe.read(self.pipe_delay);
        // The nodes and the flare of the far end send the high part of the wave back sooner.
        let [entered, left] = self.mode;
        let spread = wind.spread * (back - left) + entered;
        self.mode = [back, spread];
        self.low += (1.0 - wind.pole) * (spread - self.low);
        let returning = wind.reflection * self.low;
        self.breath += (wind.breath - self.breath) * wind.ramp;
        self.blown += self.breath;
        // The jet as it reaches the edge: what left the lips half a period ago.
        let arriving = self.jet.read(self.jet_delay);
        let white = self.noise.next();
        let air_hp = wind.air_hp * (self.air_hp + white - self.air_prev);
        self.air_prev = white;
        self.air_hp = air_hp;
        self.air_lp += (1.0 - wind.air_lp) * (air_hp - self.air_lp);
        let (mut into, mut crossing) = (MOUTH * returning, 0.0);
        if self.breath < 1.0e-6 {
            // No jet, no turbulence, nothing fed in: the pipe only rings down.
            self.jet.write(0.0);
        } else {
            let [first, second] = &mut self.hiss;
            *first += wind.smooth * (white - *first);
            *second += wind.smooth * (*first - *second);
            // The sloshing air pushes the jet where it leaves the lips; it reaches the edge
            // later, less the quick wobbles a jet does not carry.
            self.jet
                .write(returning + wind.noise * self.breath * *second);
            self.swing += wind.sway * (arriving - self.swing);
            // A jet wholly inside or wholly outside can do no more: the share that goes in
            // saturates either way, measured from where the edge splits it at rest.
            crossing = wind.rest - (wind.gain * self.swing / self.breath + wind.offset).tanh();
            into += self.breath * crossing;
        }
        let mut buzz = 0.0;
        if wind.drive > 0.0 {
            // The pressure under the skin: the wave going out less the one coming back, which
            // makes the open ends the nodes they are.
            let along = 0.5 * DIMO_PLACE * self.pipe_delay;
            let under = self.pipe.read(along) - self.pipe.read(self.pipe_delay - along);
            let speed = self.dimo.push(wind.skin, wind.drive * under);
            into -= wind.reaction * speed;
            buzz = wind.buzz * speed;
        }
        self.pipe.write(into);
        self.ear.hear(into);
        // What is heard is the air moving in and out of the hole — the change in what is there —
        // with the skin's own motion and the breath that never went in.
        let radiated = (into - self.last) * wind.slope;
        self.last = into;
        let air = self.breath * (wind.air + wind.grit * crossing * crossing) + wind.burst;
        radiated + buzz + air * self.air_lp
    }

    /// One host sample, from as many internal ones as the note was started with.
    #[inline]
    fn sample(&mut self) -> f32 {
        if self.oversampling == 2 {
            let first = self.step();
            let second = self.step();
            self.decimator.process(first, second)
        } else {
            self.step()
        }
    }
}

/// The bamboo winds.
pub(super) struct BambooWinds {
    rate: f32,
    settings: Settings,
    performance: Performance,
    voices: Vec<Voice>,
    pan_step: f32,
    expression: f32,
    /// What air the players have.
    lungs: Lungs,
    /// Their fingers on the holes, and their breaths.
    fingers: Fingers,
}

impl BambooWinds {
    pub(super) fn new() -> Self {
        Self {
            rate: 48_000.0,
            settings: Settings::default(),
            performance: Performance::default(),
            voices: Vec::new(),
            pan_step: 1.0,
            expression: 1.0,
            lungs: Lungs::default(),
            fingers: Fingers::default(),
        }
    }

    /// Takes what voice `index` has blown for a control tick of `seconds` out of its player's
    /// chest. Returns `true` when the player has breathed in and is to start the note again.
    fn blow(&mut self, index: usize, seconds: f32) -> bool {
        let settings = self.settings;
        let Some(voice) = self.voices.get_mut(index) else {
            return false;
        };
        let flow = std::mem::take(&mut voice.blown) / (TICK * voice.oversampling) as f32;
        let gusty = if settings.technique == Technique::MuraIki {
            1.5
        } else {
            1.0
        };
        let litres = flow * settings.bamboo.litres * gusty * seconds;
        let asked = self.performance.speaking() > 0.0;
        let air = self
            .lungs
            .blow(index, litres, settings.lungs, asked, seconds);
        voice.support = air.support;
        air.again
    }

    /// The player's fingers, or the raft of pipes, are set for `note`.
    fn finger(&mut self, index: usize, note: &Note) {
        let mechanism = if self.settings.instrument == Instrument::PanFlute {
            RAFT
        } else {
            FINGERTIPS
        };
        let level = KEY_LEVEL * self.settings.key_noise;
        let player = self.lungs.player(index);
        self.fingers.finger(
            player,
            note.pitch,
            Some(mechanism),
            level,
            note.pan,
            note.seed,
        );
    }

    fn oversampling(&self, quality: Quality) -> usize {
        if quality == Quality::Draft || self.rate >= 88_200.0 {
            1
        } else {
            2
        }
    }

    fn conduct(&mut self, index: usize, start: bool) {
        let (settings, rate, performance) = (self.settings, self.rate, self.performance);
        let expression = self.expression;
        let Some(voice) = self.voices.get_mut(index) else {
            return;
        };
        let bamboo = settings.bamboo;
        let internal = rate * voice.oversampling as f32;
        let ticks_per_second = rate / TICK as f32;
        if start {
            voice.slid = voice.key;
        } else {
            super::slide(&mut voice.slid, voice.key, &performance, ticks_per_second);
        }
        let target = voice.slid + performance.bend;
        if start {
            voice.pitch = target;
        } else {
            let glide_tau = if performance.portamento { 0.015 } else { 0.003 };
            voice.pitch +=
                (target - voice.pitch) * (1.0 - (-1.0 / (glide_tau * ticks_per_second)).exp());
        }
        let seconds = voice.spoke as f32 / ticks_per_second;

        // The vibrato is the breath's before it is the pitch's, and blooms on a held note.
        let bloom = ((seconds - 0.2) / 0.4).clamp(0.0, 1.0);
        let bloom = bloom * bloom * (3.0 - 2.0 * bloom);
        let sway = (settings.vibrato + 0.4 * performance.modulation) * bloom;
        voice.vibrato =
            (voice.vibrato + voice.vibrato_rate * (0.92 + 0.08 * bloom) / ticks_per_second).fract();
        let wave = (TAU * voice.vibrato).sin();
        voice.drift += (voice.noise.next() * 2.0 - voice.drift) * 0.02;
        let asked = settings.pressure
            * (0.1 + 0.9 * voice.velocity)
            * (0.25 + 0.75 * expression)
            * performance.breath.clamp(0.0, 1.0);
        let breath =
            (asked * voice.support * (1.0 + (1.2 * sway).min(0.32) * wave)).clamp(0.0, 1.0);
        let scoop = nod(settings.nod, seconds) * bamboo.nod * (1.0 - 0.6 * voice.agility);
        let cents = voice.drift + 100.0 * SWAY * sway * wave + scoop;
        let fundamental = hertz(voice.pitch + cents / 100.0).clamp(LOWEST_HZ, internal * 0.2);

        let brisk = settings.attack * (1.0 - 0.42 * voice.agility);
        let (roll, attack) = if settings.technique == Technique::Flutter {
            let rolls = super::FLUTTER_HZ + 2.0 * (voice.vibrato_rate - 5.0);
            (
                super::flutter(seconds, rolls, FLUTTER),
                brisk.min(super::FLUTTER_TURN),
            )
        } else {
            (1.0, brisk)
        };
        let effort = breath;
        let breath = breath * roll;
        let blowing = voice.held && voice.support > 0.0;
        let time = if blowing {
            attack
        } else {
            (settings.release * 0.3).max(0.004)
        };

        // The far end, and what its filters keep of the round trip.
        let corner = (bamboo.corner_hz * (fundamental / 600.0).powf(bamboo.corner_law))
            .max(2.5 * fundamental);
        let pole = lowpass_pole(corner, internal);
        let turn = TAU * fundamental / internal;
        let period = internal / fundamental;
        let trip = if bamboo.stopped { 0.5 * period } else { period };
        let low = (bamboo.dispersion * trip).clamp(1.0, 8.0);
        let spread = (1.0 - low) / (1.0 + low);

        // The top of the range thins out: less of the jet is offered to a short pipe's modes.
        let high = ((voice.pitch - 74.0) / 20.0).clamp(0.0, 1.0);
        let offset = (bamboo.offset + bamboo.offset_reach * settings.jet) * (1.0 - 0.35 * high);
        let profile = (1.0 - offset.tanh().powi(2)).max(0.2);
        let jet_corner = bamboo.jet_corner * (1.0 - 0.25 * high) * fundamental;
        let jet_pole = lowpass_pole(jet_corner, internal);
        let grit = if settings.instrument == Instrument::Shakuhachi {
            settings.membrane
        } else {
            0.0
        };
        // How strongly the jet must be deflected for the pipe to sound at all, which is what a
        // round trip loses, through the part of the jet's profile the edge meets; and how far
        // over that it is, which is what makes a hard-blown note bright.
        let threshold = (1.0 / (WALL * lowpass_gain(pole, turn)) - MOUTH).max(0.05)
            / (profile * lowpass_gain(jet_pole, turn));
        let over = ((bamboo.over
            + bamboo.over_law * (1.0 + 0.5 * grit) * (1.0 - 0.45 * high) * effort * effort)
            * (1.0 - FLUTTER_UNDER * (1.0 - roll) / FLUTTER))
            .max(1.02);
        let chiff = 1.0 + CHIFF * (-seconds / CHIFF_SECONDS).exp();

        // The air that goes past the pipe. It is as loud in any band whatever the rate.
        let density = (internal / REFERENCE_RATE).sqrt();
        let mura = settings.technique == Technique::MuraIki;
        let gusts = if mura { GUSTY } else { 1.0 };
        let airy = bamboo.air * density;
        // A burst rises in a couple of milliseconds, and a note swelled into has none.
        let burst = |lasts: f32| {
            let abrupt = (0.05 / settings.attack.max(0.005)).min(1.0);
            abrupt * (1.0 - (-seconds / 0.002).exp()) * (-seconds / lasts).exp()
        };
        let mut blast = 0.0;
        if mura {
            blast += BLAST * (0.35 + settings.noise) * burst(BLAST_SECONDS);
        }
        if settings.instrument == Instrument::PanFlute {
            blast += RIM * settings.membrane * burst(RIM_SECONDS);
        }
        let inside = if mura {
            GUSTY + BLAST_INSIDE * burst(BLAST_SECONDS)
        } else {
            1.0
        };
        let speaking = performance.speaking();

        let dimo = settings.instrument == Instrument::Dizi && settings.membrane > 0.0;
        let hard = effort.min(1.0);
        voice.body.set_coefficients(BiquadCoefficients::peaking(
            f64::from(rate),
            bamboo.body_hz.min(rate * 0.4),
            bamboo.body_q,
            bamboo.body_soft + (bamboo.body_loud - bamboo.body_soft) * hard,
        ));
        voice.octave.set_coefficients(BiquadCoefficients::peaking(
            f64::from(rate),
            (2.0 * fundamental).min(rate * 0.4),
            2.5,
            bamboo.octave_soft + (bamboo.octave_loud - bamboo.octave_soft) * hard,
        ));
        voice.wind = Wind {
            breath: if blowing { breath } else { 0.0 },
            ramp: 1.0 - (-1.0 / (time.max(0.001) * internal)).exp(),
            offset,
            rest: offset.tanh(),
            gain: threshold * over * chiff * speaking,
            noise: (0.006 + settings.noise * 0.16) * bamboo.rough * inside * density,
            smooth: 1.0 - lowpass_pole(3_200.0, internal),
            sway: 1.0 - jet_pole,
            open: 1.0 - FLUTTER_HEARD * (1.0 - roll) / FLUTTER,
            onset: 1.0 - (-1.0 / ((ONSET * attack).max(0.001) * rate)).exp(),
            pole,
            reflection: if bamboo.stopped { -WALL } else { WALL },
            spread,
            skin: if dimo {
                Skin::tuned(
                    (DIMO_RATIO * fundamental).clamp(DIMO_LOWEST, DIMO_HIGHEST),
                    internal,
                )
            } else {
                Skin::default()
            },
            drive: if dimo {
                DIMO_DRIVE * (0.35 + 0.65 * settings.membrane)
            } else {
                0.0
            },
            // Past the note whose skin is as tight as it goes, it is heard no louder for being
            // driven faster than it can follow.
            buzz: DIMO_LEVEL
                * settings.membrane.powf(0.7)
                * TAU
                * fundamental.min(DIMO_HIGHEST / DIMO_RATIO)
                / REFERENCE_RATE,
            reaction: DIMO_REACTION * settings.membrane * 2.0 * DIMO_DAMPING / DIMO_DRIVE,
            air: settings.noise * airy * gusts * 0.045,
            grit: grit * airy * gusts * 0.03,
            burst: if blowing {
                blast * airy * effort * speaking * 0.10
            } else {
                0.0
            },
            air_hp: lowpass_pole(bamboo.air_low.min(internal * 0.35), internal),
            air_lp: lowpass_pole(bamboo.air_high.min(internal * 0.42), internal),
            slope: internal / REFERENCE_RATE,
            loudness: bamboo.level[settings.technique as usize]
                * (asked / MIDDLING).max(0.05).powf(-EASED)
                * (bamboo.register_hz / fundamental)
                    .powf(REGISTER_LAW)
                    .clamp(0.03, 4.0),
        };

        // What the curve and the harmonics it makes pull the note by, the player hears.
        voice.settled += 1;
        let tick = 1.0 / ticks_per_second;
        if start {
            voice.trim = bamboo.pull;
            voice.aim = fundamental;
        } else {
            // The resonator the ear listens through lags a moving note, and so must what it is
            // held against.
            let lag = (1.0 / (PI * EAR_WIDTH) + 0.5) / fundamental;
            voice.aim += (fundamental - voice.aim) * (1.0 - (-tick / lag).exp());
        }
        voice.ear.tune(fundamental, EAR_WIDTH, internal);
        // A nod is meant, and is not to be corrected; nor is a note whose resonator is still
        // filling to be believed.
        let nodded = (seconds - nod_seconds(settings.nod)) * fundamental > EAR_NODS;
        let waited = voice.settled as f32 * tick * fundamental > EAR_WAITS;
        if voice.held && voice.level > 1.0e-4 && waited && nodded {
            voice
                .ear
                .correct(&mut voice.trim, voice.aim, TRIM_GAIN, TRIM_LIMIT, internal);
        }
        let played = fundamental * (-voice.trim / 1200.0).exp2();
        // The pipe sounds the note whose period — or half of it, stopped — is one trip along it
        // and back, less what the far end's filters keep; the jet crosses in half a period.
        let trip = trip * fundamental / played.max(1.0);
        let pipe = (trip - lowpass_delay(pole, turn) - allpass_delay(spread, turn))
            .clamp(2.0, voice.pipe.reach());
        let jet = (period * 0.5 - lowpass_delay(jet_pole, turn)).clamp(2.0, voice.jet.reach());
        if start || voice.pipe_delay == 0.0 {
            voice.pipe_delay = pipe;
            voice.jet_delay = jet;
            voice.pipe_step = 0.0;
            voice.jet_step = 0.0;
        } else {
            let steps = (TICK * voice.oversampling) as f32;
            voice.pipe_step = (pipe - voice.pipe_delay) / steps;
            voice.jet_step = (jet - voice.jet_delay) / steps;
        }
    }
}

impl BambooWinds {
    /// Begins the note voice `index` has been given on an empty pipe, whatever was sounding
    /// there fading out beside it.
    fn begin(&mut self, index: usize) {
        let rate = self.rate;
        let Some(voice) = self.voices.get_mut(index) else {
            return;
        };
        let left = if voice.sounding { voice.heard } else { 0.0 };
        voice.clear();
        voice.declick = Declick::from(left, rate);
        voice.blocker = DcBlocker::new(12.0, rate);
        voice.heard = 0.0;
        voice.sounding = true;
        voice.held = true;
        voice.mute.open();
        voice.spoke = 0;
        voice.level = 1.0;
        self.conduct(index, true);
        if let Some(voice) = self.voices.get_mut(index) {
            voice.loudness = voice.wind.loudness;
        }
        self.tongue(index);
    }

    /// Tongues voice `index`: in a run of short notes with more of the breath already poised.
    fn tongue(&mut self, index: usize) {
        if let Some(voice) = self.voices.get_mut(index) {
            let abrupt = (SEED_ATTACK / self.settings.attack.max(0.001)).min(1.0);
            let internal = self.rate * voice.oversampling as f32;
            let period = internal / voice.aim.max(LOWEST_HZ);
            let returned = WALL * lowpass_gain(voice.wind.pole, TAU / period);
            let poised = (POISED + (1.0 - POISED) * 0.5 * voice.agility) * abrupt;
            voice.tongue(period, returned, poised, SEED * abrupt);
        }
    }
}

impl Engine for BambooWinds {
    fn prepare(&mut self, rate: f32, voices: usize) {
        self.rate = rate;
        let internal = rate * self.oversampling(Quality::High) as f32;
        let longest = (internal / LOWEST_HZ).ceil() as usize;
        self.voices = (0..voices)
            .map(|_| {
                let mut voice = Voice::default();
                voice.pipe.prepare(longest);
                voice.jet.prepare(longest / 2);
                voice
            })
            .collect();
        self.lungs.prepare(voices);
        self.fingers.prepare(rate, voices);
        self.pan_step = 1.0 - (-1.0 / (0.010 * rate)).exp();
        self.reset();
    }

    fn reset(&mut self) {
        for voice in &mut self.voices {
            voice.clear();
            voice.sounding = false;
            voice.held = false;
            voice.mute.open();
            voice.declick = Declick::default();
            voice.heard = 0.0;
            voice.level = 0.0;
            voice.noise = Noise::default();
        }
        self.lungs.reset();
        self.fingers.reset();
        self.expression = self.performance.expression;
    }

    fn configure(&mut self, params: &ParamBank) {
        let instrument = match params.at(P_INSTRUMENT).round() as i32 {
            1 => Instrument::Dizi,
            2 => Instrument::PanFlute,
            _ => Instrument::Shakuhachi,
        };
        let another = self.settings.instrument != instrument;
        self.settings = Settings {
            pressure: params.at(P_PRESSURE),
            jet: params.at(P_JET),
            noise: params.at(P_NOISE),
            membrane: params.at(P_MEMBRANE),
            nod: params.at(P_NOD),
            attack: params.at(P_ATTACK),
            release: params.at(P_RELEASE),
            vibrato: params.at(P_VIBRATO),
            technique: match params.at(P_TECHNIQUE).round() as i32 {
                1 => Technique::MuraIki,
                2 => Technique::Flutter,
                _ => Technique::Normal,
            },
            instrument,
            bamboo: Bamboo::of(instrument),
            lungs: (params.at(P_BREATHING) >= 0.5).then(|| params.at(P_LUNGS)),
            key_noise: params.at(P_KEY_NOISE),
        };
        if another {
            // The wave in one tube means nothing in another: a held note is begun again on the
            // new one, and one already let go is not.
            for index in 0..self.voices.len() {
                let voice = &mut self.voices[index];
                if voice.sounding && voice.held {
                    self.begin(index);
                } else if voice.sounding {
                    voice.mute.close(self.rate);
                }
            }
        }
    }

    fn start(&mut self, index: usize, note: &Note, quality: Quality) {
        let rate = self.rate;
        let oversampling = self.oversampling(quality);
        let width = self.performance.width;
        let (support, agility) = self
            .lungs
            .start_paced(index, note.pitch, TICK as f32 / rate);
        self.finger(index, note);
        let Some(voice) = self.voices.get_mut(index) else {
            return;
        };
        voice.key = note.pitch;
        voice.velocity = note.velocity;
        voice.oversampling = oversampling;
        voice.pan = note.pan;
        voice.pan_now = note.pan * width;
        voice.blown = 0.0;
        voice.support = support;
        voice.agility = agility;
        voice.noise.seed(note.seed);
        voice.vibrato = 0.0;
        voice.vibrato_rate = 4.7 + 0.6 * voice.noise.next().abs();
        self.begin(index);
    }

    fn glide(&mut self, index: usize, note: &Note) -> bool {
        let Some(voice) = self.voices.get_mut(index) else {
            return false;
        };
        if !voice.sounding {
            return false;
        }
        if (note.pitch - voice.key).abs() >= 0.5 {
            // What the ear's resonator still holds is the note before.
            voice.ear.clear();
            voice.settled = 0;
        }
        voice.key = note.pitch;
        voice.velocity = note.velocity;
        voice.held = true;
        self.lungs.slur(index, note.pitch);
        self.finger(index, note);
        true
    }

    fn stop(&mut self, index: usize) {
        if let Some(voice) = self.voices.get_mut(index) {
            voice.held = false;
        }
        self.lungs.release(index);
    }

    fn silence(&mut self, index: usize) {
        let rate = self.rate;
        if let Some(voice) = self.voices.get_mut(index) {
            voice.held = false;
            voice.mute.close(rate);
        }
        self.lungs.release(index);
    }

    fn perform(&mut self, performance: &Performance) {
        self.performance = *performance;
    }

    fn render(&mut self, mid: &mut [f32], side: &mut [f32], tick: bool) {
        let frames = mid.len().min(side.len()).min(TICK);
        let width = self.performance.width;
        if tick {
            // Breath follows the expression pedal over a couple of hundredths of a second.
            let follow = 1.0 - (-1.0 / (0.02 * self.rate / TICK as f32)).exp();
            self.expression += (self.performance.expression - self.expression) * follow;
            let seconds = TICK as f32 / self.rate;
            self.lungs.tick();
            let breath = INHALE_LEVEL * self.settings.noise / DEFAULT_NOISE;
            let (lungs, capacity) = (&self.lungs, self.settings.lungs);
            self.fingers.tick(lungs, capacity, seconds, breath);
            for index in 0..self.voices.len() {
                let voice = &mut self.voices[index];
                if !voice.sounding {
                    continue;
                }
                voice.spoke += 1;
                if voice.mute.is_closed() || (!voice.held && voice.level < 2.0e-5) {
                    voice.sounding = false;
                    continue;
                }
                voice.level *= 0.9;
                let again = self.blow(index, seconds);
                if again {
                    self.voices[index].spoke = 0;
                }
                self.conduct(index, false);
                if again {
                    self.tongue(index);
                }
            }
        }
        for voice in self.voices.iter_mut().filter(|voice| voice.sounding) {
            let target = voice.pan * width;
            for (to_mid, to_side) in mid.iter_mut().zip(side.iter_mut()).take(frames) {
                let heard = voice.sample();
                let heard = voice
                    .octave
                    .process_sample(voice.body.process_sample(heard));
                voice.loudness += (voice.wind.loudness - voice.loudness) * self.pan_step;
                voice.onset += (voice.wind.open - voice.onset) * voice.wind.onset;
                let heard = voice.blocker.next(heard)
                    * voice.mute.next()
                    * DRIVE
                    * voice.loudness
                    * voice.onset
                    + voice.declick.next();
                voice.heard = heard;
                voice.pan_now += (target - voice.pan_now) * self.pan_step;
                voice.level = voice.level.max(heard.abs());
                *to_mid += heard;
                *to_side += heard * voice.pan_now;
            }
        }
        self.fingers
            .render(&mut mid[..frames], &mut side[..frames], width);
    }

    fn level(&self, index: usize) -> f32 {
        self.voices
            .get(index)
            .filter(|voice| voice.sounding)
            .map_or(0.0, |voice| voice.level.clamp(1.0e-6, 1.0))
    }

    fn is_held(&self, index: usize) -> bool {
        self.voices.get(index).is_some_and(|voice| voice.held)
    }

    fn pressure(&self) -> f32 {
        self.settings.pressure
    }

    fn observe(&self, index: usize, picture: &mut MotionVoice) {
        let Some(voice) = self.voices.get(index) else {
            return;
        };
        picture.level = self.level(index);
        picture.contact = 0.0;
        picture.excitation = voice.breath;
        // Pressure along the pipe. An open end turns the wave over, so what comes back is taken
        // from what goes out and both ends are nodes; a plugged one does not, and the pressure
        // is greatest there.
        let delay = voice.pipe_delay.max(4.0);
        let turned = if voice.wind.reflection < 0.0 {
            1.0
        } else {
            -1.0
        };
        let count = picture.points.len();
        for (at, point) in picture.points.iter_mut().enumerate() {
            let x = at as f32 / (count - 1) as f32;
            let out = voice.pipe.read(2.0 + x * (delay * 0.5 - 2.0).max(0.0));
            let back = voice.pipe.read(delay - x * delay * 0.5);
            *point = (out + turned * back) * DISPLAY;
        }
        picture.modes = [0.0; auris_core::motion::MOTION_MODES];
        // What steered the jet through the last period is still crossing the hole behind what
        // has arrived: where each part of it met the edge is where it will.
        let period = if turned > 0.0 { 2.0 * delay } else { delay };
        let reach = voice.jet.reach() - voice.jet_delay - 2.0;
        let seen = period.min(reach).max(4.0);
        let breath = voice.breath.max(1.0e-4);
        for (index, sample) in picture.scope.iter_mut().enumerate() {
            let back = seen * (1.0 - index as f32 / MOTION_SCOPE as f32);
            let steered = voice.jet.read(voice.jet_delay + back) / breath;
            *sample = -(voice.wind.gain * steered + voice.wind.offset).tanh();
        }
        harmonics(
            |along| voice.pipe.read((period * (1.0 - along)).max(2.0)) * DISPLAY,
            &mut picture.partials,
        );
    }
}

#[cfg(test)]
mod tests {
    use auris_core::plugin::pitch_to_hz;
    use auris_core::{
        AudioBuffer, Instrument as _, NoteEvent, Parameterized, PrepareContext, ProcessContext,
    };

    use super::super::{Model, Physical};
    use super::*;
    use crate::level_reference::{REFERENCE_LUFS, phrase, render};
    use crate::test_support::{
        Rig, band_amplitude, count_allocations, goertzel, max_step, peak, peak_db, rms,
    };

    const NAMES: [&str; 3] = ["Shakuhachi", "Dizi", "Pan Flute"];
    const SHAKUHACHI: usize = 0;
    const DIZI: usize = 1;
    const PAN_FLUTE: usize = 2;
    const MURA_IKI: f32 = 1.0;
    const FLUTTERED: f32 = 2.0;

    /// Instrument number `which` with a steady breath, and `settings` over that.
    fn blown(which: usize, settings: &[(&str, f32)]) -> Physical {
        let mut instrument = Physical::new(Model::Shakuhachi);
        let steady = [("instrument", which as f32), ("vibrato", 0.0)];
        for (key, value) in steady.iter().chain(settings) {
            assert!(instrument.set_param_by_key(key, *value), "{key}");
        }
        instrument
    }

    fn rig(which: usize, settings: &[(&str, f32)]) -> Rig {
        Rig::new(Box::new(blown(which, settings)), 48_000.0, 256, 2)
    }

    fn on(pitch: u8, velocity: f32) -> NoteEvent {
        NoteEvent::note_on(0, pitch, velocity)
    }

    fn off(frame: u32, key: u8) -> NoteEvent {
        NoteEvent::NoteOff { frame, key }
    }

    fn hz(pitch: u8) -> f64 {
        f64::from(pitch_to_hz(f32::from(pitch)))
    }

    fn db(samples: &[f32]) -> f64 {
        20.0 * f64::from(rms(samples)).max(1.0e-12).log10()
    }

    /// Cents from `pitch` at which a held note's fundamental peaks, to a twentieth of one: a
    /// coarse search and a fine one inside it.
    fn cents_off(samples: &[f32], rate: f64, pitch: u8) -> f64 {
        let best = |from: f64, step: f64, count: i32| {
            (-count..=count)
                .map(|n| from + step * f64::from(n))
                .max_by(|a, b| {
                    let at =
                        |cents: f64| goertzel(samples, rate, hz(pitch) * (cents / 1200.0).exp2());
                    at(*a).total_cmp(&at(*b))
                })
                .unwrap()
        };
        let near = best(0.0, 3.0, 20);
        best(near, 0.05, 60)
    }

    /// How much of `samples` is at `hz`, through a Hann window, which keeps a note's own
    /// harmonics out of what is measured between them.
    fn windowed(samples: &[f32], hz: f64) -> f64 {
        let last = (samples.len() - 1) as f64;
        let shaped: Vec<f32> = samples
            .iter()
            .enumerate()
            .map(|(n, sample)| {
                let turn = std::f64::consts::TAU * n as f64 / last;
                (f64::from(*sample) * (1.0 - turn.cos())) as f32
            })
            .collect();
        goertzel(&shaped, 48_000.0, hz)
    }

    /// Decibels of the first `count` harmonics of `pitch` against the first.
    fn harmonics_db(samples: &[f32], pitch: u8, count: usize) -> Vec<f64> {
        let first = windowed(samples, hz(pitch));
        (1..=count)
            .map(|n| 20.0 * (windowed(samples, hz(pitch) * n as f64) / first).log10())
            .collect()
    }

    /// What is heard half way between the first harmonics, which is breath and nothing else,
    /// against the whole.
    fn breath_db(samples: &[f32], pitch: u8) -> f64 {
        let between = [1.5, 2.5, 3.5, 4.5].map(|n| {
            [-11.0, -5.0, 0.0, 5.0, 11.0]
                .map(|away| windowed(samples, hz(pitch) * n + away).powi(2))
                .iter()
                .sum::<f64>()
        });
        10.0 * (between.iter().sum::<f64>() / 20.0).log10() - db(samples)
    }

    /// Half a second of a note half a second in.
    fn held(which: usize, settings: &[(&str, f32)], pitch: u8, velocity: f32) -> Vec<f32> {
        rig(which, settings).render(48_000, &[on(pitch, velocity)])[24_000..].to_vec()
    }

    /// Cents from `pitch` over the ten milliseconds of `samples` around frame `at`, from how
    /// far the fundamental's phase has turned against its own.
    fn cents_at(samples: &[f32], pitch: u8, at: usize) -> f64 {
        let tau = std::f64::consts::TAU;
        let window = (3.0 * 48_000.0 / hz(pitch)).round() as usize;
        let phase = |from: usize| {
            let (mut re, mut im) = (0.0, 0.0);
            for (n, sample) in samples[from..from + window].iter().enumerate() {
                let turn = tau * hz(pitch) * (from + n) as f64 / 48_000.0;
                let hann = 1.0 - (tau * n as f64 / window as f64).cos();
                re += f64::from(*sample) * hann * turn.cos();
                im -= f64::from(*sample) * hann * turn.sin();
            }
            im.atan2(re)
        };
        let from = at.saturating_sub(window / 2 + 48);
        let turned = phase(from + 96) - phase(from);
        let turned = (turned + tau / 2.0).rem_euclid(tau) - tau / 2.0;
        1200.0 * (1.0 + turned / tau * 500.0 / hz(pitch)).log2()
    }

    #[test]
    fn the_controls_are_what_a_saved_project_names() {
        let instrument = Physical::new(Model::Shakuhachi);
        assert_eq!(instrument.descriptor().id, "auris.physical.shakuhachi");
        assert_eq!(instrument.descriptor().name, "Physical Bamboo Flute");
        let expected = [
            ("pressure", "Breath Pressure", 0.0, 1.0, 0.55),
            ("jet_shape", "Embouchure", 0.0, 1.0, 0.45),
            ("breath_noise", "Breath Noise", 0.0, 1.0, 0.22),
            ("membrane", "Dimo & Buzz", 0.0, 1.0, 0.50),
            ("head_nod", "Meri Scoop", 0.0, 1.0, 0.30),
            ("attack", "Attack", 0.005, 0.4, 0.04),
            ("release", "Release", 0.01, 0.5, 0.08),
            ("vibrato", "Vibrato", 0.0, 0.6, 0.12),
            ("legato", "Legato", 0.0, 1.0, 0.0),
            ("technique", "Technique", 0.0, 2.0, 0.0),
            ("instrument", "Instrument", 0.0, 2.0, 0.0),
        ];
        let own = descriptors();
        for (id, (param, wanted)) in own.iter().zip(expected).enumerate() {
            assert_eq!(param.id.index(), id);
            assert_eq!(
                (
                    param.key.as_ref(),
                    param.name.as_ref(),
                    param.min,
                    param.max,
                    param.default
                ),
                wanted
            );
        }
        let rest: Vec<_> = own[11..].iter().map(|param| param.key.as_ref()).collect();
        assert_eq!(rest, ["breathing", "lung_capacity", "key_noise"]);
        assert_eq!(own[13].name, "Finger Noise");
        assert_eq!(own[13].default, 0.20);
        for id in [5, 6] {
            assert_eq!(own[id].curve, ParamValueCurve::Logarithmic);
        }
        let choices = |key: &str| instrument.descriptor_for_key(key).unwrap().choices.to_vec();
        assert_eq!(choices("instrument"), NAMES);
        assert_eq!(choices("technique"), ["Normal", "Mura-iki", "Flutter"]);
        assert_eq!(Model::Shakuhachi.instrument_selector().unwrap().id.0, 10);
        assert!(Model::Shakuhachi.is_sustained());
        assert_eq!(Model::Shakuhachi.voices(), 12);
    }

    /// The worst tuning of one instrument over its range, every way it is blown.
    fn in_tune(which: usize) {
        let mut worst = 0.0_f64;
        for pitch in (50..=91_u8).step_by(5).chain([91]) {
            for (velocity, pressure) in [
                (0.25, 0.25),
                (0.25, 0.95),
                (0.6, 0.55),
                (1.0, 0.25),
                (1.0, 0.95),
            ] {
                let audio =
                    rig(which, &[("pressure", pressure)]).render(43_200, &[on(pitch, velocity)]);
                let settled = &audio[12_000..];
                assert!(db(settled) > -60.0, "{pitch} at {velocity}: silent");
                let cents = cents_off(settled, 48_000.0, pitch);
                worst = worst.max(cents.abs());
                assert!(
                    cents.abs() < 1.5,
                    "{} {pitch} at velocity {velocity}, pressure {pressure}: {cents:.2} cents",
                    NAMES[which]
                );
            }
        }
        println!("{}: {worst:.2} cents at the furthest", NAMES[which]);
    }

    #[test]
    fn a_shakuhachi_is_in_tune_across_its_range_at_every_dynamic() {
        in_tune(SHAKUHACHI);
    }

    #[test]
    fn a_dizi_is_in_tune_across_its_range_at_every_dynamic() {
        in_tune(DIZI);
    }

    #[test]
    fn a_pan_flute_is_in_tune_across_its_range_at_every_dynamic() {
        in_tune(PAN_FLUTE);
    }

    #[test]
    fn neither_a_technique_a_control_nor_the_rate_moves_the_note() {
        for (which, name) in NAMES.into_iter().enumerate() {
            for (settings, rate) in [
                (&[("technique", MURA_IKI)][..], 48_000.0),
                (&[("technique", FLUTTERED)][..], 48_000.0),
                (&[("jet_shape", 0.0)][..], 48_000.0),
                (&[("jet_shape", 1.0), ("pressure", 1.0)][..], 48_000.0),
                (&[("membrane", 1.0), ("pressure", 1.0)][..], 48_000.0),
                (&[("head_nod", 1.0)][..], 48_000.0),
                (&[("quality", 0.0)][..], 48_000.0),
                (&[][..], 44_100.0),
                (&[][..], 96_000.0),
                (&[][..], 192_000.0),
            ] {
                for pitch in [55_u8, 72, 88] {
                    let mut player = Rig::new(Box::new(blown(which, settings)), rate, 256, 2);
                    let audio = player.render((rate * 0.9) as usize, &[on(pitch, 0.8)]);
                    let cents = cents_off(&audio[(rate * 0.25) as usize..], rate, pitch);
                    assert!(
                        cents.abs() < 1.5,
                        "{name} {pitch} with {settings:?} at {rate}: {cents:.2} cents"
                    );
                }
            }
        }
    }

    #[test]
    fn a_stopped_pipe_sounds_its_own_note_and_the_odd_harmonics_of_it() {
        for pitch in [55_u8, 64, 72, 84] {
            for velocity in [0.4, 1.0] {
                let audio = held(PAN_FLUTE, &[], pitch, velocity);
                let levels = harmonics_db(&audio, pitch, 5);
                let under = 20.0 * (windowed(&audio, hz(pitch) / 2.0)).log10() - db(&audio);
                assert!(under < -45.0, "{pitch}: an octave under at {under:.1} dB");
                // A little of the octave, for warmth, and always less than the twelfth.
                assert!(
                    (-35.0..-18.0).contains(&levels[1]) && levels[2] > levels[1] + 4.0,
                    "{pitch} at {velocity}: {levels:.1?}"
                );
            }
        }
    }

    #[test]
    fn an_open_pipe_has_every_harmonic() {
        for which in [SHAKUHACHI, DIZI] {
            for pitch in [60_u8, 67, 74] {
                let levels = harmonics_db(&held(which, &[], pitch, 0.9), pitch, 4);
                assert!(
                    levels[1] > -14.0 && levels[2] > -16.0 && levels[3] > -24.0,
                    "{} {pitch}: {levels:.1?}",
                    NAMES[which]
                );
                assert!(
                    levels[1..].iter().all(|level| *level < 0.0),
                    "{} {pitch}: the fundamental is not the strongest, {levels:.1?}",
                    NAMES[which]
                );
            }
        }
    }

    #[test]
    fn every_pipe_brightens_and_swells_the_harder_it_is_blown() {
        for (which, name) in NAMES.into_iter().enumerate() {
            for pitch in [57_u8, 69, 81] {
                let takes = [0.25, 0.65, 1.0].map(|velocity| held(which, &[], pitch, velocity));
                let above = takes.each_ref().map(|take| {
                    let levels = harmonics_db(take, pitch, 9);
                    let power = |level: &f64| 10.0_f64.powf(level / 10.0);
                    10.0 * levels[1..].iter().map(power).sum::<f64>().log10()
                });
                assert!(
                    above[0] + 1.0 < above[1] && above[1] + 1.0 < above[2],
                    "{name} {pitch}: overtones at {above:.1?} dB"
                );
                let span = db(&takes[2]) - db(&takes[0]);
                assert!((8.0..25.0).contains(&span), "{name} {pitch}: {span:.1} dB");
            }
        }
    }

    #[test]
    fn a_nod_scoops_the_start_of_a_note_and_leaves_it_exactly_on_pitch() {
        for depth in [0.05_f32, 0.3, 1.0] {
            let least = nod(depth, 0.0);
            assert!((-35.0..=-15.0).contains(&least), "{depth}: {least} cents");
            let lasts = nod_seconds(depth);
            assert!((0.035..=0.070).contains(&lasts), "{depth}: {lasts} s");
            assert_eq!(nod(depth, lasts), 0.0);
            assert_eq!(nod(depth, 5.0), 0.0);
        }
        assert_eq!(nod(0.0, 0.0), 0.0);

        for pitch in [69_u8, 76, 81] {
            let start = |depth: f32| {
                let settings = [
                    ("head_nod", depth),
                    ("breath_noise", 0.0),
                    ("membrane", 0.0),
                ];
                let audio = rig(SHAKUHACHI, &settings).render(24_000, &[on(pitch, 0.8)]);
                [480, 5_760].map(|at| cents_at(&audio, pitch, at))
            };
            let (none, some, all) = (start(0.0), start(0.3), start(1.0));
            assert!(none[0].abs() < 6.0, "{pitch}: {none:.1?}");
            assert!((-25.0..-10.0).contains(&some[0]), "{pitch}: {some:.1?}");
            assert!((-40.0..-25.0).contains(&all[0]), "{pitch}: {all:.1?}");
            for settled in [none[1], some[1], all[1]] {
                assert!(settled.abs() < 1.5, "{pitch}: {settled:.2} cents at 120 ms");
            }
        }
    }

    #[test]
    fn a_slur_has_no_nod_in_it_and_does_not_stop_the_air() {
        for (which, name) in NAMES.into_iter().enumerate() {
            for leap in [2_u8, 7, 12] {
                let slurred = |depth: f32| {
                    let settings = [
                        ("legato", 1.0),
                        ("head_nod", depth),
                        ("breath_noise", 0.0),
                        ("membrane", 0.0),
                    ];
                    let mut line = rig(which, &settings);
                    let before = line.render(24_000, &[on(64, 0.8)]);
                    let after = line.render(48_000, &[on(64 + leap, 0.8)]);
                    assert_eq!(line.instrument.active_voices(), 1, "{name} +{leap}");
                    let quietest = after.chunks(480).map(db).fold(f64::INFINITY, f64::min);
                    assert!(
                        quietest > db(&before[12_000..]) - 15.0,
                        "{name} +{leap}: falls to {quietest:.1} dB"
                    );
                    after
                };
                let (plain, nodded) = (slurred(0.0), slurred(1.0));
                let apart =
                    cents_at(&nodded, 64 + leap, 1_440) - cents_at(&plain, 64 + leap, 1_440);
                assert!(apart.abs() < 6.0, "{name} +{leap}: {apart:.1} cents apart");
                let cents = cents_off(&plain[12_000..], 48_000.0, 64 + leap);
                assert!(cents.abs() < 1.5, "{name} +{leap}: {cents:.2} cents");
            }
        }
    }

    #[test]
    fn the_dimo_rings_at_its_pitch_and_stiffens_the_further_it_is_pushed() {
        let rate = 96_000.0;
        // Let go from `height`, how many times a second it swings over the first few.
        let rings = |height: f32, hz: f32| {
            let skin = Skin::tuned(hz, rate);
            let mut dimo = Dimo {
                now: height,
                before: height,
            };
            let (mut crossings, mut first, mut last) = (0, 0, 0);
            let mut before = height;
            for n in 0..2_000 {
                dimo.push(skin, 0.0);
                if before <= 0.0 && dimo.now > 0.0 && crossings < 4 {
                    crossings += 1;
                    if crossings == 1 {
                        first = n;
                    }
                    last = n;
                }
                before = dimo.now;
            }
            3.0 * rate / (last - first) as f32
        };
        for hz in [1_400.0, 2_500.0, 5_200.0] {
            let small = rings(1.0e-3, hz);
            assert!((small / hz - 1.0).abs() < 0.03, "{hz} rings at {small}");
            let pushed = rings(4.0, hz);
            assert!(pushed > 1.15 * small, "{hz}: {small} then {pushed}");
        }
    }

    #[test]
    fn nothing_can_run_the_dimo_away() {
        let mut noise = Noise::default();
        for rate in [8_000.0_f32, 48_000.0, 192_000.0] {
            for push in [1.0_f32, 8.0, 40.0] {
                let mut dimo = Dimo::default();
                let mut skin = Skin::tuned(1_400.0, rate);
                let mut top = 0.0_f32;
                for n in 0..40_000 {
                    if n % 64 == 0 {
                        skin = Skin::tuned(1_400.0 + 1_900.0 * (1.0 + noise.next()), rate);
                    }
                    let square = if (n / 40) % 2 == 0 { push } else { -push };
                    let speed = dimo.push(skin, square * (0.5 + 0.5 * noise.next()));
                    top = top.max(speed.abs()).max(dimo.now.abs());
                }
                // A linear skin this lightly damped would swing at most 1/2ζ times the push.
                assert!(
                    top.is_finite() && top < 2.0 * push / (2.0 * DIMO_DAMPING),
                    "{rate} Hz pushed {push}: {top}"
                );
                // Left alone it comes to rest, whatever it was doing.
                for _ in 0..(rate as usize) {
                    dimo.push(skin, 0.0);
                }
                assert!(dimo.now.abs() < 1.0e-6, "{rate} Hz: {}", dimo.now);
            }
        }
    }

    #[test]
    fn the_dimo_buzzes_between_two_and_six_kilohertz_and_more_with_the_breath() {
        // What the skin adds over the bare bamboo in the harmonics there, against the note.
        let nasal = |pitch: u8, velocity: f32, membrane: f32| {
            let audio = held(DIZI, &[("membrane", membrane)], pitch, velocity);
            let power: f64 = (2..=40)
                .map(|n| hz(pitch) * f64::from(n))
                .filter(|hz| (2_000.0..6_000.0).contains(hz))
                .map(|hz| windowed(&audio, hz).powi(2))
                .sum();
            10.0 * power.log10() - 20.0 * windowed(&audio, hz(pitch)).log10()
        };
        for pitch in [62_u8, 69, 76] {
            let bare = nasal(pitch, 0.8, 0.0);
            let some = nasal(pitch, 0.8, 0.5);
            let full = nasal(pitch, 0.8, 1.0);
            assert!(
                bare + 4.0 < some && some + 2.0 < full,
                "{pitch}: {bare:.1}, {some:.1}, {full:.1} dB"
            );
            let (soft, loud) = (nasal(pitch, 0.25, 0.5), nasal(pitch, 1.0, 0.5));
            assert!(soft + 2.0 < loud, "{pitch}: {soft:.1} to {loud:.1} dB");
            // The skin is heard; the bore's own note is as loud with it as without.
            let note = |membrane: f32| {
                windowed(
                    &held(DIZI, &[("membrane", membrane)], pitch, 0.8),
                    hz(pitch),
                )
            };
            let moved = 20.0 * (note(1.0) / note(0.0)).log10();
            assert!(moved.abs() < 3.0, "{pitch}: the note moved {moved:.1} dB");
        }
    }

    #[test]
    fn the_buzz_control_is_grit_on_a_shakuhachi_and_chiff_on_a_pan_flute() {
        let grit = |amount: f32| {
            let settings = [("membrane", amount), ("breath_noise", 0.1)];
            breath_db(&held(SHAKUHACHI, &settings, 67, 0.8), 67)
        };
        assert!(grit(1.0) > grit(0.0) + 2.0, "{} {}", grit(0.0), grit(1.0));
        // The burst across the rim is over almost as soon as the note begins.
        let chiff = |amount: f32| {
            let settings = [("membrane", amount), ("breath_noise", 0.1)];
            rig(PAN_FLUTE, &settings).render(48_000, &[on(72, 0.8)])
        };
        let added: Vec<f32> = chiff(1.0)
            .iter()
            .zip(chiff(0.0))
            .map(|(a, b)| a - b)
            .collect();
        let (early, late) = (db(&added[..1_920]), db(&added[14_400..]));
        let note = db(&chiff(0.0)[14_400..]);
        assert!(
            (note - 30.0..note).contains(&early),
            "{early:.1}, {note:.1}"
        );
        assert!(late < early - 60.0, "{early:.1} then {late:.1} dB");
    }

    #[test]
    fn mura_iki_begins_with_a_blast_of_wind_and_stays_rougher() {
        for (which, name) in NAMES.into_iter().enumerate() {
            let take = |technique: f32| {
                let settings = [("technique", technique), ("membrane", 0.0)];
                rig(which, &settings).render(48_000, &[on(67, 0.9)])
            };
            let (plain, windy) = (take(0.0), take(MURA_IKI));
            // Air at six kilohertz stands well over the harmonics of either.
            let air = |audio: &[f32]| 20.0 * band_amplitude(audio, 48_000.0, 6_100.0).log10();
            let blast = air(&windy[480..4_800]) - air(&plain[480..4_800]);
            assert!(blast > 6.0, "{name}: the blast is {blast:.1} dB over");
            let fell = air(&windy[480..4_800]) - air(&windy[24_000..28_320]);
            assert!(fell > 4.0, "{name}: the blast falls {fell:.1} dB");
            let rough = breath_db(&windy[24_000..], 67) - breath_db(&plain[24_000..], 67);
            assert!(rough > 3.0, "{name}: {rough:.1} dB rougher");
        }
    }

    #[test]
    fn a_fluttered_tongue_rolls_two_dozen_times_a_second() {
        for (which, name) in NAMES.into_iter().enumerate() {
            for pitch in [62_u8, 74, 86] {
                let take = |technique: f32| {
                    let settings = [("technique", technique), ("breath_noise", 0.05)];
                    let audio = rig(which, &settings).render(72_000, &[on(pitch, 0.8)]);
                    audio[24_000..].chunks(240).map(db).collect::<Vec<_>>()
                };
                let (plain, rolled) = (take(0.0), take(FLUTTERED));
                let swing = |levels: &[f64]| {
                    let mean = levels.iter().sum::<f64>() / levels.len() as f64;
                    let square = levels.iter().map(|level| (level - mean).powi(2));
                    (square.sum::<f64>() / levels.len() as f64).sqrt()
                };
                assert!(
                    swing(&rolled) > 1.5 && swing(&rolled) > 3.0 * swing(&plain),
                    "{name} {pitch}: {:.2} dB against {:.2}",
                    swing(&rolled),
                    swing(&plain)
                );
                let mean = rolled.iter().sum::<f64>() / rolled.len() as f64;
                let at = |rolls: f64| {
                    let (mut re, mut im) = (0.0, 0.0);
                    for (n, level) in rolled.iter().enumerate() {
                        let turn = std::f64::consts::TAU * rolls * n as f64 / 200.0;
                        re += (level - mean) * turn.cos();
                        im += (level - mean) * turn.sin();
                    }
                    re.hypot(im)
                };
                let rolls = (8..=40)
                    .max_by(|a, b| at(f64::from(*a)).total_cmp(&at(f64::from(*b))))
                    .unwrap();
                assert!(
                    (22..=27).contains(&rolls),
                    "{name} {pitch}: {rolls} a second"
                );
            }
        }
    }

    #[test]
    fn a_soft_note_speaks_within_ninety_milliseconds_and_without_an_accent() {
        for (which, name) in NAMES.into_iter().enumerate() {
            for pitch in (50..=91_u8).step_by(6).chain([91]) {
                for (velocity, pressure) in [(0.25, 0.55), (0.25, 0.25), (0.6, 0.55), (1.0, 0.95)] {
                    let audio = rig(which, &[("pressure", pressure)])
                        .render(48_000, &[on(pitch, velocity)]);
                    let settled = rms(&audio[24_000..]);
                    let spoke = audio
                        .chunks(240)
                        .position(|chunk| rms(chunk) > 0.5 * settled)
                        .unwrap();
                    assert!(
                        spoke * 5 < 90,
                        "{name} {pitch} at {velocity}: {} ms",
                        spoke * 5
                    );
                    let loudest = audio[..24_000].chunks(2_400).map(rms).fold(0.0, f32::max);
                    let over = 20.0 * (loudest / settled).log10();
                    assert!(
                        over < 3.0,
                        "{name} {pitch} at {velocity}: {over:.1} dB over"
                    );
                }
            }
        }
    }

    #[test]
    fn the_vibrato_blooms_and_is_the_breaths_before_it_is_the_pitchs() {
        for (which, name) in NAMES.into_iter().enumerate() {
            let settings = [("vibrato", 0.3), ("breath_noise", 0.0), ("membrane", 0.0)];
            let audio = rig(which, &settings).render(96_000, &[on(69, 0.7)]);
            let swing = |values: Vec<f64>| {
                values.iter().copied().fold(f64::MIN, f64::max)
                    - values.iter().copied().fold(f64::MAX, f64::min)
            };
            let level =
                |from: usize| swing(audio[from..from + 19_200].chunks(960).map(db).collect());
            let (early, late) = (level(3_840), level(57_600));
            assert!(late > 2.0, "{name}: {late:.2} dB");
            assert!(late > 1.5 * early, "{name}: {early:.2} to {late:.2} dB");
            let pitch = swing(
                (0..40)
                    .map(|n| cents_at(&audio, 69, 57_600 + 480 * n))
                    .collect(),
            );
            assert!((8.0..30.0).contains(&pitch), "{name}: {pitch:.1} cents");
            let mean = cents_off(&audio[24_000..], 48_000.0, 69);
            assert!(mean.abs() < 4.0, "{name}: sways about {mean:.1} cents");
        }
    }

    #[test]
    fn every_instrument_and_technique_plays_its_phrase_at_the_packs_loudness() {
        for (which, name) in NAMES.into_iter().enumerate() {
            for (technique, way) in ["Normal", "Mura-iki", "Flutter"].into_iter().enumerate() {
                let mut instrument = Physical::new(Model::Shakuhachi);
                instrument.set_param_by_key("instrument", which as f32);
                instrument.set_param_by_key("technique", technique as f32);
                let audio = render(&mut instrument, &phrase(Model::Shakuhachi.id()));
                let lufs = auris_dsp::loudness::integrated_lufs(&audio).unwrap();
                let top = audio
                    .iter_channels()
                    .map(peak_db)
                    .fold(f32::NEG_INFINITY, f32::max);
                println!("{name}, {way}: {lufs:.2} LUFS, peak {top:.2} dBFS");
                assert!(
                    (lufs - REFERENCE_LUFS).abs() < 0.35,
                    "{name}, {way}: {lufs} LUFS"
                );
                assert!(top < -1.5, "{name}, {way} peaks at {top} dBFS");
            }
        }
    }

    #[test]
    fn the_whole_keyboard_and_the_widest_bends_stay_finite_and_bounded_at_every_rate() {
        for (which, name) in NAMES.into_iter().enumerate() {
            for (rate, step) in [(8_000.0, 11), (48_000.0, 6), (192_000.0, 25)] {
                for (n, pitch) in (0..=127_u8).step_by(step).chain([127]).enumerate() {
                    let settings = [
                        ("technique", (n % 3) as f32),
                        ("pressure", 1.0),
                        ("membrane", 1.0),
                        ("jet_shape", (n % 2) as f32),
                        ("breath_noise", 1.0),
                    ];
                    let mut player = Rig::new(Box::new(blown(which, &settings)), rate, 256, 2);
                    let quarter = (rate * 0.06) as u32;
                    let bend = |frame, semitones| NoteEvent::PitchBend { frame, semitones };
                    let audio = player.render(
                        4 * quarter as usize,
                        &[
                            on(pitch, 1.0),
                            bend(quarter, 24.0),
                            bend(2 * quarter, -24.0),
                            bend(3 * quarter, 0.0),
                        ],
                    );
                    assert!(
                        audio.iter().all(|sample| sample.is_finite()) && peak(&audio) < 3.0,
                        "{name} {pitch} at {rate} Hz peaks at {}",
                        peak(&audio)
                    );
                }
            }
        }
    }

    #[test]
    fn nonsense_from_the_host_is_survived() {
        let keys: Vec<_> = descriptors()
            .iter()
            .map(|param| param.key.to_string())
            .collect();
        for rate in [8_000.0, 22_050.0, 192_000.0, f64::MAX] {
            for value in [f32::NAN, f32::INFINITY, f32::NEG_INFINITY, 1.0e30] {
                let mut instrument = Physical::new(Model::Shakuhachi);
                instrument.prepare(&PrepareContext::new(rate, 256, 2));
                let mut buffer = AudioBuffer::stereo(256, rate);
                let ctx = ProcessContext::realtime(rate, 256, 0, 120.0, true);
                instrument.process(&[on(60, 0.8)], &mut buffer, &ctx);
                for key in &keys {
                    instrument.set_param_by_key(key, value);
                    let bend = NoteEvent::PitchBend {
                        frame: 10,
                        semitones: value,
                    };
                    instrument.process(&[bend, on(72, value)], &mut buffer, &ctx);
                    let finite = buffer
                        .iter_channels()
                        .all(|channel| channel.iter().all(|sample| sample.is_finite()));
                    assert!(finite, "{key} at {value}, {rate} Hz");
                }
            }
        }
    }

    #[test]
    fn changing_the_instrument_under_a_held_note_is_survived() {
        let mut player = rig(SHAKUHACHI, &[("membrane", 1.0), ("pressure", 1.0)]);
        player.render(12_000, &[on(67, 1.0)]);
        for which in [DIZI, PAN_FLUTE, SHAKUHACHI, PAN_FLUTE, DIZI, SHAKUHACHI] {
            player.set_param("instrument", which as f32);
            let audio = player.render(24_000, &[]);
            assert!(audio.iter().all(|sample| sample.is_finite()) && peak(&audio) < 2.0);
            assert!(db(&audio[12_000..]) > -40.0, "{} fell silent", NAMES[which]);
        }
        let cents = cents_off(&player.render(24_000, &[]), 48_000.0, 67);
        assert!(cents.abs() < 1.5, "{cents:.2} cents");
    }

    #[test]
    fn no_breath_is_silence_and_a_released_note_ends() {
        for (which, name) in NAMES.into_iter().enumerate() {
            let silent = rig(which, &[("pressure", 0.0)]).render(12_000, &[on(67, 1.0)]);
            assert_eq!(peak(&silent), 0.0, "{name}");
            for (release, longest) in [(0.01, 0.1), (0.5, 1.5)] {
                let mut player = rig(which, &[("release", release)]);
                player.render(24_000, &[on(67, 0.9)]);
                player.render((48_000.0 * longest) as usize, &[off(0, 67)]);
                let left = player.render(24_000, &[]);
                assert!(peak(&left) < 1.0e-3, "{name}: {} left", peak(&left));
                player.render(48_000, &[]);
                assert_eq!(player.instrument.active_voices(), 0, "{name}");
            }
        }
    }

    #[test]
    fn a_run_of_short_notes_speaks_sooner_than_a_tune() {
        // The breath is kept poised through a run, and each of its notes is at its height
        // sooner than the first, which is begun from nothing.
        for (which, name) in NAMES.into_iter().enumerate() {
            let events: Vec<NoteEvent> = (0..8_u32)
                .flat_map(|n| {
                    let key = 67 + (n % 4) as u8;
                    [
                        NoteEvent::note_on(n * 5_760, key, 0.8),
                        off(n * 5_760 + 4_800, key),
                    ]
                })
                .collect();
            let audio = rig(which, &[("head_nod", 0.0)]).render(8 * 5_760, &events);
            let begun = |n: usize| db(&audio[n * 5_760..n * 5_760 + 960]);
            assert!(
                begun(4) > begun(0) + 1.0,
                "{name}: {:.1} dB, then {:.1}",
                begun(0),
                begun(4)
            );
        }
    }

    #[test]
    fn a_player_runs_out_of_breath_and_starts_again_in_tune() {
        for (which, name) in NAMES.into_iter().enumerate() {
            let settings = [("breathing", 1.0), ("breath_noise", 0.0)];
            let audio = rig(which, &settings).render(48_000 * 20, &[on(67, 1.0)]);
            let full = db(&audio[48_000..96_000]);
            let quiet: Vec<_> = audio
                .chunks(960)
                .enumerate()
                .skip(50)
                .filter(|(_, chunk)| db(chunk) < full - 20.0)
                .map(|(index, _)| index)
                .collect();
            let at = *quiet.first().expect("a breath") as f64 * 0.02;
            assert!((5.0..18.0).contains(&at), "{name} breathes at {at} s");
            let gap = quiet
                .iter()
                .zip(quiet[0]..)
                .take_while(|(a, b)| **a == *b)
                .count();
            assert!((8..50).contains(&gap), "{name}: {} ms", gap * 20);
            let from = (quiet[0] + gap + 15) * 960;
            let after = &audio[from..from + 36_000];
            assert!((db(after) - full).abs() < 2.0, "{name}: {}", db(after));
            let cents = cents_off(after, 48_000.0, 67);
            assert!(cents.abs() < 1.5, "{name}: {cents:.2} cents after a breath");
        }
    }

    #[test]
    fn the_note_and_the_breath_in_it_are_as_loud_at_every_rate() {
        for (which, name) in NAMES.into_iter().enumerate() {
            let measured = [44_100.0, 48_000.0, 96_000.0, 192_000.0].map(|rate| {
                let settings = [("breath_noise", 0.5), ("membrane", 0.0)];
                let mut player = Rig::new(Box::new(blown(which, &settings)), rate, 256, 2);
                let audio = player.render((rate * 1.5) as usize, &[on(72, 0.6)]);
                let settled = &audio[(rate * 0.5) as usize..];
                (
                    db(settled),
                    20.0 * band_amplitude(settled, rate, hz(72) * 2.5).log10(),
                )
            });
            let spread = |values: [f64; 4]| {
                values.into_iter().fold(f64::MIN, f64::max)
                    - values.into_iter().fold(f64::MAX, f64::min)
            };
            let (level, breath) = (
                spread(measured.map(|both| both.0)),
                spread(measured.map(|both| both.1)),
            );
            assert!(level < 0.5 && breath < 4.0, "{name}: {measured:.1?}");
        }
    }

    #[test]
    fn fingers_are_heard_on_their_holes_when_the_note_changes() {
        for (which, name) in NAMES.into_iter().enumerate() {
            let take = |noise: f32| {
                let mut line = rig(which, &[("legato", 1.0), ("key_noise", noise)]);
                line.render(
                    14_400,
                    &[
                        on(69, 0.7),
                        NoteEvent::note_on(9_600, 62, 0.7),
                        off(9_700, 69),
                    ],
                )
            };
            let added: Vec<f32> = take(1.0)
                .iter()
                .zip(take(0.0))
                .map(|(a, b)| a - b)
                .collect();
            assert_eq!(peak(&added[..9_600]), 0.0, "{name}: before");
            let level = db(&added[9_600..11_520]);
            assert!((-75.0..-30.0).contains(&level), "{name}: {level:.1} dB");
            assert!(db(&added[12_000..]) < level - 40.0, "{name}: rings on");
        }
    }

    #[test]
    fn a_stolen_voice_leaves_no_click() {
        for (which, name) in NAMES.into_iter().enumerate() {
            let mut player = rig(which, &[("membrane", 0.0), ("breath_noise", 0.0)]);
            let chord: Vec<_> = (0..12).map(|n| on(55 + 2 * n, 0.8)).collect();
            let before = player.render(12_000, &chord);
            let steady = max_step(&before[6_000..]);
            let stolen = player.render(1_024, &[NoteEvent::note_on(128, 72, 0.8)]);
            assert_eq!(player.instrument.active_voices(), 12, "{name}");
            let step = max_step(&stolen[120..240]);
            assert!(step < 1.5 * steady, "{name}: {step} against {steady}");
        }
    }

    #[test]
    fn a_pipes_picture_has_a_node_at_an_open_end_and_the_most_pressure_at_a_plug() {
        for (which, name) in NAMES.into_iter().enumerate() {
            let mut player = rig(which, &[]);
            let monitor = player.instrument.motion_monitor().unwrap();
            monitor.watch(true);
            player.render(24_000, &[on(67, 0.8)]);
            let mut swing = [0.0_f32; 64];
            for _ in 0..12 {
                player.render(1_701, &[]);
                let points = monitor.read().unwrap().voices[0].points;
                for (most, point) in swing.iter_mut().zip(points) {
                    *most = most.max(point.abs());
                }
            }
            let most = swing.iter().copied().fold(0.0, f32::max);
            assert!((0.002..0.05).contains(&most), "{name}: {most}");
            assert!(swing[0] < 0.4 * most, "{name}: {swing:.3?}");
            if which == PAN_FLUTE {
                assert!(swing[63] > 0.9 * most, "{name}: {swing:.3?}");
            } else {
                assert!(swing[63] < 0.1 * most, "{name}: {swing:.3?}");
            }
        }
    }

    #[test]
    fn the_all_pass_delays_a_wave_by_what_is_taken_off_the_pipe() {
        for coefficient in [0.0_f32, -0.4, -0.78] {
            // So many whole turns in what is measured.
            for turns in [60_u16, 600, 2_400] {
                let turn = TAU * f32::from(turns) / 36_000.0;
                let (mut state, mut re, mut im) = ([0.0_f32; 2], 0.0_f64, 0.0_f64);
                for n in 0..40_000 {
                    let phase = f64::from(turn) * f64::from(n);
                    let input = phase.sin() as f32;
                    let output = coefficient * (input - state[1]) + state[0];
                    state = [input, output];
                    if n >= 4_000 {
                        re += f64::from(output) * phase.sin();
                        im += f64::from(output) * phase.cos();
                    }
                }
                let measured = -im.atan2(re) / f64::from(turn);
                let known = f64::from(allpass_delay(coefficient, turn));
                assert!(
                    (measured - known).abs() < 0.02,
                    "{coefficient} at {turn}: {measured} against {known}"
                );
            }
        }
    }

    #[test]
    fn nothing_depends_on_the_block_size_or_allocates() {
        for (which, name) in NAMES.into_iter().enumerate() {
            for technique in [0.0, MURA_IKI, FLUTTERED] {
                let build = || {
                    blown(
                        which,
                        &[("technique", technique), ("legato", 1.0), ("vibrato", 0.3)],
                    )
                };
                let events = [
                    NoteEvent::note_on(73, 60, 0.9),
                    NoteEvent::note_on(1_301, 67, 0.5),
                    NoteEvent::PitchBend {
                        frame: 2_000,
                        semitones: 0.5,
                    },
                    off(3_333, 67),
                    off(6_100, 60),
                ];
                let takes = [32, 250, 1_024].map(|block| {
                    Rig::new(Box::new(build()), 48_000.0, block, 2).render_stereo(9_000, &events)
                });
                assert!(peak(&takes[0].0) > 0.0);
                assert!(takes[0] == takes[1] && takes[0] == takes[2], "{name}");

                let mut instrument = build();
                instrument.prepare(&PrepareContext::new(48_000.0, 256, 2));
                let mut buffer = AudioBuffer::stereo(256, 48_000.0);
                let ctx = ProcessContext::realtime(48_000.0, 256, 0, 120.0, true);
                let id = |key: &str| instrument.descriptor_for_key(key).unwrap().id;
                let (quality, kind) = (id("quality"), id("instrument"));
                let allocations = count_allocations(|| {
                    for step in 0..60_u8 {
                        instrument.set_param(quality, f32::from(step % 3));
                        instrument.set_param(kind, f32::from(step % 4 % 3));
                        let key = 30 + step;
                        instrument.process(&[on(key, 0.9), off(200, key - 2)], &mut buffer, &ctx);
                    }
                    instrument.process(&[NoteEvent::AllSoundOff { frame: 50 }], &mut buffer, &ctx);
                    instrument.reset();
                });
                assert_eq!(allocations, 0, "{name} technique {technique}");
            }
        }
    }
}
