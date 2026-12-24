//! Vessel flutes: an ocarina, a bottle blown across its neck, and a xun.
//!
//! None of these is a pipe. A ribbon of breath crosses an opening and is pushed to one side of
//! an edge and the other, as in any flute, but what pushes it is not a wave that has been to a
//! far end and back: the whole vessel breathes at once. The air in the opening is a mass, the
//! air inside a spring, and a mass on a spring has one resonance,
//!
//! ```text
//! f = c/2π · √(A / (V·L))
//! ```
//!
//! for an opening of area `A` and effective length `L` into a volume `V`. Uncovering a hole
//! anywhere on the shell raises the note by what it adds to `A`, which is why an ocarina's
//! holes may be put wherever the fingers fall, and there is no second register to blow up to.
//! There is no harmonic series behind the note either: what the jet puts in above it finds
//! nothing to ring, and the sound is the roundest any wind makes.
//!
//! So the model is one mass on one spring, a jet that takes a quarter of a period to cross to
//! the edge, and a curve that saturates. The quarter is the other half of the difference from a
//! pipe: the flow through the opening already lags the pressure that drives it by a quarter,
//! and the two together are what the jet must be late by to push the way the air is going.
//! Harder breath crosses sooner, and the player shades the holes to stay on the note; by how
//! much is known exactly, so the vessel is tuned for it. What the curve pulls the note by
//! beyond that, the player hears and takes out.
//!
//! What a shell of clay or glass adds is small and is not harmonic: two dull resonances of the
//! air sloshing inside it, near four and six times the note, its walls, and the breath that
//! misses the edge, which a bottle's neck makes a hollow rush of.

use std::f32::consts::{FRAC_PI_2, PI, TAU};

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
const P_VESSEL: u32 = 3;
const P_SCOOP: u32 = 4;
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
    std::borrow::Cow::Borrowed("Ocarina"),
    std::borrow::Cow::Borrowed("Blown Bottle"),
    std::borrow::Cow::Borrowed("Xun"),
];

/// The ways of blowing, in parameter-value order.
const TECHNIQUES: &[std::borrow::Cow<'static, str>] = &[
    std::borrow::Cow::Borrowed("Normal"),
    std::borrow::Cow::Borrowed("Overblown Chiff"),
    std::borrow::Cow::Borrowed("Flutter"),
];

/// Which vessel is being blown.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum Instrument {
    #[default]
    Ocarina,
    Bottle,
    Xun,
}

/// How it is being blown.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum Technique {
    /// A singing tone.
    #[default]
    Normal,
    /// More breath than the edge can use: a blast of air the note comes out of, and a rougher
    /// one under it. A vessel has no octave to jump to.
    Overblown,
    /// The tongue rolled against the breath.
    Flutter,
}

/// What sets one vessel and its jet apart from another's.
#[derive(Clone, Copy, Debug)]
struct Vessel {
    /// The air inside, in litres, of the size made for `register_hz`, and the effective length
    /// of its opening in metres: the wall or the neck, and the air either side that moves too.
    litres: f32,
    neck: f32,
    register_hz: f32,
    /// What the shell and the opening the jet crosses take of the resonance, as the inverse of
    /// its quality: little for glass, more for clay fired without a glaze.
    porosity: f32,
    /// Where the edge sits in the jet before the Jet Shape control moves it, and how far the
    /// control does: how strong the octave is.
    offset: f32,
    offset_reach: f32,
    /// How far over what the vessel needs to sound the jet is driven at no breath, and what a
    /// full breath adds as its square.
    over: f32,
    over_law: f32,
    /// How much of the jet itself is heard as it swings out over the edge, against the air it
    /// moves in the opening: nearly all there is of the harmonics.
    spill: f32,
    /// How rough the jet is inside the vessel, and how much of its air is heard outside it:
    /// evenly, and in puffs as the jet swings across the edge.
    rough: f32,
    air: f32,
    puffs: f32,
    /// The band the air outside is heard in.
    air_low: f32,
    air_high: f32,
    /// How much of the breath's rush the opening itself colours, around the note and 2.4 of it.
    halo: f32,
    /// How loud the breath's first rush across the edge is, and the seconds it is over in.
    chiff: f32,
    chiff_seconds: f32,
    /// Two resonances of the air sloshing inside the shell: the inverse of their quality, how
    /// loud they are, and how hard a tongued note knocks them.
    slosh_loss: f32,
    slosh: f32,
    knock: f32,
    /// The broad resonance of the shell, and the most decibels it stands out by.
    shell_hz: f32,
    shell_q: f32,
    shell_db: f32,
    /// Where the walls begin to soak up the top.
    dull_hz: f32,
    /// How deep a scoop bends the start of a note, and how long it takes, against the ocarina's.
    scoop: f32,
    scoop_slow: f32,
    /// How much of the wave a note will settle to the tongue starts the vessel with.
    seed: f32,
    /// Gain that brings each technique to the same loudness.
    level: [f32; 3],
    /// Litres a second in the jet at a full breath.
    flow: f32,
}

impl Vessel {
    const fn of(instrument: Instrument) -> Self {
        match instrument {
            Instrument::Ocarina => Self {
                litres: 0.12,
                neck: 0.010,
                register_hz: 660.0,
                porosity: 0.075,
                offset: 0.20,
                offset_reach: 0.60,
                over: 1.15,
                over_law: 1.80,
                spill: 0.34,
                rough: 0.42,
                air: 0.12,
                puffs: 0.18,
                air_low: 2_000.0,
                air_high: 4_800.0,
                halo: 0.15,
                chiff: 0.5,
                chiff_seconds: 0.012,
                slosh_loss: 0.12,
                slosh: 0.12,
                knock: 0.05,
                shell_hz: 1_100.0,
                shell_q: 0.9,
                shell_db: 4.0,
                dull_hz: 4_600.0,
                scoop: 0.45,
                scoop_slow: 0.8,
                seed: 0.6,
                level: [1.060, 0.938, 1.775],
                flow: 0.35,
            },
            Instrument::Bottle => Self {
                litres: 0.33,
                neck: 0.050,
                register_hz: 196.0,
                porosity: 0.055,
                offset: 0.30,
                offset_reach: 0.70,
                over: 1.15,
                over_law: 1.90,
                spill: 0.42,
                rough: 1.6,
                air: 0.55,
                puffs: 0.60,
                air_low: 900.0,
                air_high: 6_500.0,
                halo: 1.6,
                chiff: 2.4,
                chiff_seconds: 0.045,
                slosh_loss: 0.03,
                slosh: 0.14,
                knock: 0.16,
                shell_hz: 2_600.0,
                shell_q: 1.2,
                shell_db: 3.0,
                dull_hz: 12_000.0,
                scoop: 0.8,
                scoop_slow: 1.0,
                seed: 0.35,
                level: [0.825, 0.742, 1.395],
                flow: 0.8,
            },
            Instrument::Xun => Self {
                litres: 0.25,
                neck: 0.014,
                register_hz: 392.0,
                porosity: 0.13,
                offset: 0.14,
                offset_reach: 0.50,
                over: 1.12,
                over_law: 1.70,
                spill: 0.30,
                rough: 0.75,
                air: 0.22,
                puffs: 0.24,
                air_low: 650.0,
                air_high: 2_400.0,
                halo: 0.55,
                chiff: 0.9,
                chiff_seconds: 0.025,
                slosh_loss: 0.30,
                slosh: 0.45,
                knock: 0.02,
                shell_hz: 620.0,
                shell_q: 0.7,
                shell_db: 3.0,
                dull_hz: 2_100.0,
                scoop: 1.5,
                scoop_slow: 1.4,
                seed: 0.55,
                level: [1.002, 0.868, 1.682],
                flow: 0.6,
            },
        }
    }

    /// Cubic metres of the vessel a player would take up to sound `hz`. An octave needs four
    /// times the opening for the air inside: half of that is a smaller vessel of the family,
    /// and the other half is fingers lifted off its holes.
    fn volume(&self, hz: f32) -> f32 {
        self.litres * 1.0e-3 * self.register_hz / hz
    }

    /// Square metres of opening that sound `hz`: the mouth and every hole not under a finger.
    fn aperture(&self, hz: f32) -> f32 {
        self.volume(hz) * self.neck * (TAU * hz / SOUND).powi(2)
    }

    /// What the resonance at `hz` loses, as the inverse of its quality.
    ///
    /// The opening radiates as a point source does, `ω³V / 4πc³` of the energy in it a radian,
    /// which grows with the note; the air drags on the rim through a layer that thins as the
    /// note rises; and the shell takes its share of both.
    fn loss(&self, hz: f32) -> f32 {
        let turn = TAU * hz;
        let radiated = (turn / SOUND).powi(3) * self.volume(hz) / (4.0 * PI);
        let layer = (2.0 * AIR_VISCOSITY / turn).sqrt();
        let rim = 2.0 * layer / (self.aperture(hz) / PI).sqrt();
        (radiated + rim + self.porosity).clamp(0.02, 0.5)
    }
}

impl Default for Vessel {
    fn default() -> Self {
        Self::of(Instrument::Ocarina)
    }
}

/// Metres a second sound goes in air, and the air's kinematic viscosity.
const SOUND: f32 = 343.0;
const AIR_VISCOSITY: f32 = 1.5e-5;
/// Lowest note the jet's line holds a whole period of.
const LOWEST_HZ: f32 = 20.0;
/// The highest note that can be sounded, as a share of the internal rate.
const HIGHEST: f32 = 0.17;
/// Scale of cavity pressure in the picture a frontend draws.
const DISPLAY: f32 = 0.04;
/// Scale of what the instrument radiates.
const DRIVE: f32 = 0.8;
/// The internal rate the noise is scaled at; at any other it is brought to the level it has here.
const REFERENCE_RATE: f32 = 96_000.0;
/// How far a soft breath's wave, which falls away as the square of the breath once the jet is
/// barely over what the vessel needs, is brought back up toward falling with it; and the breath
/// it is measured from.
const EASED: f32 = 0.45;
const MIDDLING: f32 = 0.45;
/// The power of the note its level goes up by: the faster the air in the opening moves the
/// better it is heard, less most of that for the smaller opening of a smaller vessel.
const REGISTER_LAW: f32 = 0.15;

/// How far a jet's crossing may stray either way from a quarter of a period before the player
/// leans in or away, as shares of it; the power of the breath its speed goes as is a half.
const EARLIEST: f32 = 0.75;
const LATEST: f32 = 1.30;
/// Where the jet stops following what steers it, as a multiple of the note.
const JET_CORNER: f32 = 2.6;

/// How much of the breath is behind a tongued note as it is let go, and the attack at which
/// that and the wave started with it are whole: a note swelled into is hardly tongued at all.
const POISED: f32 = 0.35;
const SEED_ATTACK: f32 = 0.035;
/// How much sooner than the breath reaches its height the vessel is heard at its own.
const ONSET: f32 = 0.3;
/// The seconds a player takes to let the breath go, and how much harder they blow until then.
const KICK_SECONDS: f32 = 0.025;
const KICK: f32 = 0.4;

/// How much of a period's measured error the player takes out at once, and the most they move
/// the note by, in cents.
const TRIM_GAIN: f32 = 0.05;
const TRIM_LIMIT: f32 = 60.0;
/// How wide the ear's resonator is, as a share of the note.
const EAR_WIDTH: f32 = 0.12;
/// Periods a new note sounds before the ear trusts what it hears.
const EAR_WAITS: f32 = 7.0;
/// Periods after a scoop is over that its resonator still remembers it.
const EAR_SCOOPS: f32 = 4.0;

/// The shallowest and the deepest scoop, in cents, and the seconds each takes to rise out of.
const SCOOP_LEAST: f32 = 12.0;
const SCOOP_MOST: f32 = 45.0;
const SCOOP_QUICKEST: f32 = 0.035;
const SCOOP_SLOWEST: f32 = 0.075;
/// How much of the Vibrato control's semitones the pitch sways; the rest is heard as breath.
const SWAY: f32 = 0.35;

/// How much a rolled tongue takes away at each roll: of the breath, and of how far over what
/// the vessel needs to sound the jet is driven.
const FLUTTER: f32 = 0.5;
const FLUTTER_UNDER: f32 = 0.05;
/// How much of what leaves the mouth the tongue takes at each roll.
const FLUTTER_HEARD: f32 = 0.5;

/// Seconds an overblown note's blast takes to blow itself out, how loud it is outside the
/// vessel and in, how much rougher the breath under the note stays, and how much further over
/// what the vessel needs the jet is driven.
const BLAST_SECONDS: f32 = 0.085;
const BLAST: f32 = 2.6;
const BLAST_INSIDE: f32 = 4.0;
const GUSTY: f32 = 2.2;
const OVERBLOWN: f32 = 1.35;

/// The two resonances of the air inside the shell, against the note, and how strong the second
/// is against the first. Neither is where a harmonic is.
const SLOSH_RATIOS: [f32; 2] = [3.9, 5.7];
const SLOSH_SHARES: [f32; 2] = [1.0, 0.6];
/// Where the rush of air across the opening is coloured, against the note, the inverse of the
/// quality of each, and its share.
const HALO_RATIOS: [f32; 2] = [1.0, 2.4];
const HALO_LOSS: [f32; 2] = [0.45, 0.40];
const HALO_SHARES: [f32; 2] = [0.7, 1.0];

/// The breath noise control's default, against which a breath drawn in is heard.
const DEFAULT_NOISE: f32 = 0.20;
/// How loud a breath drawn in is at the default breath noise.
const INHALE_LEVEL: f32 = 0.012;
/// How loud a fingertip closing its hole is at the Finger Noise control's top.
const KEY_LEVEL: f32 = 0.045;
const KEY_NOISE: f32 = 0.18;
/// A fingertip on a hole in a glazed shell: a small hollow pat.
const TERRACOTTA: Mechanism = Mechanism {
    hz: 1_300.0,
    ring: 0.010,
    tick: 0.6,
};
/// The same on thick unglazed clay.
const CLAY: Mechanism = Mechanism {
    hz: 820.0,
    ring: 0.012,
    tick: 0.7,
};

pub(super) fn descriptors() -> Vec<ParamDescriptor> {
    vec![
        ParamDescriptor::percent(P_PRESSURE, "pressure", "Breath Pressure", 0.55),
        ParamDescriptor::percent(P_JET, "jet_shape", "Jet Shape", 0.38),
        ParamDescriptor::percent(P_NOISE, "breath_noise", "Breath Noise", DEFAULT_NOISE),
        ParamDescriptor::percent(P_VESSEL, "vessel_tone", "Vessel Tone", 0.45),
        ParamDescriptor::percent(P_SCOOP, "scoop", "Breath Scoop", 0.22),
        ParamDescriptor::new(P_ATTACK, "attack", "Attack", 0.005, 0.4, 0.035)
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

/// A mass of air on a spring of air: the flow through an opening, and how fast it is changing.
///
/// `flow' = ω·surge`, `surge' = ω·(push − loss·surge − flow)`, whose energy `½surge² + ½flow²`
/// changes only by what is pushed in and what is lost. Stepped by the trapezium rule solved for
/// the end of the step, which keeps that so at any pitch and through any change of it. The
/// surge is the pressure in the vessel less what the opening loses, and, being how fast the air
/// outside is pushed, it is what is heard.
#[derive(Clone, Copy, Debug, Default)]
struct Cavity {
    surge: f32,
    flow: f32,
}

impl Cavity {
    /// Pushes the air with `push` through a cavity whose [`stiffness`] is `stiffness` and loss
    /// `loss`. Returns the surge and the flow at the end of the step.
    #[inline]
    fn push(&mut self, stiffness: f32, loss: f32, push: f32) -> (f32, f32) {
        let surge =
            (self.surge + stiffness * (push - self.flow)) / (1.0 + stiffness * (stiffness + loss));
        let flow = self.flow + stiffness * surge;
        self.surge = 2.0 * surge - self.surge;
        self.flow = 2.0 * flow - self.flow;
        (surge, flow)
    }
}

/// How far a [`Cavity`] tuned to `hz` goes in half a step at `rate`: the tangent the trapezium
/// rule bends frequency by, so that it rings exactly there.
fn stiffness(hz: f32, rate: f32) -> f32 {
    (PI * (hz / rate).min(0.45)).tan()
}

/// Tunes a vessel losing `loss` so that, with a jet that arrives `late` radians after it was
/// steered, it sounds a note whose [`stiffness`] is `sounded`. Returns the vessel's own
/// stiffness and how much of a push at that note, times the loss, comes out as flow.
///
/// Round the loop the vessel, the jet and the turning-over at the edge must come to a whole
/// turn. A jet a quarter late needs the flow a quarter behind the push, which is the resonance
/// itself; one earlier or later needs a vessel tuned a little to one side.
fn tune(sounded: f32, loss: f32, late: f32) -> (f32, f32) {
    let (sine, cosine) = late.clamp(0.25, PI - 0.25).sin_cos();
    let lean = loss * cosine / sine;
    // `x² − lean·x − 1 = 0`, for the note against the vessel's own.
    let against = 0.5 * (lean + (lean * lean + 4.0).sqrt());
    (sounded / against, sine / against)
}

/// Shares of a quarter period a jet blown with `breath` takes to cross to the edge.
fn crossing(breath: f32) -> f32 {
    (MIDDLING / breath.max(1.0e-3))
        .sqrt()
        .clamp(EARLIEST, LATEST)
}

/// Seconds a scoop of `depth`, from none to the deepest, takes to rise out of; none for none.
fn scoop_seconds(depth: f32) -> f32 {
    if depth <= 0.0 {
        return 0.0;
    }
    SCOOP_QUICKEST + (SCOOP_SLOWEST - SCOOP_QUICKEST) * depth.min(1.0)
}

/// Cents a scoop holds a note under its pitch when `risen` of it, from none to all, is over.
fn scoop(depth: f32, risen: f32) -> f32 {
    if depth <= 0.0 {
        return 0.0;
    }
    let depth = depth.min(1.0);
    // The last of the control's travel fades it out, so that none is reached without a step.
    let cents = (SCOOP_LEAST + (SCOOP_MOST - SCOOP_LEAST) * depth) * (depth / 0.05).min(1.0);
    -cents * (0.5 + 0.5 * (PI * risen.clamp(0.0, 1.0)).cos())
}

#[derive(Clone, Copy, Debug, Default)]
struct Settings {
    pressure: f32,
    jet: f32,
    noise: f32,
    tone: f32,
    scoop: f32,
    attack: f32,
    release: f32,
    /// Semitones of the vibrato control.
    vibrato: f32,
    technique: Technique,
    instrument: Instrument,
    vessel: Vessel,
    /// Litres a chest holds that a player can use, when they have to breathe.
    lungs: Option<f32>,
    key_noise: f32,
}

/// What a voice needs for one control tick.
#[derive(Clone, Copy, Debug, Default)]
struct Wind {
    /// How much air the jet carries, which is the most it can put into the vessel.
    breath: f32,
    ramp: f32,
    /// Where the edge sits in the jet, off its centre, and what that alone lets in.
    offset: f32,
    rest: f32,
    /// How strongly the flow through the opening deflects the jet.
    gain: f32,
    /// Roughness of the jet, and how much of the way each stage of its smoothing goes.
    noise: f32,
    smooth: f32,
    /// How much of the way the jet moves each sample toward what steers it.
    sway: f32,
    /// How far the tongue leaves the mouth open, and how fast, a host sample, the note comes
    /// away from it.
    open: f32,
    onset: f32,
    /// What the vessel loses.
    loss: f32,
    /// The air inside the shell: how stiff each resonance is, what they lose, and how loud.
    slosh: [f32; 2],
    slosh_loss: f32,
    slosh_level: [f32; 2],
    /// The rush of air the opening colours.
    halo: [f32; 2],
    halo_level: [f32; 2],
    /// Air heard outside: with the breath, in puffs as the jet crosses the edge, the jet itself,
    /// and the rush at the start of a note whatever the breath is by then.
    air: f32,
    puffs: f32,
    spill: f32,
    burst: f32,
    air_hp: f32,
    air_lp: f32,
    loudness: f32,
    /// How much of the way the walls let the sound move each host sample.
    dull: f32,
}

#[derive(Clone, Debug)]
struct Voice {
    /// The air in the opening on the spring of the air in the vessel.
    cavity: Cavity,
    stiffness: f32,
    stiffness_step: f32,
    /// The jet on its way across the opening.
    jet: Line,
    jet_delay: f32,
    jet_step: f32,
    /// The jet as the edge meets it: what crossed, less its fastest wobbles.
    swing: f32,
    /// The jet as it is heard out past the edge, where it has spread and lost its corners.
    spilt: f32,
    slosh: [Cavity; 2],
    halo: [Cavity; 2],
    breath: f32,
    /// Pressure in the vessel at the last sample, for the picture.
    pressure: f32,
    hiss: [f32; 2],
    air_hp: f32,
    air_prev: f32,
    air_lp: f32,
    /// How far the note has come away from the tongue.
    onset: f32,
    ear: Ear,
    /// Cents the vessel is played under the note, and the note as the ear's resonator lags it.
    trim: f32,
    aim: f32,
    /// Control ticks since the pitch last jumped, for how soon the ear is trusted.
    settled: usize,
    /// The period of the note being played, in internal samples.
    period: f32,
    oversampling: usize,
    decimator: Decimator,
    blocker: DcBlocker,
    shell: Biquad,
    dull: f32,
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
            cavity: Cavity::default(),
            stiffness: 0.0,
            stiffness_step: 0.0,
            jet: Line::default(),
            jet_delay: 0.0,
            jet_step: 0.0,
            swing: 0.0,
            spilt: 0.0,
            slosh: [Cavity::default(); 2],
            halo: [Cavity::default(); 2],
            breath: 0.0,
            pressure: 0.0,
            hiss: [0.0; 2],
            air_hp: 0.0,
            air_prev: 0.0,
            air_lp: 0.0,
            onset: 0.0,
            ear: Ear::default(),
            trim: 0.0,
            aim: 440.0,
            settled: 0,
            period: 100.0,
            oversampling: 1,
            decimator: Decimator::default(),
            blocker: DcBlocker::default(),
            shell: Biquad::default(),
            dull: 0.0,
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
        self.cavity = Cavity::default();
        self.stiffness = 0.0;
        self.jet.clear();
        self.jet_delay = 0.0;
        self.swing = 0.0;
        self.spilt = 0.0;
        self.slosh = [Cavity::default(); 2];
        self.halo = [Cavity::default(); 2];
        self.breath = 0.0;
        self.pressure = 0.0;
        self.hiss = [0.0; 2];
        self.air_hp = 0.0;
        self.air_prev = 0.0;
        self.air_lp = 0.0;
        self.onset = 0.0;
        self.ear.clear();
        self.trim = 0.0;
        self.settled = 0;
        self.drift = 0.0;
        self.shell.reset();
        self.dull = 0.0;
        self.decimator.reset();
    }

    /// Lets the breath at the lips go: `poised` of it already there, the air in the vessel and
    /// the jet moving `strength` of the way they will settle to, and the air against the walls
    /// knocked by `knock`.
    ///
    /// A vessel left to find its note from a hiss would take a dozen periods over it.
    fn tongue(&mut self, poised: f32, strength: f32, knock: f32) {
        self.breath = self.breath.max(poised * self.wind.breath);
        self.onset = 0.0;
        let height = strength * self.wind.breath;
        let turn = TAU / self.period.max(4.0);
        let samples = (self.period.ceil() as usize + 4).min(self.jet.reach() as usize);
        for back in (1..=samples).rev() {
            // Upward through nothing as the first sample of the note is made.
            self.jet.write(-height * (turn * back as f32).sin());
        }
        // The state between samples that goes with that: the flow half a step on.
        self.cavity = Cavity {
            surge: height,
            flow: 0.0,
        };
        for (mode, share) in self.slosh.iter_mut().zip(SLOSH_SHARES) {
            mode.surge += knock * share * self.wind.breath;
        }
    }

    /// One internal sample. Returns what leaves the instrument.
    #[inline]
    fn step(&mut self) -> f32 {
        let wind = self.wind;
        self.stiffness += self.stiffness_step;
        self.jet_delay += self.jet_step;
        self.breath += (wind.breath - self.breath) * wind.ramp;
        self.blown += self.breath;
        let white = self.noise.next();
        let air_hp = wind.air_hp * (self.air_hp + white - self.air_prev);
        self.air_prev = white;
        self.air_hp = air_hp;
        self.air_lp += (1.0 - wind.air_lp) * (air_hp - self.air_lp);
        // The jet as it reaches the edge: what left the lips a quarter of a period ago.
        let arriving = self.jet.read(self.jet_delay);
        let (mut into, mut split, mut rough) = (0.0, 0.0, 0.0);
        if self.breath >= 1.0e-6 {
            let [first, second] = &mut self.hiss;
            *first += wind.smooth * (white - *first);
            *second += wind.smooth * (*first - *second);
            rough = wind.noise * self.breath * *second;
            self.swing += wind.sway * (arriving - self.swing);
            // A jet wholly inside or wholly outside can do no more: the share that goes in
            // saturates either way, measured from where the edge splits it at rest.
            split = wind.rest - (wind.gain * self.swing / self.breath + wind.offset).tanh();
            into = self.breath * split;
        }
        let (surge, flow) = self
            .cavity
            .push(self.stiffness, wind.loss, wind.loss * into);
        // The flow through the opening pushes the jet where it leaves the lips.
        self.jet.write(flow + rough);
        self.pressure = surge + wind.loss * flow;
        self.ear.hear(surge);
        let gust = self.breath * (wind.air + wind.puffs * split * split) + wind.burst;
        let air = gust * self.air_lp;
        self.spilt += wind.sway * (into - self.spilt);
        let mut heard = surge + wind.spill * self.spilt + air;
        for (mode, (stiffness, level)) in self
            .slosh
            .iter_mut()
            .zip(wind.slosh.into_iter().zip(wind.slosh_level))
        {
            let push = wind.slosh_loss * (into + air);
            heard += level * mode.push(stiffness, wind.slosh_loss, push).0;
        }
        for (band, (stiffness, (loss, level))) in self.halo.iter_mut().zip(
            wind.halo
                .into_iter()
                .zip(HALO_LOSS.into_iter().zip(wind.halo_level)),
        ) {
            heard += band.push(stiffness, loss, loss * level * gust * white).0;
        }
        heard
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

/// The vessel flutes.
pub(super) struct VesselFlutes {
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

impl VesselFlutes {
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
        let gusty = if settings.technique == Technique::Overblown {
            1.5
        } else {
            1.0
        };
        let litres = flow * settings.vessel.flow * gusty * seconds;
        let asked = self.performance.speaking() > 0.0;
        let air = self
            .lungs
            .blow(index, litres, settings.lungs, asked, seconds);
        voice.support = air.support;
        air.again
    }

    /// The player's fingers are set for `note`. A bottle has no holes to cover: its player
    /// takes up another.
    fn finger(&mut self, index: usize, note: &Note) {
        let mechanism = match self.settings.instrument {
            Instrument::Ocarina => Some(TERRACOTTA),
            Instrument::Bottle => None,
            Instrument::Xun => Some(CLAY),
        };
        let level = KEY_LEVEL * self.settings.key_noise;
        let player = self.lungs.player(index);
        self.fingers
            .finger(player, note.pitch, mechanism, level, note.pan, note.seed);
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
        let vessel = settings.vessel;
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
        let rises = scoop_seconds(settings.scoop) * vessel.scoop_slow;
        let scooped = scoop(settings.scoop, seconds / rises.max(1.0e-4))
            * vessel.scoop
            * (1.0 - 0.6 * voice.agility);
        let cents = voice.drift + 100.0 * SWAY * sway * wave + scooped;
        let fundamental = hertz(voice.pitch + cents / 100.0).clamp(LOWEST_HZ, internal * HIGHEST);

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

        // What the curve and the harmonics it makes pull the note by, the player hears.
        voice.settled += 1;
        let tick = 1.0 / ticks_per_second;
        if start {
            voice.aim = fundamental;
        } else {
            // The resonator the ear listens through lags a moving note, and so must what it is
            // held against.
            let lag = (1.0 / (PI * EAR_WIDTH) + 0.5) / fundamental;
            voice.aim += (fundamental - voice.aim) * (1.0 - (-tick / lag).exp());
        }
        voice.ear.tune(fundamental, EAR_WIDTH, internal);
        // A scoop is meant, and is not to be corrected; nor is a note whose resonator is still
        // filling to be believed.
        let scooping = (seconds - rises) * fundamental <= EAR_SCOOPS;
        let waited = voice.settled as f32 * tick * fundamental > EAR_WAITS;
        if voice.held && voice.level > 1.0e-4 && waited && !scooping {
            voice
                .ear
                .correct(&mut voice.trim, voice.aim, TRIM_GAIN, TRIM_LIMIT, internal);
        }
        let played = fundamental * (-voice.trim / 1200.0).exp2();

        // How late the jet arrives, and the vessel that sounds the note with one that late.
        let turn = TAU * played / internal;
        let period = internal / played;
        let jet_pole = lowpass_pole(JET_CORNER * played, internal);
        let trailing = lowpass_delay(jet_pole, turn);
        let flight = (0.25 * period * crossing(effort) - trailing).clamp(2.0, voice.jet.reach());
        let loss = vessel.loss(fundamental);
        let (own, returned) = tune(
            stiffness(played, internal),
            loss,
            turn * (flight + trailing),
        );

        // The top of the range thins out: less of the jet is offered to a small opening.
        let high = ((voice.pitch - 74.0) / 20.0).clamp(0.0, 1.0);
        let offset = (vessel.offset + vessel.offset_reach * settings.jet) * (1.0 - 0.35 * high);
        let profile = (1.0 - offset.tanh().powi(2)).max(0.2);
        let overblown = settings.technique == Technique::Overblown;
        // How strongly the jet must be deflected for the vessel to sound at all, through the
        // part of the jet's profile the edge meets; and how far over that it is.
        let threshold = 1.0 / (returned * profile * lowpass_gain(jet_pole, turn)).max(0.05);
        let over = ((vessel.over + vessel.over_law * effort * effort)
            * (1.0 - FLUTTER_UNDER * (1.0 - roll) / FLUTTER))
            .max(1.04)
            * if overblown { OVERBLOWN } else { 1.0 };
        let kick = 1.0 + KICK * (-seconds / KICK_SECONDS).exp();

        // The air that goes past the vessel. It is as loud in any band whatever the rate.
        let density = (internal / REFERENCE_RATE).sqrt();
        let gusts = if overblown { GUSTY } else { 1.0 };
        // A burst rises in a couple of milliseconds, and a note swelled into has none.
        let burst = |lasts: f32| {
            let abrupt = (0.05 / settings.attack.max(0.005)).min(1.0);
            abrupt * (1.0 - (-seconds / 0.002).exp()) * (-seconds / lasts).exp()
        };
        let mut rush = vessel.chiff
            * (0.25 + settings.noise)
            * (0.75 + 1.1 * settings.scoop)
            * burst(vessel.chiff_seconds);
        let mut inside = 1.0;
        if overblown {
            let blast = burst(BLAST_SECONDS);
            rush += BLAST * (0.35 + settings.noise) * blast;
            inside = GUSTY + BLAST_INSIDE * blast;
        }
        let speaking = performance.speaking();
        let loudness = vessel.level[settings.technique as usize]
            * (asked / MIDDLING).max(0.05).powf(-EASED)
            * (fundamental / vessel.register_hz)
                .powf(REGISTER_LAW)
                .clamp(0.5, 2.0);

        voice.shell.set_coefficients(BiquadCoefficients::peaking(
            f64::from(rate),
            vessel.shell_hz.min(rate * 0.4),
            vessel.shell_q,
            vessel.shell_db * settings.tone,
        ));
        let halo = vessel.halo * settings.noise.sqrt() * density;
        let slosh = vessel.slosh * settings.tone;
        voice.wind = Wind {
            breath: if blowing { breath } else { 0.0 },
            ramp: 1.0 - (-1.0 / (time.max(0.001) * internal)).exp(),
            offset,
            rest: offset.tanh(),
            gain: threshold * over * kick * speaking,
            noise: (0.004 + settings.noise * 0.12) * vessel.rough * inside * density,
            smooth: 1.0 - lowpass_pole(3_200.0, internal),
            sway: 1.0 - jet_pole,
            open: 1.0 - FLUTTER_HEARD * (1.0 - roll) / FLUTTER,
            onset: 1.0 - (-1.0 / ((ONSET * attack).max(0.001) * rate)).exp(),
            loss,
            slosh: SLOSH_RATIOS.map(|ratio| stiffness(ratio * fundamental, internal)),
            slosh_loss: vessel.slosh_loss,
            // One pushed past the top of the band is not there to be heard.
            slosh_level: std::array::from_fn(|n| {
                let room = 1.0 - SLOSH_RATIOS[n] * fundamental / (0.40 * internal);
                slosh * SLOSH_SHARES[n] * (4.0 * room).clamp(0.0, 1.0)
            }),
            halo: HALO_RATIOS.map(|ratio| stiffness(ratio * fundamental, internal)),
            halo_level: HALO_SHARES.map(|share| share * halo),
            air: settings.noise * vessel.air * density * gusts,
            puffs: settings.noise * vessel.puffs * density * gusts,
            spill: vessel.spill,
            burst: if blowing {
                rush * vessel.air * density * effort * speaking
            } else {
                0.0
            },
            air_hp: lowpass_pole(vessel.air_low.min(internal * 0.35), internal),
            air_lp: lowpass_pole(vessel.air_high.min(internal * 0.42), internal),
            loudness,
            dull: 1.0 - lowpass_pole(vessel.dull_hz.max(2.0 * fundamental), rate),
        };
        voice.period = period;
        if start || voice.jet_delay == 0.0 {
            voice.stiffness = own;
            voice.jet_delay = flight;
            voice.stiffness_step = 0.0;
            voice.jet_step = 0.0;
        } else {
            let steps = (TICK * voice.oversampling) as f32;
            voice.stiffness_step = (own - voice.stiffness) / steps;
            voice.jet_step = (flight - voice.jet_delay) / steps;
        }
    }

    /// Begins the note voice `index` has been given in a still vessel, whatever was sounding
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
        let (vessel, tone) = (self.settings.vessel, self.settings.tone);
        let abrupt = (SEED_ATTACK / self.settings.attack.max(0.001)).min(1.0);
        if let Some(voice) = self.voices.get_mut(index) {
            let poised = (POISED + (1.0 - POISED) * 0.5 * voice.agility) * abrupt;
            voice.tongue(poised, vessel.seed * abrupt, vessel.knock * tone * abrupt);
        }
    }
}

impl Engine for VesselFlutes {
    fn prepare(&mut self, rate: f32, voices: usize) {
        self.rate = rate;
        let internal = rate * self.oversampling(Quality::High) as f32;
        // A quarter period is all the jet needs; a whole one is kept for the picture.
        let longest = (internal / LOWEST_HZ).ceil() as usize;
        self.voices = (0..voices)
            .map(|_| {
                let mut voice = Voice::default();
                voice.jet.prepare(longest);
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
            1 => Instrument::Bottle,
            2 => Instrument::Xun,
            _ => Instrument::Ocarina,
        };
        let another = self.settings.instrument != instrument;
        self.settings = Settings {
            pressure: params.at(P_PRESSURE),
            jet: params.at(P_JET),
            noise: params.at(P_NOISE),
            tone: params.at(P_VESSEL),
            scoop: params.at(P_SCOOP),
            attack: params.at(P_ATTACK),
            release: params.at(P_RELEASE),
            vibrato: params.at(P_VIBRATO),
            technique: match params.at(P_TECHNIQUE).round() as i32 {
                1 => Technique::Overblown,
                2 => Technique::Flutter,
                _ => Technique::Normal,
            },
            instrument,
            vessel: Vessel::of(instrument),
            lungs: (params.at(P_BREATHING) >= 0.5).then(|| params.at(P_LUNGS)),
            key_noise: params.at(P_KEY_NOISE),
        };
        if another {
            // The air in one vessel means nothing in another: a held note is begun again in the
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
                let heard = voice.shell.process_sample(heard);
                voice.dull += voice.wind.dull * (heard - voice.dull);
                voice.loudness += (voice.wind.loudness - voice.loudness) * self.pan_step;
                voice.onset += (voice.wind.open - voice.onset) * voice.wind.onset;
                let heard = voice.blocker.next(voice.dull)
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
        // The pressure in a vessel is the same all through it, and falls to the room's across
        // the opening, which is drawn as the last quarter.
        let last = (picture.points.len() - 1) as f32;
        for (at, point) in picture.points.iter_mut().enumerate() {
            let out = ((at as f32 / last - 0.75) / 0.25).max(0.0);
            *point = voice.pressure * (FRAC_PI_2 * out).cos() * DISPLAY;
        }
        picture.modes = [0.0; auris_core::motion::MOTION_MODES];
        // What steered the jet through the last period is still in its line: where each part of
        // it met the edge is where it will.
        let period = voice.period.clamp(4.0, voice.jet.reach());
        let breath = voice.breath.max(1.0e-4);
        let steered = |along: f32| voice.jet.read((period * (1.0 - along)).max(2.0));
        for (index, sample) in picture.scope.iter_mut().enumerate() {
            let steered = steered(index as f32 / MOTION_SCOPE as f32) / breath;
            *sample = -(voice.wind.gain * steered + voice.wind.offset).tanh();
        }
        harmonics(|along| steered(along) * DISPLAY, &mut picture.partials);
        // What is heard is how fast that flow changes, a harmonic as many times faster.
        for (index, partial) in picture.partials.iter_mut().enumerate() {
            *partial *= (index + 1) as f32;
        }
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

    const NAMES: [&str; 3] = ["Ocarina", "Blown Bottle", "Xun"];
    const OCARINA: usize = 0;
    const BOTTLE: usize = 1;
    const XUN: usize = 2;
    const OVERBLOWN: f32 = 1.0;
    const FLUTTERED: f32 = 2.0;

    /// Vessel number `which` with a steady breath, and `settings` over that.
    fn blown(which: usize, settings: &[(&str, f32)]) -> Physical {
        let mut instrument = Physical::new(Model::Ocarina);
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
            let at = |n: i32| {
                let cents = from + step * f64::from(n);
                (
                    cents,
                    goertzel(samples, rate, hz(pitch) * (cents / 1200.0).exp2()),
                )
            };
            (-count..=count)
                .map(at)
                .max_by(|a, b| a.1.total_cmp(&b.1))
                .unwrap()
                .0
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

    /// Decibels of everything in `levels` past the first, together.
    fn overtones(levels: &[f64]) -> f64 {
        let power = |level: &f64| 10.0_f64.powf(level / 10.0);
        10.0 * levels[1..].iter().map(power).sum::<f64>().log10()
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

    /// Milliseconds, in fives, before a note is half as loud as it will be.
    fn spoken_ms(audio: &[f32]) -> usize {
        let settled = rms(&audio[24_000..]);
        5 * audio
            .chunks(240)
            .position(|chunk| rms(chunk) > 0.5 * settled)
            .unwrap()
    }

    #[test]
    fn the_controls_are_what_a_saved_project_names() {
        let instrument = Physical::new(Model::Ocarina);
        assert_eq!(instrument.descriptor().id, "auris.physical.ocarina");
        assert_eq!(instrument.descriptor().name, "Physical Vessel Flute");
        let expected = [
            ("pressure", "Breath Pressure", 0.0, 1.0, 0.55),
            ("jet_shape", "Jet Shape", 0.0, 1.0, 0.38),
            ("breath_noise", "Breath Noise", 0.0, 1.0, 0.20),
            ("vessel_tone", "Vessel Tone", 0.0, 1.0, 0.45),
            ("scoop", "Breath Scoop", 0.0, 1.0, 0.22),
            ("attack", "Attack", 0.005, 0.4, 0.035),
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
        assert_eq!(own[13].default, 0.18);
        for id in [5, 6] {
            assert_eq!(own[id].curve, ParamValueCurve::Logarithmic);
        }
        let shared: Vec<_> = instrument.parameters()[14..]
            .iter()
            .map(|param| param.key.to_string())
            .collect();
        assert_eq!(shared, ["level", "width", "quality"]);
        let choices = |key: &str| instrument.descriptor_for_key(key).unwrap().choices.to_vec();
        assert_eq!(choices("instrument"), NAMES);
        assert_eq!(
            choices("technique"),
            ["Normal", "Overblown Chiff", "Flutter"]
        );
        assert_eq!(Model::Ocarina.instrument_selector().unwrap().id.0, 10);
        assert!(Model::Ocarina.is_sustained());
        assert_eq!(Model::Ocarina.voices(), 12);
    }

    #[test]
    fn a_vessels_opening_is_the_one_helmholtz_gives_its_note() {
        for which in [Instrument::Ocarina, Instrument::Bottle, Instrument::Xun] {
            let vessel = Vessel::of(which);
            for pitch in [48_u8, 60, 72, 84, 96] {
                let hz = pitch_to_hz(f32::from(pitch));
                let (area, volume) = (vessel.aperture(hz), vessel.volume(hz));
                let sounded = SOUND / TAU * (area / (volume * vessel.neck)).sqrt();
                assert!((sounded / hz - 1.0).abs() < 1.0e-5, "{which:?} {pitch}");
                // An octave up has twice the opening.
                let above = vessel.aperture(2.0 * hz) / area;
                assert!((above - 2.0).abs() < 1.0e-4, "{which:?} {pitch}: {above}");
            }
        }
        // A third of a litre with a neck a centimetre and a half across, which a bottle has.
        let bottle = Vessel::of(Instrument::Bottle);
        let across = 2.0 * (bottle.aperture(196.0) / PI).sqrt();
        assert!((0.013..0.020).contains(&across), "{across} m");
    }

    #[test]
    fn a_wider_opening_loses_more() {
        for which in [Instrument::Ocarina, Instrument::Bottle, Instrument::Xun] {
            let vessel = Vessel::of(which);
            let losses = [72_u8, 84, 96].map(|pitch| vessel.loss(pitch_to_hz(f32::from(pitch))));
            assert!(
                losses[0] < losses[1] && losses[1] < losses[2] && losses[2] < 0.45,
                "{which:?}: {losses:?}"
            );
        }
        let at = |which| Vessel::of(which).loss(392.0);
        assert!(at(Instrument::Bottle) < at(Instrument::Ocarina));
        assert!(at(Instrument::Ocarina) < at(Instrument::Xun));
    }

    #[test]
    fn a_cavity_rings_at_its_pitch_and_dies_as_fast_as_it_loses() {
        for (rate, hz) in [
            (96_000.0_f32, 130.0_f32),
            (96_000.0, 2_000.0),
            (16_000.0, 1_500.0),
        ] {
            let loss = 0.02;
            let stiff = stiffness(hz, rate);
            let mut cavity = Cavity {
                surge: 0.0,
                flow: 1.0,
            };
            let periods = 20.0_f32;
            let (mut crossings, mut first, mut last, mut before) = (0, 0.0, 0.0, 1.0_f32);
            let mut n = 0.0_f32;
            while crossings <= periods as i32 {
                let (_, flow) = cavity.push(stiff, loss, 0.0);
                if before <= 0.0 && flow > 0.0 {
                    last = n - flow / (flow - before);
                    if crossings == 0 {
                        first = last;
                    }
                    crossings += 1;
                }
                before = flow;
                n += 1.0;
            }
            let heard = periods * rate / (last - first);
            assert!((heard / hz - 1.0).abs() < 1.0e-3, "{hz} rings at {heard}");
            // The amplitude falls by half the loss a radian, a little less near the band edge.
            let fell = cavity.surge.hypot(cavity.flow).ln();
            let expected = -0.5 * loss * TAU * hz * n / rate;
            assert!(
                (fell / expected - 1.0).abs() < 0.07,
                "{hz}: {fell} against {expected} nepers"
            );
        }
    }

    #[test]
    fn nothing_can_run_a_cavity_away() {
        // Retuned anywhere on every step with nothing pushing it, its energy only falls.
        let mut noise = Noise::default();
        let mut cavity = Cavity {
            surge: 3.0,
            flow: -4.0,
        };
        let mut energy = 25.0_f32;
        for _ in 0..50_000 {
            let stiff = stiffness(24_000.0 * (1.0 + noise.next()), 96_000.0);
            cavity.push(stiff, 0.02, 0.0);
            let now = cavity.surge.powi(2) + cavity.flow.powi(2);
            assert!(
                now <= energy * (1.0 + 1.0e-5) + 1.0e-30,
                "{energy} then {now}"
            );
            energy = now;
        }
        // Pushed as hard as may be at its own note, it goes no further than its loss allows.
        for loss in [0.02_f32, 0.1, 0.5] {
            let stiff = stiffness(700.0, 96_000.0);
            let mut cavity = Cavity::default();
            let mut top = 0.0_f32;
            for n in 0..60_000 {
                let push = (TAU * 700.0 * n as f32 / 96_000.0).sin().signum();
                top = top.max(cavity.push(stiff, loss, loss * push).1.abs());
            }
            assert!((1.0..1.6).contains(&top), "losing {loss}: {top}");
        }
    }

    #[test]
    fn a_vessel_is_tuned_for_a_jet_that_is_early_or_late() {
        let rate = 96_000.0_f32;
        for (turns, late, loss) in [
            (60_u16, 1.2_f32, 0.08_f32),
            (60, FRAC_PI_2, 0.08),
            (400, 2.0, 0.2),
            (900, 1.9, 0.3),
        ] {
            // So many whole turns in what is measured.
            let turn = TAU * f32::from(turns) / 48_000.0;
            let hz = turn * rate / TAU;
            let (own, returned) = tune(stiffness(hz, rate), loss, late);
            let mut cavity = Cavity::default();
            let (mut re, mut im) = (0.0_f64, 0.0_f64);
            for n in 0..96_000 {
                let phase = f64::from(turn) * f64::from(n);
                let flow = cavity.push(own, loss, loss * phase.sin() as f32).1;
                if n >= 48_000 {
                    re += f64::from(flow) * phase.sin() / 24_000.0;
                    im += f64::from(flow) * phase.cos() / 24_000.0;
                }
            }
            assert!((re.hypot(im) as f32 / returned - 1.0).abs() < 2.0e-3);
            // The vessel's lag and the jet's make half a turn; the edge makes the other.
            let lag = -im.atan2(re) as f32 + late;
            assert!((lag - PI).abs() < 2.0e-3, "{turns} {late}: {lag}");
        }
        // At a middling breath the jet takes its quarter; blown harder it crosses sooner.
        assert_eq!(crossing(MIDDLING), 1.0);
        assert!(crossing(0.3) > 1.0 && crossing(0.7) < 1.0);
        assert_eq!((crossing(0.0), crossing(1.0e9)), (LATEST, EARLIEST));
    }

    /// The worst tuning of one vessel from C3 to C7, every way it is blown.
    fn in_tune(which: usize) {
        let mut worst = 0.0_f64;
        for pitch in (48..=96_u8).step_by(3) {
            for (velocity, pressure) in [
                (0.25, 0.2),
                (0.25, 0.9),
                (0.6, 0.55),
                (1.0, 0.2),
                (1.0, 0.9),
            ] {
                let audio =
                    rig(which, &[("pressure", pressure)]).render(43_200, &[on(pitch, velocity)]);
                let settled = &audio[12_000..];
                assert!(db(settled) > -60.0, "{pitch} at {velocity}: silent");
                let cents = cents_off(settled, 48_000.0, pitch);
                worst = worst.max(cents.abs());
                assert!(
                    cents.abs() <= 1.0,
                    "{} {pitch} at velocity {velocity}, pressure {pressure}: {cents:.2} cents",
                    NAMES[which]
                );
            }
        }
        println!("{}: {worst:.2} cents at the furthest", NAMES[which]);
    }

    #[test]
    fn an_ocarina_is_within_a_cent_over_four_octaves_at_every_dynamic() {
        in_tune(OCARINA);
    }

    #[test]
    fn a_blown_bottle_is_within_a_cent_over_four_octaves_at_every_dynamic() {
        in_tune(BOTTLE);
    }

    #[test]
    fn a_xun_is_within_a_cent_over_four_octaves_at_every_dynamic() {
        in_tune(XUN);
    }

    #[test]
    fn neither_a_technique_a_control_nor_the_rate_moves_the_note() {
        for (which, name) in NAMES.into_iter().enumerate() {
            for (settings, rate) in [
                (&[("technique", OVERBLOWN)][..], 48_000.0),
                (&[("technique", FLUTTERED)][..], 48_000.0),
                (&[("jet_shape", 0.0)][..], 48_000.0),
                (&[("jet_shape", 1.0), ("pressure", 1.0)][..], 48_000.0),
                (&[("vessel_tone", 1.0), ("scoop", 1.0)][..], 48_000.0),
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
    fn a_vessel_sounds_its_note_and_next_to_nothing_over_it() {
        for (which, name) in NAMES.into_iter().enumerate() {
            for pitch in [48_u8, 60, 72, 84] {
                let levels = harmonics_db(&held(which, &[], pitch, 0.8), pitch, 8);
                for level in &levels[1..3] {
                    assert!(
                        (-40.0..-18.0).contains(level),
                        "{name} {pitch}: {levels:.1?}"
                    );
                }
                assert!(
                    levels[3..].iter().all(|level| *level < -33.0),
                    "{name} {pitch}: {levels:.1?}"
                );
            }
        }
        // An ocarina's fourth harmonic and all above it are lost under everything else.
        let levels = harmonics_db(&held(OCARINA, &[], 72, 0.8), 72, 8);
        assert!(
            levels[3..].iter().all(|level| *level < -35.0),
            "{levels:.1?}"
        );
    }

    #[test]
    fn an_ocarina_has_none_of_the_overtones_of_an_open_pipe() {
        for pitch in [62_u8, 67, 74] {
            let vessel = overtones(&harmonics_db(&held(OCARINA, &[], pitch, 0.8), pitch, 6));
            // A concert flute and a dizi, each blown as it comes.
            for (model, instrument) in [(Model::TinWhistle, 1.0), (Model::Shakuhachi, 1.0)] {
                let mut pipe = Physical::new(model);
                pipe.set_param_by_key("instrument", instrument);
                pipe.set_param_by_key("vibrato", 0.0);
                let audio =
                    Rig::new(Box::new(pipe), 48_000.0, 256, 2).render(48_000, &[on(pitch, 0.8)]);
                let open = overtones(&harmonics_db(&audio[24_000..], pitch, 6));
                assert!(
                    vessel < -20.0 && vessel < open - 10.0,
                    "{pitch}: {vessel:.1} dB against {model:?}'s {open:.1}"
                );
            }
        }
    }

    #[test]
    fn a_xun_is_the_darkest_of_them() {
        for pitch in [55_u8, 67, 79] {
            let above = [OCARINA, BOTTLE, XUN]
                .map(|which| overtones(&harmonics_db(&held(which, &[], pitch, 0.8), pitch, 8)));
            assert!(
                above[XUN] + 1.5 < above[OCARINA] && above[XUN] + 1.5 < above[BOTTLE],
                "{pitch}: {above:.1?}"
            );
        }
    }

    #[test]
    fn an_edge_off_the_centre_of_the_jet_adds_the_octave() {
        for (which, name) in NAMES.into_iter().enumerate() {
            let octave = |jet: f32| {
                let settings = [("jet_shape", jet), ("breath_noise", 0.0)];
                harmonics_db(&held(which, &settings, 67, 0.8), 67, 2)[1]
            };
            let (centred, some, far) = (octave(0.0), octave(0.38), octave(1.0));
            assert!(
                centred + 3.0 < some && some + 1.0 < far && far < -12.0,
                "{name}: {centred:.1}, {some:.1}, {far:.1} dB"
            );
        }
    }

    #[test]
    fn every_vessel_swells_and_grows_a_little_brighter_the_harder_it_is_blown() {
        for (which, name) in NAMES.into_iter().enumerate() {
            for pitch in [57_u8, 69, 81] {
                let takes = [0.25, 0.6, 1.0].map(|velocity| held(which, &[], pitch, velocity));
                // The octave is the edge's; the harmonics over it are the hard blowing's.
                let above = takes.each_ref().map(|take| {
                    let levels = harmonics_db(take, pitch, 5);
                    levels[2]
                });
                assert!(
                    above[0] + 1.0 < above[1] && above[1] + 1.0 < above[2],
                    "{name} {pitch}: the twelfth at {above:.1?} dB"
                );
                let span = db(&takes[2]) - db(&takes[0]);
                assert!((6.0..20.0).contains(&span), "{name} {pitch}: {span:.1} dB");
            }
        }
    }

    #[test]
    fn a_bottle_begins_with_a_rush_of_air_an_ocarina_has_not() {
        for pitch in [55_u8, 60, 67, 74] {
            let [ocarina, bottle] = [OCARINA, BOTTLE].map(|which| {
                let audio = rig(which, &[]).render(48_000, &[on(pitch, 0.8)]);
                // Between the harmonics over the first sixty milliseconds, against the note.
                let rush = breath_db(&audio[..2_880], pitch) + db(&audio[..2_880]);
                (
                    rush - db(&audio[24_000..]),
                    breath_db(&audio[24_000..], pitch),
                )
            });
            assert!(
                bottle.0 > ocarina.0 + 6.0,
                "{pitch}: starts at {:.1} dB against {:.1}",
                bottle.0,
                ocarina.0
            );
            assert!(
                bottle.1 > ocarina.1 + 6.0,
                "{pitch}: goes on at {:.1} dB against {:.1}",
                bottle.1,
                ocarina.1
            );
        }
    }

    #[test]
    fn the_breath_in_a_bottle_is_hollow_around_two_and_a_half_times_the_note() {
        // Read off the harmonics, a neck's rush falls away either side of 2.4 of the note.
        let audio = rig(BOTTLE, &[("breath_noise", 0.6), ("vessel_tone", 0.0)])
            .render(144_000, &[on(72, 0.8)]);
        let at = |ratio: f64| {
            let power: f64 = (-20..=20)
                .map(|n| hz(72) * ratio + 3.0 * f64::from(n))
                .map(|hz| windowed(&audio[24_000..], hz).powi(2))
                .sum();
            10.0 * power.log10()
        };
        let (hollow, over, far) = (at(2.4), at(4.5), at(8.5));
        assert!(
            hollow > over + 3.0 && over > far,
            "{hollow:.1}, {over:.1}, {far:.1} dB"
        );
    }

    #[test]
    fn the_shell_adds_two_resonances_that_are_not_harmonics() {
        for (which, name) in NAMES.into_iter().enumerate() {
            for ratio in SLOSH_RATIOS {
                let at = |tone: f32| {
                    let settings = [("vessel_tone", tone), ("breath_noise", 0.5)];
                    let audio = held(which, &settings, 67, 0.8);
                    let power: f64 = (-6..=6)
                        .map(|n| hz(67) * f64::from(ratio) + 3.0 * f64::from(n))
                        .map(|hz| windowed(&audio, hz).powi(2))
                        .sum();
                    10.0 * power.log10() - 20.0 * windowed(&audio, hz(67)).log10()
                };
                let (bare, full) = (at(0.0), at(1.0));
                assert!(
                    full > bare + 0.5 && full < -25.0,
                    "{name} at {ratio}: {bare:.1} then {full:.1} dB"
                );
            }
        }
    }

    #[test]
    fn glass_goes_on_ringing_from_the_tongue_after_clay_has_stopped() {
        // Samples a knock on the shell of a middle C takes to fall by sixty decibels.
        let rings = [Instrument::Ocarina, Instrument::Bottle, Instrument::Xun].map(|which| {
            let vessel = Vessel::of(which);
            let stiff = stiffness(SLOSH_RATIOS[0] * 261.6, 96_000.0);
            let mut air = Cavity {
                surge: 1.0,
                flow: 0.0,
            };
            (0..96_000)
                .find(|_| {
                    air.push(stiff, vessel.slosh_loss, 0.0);
                    air.surge.hypot(air.flow) < 1.0e-3
                })
                .unwrap()
        });
        assert!(
            rings[BOTTLE] > 3 * rings[OCARINA] && rings[OCARINA] > 2 * rings[XUN],
            "{rings:?}"
        );
        // And it is heard: the knock is most of what the shell adds to the start of a bottle's
        // note, and is gone from it a moment later.
        let take = |tone: f32| {
            let settings = [("vessel_tone", tone), ("breath_noise", 0.0), ("scoop", 0.0)];
            rig(BOTTLE, &settings).render(9_600, &[on(60, 0.8)])
        };
        let (with, without) = (take(1.0), take(0.0));
        let added: Vec<f32> = with.iter().zip(&without).map(|(a, b)| a - b).collect();
        let at = |from: usize| windowed(&added[from..from + 1_440], hz(60) * 3.7);
        let fell = 20.0 * (at(0) / at(1_440)).log10();
        assert!(fell > 8.0, "falls {fell:.1} dB");
    }

    #[test]
    fn a_scoop_bends_the_start_of_a_note_and_leaves_it_exactly_on_pitch() {
        assert_eq!((scoop(0.0, 0.0), scoop_seconds(0.0)), (0.0, 0.0));
        for depth in [0.05_f32, 0.22, 1.0] {
            let least = scoop(depth, 0.0);
            assert!((-45.0..=-12.0).contains(&least), "{depth}: {least} cents");
            assert_eq!((scoop(depth, 1.0), scoop(depth, 9.0)), (0.0, 0.0));
            assert!(scoop(depth, 0.3) < scoop(depth, 0.6));
        }
        for pitch in [69_u8, 76, 81] {
            let start = |which: usize, depth: f32| {
                let settings = [("scoop", depth), ("breath_noise", 0.0)];
                let audio = rig(which, &settings).render(24_000, &[on(pitch, 0.8)]);
                [480, 9_600].map(|at| cents_at(&audio, pitch, at))
            };
            for (which, name) in NAMES.into_iter().enumerate() {
                let (none, all) = (start(which, 0.0), start(which, 1.0));
                assert!(none[0].abs() < 6.0, "{name} {pitch}: {none:.1?}");
                assert!(all[0] < none[0] - 10.0, "{name} {pitch}: {all:.1?}");
                for settled in [none[1], all[1]] {
                    assert!(settled.abs() < 1.0, "{name} {pitch}: {settled:.2} cents");
                }
            }
            // A tilted head bends a xun much further than breath alone does an ocarina.
            let (ocarina, xun) = (start(OCARINA, 0.6)[0], start(XUN, 0.6)[0]);
            assert!(xun < ocarina - 15.0, "{pitch}: {xun:.1} and {ocarina:.1}");
        }
    }

    #[test]
    fn a_vessel_speaks_at_once_and_without_an_accent() {
        for (which, name) in NAMES.into_iter().enumerate() {
            let longest = if which == BOTTLE { 45 } else { 30 };
            let mut slowest = 0;
            for pitch in (48..=96_u8).step_by(6) {
                for (velocity, pressure) in [(0.25, 0.2), (0.25, 0.55), (0.6, 0.55), (1.0, 0.9)] {
                    let audio = rig(which, &[("pressure", pressure)])
                        .render(48_000, &[on(pitch, velocity)]);
                    let spoke = spoken_ms(&audio);
                    slowest = slowest.max(spoke);
                    assert!(
                        spoke < longest,
                        "{name} {pitch} at {velocity}, {pressure}: {spoke} ms"
                    );
                    let settled = rms(&audio[24_000..]);
                    let loudest = audio[..24_000].chunks(2_400).map(rms).fold(0.0, f32::max);
                    let over = 20.0 * (loudest / settled).log10();
                    assert!(
                        over < 2.0,
                        "{name} {pitch} at {velocity}: {over:.1} dB over"
                    );
                }
            }
            println!("{name}: {slowest} ms at the slowest");
        }
    }

    #[test]
    fn an_overblown_note_begins_with_a_blast_of_wind_and_has_no_octave_to_jump_to() {
        for (which, name) in NAMES.into_iter().enumerate() {
            let take = |technique: f32| {
                let settings = [("technique", technique), ("pressure", 1.0)];
                rig(which, &settings).render(48_000, &[on(67, 1.0)])
            };
            let (plain, windy) = (take(0.0), take(OVERBLOWN));
            let air = |audio: &[f32]| breath_db(audio, 67) + db(audio);
            let blast = air(&windy[480..4_800]) - air(&plain[480..4_800]);
            assert!(blast > 4.0, "{name}: the blast is {blast:.1} dB over");
            let fell = air(&windy[480..4_800]) - air(&windy[24_000..28_320]);
            assert!(fell > 3.0, "{name}: the blast falls {fell:.1} dB");
            let rough = breath_db(&windy[24_000..], 67) - breath_db(&plain[24_000..], 67);
            assert!(rough > 2.5, "{name}: {rough:.1} dB rougher");
            let levels = harmonics_db(&windy[24_000..], 67, 3);
            assert!(
                levels[1] < -18.0 && levels[2] < -18.0,
                "{name}: {levels:.1?}"
            );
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
                let mean = rolled.iter().sum::<f64>() / rolled.len() as f64;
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
    fn the_vibrato_blooms_and_is_the_breaths_before_it_is_the_pitchs() {
        for (which, name) in NAMES.into_iter().enumerate() {
            let settings = [("vibrato", 0.3), ("breath_noise", 0.0)];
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
    fn a_slur_does_not_stop_the_air_and_lands_on_its_note() {
        for (which, name) in NAMES.into_iter().enumerate() {
            for leap in [2_u8, 7, 12] {
                let mut line = rig(which, &[("legato", 1.0), ("breath_noise", 0.0)]);
                let before = line.render(24_000, &[on(64, 0.8)]);
                let after = line.render(48_000, &[on(64 + leap, 0.8)]);
                assert_eq!(line.instrument.active_voices(), 1, "{name} +{leap}");
                let quietest = after.chunks(480).map(db).fold(f64::INFINITY, f64::min);
                assert!(
                    quietest > db(&before[12_000..]) - 10.0,
                    "{name} +{leap}: falls to {quietest:.1} dB"
                );
                let cents = cents_off(&after[12_000..], 48_000.0, 64 + leap);
                assert!(cents.abs() <= 1.0, "{name} +{leap}: {cents:.2} cents");
            }
        }
    }

    #[test]
    fn every_vessel_and_technique_plays_its_phrase_at_the_packs_loudness() {
        for (which, name) in NAMES.into_iter().enumerate() {
            for (technique, way) in ["Normal", "Overblown Chiff", "Flutter"]
                .into_iter()
                .enumerate()
            {
                let mut instrument = Physical::new(Model::Ocarina);
                instrument.set_param_by_key("instrument", which as f32);
                instrument.set_param_by_key("technique", technique as f32);
                let audio = render(&mut instrument, &phrase(Model::Ocarina.id()));
                let lufs = auris_dsp::loudness::integrated_lufs(&audio).unwrap();
                let top = audio
                    .iter_channels()
                    .map(peak_db)
                    .fold(f32::NEG_INFINITY, f32::max);
                println!("{name}, {way}: {lufs:.2} LUFS, peak {top:.2} dBFS");
                assert!(
                    (lufs - REFERENCE_LUFS).abs() <= 0.25,
                    "{name}, {way}: {lufs} LUFS"
                );
                assert!(top < -1.5, "{name}, {way} peaks at {top} dBFS");
            }
        }
    }

    #[test]
    fn the_range_is_even() {
        for (which, name) in NAMES.into_iter().enumerate() {
            let levels: Vec<f64> = (48..=96_u8)
                .step_by(4)
                .map(|pitch| db(&held(which, &[], pitch, 0.7)))
                .collect();
            let spread = levels.iter().copied().fold(f64::MIN, f64::max)
                - levels.iter().copied().fold(f64::MAX, f64::min);
            assert!(spread < 7.0, "{name}: {levels:.1?}");
            assert!(
                levels
                    .windows(2)
                    .all(|pair| (pair[1] - pair[0]).abs() < 2.5),
                "{name}: {levels:.1?}"
            );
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
                        ("vessel_tone", 1.0),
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
                        audio.iter().all(|sample| sample.is_finite()) && peak(&audio) < 2.0,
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
                let mut instrument = Physical::new(Model::Ocarina);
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
    fn changing_the_vessel_under_a_held_note_is_survived() {
        let mut player = rig(OCARINA, &[("vessel_tone", 1.0), ("pressure", 1.0)]);
        player.render(12_000, &[on(67, 1.0)]);
        for which in [BOTTLE, XUN, OCARINA, XUN, BOTTLE, OCARINA] {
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
    fn a_player_runs_out_of_breath_and_starts_again_in_tune() {
        for (which, name) in NAMES.into_iter().enumerate() {
            let settings = [
                ("breathing", 1.0),
                ("lung_capacity", 2.0),
                ("breath_noise", 0.0),
            ];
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
            assert!((3.0..18.0).contains(&at), "{name} breathes at {at} s");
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
                let mut player = Rig::new(
                    Box::new(blown(which, &[("breath_noise", 0.5)])),
                    rate,
                    256,
                    2,
                );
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
    fn fingers_are_heard_on_holes_and_a_bottle_has_none() {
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
            if which == BOTTLE {
                assert_eq!(peak(&added), 0.0, "{name}");
                continue;
            }
            assert_eq!(peak(&added[..9_600]), 0.0, "{name}: before");
            let level = db(&added[9_600..11_520]);
            assert!((-75.0..-30.0).contains(&level), "{name}: {level:.1} dB");
            assert!(db(&added[12_000..]) < level - 40.0, "{name}: rings on");
        }
    }

    #[test]
    fn a_stolen_voice_leaves_no_click() {
        for (which, name) in NAMES.into_iter().enumerate() {
            let mut player = rig(which, &[("breath_noise", 0.0)]);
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
    fn the_mono_downmix_is_the_instrument_at_any_width() {
        for (which, name) in NAMES.into_iter().enumerate() {
            let take = |width: f32, channels: usize| {
                let player = blown(which, &[("width", width)]);
                Rig::new(Box::new(player), 48_000.0, 256, channels)
                    .render_stereo(9_600, &[on(50, 0.8), NoteEvent::note_on(2_000, 90, 0.8)])
            };
            let ((left, right), (mono, _)) = (take(1.0, 2), take(1.0, 1));
            let (narrow, _) = take(0.0, 2);
            for (n, mono) in mono.iter().enumerate() {
                let mid = 0.5 * (left[n] + right[n]);
                assert!((mid - mono).abs() < 1.0e-6, "{name} frame {n}");
                assert!((mid - narrow[n]).abs() < 1.0e-6, "{name} frame {n}");
            }
            assert!(left != right, "{name}: two notes apart are heard apart");
        }
    }

    #[test]
    fn a_vessels_picture_is_one_pressure_inside_and_none_at_the_opening() {
        for (which, name) in NAMES.into_iter().enumerate() {
            let mut player = rig(which, &[]);
            let monitor = player.instrument.motion_monitor().unwrap();
            monitor.watch(true);
            player.render(24_000, &[on(67, 0.8)]);
            let mut most = 0.0_f32;
            for _ in 0..12 {
                player.render(1_701, &[]);
                let frame = monitor.read().unwrap();
                let points = frame.voices[0].points;
                most = most.max(points[0].abs());
                assert!(points[..40].iter().all(|point| *point == points[0]));
                assert!(points[63].abs() <= 1.0e-6, "{name}");
                let partials = frame.voices[0].partials;
                assert!(
                    partials[1..]
                        .iter()
                        .all(|partial| *partial < 0.25 * partials[0]),
                    "{name}: {partials:?}"
                );
            }
            assert!((0.002..0.05).contains(&most), "{name}: {most}");
        }
    }

    #[test]
    fn nothing_depends_on_the_block_size_or_allocates() {
        for (which, name) in NAMES.into_iter().enumerate() {
            for technique in [0.0, OVERBLOWN, FLUTTERED] {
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
