//! Eastern and drone bowed strings: an erhu, a morin khuur and a hurdy-gurdy.
//!
//! All three are one string under rosin, solved the way the orchestral strings are: two
//! travelling waves either side of the bow, and a friction that sticks or slides at the one
//! speed where the falling friction curve and the string's own impedance agree. What makes
//! each of them itself is everything round that string.
//!
//! An **erhu** has no fingerboard and no wooden top. Its bridge stands on a python skin
//! stretched over the front of a small hexagonal tube, and a skin answers the string where a
//! violin's plates are quietest, between 900 Hz and 3 kHz: the nasal, sung colour of the
//! instrument, which is the skin's own modes and the tube behind them. The finger stops the
//! string in the air, so it slides along it as far as an octave without a break, and it
//! shakes a note by pressing as much as by rolling. Pressing a string that nothing backs
//! stretches it, which can only raise the note: the vibrato leans sharp, and blooms after the
//! note has settled.
//!
//! A **morin khuur** is strung with bundles of horsehair or nylon, a hundred strands and more
//! lying side by side, over a deep trapezoid of wood. No two strands are at quite the same
//! tension, so part of the wave comes back from the far end a little later than the rest: the
//! top of the spectrum is taken off and smeared, the string loses more of itself each period,
//! and the hair of the bow has many surfaces to rub on. That is its smoke.
//!
//! A **hurdy-gurdy** is bowed by a rosined wheel. The wheel never turns round, so there is no
//! bow change and a note lasts as long as the crank goes; what rosin it carries is not even
//! all the way round, and the tone breathes at the wheel's own pace. Keys press tangents
//! against the string: a note changes at once and cannot be slid to. Beside the melody string
//! run the drones, and one of them, the *trompette*, stands on a loose bridge — the *chien*,
//! the dog — with one foot free. Cranked gently the foot stays down. A flick of the wrist
//! makes the string pull harder than the foot is held, the foot lifts, and it comes down on the
//! soundboard once a period with a rap: the buzz the instrument is known by. It is solved here
//! as what it is, a small mass thrown up by the string's force and landing with less speed
//! than it fell with, so it can only lose energy and never feeds any back to the string.
//!
//! Each player listens, as the orchestral ones do. A string that slips more than once a
//! period is leaned into, and bowed nearer the bridge if leaning does not stop it; and because
//! a firm bow pulls a note flat, more the higher it is, the period of what is sounding is timed
//! and the stopping finger moved until it is the note's.

use std::borrow::Cow;
use std::f32::consts::{PI, TAU};

use auris_core::motion::{MOTION_BODY, MOTION_POINTS, MOTION_SCOPE, MotionVoice};
use auris_core::{ParamDescriptor, ParamUnit, ParamValueCurve};
use auris_dsp::{Biquad, BiquadCoefficients, DcBlocker};

use super::body::{self, Radiator, seeded};
use super::bowed::{
    GRIP, NEARER, NEARER_FROM, NEAREST_DRAWN, SLIDE, SLIP, SPLIT, SPLIT_LISTENINGS, Spread,
    evened_stroke, friction, stroke_speed,
};
use super::rotors::pole;
use super::waveguide::{Decimator, Ear, Line, Noise, lowpass_delay, lowpass_gain, lowpass_pole};
use super::{
    Declick, Engine, Mute, Note, Performance, Quality, TICK, harmonics, hertz, touch_position,
};
use crate::ParamBank;

const P_INSTRUMENT: u32 = 0;
const P_PRESSURE: u32 = 1;
const P_SPEED: u32 = 2;
const P_POSITION: u32 = 3;
const P_DAMPING: u32 = 4;
const P_BODY: u32 = 5;
const P_BUZZ: u32 = 6;
const P_DRONE: u32 = 7;
const P_VIBRATO: u32 = 8;
const P_GLIDE: u32 = 9;
const P_LEGATO: u32 = 10;
const P_RELEASE: u32 = 11;
const P_TECHNIQUE: u32 = 12;

/// The lightest and the heaviest bow the pressure control asks for, as shares of the most a
/// string takes at the bow's speed and place: the range the orchestral strings were measured
/// to hold Helmholtz's motion in.
const LIGHTEST: f32 = 0.12;
const HEAVIEST: f32 = 0.6;
/// Where on that scale the Bow Pressure control's middle sits. The control rests at its
/// middle; the string is steadiest a third of the way up the scale.
const PRESSURE_REST: f32 = 0.3;
/// The nearest the bridge, as a share of the sounding string, that the string holds its
/// motion, and how much of the way a bow could not go becomes weight.
const NEAREST_HELD: f32 = 0.09;
const LEAN: f32 = 0.5;
/// The share a note is caught at on a full stroke and on the softest one.
const CATCH: f32 = 0.55;
const CATCH_SOFT: f32 = 0.34;
/// Periods over which that first firmness eases to the pressure asked for.
const EASE_PERIODS: f32 = 16.0;
/// Fewest internal samples a kink may take from the bow to the bridge and back before the
/// string is run at twice the rate again.
const FINEST: f32 = 9.0;
/// Periods a player listens for before making up their mind, and the least time that takes.
const LISTEN_PERIODS: f32 = 5.0;
const LISTEN_SECONDS: f32 = 0.025;
/// How much of the pitch error heard in one listening the finger takes out; the most it moves
/// at once, and ever, as shares of the string's length.
const INTONATION: f32 = 0.5;
const NUDGE: f32 = 0.003;
const REACH: f32 = 0.02;
/// How far from the period it is meant to have a period heard may be and still be taken for
/// one of the note's: a bow turning round, or a string not yet caught, is neither.
const EVEN: f32 = 0.06;
/// How wide the ear's own resonance is, as a share of the note: wide enough to follow a
/// vibrato, narrow enough that it hears one crossing a period under the brightest tone.
const EAR_WIDTH: f32 = 0.25;
/// Lowest note a string is long enough for.
const LOWEST_HZ: f32 = 24.0;
/// How much of the loss filter's delay the loop is shortened by before anybody has listened.
const FILTER_SHARE: f32 = 0.9;
const DISPLAY: f32 = 0.012;
/// Scale of a string's wave at the bridge before the body, bowed and plucked.
const DRIVE: f32 = 0.35;
const PLUCK_DRIVE: f32 = 1.5;
/// How much more readily a gripped string gives under the hair than it is carried sideways,
/// below which multiple of the note it does not, and the notes between which it stops doing
/// so: the effective torsion the orchestral strings settle their low notes with.
const TWIST: f32 = 2.0;
const TWIST_BELOW: f32 = 2.0;
const TWIST_FULL_HZ: f32 = 131.0;
const TWIST_NONE_HZ: f32 = 262.0;
/// Where a plucking finger is along an open string, from the bridge, and the seconds it takes
/// to let go.
const PLUCKED_AT: f32 = 0.22;
const LET_GO: f32 = 1.5e-3;
/// Strokes a second of a bowed tremolo, there and back counting as two; how far from that a
/// player may be; and the longest a bow takes to turn round in one.
const TREMOLO_HZ: f32 = 11.0;
const TREMOLO_SPREAD: f32 = 0.1;
const TREMOLO_TURN: f32 = 0.006;
/// Metres a second the hair moves when the string's own unit of speed is one.
const METRES: f32 = 0.6;
/// The time constant of a bow turning round at its end: the quickest, in seconds, and the
/// fewest periods of the note; and how many of those the arm is at it.
const TURN: f32 = 0.012;
const TURN_PERIODS: f32 = 3.0;
const TURN_LONG: f32 = 6.0;
/// Seconds from the start of a note or of a turn in which the string is being taken up, what
/// is left of the extra weight each time the string is heard to be moving, and how much harder
/// a player leans as the bow comes round.
const TAKING_UP: f32 = 0.6;
const LET_OFF: f32 = 0.9;
const TAKE_UP: f32 = 0.6;
const FREE_HZ: f32 = 10.0;
const TAKEN_UP_HZ: f32 = 200.0;
/// How much of the bow a stroke wants ahead of it, and the seconds of rest after which a
/// player starts from the frog again.
const LEAST_LEFT: f32 = 0.25;
const RETAKE: f32 = 0.5;
/// How many times nearer the bridge controller 74 moves the bow at the top of its travel, how
/// many times further at the bottom, and how much lighter a stroke out there is.
const TOWARD_BRIDGE: f32 = 3.0;
const TOWARD_FINGERBOARD: f32 = 2.0;
const TASTO_LIGHTER: f32 = 0.3;
const NEAREST_BOW: f32 = 0.03;
const FURTHEST_BOW: f32 = 0.25;
/// How far a player goes toward evening out a note the body favours or refuses.
const EVENING: f32 = 0.7;
/// How much a bow's speed sways within a stroke and how quickly; how much the hand's weight
/// wavers and how quickly; and when in a stroke the arm begins to do either.
const SWAY: f32 = 0.075;
const SWAY_SECONDS: f32 = 0.55;
const PRESS_TREMOR: f32 = 0.1;
const TREMOR_SECONDS: f32 = 0.25;
const WANDER_FROM: f32 = 0.15;
const WANDER_OVER: f32 = 0.35;

/// Cents of vibrato, either side, at the top of the Vibrato control's first semitone: the
/// control is the whole swing, from the bottom of the shake to its top.
const VIBRATO_CENTS: f32 = 50.0;
/// Cents the modulation wheel adds to that.
const WHEEL_CENTS: f32 = 45.0;
/// Seconds a vibrato takes to come in once a note has waited for it.
const BLOOM_SECONDS: f32 = 0.32;
/// How much faster a player draws the bow as a pressed vibrato blooms, at its deepest.
const BLOOM: f32 = 0.1;
/// The shortest a finger or a tangent takes to be on a slurred note, in seconds.
const KEYED: f32 = 0.003;
/// How far short of its note a finger may be, in semitones, and still be sliding.
const SLIDING: f32 = 0.08;

/// Turns a second of a hurdy-gurdy's wheel at the bottom of the Bow Speed control, and what
/// the top of it adds.
const WHEEL_HZ: f32 = 2.5;
const WHEEL_FASTER: f32 = 1.5;
/// How uneven the rosin is round the wheel, as shares of its grip, at once, twice and three
/// times a turn.
const ROSIN_ROUND: [(f32, f32); 3] = [(0.034, 0.0), (0.02, 1.3), (0.012, 2.1)];
/// How much faster a full flick of the wrist turns the wheel, the velocity under which there
/// is no flick, and the seconds a flick takes to arrive and to pass: from rest, where the
/// string has to speak first, and under a wheel already turning.
const COUP: f32 = 0.85;
const COUP_FROM: f32 = 0.35;
const COUP_RISES: (f32, f32) = (0.1, 0.03);
const COUP_PASSES: f32 = 0.12;
/// How much faster the modulation wheel all the way up turns the crank.
const CRANKED: f32 = 0.75;
/// Wrist strokes in a turn of the wheel under the tremolo, how much of the time between two
/// each takes, how much faster one turns the wheel, and what the wheel keeps between them.
const COUPS_A_TURN: f32 = 2.0;
const COUP_SHARE: f32 = 0.5;
const COUP_STROKE: f32 = 1.0;
const COUP_BETWEEN: f32 = 0.85;
/// The pull of the dog's string, as a multiple of what it is at an ordinary crank, at which
/// the foot is held with the Chien control at nothing, and how much of that the control takes
/// away as its square root. At nothing the dog's string is slack and the foot never lifts.
const DOG_HELD: f32 = 1.75;
const DOG_EASED: f32 = 1.0;
/// The dog's foot, in units where time is counted in periods of its string and a force of one
/// is the string's ordinary pull: how fast a unit of force past the foot's hold speeds it up,
/// what the air and the string's own friction take, how much of its speed it keeps on
/// landing, the speed under which it stays down, the landing speed at which the board has
/// taken half of what a harder one could give it, and the bounds no drive takes it past.
const DOG_PULL: f32 = 40.0;
const DOG_DRAG: f32 = 3.0;
const DOG_BOUNCE: f32 = 0.3;
const DOG_SETTLES: f32 = 0.4;
const DOG_SOFT: f32 = 1.5;
const DOG_FASTEST: f32 = 40.0;
const DOG_HIGHEST: f32 = 2.0;
const DOG_HARDEST: f32 = 6.0;
/// What the dog's string sends the bridge at an ordinary crank, as a
/// share of the bow's speed over its place: a half by Helmholtz's motion, and a little under
/// it measured, on the side of the wave that lifts the foot.
const DOG_EXPECTS: f32 = 0.43;
/// Where the rap of the foot on the soundboard is heard, in hertz and sharpness, how loud the
/// upper of the two is against the lower, how loud the rap is, and how much of the string's
/// push the lifted foot keeps from the board.
const KNOCK: [(f32, f32); 2] = [(1_900.0, 1.2), (3_500.0, 1.6)];
const KNOCK_UPPER: f32 = 0.8;
const CHIEN_KNOCK: f32 = 2.4;
const CHIEN_SHARE: f32 = 0.5;

/// Where the Sympathetic & Drone control starts the wheel on the drones, how loud each is
/// against the melody string with the control all the way up, how loud the lower one is
/// against the trompette, and where along themselves the wheel meets them.
const DRONES_FROM: f32 = 0.25;
const DRONE_LEVEL: f32 = 0.63;
const MOUCHE: f32 = 0.8;
const DRONE_AT: f32 = 0.1;
/// The octave the trompette is tuned into, by its lowest key, and how far under it the second
/// drone sounds: a fourth, which is the fifth of the trompette's note.
const TROMPETTE_FROM: f32 = 53.0;
const MOUCHE_UNDER: f32 = 5.0;
/// Strings that answer without being bowed, the partials of each that are kept, and how loud
/// one is against the bowed string when a partial of each fall together, with the control all
/// the way up.
const HALO_STRINGS: usize = 2;
const HALO_PARTIALS: usize = 6;
const HALO: f32 = 0.55;

/// Which of the three instruments is played.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum Kind {
    #[default]
    Erhu,
    MorinKhuur,
    HurdyGurdy,
}

const INSTRUMENTS: &[Cow<'static, str>] = &[
    Cow::Borrowed("Erhu"),
    Cow::Borrowed("Morin Khuur"),
    Cow::Borrowed("Hurdy-Gurdy"),
];

impl Kind {
    fn from_value(value: f32) -> Self {
        match value.round() as i32 {
            i32::MIN..=0 => Self::Erhu,
            1 => Self::MorinKhuur,
            _ => Self::HurdyGurdy,
        }
    }

    const fn index(self) -> usize {
        match self {
            Self::Erhu => 0,
            Self::MorinKhuur => 1,
            Self::HurdyGurdy => 2,
        }
    }

    fn maker(self) -> &'static Maker {
        &MAKERS[self.index()]
    }
}

/// What a maker decides: how an instrument is strung and what it is bowed with.
#[derive(Clone, Copy, Debug)]
struct Maker {
    /// The open strings, low then high, in hertz.
    open: [f32; 2],
    /// Hair a player has to draw, in metres. A wheel has no end, and none.
    hair: f32,
    /// Where the bridge stops sending the top of the wave back, at A4 with no damping.
    corner: f32,
    /// Periods a bowed string takes to lose sixty decibels of what it has.
    ring: f32,
    /// How much of a wave the stopped end sends back: a finger in the air, a loop of thread,
    /// or a tangent.
    nut: f32,
    /// Where the rosin's roughness falls away, in hertz, and how rough it is.
    rosin_hz: f32,
    grit: f32,
    /// Seconds in which the bow or the wheel comes up to speed.
    response: f32,
    /// How much of an articulation's bite a stroke has.
    bite: f32,
    /// How much of the wave comes back late along a bundle of strands, and how much later, as
    /// a share of the way.
    strands: f32,
    stretch: f32,
    /// Shakes a second of a vibrato, how deep one is against the control, and how much of it
    /// is the finger pressing the string sharp rather than rolling on it.
    vibrato_hz: f32,
    vibrato: f32,
    pressed: f32,
    /// How much of the arm's swaying a stroke has: a wheel is steadier than an arm.
    sway: f32,
    /// Seconds a string that is not bowed rings for after it has answered.
    halo: f32,
    /// What brings the three to the same loudness on the level reference's phrase, bowed and
    /// plucked. Measured, like the models' own normalisation.
    level: f32,
    pluck: f32,
}

const MAKERS: [Maker; 3] = [
    // Steel strings a fifth apart, d' and a', on a skin.
    Maker {
        open: [293.66, 440.0],
        hair: 0.62,
        corner: 5_400.0,
        ring: 250.0,
        nut: 0.995_5,
        rosin_hz: 1_900.0,
        grit: 1.0,
        response: 0.06,
        bite: 1.0,
        strands: 0.0,
        stretch: 0.0,
        vibrato_hz: 5.9,
        vibrato: 1.0,
        pressed: 0.32,
        sway: 1.0,
        halo: 1.2,
        level: 1.725,
        pluck: 2.4,
    },
    // Bundles of hair a fourth apart, f and b flat.
    Maker {
        open: [174.61, 233.08],
        hair: 0.55,
        corner: 3_100.0,
        ring: 170.0,
        nut: 0.994,
        rosin_hz: 1_250.0,
        grit: 1.35,
        response: 0.075,
        bite: 0.75,
        strands: 0.24,
        stretch: 0.003_2,
        vibrato_hz: 5.2,
        vibrato: 0.85,
        pressed: 0.15,
        sway: 1.0,
        halo: 1.6,
        level: 1.007,
        pluck: 1.0,
    },
    // One gut chanterelle at g', shortened by tangents.
    Maker {
        open: [392.0, 392.0],
        hair: 0.0,
        corner: 4_300.0,
        ring: 280.0,
        nut: 0.997,
        rosin_hz: 1_500.0,
        grit: 0.8,
        response: 0.085,
        bite: 0.6,
        strands: 0.0,
        stretch: 0.0,
        vibrato_hz: 5.0,
        vibrato: 0.3,
        pressed: 0.0,
        sway: 0.3,
        halo: 2.2,
        level: 0.685,
        pluck: 1.0,
    },
];

impl Maker {
    /// The open string a note at `hz` is stopped on: the highest that reaches it.
    fn string_for(&self, hz: f32) -> f32 {
        if self.open[1] <= hz * 1.03 {
            self.open[1]
        } else {
            self.open[0]
        }
    }

    /// The string beside it, which nobody is bowing.
    fn beside(&self, open: f32) -> f32 {
        if open == self.open[1] {
            self.open[0]
        } else {
            self.open[1]
        }
    }
}

/// The bodies of the three, in the order of [`Kind::index`].
const BODIES: [&body::BodySpec; 3] = [&body::ERHU, &body::MORIN_KHUUR, &body::HURDY_GURDY];

/// How much further along the sounding string a bow is than along the open one: the bow stays
/// where it is while the string is shortened, and a player makes up about half of that.
fn stopped(open: f32, hz: f32) -> f32 {
    (hz / open.max(1.0)).max(1.0).sqrt()
}

/// How the string is played.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum Technique {
    /// With the bow or the wheel.
    #[default]
    Bowed,
    /// Plucked with a finger.
    Pizzicato,
    /// The bow shaken back and forth; on a wheel, the wrist jerking the crank.
    Tremolo,
}

const TECHNIQUES: &[Cow<'static, str>] = &[
    Cow::Borrowed("Bowed"),
    Cow::Borrowed("Pizzicato"),
    Cow::Borrowed("Tremolo"),
];

impl Technique {
    fn from_value(value: f32) -> Self {
        match value.round() as i32 {
            i32::MIN..=0 => Self::Bowed,
            1 => Self::Pizzicato,
            _ => Self::Tremolo,
        }
    }
}

pub(super) fn descriptors() -> Vec<ParamDescriptor> {
    vec![
        ParamDescriptor::new(P_INSTRUMENT, "instrument", "Instrument", 0.0, 2.0, 0.0)
            .with_choices(INSTRUMENTS)
            .with_description(
                "Erhu (python-skin fiddle), Morin Khuur (horsehead fiddle), or Hurdy-Gurdy \
                 (wheel fiddle with drones and a buzzing bridge).",
            ),
        ParamDescriptor::percent(P_PRESSURE, "bow_pressure", "Bow Pressure", 0.5),
        ParamDescriptor::percent(P_SPEED, "bow_speed", "Bow Speed", 0.55)
            .with_description("How fast the bow is drawn, or the hurdy-gurdy's crank turned."),
        ParamDescriptor::new(P_POSITION, "position", "Bow Position", 0.04, 0.25, 0.11)
            .with_unit(ParamUnit::Percent),
        ParamDescriptor::percent(P_DAMPING, "damping", "Damping", 0.25),
        ParamDescriptor::percent(P_BODY, "body", "Body & Skin", 0.85),
        ParamDescriptor::percent(P_BUZZ, "buzz", "Chien & Rosin Grit", 0.3).with_description(
            "Hurdy-Gurdy: how readily the buzzing bridge lifts on a crank burst (velocity or \
             the modulation wheel). Erhu and Morin Khuur: the bite of the rosin.",
        ),
        ParamDescriptor::percent(P_DRONE, "drone", "Sympathetic & Drone", 0.18).with_description(
            "Strings that answer the bowed one. On the Hurdy-Gurdy, above a quarter the wheel \
             also sounds drones on the root and fifth of the first note of a slurred phrase.",
        ),
        ParamDescriptor::new(P_VIBRATO, "vibrato", "Vibrato", 0.0, 0.8, 0.28)
            .with_unit(ParamUnit::Semitones),
        ParamDescriptor::new(P_GLIDE, "glide", "Slide Time", 0.0, 0.6, 0.06)
            .with_unit(ParamUnit::Seconds)
            .with_description(
                "How long a finger takes to slide to a slurred note. A hurdy-gurdy's keys do \
                 not slide.",
            ),
        // One string, one line: a key over a held one slides to it unless told otherwise.
        ParamDescriptor::toggle(P_LEGATO, "legato", "Legato", true),
        ParamDescriptor::new(P_RELEASE, "release", "Release", 0.02, 1.5, 0.18)
            .with_unit(ParamUnit::Seconds)
            .with_curve(ParamValueCurve::Logarithmic),
        ParamDescriptor::new(P_TECHNIQUE, "technique", "Technique", 0.0, 2.0, 0.0)
            .with_choices(TECHNIQUES)
            .with_description(
                "Bowed, Pizzicato (plucked), or Tremolo: a shaken bow, or on the Hurdy-Gurdy \
                 wrist strokes on the crank that pulse the buzzing bridge.",
            ),
    ]
}

#[derive(Clone, Copy, Debug, Default)]
struct Settings {
    kind: Kind,
    pressure: f32,
    speed: f32,
    position: f32,
    damping: f32,
    body: f32,
    buzz: f32,
    drone: f32,
    vibrato: f32,
    glide: f32,
    release: f32,
    technique: Technique,
}

impl Settings {
    /// Where the Bow Pressure control sits between the lightest bow and the heaviest: its
    /// middle at the string's steadiest, and its ends at the ends.
    fn weight(&self) -> f32 {
        let from_rest = self.pressure - 0.5;
        let slope = if from_rest >= 0.0 {
            (1.0 - PRESSURE_REST) / 0.5
        } else {
            PRESSURE_REST / 0.5
        };
        (PRESSURE_REST + from_rest * slope).clamp(0.0, 1.0)
    }

    /// The pull at which the dog's foot is held; never reached with the control at nothing.
    fn dog_hold(&self) -> f32 {
        if self.buzz > 0.0 {
            DOG_HELD - DOG_EASED * self.buzz.min(1.0).sqrt()
        } else {
            f32::INFINITY
        }
    }

    /// How loud the drones are against the melody string.
    fn drones(&self) -> f32 {
        let over = ((self.drone - DRONES_FROM) / (1.0 - DRONES_FROM)).clamp(0.0, 1.0);
        DRONE_LEVEL * over * over * (3.0 - 2.0 * over)
    }
}

/// How much faster a flick of the wrist is turning the wheel `seconds` after it began: rising
/// over `rise` seconds and passing after.
fn coup(seconds: f32, rise: f32) -> f32 {
    let up = (seconds / rise.max(1.0e-3)).clamp(0.0, 1.0);
    up * up * (3.0 - 2.0 * up) * (-(seconds - rise).max(0.0) / COUP_PASSES).exp()
}

/// The shape of a shaken finger: `turn` in radians, `pressed` how much of the shake is the
/// finger pressing the string sharp. A rolling finger goes as far under the note as over it;
/// a pressing one only raises it, so the shake goes further up than down.
fn shake(turn: f32, pressed: f32) -> f32 {
    let rolled = turn.sin();
    rolled + pressed * 0.5 * (rolled + 1.0) * (rolled + 1.0)
}

/// What a string is bowed with for one control tick.
#[derive(Clone, Copy, Debug, Default)]
struct Bow {
    speed: f32,
    force: f32,
    ramp: f32,
    /// The ramp a bow being turned round follows instead.
    turn: f32,
    rough: f32,
    rough_pole: f32,
    /// How readily the string rolls under the hair, and the pole of the high-pass that keeps
    /// it from rolling at the note's own pace.
    roll: f32,
    twist: f32,
    pole: f32,
    bridge: f32,
    nut: f32,
    /// How much of the wave comes back late along a bundle of strands.
    strands: f32,
}

/// Where a string is aimed for one control tick.
#[derive(Clone, Copy, Debug)]
struct Aim {
    /// What it is to sound at, the vibrato in it.
    hz: f32,
    internal: f32,
    pole: f32,
    filter_share: f32,
    /// Where it is bowed or was plucked, in internal samples of the waves' trip to the bridge
    /// and back, and the nearest the bridge it may be.
    aimed: f32,
    nearest: f32,
    /// The whole trip round the string at the note without its vibrato.
    whole: f32,
    /// How much later the late strands come back, as a share of the way.
    stretch: f32,
    strands: f32,
    /// Internal samples in the tick.
    steps: f32,
    /// The share of the most the string takes that the bow is at.
    share: f32,
    held: bool,
    plucked: bool,
    start: bool,
    /// Whether what is sounding is a note to judge: not one a finger is still sliding to.
    judged: bool,
}

/// One string in two pieces either side of the bow, and the player's sense of it.
#[derive(Clone, Debug, Default)]
struct Wire {
    /// Waves on their way to the bridge and back, and to the stopped end and back.
    bridge: Line,
    nut: Line,
    /// State of the bridge's loss filter, and of the rosin's roughness.
    low: f32,
    rough_low: f32,
    stuck: bool,
    /// The string's rolling under the hair: see the orchestral strings.
    rolling: f32,
    rubbed: f32,
    caught: bool,
    slipped: bool,
    /// How much harder than asked the player has found the string needs, what that comes back
    /// to when nothing has just been turned, and how far the finger has moved to bring the
    /// note into tune, as a share of the string. And how much nearer the bridge than asked
    /// the string has had to be bowed, as a share of where that was.
    press: f32,
    settled: f32,
    trim: f32,
    nearer: f32,
    /// What the player has heard since last making up their mind: internal samples listened
    /// to, times the string let go, and the periods the note was meant to have, summed over
    /// the control ticks counted beside them. And every slide long enough to be a slip,
    /// however soon after the last, with the listenings running in which there were two of
    /// those a period.
    watched: u32,
    slips: u32,
    pieces: u32,
    split: u8,
    meant: f32,
    ticks: u32,
    /// Samples the string has been sliding, and gripped; how long each has to last to count;
    /// and how long ago the last slip began, with how soon another counts as its own.
    run: u32,
    gap: u32,
    real: u32,
    chatter: u32,
    since: u32,
    apart: u32,
    /// Listenings still to sit out after leaning into the string.
    patience: u8,
    /// The player's ear: a resonance on the note that times its periods, what the string
    /// rests at, and the periods heard that were the note's, summed and counted.
    ear: Ear,
    rest: f32,
    rest_step: f32,
    expect: f32,
    heard: f32,
    periods: u32,
    /// How fast the bow is moving now, and the factors the arm's swaying puts on its speed
    /// and its weight.
    speed: f32,
    hurry: f32,
    haste: f32,
    pressing: f32,
    heft: f32,
    arm: Noise,
    noise: Noise,
    /// Cents the hand has wandered from the note.
    drift: f32,
    /// The waves' delays, and how much each moves an internal sample.
    bridge_delay: f32,
    bridge_step: f32,
    nut_delay: f32,
    nut_step: f32,
    /// How much longer the late strands' way is.
    late: f32,
    /// What a plucking finger still holds the string aside with, and how much of it goes
    /// each internal sample.
    hold: f32,
    let_go: f32,
    /// Which way the bow is going, how far along the hair the string is in metres, and the
    /// seconds left of turning it round and of taking the string up again after.
    stroke: f32,
    along: f32,
    turning: f32,
    taking_up: f32,
}

impl Wire {
    fn prepare(&mut self, longest: usize) {
        // The late strands read a little past the string's own length.
        self.nut.prepare(longest + longest / 64 + 8);
        self.bridge.prepare(longest / 2);
    }

    fn clear(&mut self) {
        self.bridge.clear();
        self.nut.clear();
        self.low = 0.0;
        self.rough_low = 0.0;
        self.stuck = false;
        self.rolling = 0.0;
        self.rubbed = 0.0;
        self.caught = false;
        self.slipped = false;
        self.press = 1.0;
        self.settled = 1.0;
        self.trim = 0.0;
        self.nearer = 1.0;
        self.split = 0;
        self.forget();
        self.run = 0;
        self.gap = 0;
        self.since = 0;
        self.patience = 0;
        self.ear = Ear::default();
        self.rest = 0.0;
        self.speed = 0.0;
        self.hurry = 0.0;
        self.haste = 1.0;
        self.pressing = 0.0;
        self.heft = 1.0;
        self.drift = 0.0;
        self.bridge_step = 0.0;
        self.nut_delay = 0.0;
        self.nut_step = 0.0;
        self.late = 1.0;
        self.hold = 0.0;
        self.let_go = 0.0;
        self.stroke = 1.0;
        self.along = 0.0;
        self.turning = 0.0;
        self.taking_up = 0.0;
    }

    /// Starts listening afresh.
    fn forget(&mut self) {
        self.watched = 0;
        self.slips = 0;
        self.pieces = 0;
        self.meant = 0.0;
        self.ticks = 0;
        self.heard = 0.0;
        self.periods = 0;
    }

    /// Draws the bow for a control tick of `seconds`, and turns it round where `hair` ends:
    /// `turn` is how long that takes, and `lean` how much harder the player then leans.
    fn draw(&mut self, seconds: f32, hair: f32, turn: f32, lean: f32) {
        self.turning = (self.turning - seconds).max(0.0);
        self.along = (self.along + self.speed * METRES * seconds).clamp(0.0, hair);
        let left = if self.stroke > 0.0 {
            hair - self.along
        } else {
            self.along
        };
        if left <= 0.0 {
            self.stroke = -self.stroke;
            self.turning = turn;
            self.taking_up = TAKING_UP;
            self.press *= lean;
            self.forget();
            self.split = 0;
            self.patience = 0;
        }
    }

    /// Sets the string's length and the bow's place on it for the coming tick, and has the
    /// player make up their mind about what they have heard.
    fn aim(&mut self, aim: &Aim) {
        let turn = TAU * aim.hz / aim.internal;
        let period = aim.internal / aim.hz - lowpass_delay(aim.pole, turn) * aim.filter_share;
        let bridge = if aim.plucked {
            // A plucked string was plucked where it was.
            if aim.start {
                (aim.aimed / aim.whole.max(1.0) * period).round().max(2.0)
            } else {
                self.bridge_delay
            }
        } else {
            // Set down on a whole sample, never nearer the bridge than the string holds, and
            // as much nearer than asked as the player has found the note needs.
            let floor = aim.nearest.min(aim.aimed.round()).max(2.0);
            (aim.aimed * self.nearer)
                .round()
                .clamp(floor, (0.3 * aim.whole).max(floor))
        };
        // A string is taken up for so long and no longer, whether or not a bow turns.
        if !aim.start {
            self.taking_up = (self.taking_up - aim.steps / aim.internal).max(0.0);
        }
        if aim.start {
            self.bridge_delay = bridge;
            self.bridge_step = 0.0;
        } else {
            self.bridge_step = (bridge - self.bridge_delay) / aim.steps;
        }
        self.real = ((SLIP * bridge) as u32).max(2);
        self.chatter = (0.16 * bridge) as u32;
        // Pieces of one slide come a trip to the bridge and back apart, or two.
        self.apart = (2.6 * bridge).min(0.42 * period) as u32;
        let meant = aim.internal / aim.hz;
        self.meant += meant;
        self.expect = meant;
        self.ticks += 1;
        self.ear.tune(aim.hz, EAR_WIDTH, aim.internal);
        self.rest_step = 1.0 - (-0.25 * turn).exp();
        let listened = (LISTEN_PERIODS * period).max(LISTEN_SECONDS * aim.internal);
        if !aim.judged || aim.plucked {
            self.forget();
        } else if aim.held && self.watched as f32 >= listened {
            let meant = self.meant / self.ticks as f32;
            let slips = self.slips as f32 * meant / self.watched as f32;
            // A slide that has come in two pieces for this long is the string slipping twice,
            // however close together the two are.
            let pieces = self.pieces as f32 * meant / self.watched as f32;
            self.split = if slips <= 1.4 && pieces > SPLIT {
                self.split.saturating_add(1)
            } else {
                0
            };
            let slips = if self.split >= SPLIT_LISTENINGS {
                pieces
            } else {
                slips
            };
            if self.patience > 0 {
                self.patience -= 1;
            } else if slips > 1.4 {
                // Slipping more than once a period: a firmer bow, a little at a time, kept
                // once it is found, and given a moment to take. A string that goes on doing
                // it under a bow already that firm, or as firm as a bow gets, is being bowed
                // too far from the bridge to hold its note, and the player draws nearer.
                let most = (HEAVIEST / aim.share).max(1.0);
                if self.press >= NEARER_FROM.min(most) {
                    self.nearer = (self.nearer * NEARER).max(NEAREST_DRAWN);
                }
                self.press = (self.press * 1.25).min(most);
                self.patience = 1;
                if self.taking_up <= 0.0 {
                    self.settled = self.press;
                }
            } else if slips > 0.7 && self.slips >= 4 {
                // Moving as it should: what it took to take the string up, as the note began
                // or after a turn, is let off again.
                self.press = (self.press * LET_OFF).max(self.settled);
            }
            // The periods heard are the note being played, and the finger takes out part of
            // how far they are from the period meant.
            if self.periods >= 3 && slips <= 1.4 {
                let flat = self.heard / self.periods as f32 / meant - 1.0;
                let nudge = (INTONATION * flat).clamp(-NUDGE, NUDGE);
                self.trim = (self.trim - nudge).clamp(-REACH, REACH);
            }
            self.forget();
        }
        // What comes back late along a bundle lengthens the string by its share of the way.
        self.late = 1.0 + aim.stretch;
        let longer = 1.0 + aim.strands * aim.stretch;
        let reach = self.nut.reach() / (1.0 + aim.stretch) - 2.0;
        let wanted = ((period * (1.0 + self.trim) - bridge) / longer).clamp(3.0, reach.max(3.0));
        if aim.start || self.nut_delay == 0.0 {
            self.nut_delay = wanted;
            self.nut_step = 0.0;
        } else {
            self.nut_step = (wanted - self.nut_delay) / aim.steps;
        }
    }

    /// One internal sample. Returns the wave reaching the bridge.
    #[inline]
    fn step(&mut self, bow: &Bow) -> f32 {
        self.nut_delay += self.nut_step;
        self.bridge_delay += self.bridge_step;
        let from_bridge = self.bridge.read(self.bridge_delay);
        let mut from_nut = self.nut.read(self.nut_delay);
        if bow.strands > 0.0 {
            // Some of a bundle's strands are slacker than the rest, and their part of the wave
            // comes back after the rest of it. The two shares add up to one: nothing is gained.
            let late = self.nut.read(self.nut_delay * self.late);
            from_nut += bow.strands * (late - from_nut);
        }
        // A finger that plucks lets go, over a moment.
        self.hold = (self.hold - self.let_go).max(0.0);
        let target = bow.speed * self.haste * self.stroke;
        let (ramp, force) = if self.turning > 0.0 {
            // The weight comes off the bow as it slows, and goes back on as it gathers speed.
            let moving = (self.speed.abs() / target.abs().max(1.0e-4)).min(1.0);
            (bow.turn, bow.force * moving)
        } else {
            (bow.ramp, bow.force)
        };
        self.speed += (target - self.speed) * ramp;
        let wanted = self.speed - (from_bridge + from_nut);
        let white = self.noise.next();
        self.rough_low += (1.0 - bow.rough_pole) * (white - self.rough_low);
        let rough = bow.rough * self.rough_low;
        let weight = force * self.press * self.heft;
        // What the string is still rolling with is taken off what the hair asks of it, and the
        // rest is shared between carrying the string and twisting it.
        let twist = if self.slipped {
            bow.roll * bow.twist
        } else {
            0.0
        };
        let asked = (wanted - twist * (self.rolling - self.rubbed)) / (1.0 + twist);
        let rubbed = friction(asked, weight, &mut self.stuck, rough);
        self.slipped |= self.caught && !self.stuck;
        self.caught |= self.stuck;
        self.rolling = bow.twist * (self.rolling + rubbed - self.rubbed);
        self.rubbed = rubbed;
        let push = rubbed + self.hold;
        // A slip is the string sliding for a fair part of the time a kink takes to reach the
        // bridge and return; a second one well into the period is the string at its octave.
        // Every slide that long is counted beside them, for the one that comes in two.
        self.watched += 1;
        self.since = self.since.saturating_add(1);
        if self.stuck {
            self.gap = self.gap.saturating_add(1);
            if self.gap > self.chatter {
                self.run = 0;
            }
        } else {
            self.gap = 0;
            self.run += 1;
            if self.run == self.real {
                self.pieces += 1;
            }
            if self.run == self.real && self.since > self.apart {
                self.slips += 1;
                self.since = 0;
            }
        }
        let to_bridge = from_nut + push;
        let to_nut = from_bridge + push;
        // Both ends send a wave back upside down; the bridge takes the top off it as well.
        self.low += (1.0 - bow.pole) * (to_bridge - self.low);
        self.bridge.write(-bow.bridge * self.low);
        self.nut.write(-bow.nut * to_nut);
        // A bow pushes one way for as long as it is drawn, and the ear listens round that.
        self.rest += self.rest_step * (to_bridge - self.rest);
        self.ear.hear(to_bridge - self.rest);
        if self.ear.fresh {
            self.ear.fresh = false;
            let period = self.ear.period;
            if (period - self.expect).abs() < EVEN * self.expect {
                self.heard += period;
                self.periods += 1;
            }
        }
        to_bridge
    }

    /// Holds the string aside where its finger is, ready to be let go.
    ///
    /// A string held aside is straight either side of the finger, which is a constant wave in
    /// each of the two lines; the finger's force is what makes them agree where they meet,
    /// and taking it away lets the corner between them go.
    fn pluck(&mut self, bow: &Bow, amount: f32, let_go: f32) {
        let bridge = self.bridge_delay;
        let at = bridge / (bridge + self.nut_delay).max(1.0);
        let (toward_bridge, toward_nut) = (amount * (1.0 - at), amount * at);
        self.bridge.fill(-bow.bridge * toward_bridge);
        self.nut.fill(-bow.nut * toward_nut);
        self.low = toward_bridge;
        self.hold = toward_bridge + toward_nut;
        self.let_go = self.hold / let_go.max(1.0);
    }
}

/// The *chien*: the loose foot of the trompette's bridge, and the soundboard under it.
///
/// The string pulls the foot up with the force of its own motion, and its tension holds it
/// down; while the pull is under the hold, the foot stands on the board. Past it the foot is
/// a small mass in the air, driven by the string, and it comes down again with a rap. It
/// leaves the board with nothing and lands keeping a fixed share of the speed it fell with,
/// so every landing loses energy, what it can have is bounded outright, and nothing of it
/// goes back into the string: the buzz can be as loud as it likes and never grow by itself.
#[derive(Clone, Debug, Default)]
struct Chien {
    /// What the string rests at, and how quickly that follows it.
    mean: f32,
    mean_step: f32,
    /// What the string pulls with at an ordinary crank.
    ordinary: f32,
    /// Periods of the dog's string in an internal sample.
    pace: f32,
    /// The foot: whether it is off the board, how high, and how fast it is going.
    aloft: bool,
    height: f32,
    speed: f32,
    /// How much of the time the foot is now off the board, and how quickly that is followed.
    lifted: f32,
    ease: f32,
    /// Landings since the note began.
    landings: u32,
    /// The board where the foot lands.
    knock: [Biquad; 2],
}

impl Chien {
    /// Stands the foot on the board of an instrument run at `internal`.
    fn rest(&mut self, internal: f32) {
        self.mean = 0.0;
        self.aloft = false;
        self.height = 0.0;
        self.speed = 0.0;
        self.lifted = 0.0;
        self.landings = 0;
        self.ease = 1.0 - (-1.0 / (4.0e-4 * internal)).exp();
        for (filter, (hz, q)) in self.knock.iter_mut().zip(KNOCK) {
            *filter = Biquad::new(BiquadCoefficients::bandpass(
                f64::from(internal),
                hz.min(0.4 * internal),
                q,
            ));
        }
    }

    /// Fits the foot to a string at `hz` that pulls with `ordinary` at an unhurried crank: the
    /// dog is cut for the string it stands under.
    fn fit(&mut self, hz: f32, internal: f32, ordinary: f32) {
        self.pace = (hz / internal).clamp(1.0e-5, 0.25);
        self.mean_step = 1.0 - (-TAU * self.pace / 32.0).exp();
        self.ordinary = ordinary.max(1.0e-9);
    }

    /// The foot's energy, in its own units: what its speed holds, and what its height does
    /// against the hold.
    #[cfg(test)]
    fn energy(&self, hold: f32) -> f32 {
        0.5 * self.speed * self.speed + DOG_PULL * hold * self.height
    }

    /// One internal sample of the string's `wave` at the bridge, with the foot held to a pull
    /// of `hold`. Returns what the foot adds to what the bridge hears.
    #[inline]
    fn step(&mut self, wave: f32, hold: f32) -> f32 {
        let wave = if wave.is_finite() { wave } else { 0.0 };
        self.mean += self.mean_step * (wave - self.mean);
        // The wave is steeper one way than the other, and it is the steep side that jerks the
        // foot up.
        let moving = self.mean - wave;
        let pull = (moving / self.ordinary).clamp(-DOG_HARDEST, DOG_HARDEST);
        if !self.aloft && pull > hold {
            self.aloft = true;
            self.height = 0.0;
            self.speed = 0.0;
        }
        let mut landing = 0.0;
        if self.aloft {
            let thrown = DOG_PULL * (pull - hold) - DOG_DRAG * self.speed;
            self.speed = (self.speed + thrown * self.pace).clamp(-DOG_FASTEST, DOG_FASTEST);
            self.height += self.speed * self.pace;
            if self.height >= DOG_HIGHEST {
                // The string's own tension lets the foot go no further.
                self.height = DOG_HIGHEST;
                self.speed = self.speed.min(0.0);
            }
            if self.height <= 0.0 {
                landing = (-self.speed).max(0.0);
                self.height = 0.0;
                self.speed = DOG_BOUNCE * landing;
                self.landings = self.landings.wrapping_add(1);
                if self.speed < DOG_SETTLES {
                    self.speed = 0.0;
                    self.aloft = false;
                }
            }
        }
        self.lifted += self.ease * (f32::from(u8::from(self.aloft)) - self.lifted);
        // The momentum the foot hands the board, in the string's own units: what the string
        // gave the foot while it was in the air, less what the landing lost. A board gives
        // under a hard landing, and takes less of it.
        let taken = landing / (1.0 + landing / DOG_SOFT);
        let blow = (1.0 + DOG_BOUNCE) * taken / DOG_PULL * self.ordinary / self.pace;
        let rap =
            self.knock[0].process_sample(blow) + KNOCK_UPPER * self.knock[1].process_sample(blow);
        // While the foot is off the board, its share of the string's push does not reach it.
        CHIEN_SHARE * self.lifted * moving - CHIEN_KNOCK * rap
    }
}

/// Strings nobody bows, which answer the one that is: each a few partials that ring on.
///
/// They are driven by what the bridge is given and are only listened to, so they add to the
/// sound and take nothing from the string.
#[derive(Clone, Copy, Debug, Default)]
struct Halo {
    cosine: [f32; HALO_STRINGS * HALO_PARTIALS],
    sine: [f32; HALO_STRINGS * HALO_PARTIALS],
    gain: [f32; HALO_STRINGS * HALO_PARTIALS],
    re: [f32; HALO_STRINGS * HALO_PARTIALS],
    im: [f32; HALO_STRINGS * HALO_PARTIALS],
}

impl Halo {
    /// Tunes the strings to `strings`, in hertz (zero for one that is not there), ringing
    /// for `seconds` at their fundamentals.
    fn tune(&mut self, strings: [f32; HALO_STRINGS], seconds: f32, rate: f32) {
        *self = Self::default();
        for (string, hz) in strings.into_iter().enumerate() {
            for partial in 0..HALO_PARTIALS {
                let order = (partial + 1) as f32;
                let at = hz * order;
                if hz <= 0.0 || at >= 0.45 * rate {
                    continue;
                }
                // The upper partials of a free string die sooner than its note.
                let ringing = seconds.max(0.05) / order.powf(0.7);
                let (cosine, sine) = pole(at, 6.907_755 / ringing, rate);
                let slot = string * HALO_PARTIALS + partial;
                self.cosine[slot] = cosine;
                self.sine[slot] = sine;
                // Unity where a partial of the bowed string falls on one of these, before it
                // is weighed as a string's partials are.
                self.gain[slot] = 2.0 * (1.0 - cosine.hypot(sine)) / order;
            }
        }
    }

    /// One sample of what the bridge is given. Returns what the strings answer.
    #[inline]
    fn ring(&mut self, push: f32) -> f32 {
        let mut heard = 0.0;
        for slot in 0..HALO_STRINGS * HALO_PARTIALS {
            let turned = self.cosine[slot] * self.re[slot] - self.sine[slot] * self.im[slot]
                + push * self.gain[slot];
            self.im[slot] = self.sine[slot] * self.re[slot] + self.cosine[slot] * self.im[slot];
            self.re[slot] = turned;
            heard += turned;
        }
        heard
    }
}

#[derive(Clone, Debug)]
struct Voice {
    wire: Wire,
    /// The drones a wheel also sounds: the trompette, which stands on the dog, and the string
    /// a fourth under it.
    drones: [Wire; 2],
    drone_hz: [f32; 2],
    drone_bows: [Bow; 2],
    droning: bool,
    /// How loud the drones are, and are on their way to being.
    drone_now: f32,
    drone_goal: f32,
    chien: Chien,
    /// Whether the dog can lift at all on this note, and the pull its foot is held to.
    barking: bool,
    dog_hold: f32,
    halo: Halo,
    /// Internal samples to one output sample.
    oversampling: usize,
    decimator: Decimator,
    /// The stage before it, for a string run at four times the rate.
    halver: Decimator,
    blocker: DcBlocker,
    spread: Spread,
    kind: Kind,
    technique: Technique,
    /// The key played; the key a slurred line is sounding, which portamento slides toward a
    /// new one; where the finger is; and the pitch sounding.
    key: f32,
    slid: f32,
    finger: f32,
    pitch: f32,
    /// The slide the finger is making: where it set off from, where it is going, and the
    /// control ticks it has been on its way.
    slide_from: f32,
    slide_to: f32,
    slide_age: usize,
    /// The open string the note is stopped on, in hertz.
    open: f32,
    velocity: f32,
    /// What the bow's speed is multiplied by to even this note out, and is now.
    evened: f32,
    evening: f32,
    /// The part of that the bow cannot draw, made up after the string: the gain it is on its
    /// way to, and the gain it is at.
    lift: f32,
    lifted: f32,
    position: f32,
    sounding: bool,
    held: bool,
    pan: f32,
    pan_now: f32,
    declick_mid: Declick,
    declick_side: Declick,
    declick_body: usize,
    last_mid: f32,
    last_side: f32,
    mute: Mute,
    bow: Bow,
    /// Control ticks since the note began, since it began or was slurred to, and since the
    /// wrist last flicked the crank; and whether that flick found the wheel already turning.
    age: usize,
    slur_age: usize,
    coup_age: usize,
    coup_standing: bool,
    /// Vibrato phase in turns, its rate in hertz, its depth against the control's, and the
    /// seconds into a note before it blooms.
    vibrato: f32,
    vib_rate: f32,
    vib_depth: f32,
    vib_delay: f32,
    /// Where in a tremolo's stroke and back the arm is, in turns, and how many a second.
    tremolo: f32,
    tremolo_rate: f32,
    /// How briskly this note is articulated, from a stationary entry to a rapid passage.
    agility: f32,
    /// A shorter release, when the player has gone on to the next note while this one rings.
    damped_release: Option<f32>,
    level: f32,
}

impl Default for Voice {
    fn default() -> Self {
        Self {
            wire: Wire::default(),
            drones: Default::default(),
            drone_hz: [0.0; 2],
            drone_bows: [Bow::default(); 2],
            droning: false,
            drone_now: 0.0,
            drone_goal: 0.0,
            chien: Chien::default(),
            barking: false,
            dog_hold: f32::INFINITY,
            halo: Halo::default(),
            oversampling: 1,
            decimator: Decimator::default(),
            halver: Decimator::default(),
            blocker: DcBlocker::default(),
            spread: Spread::default(),
            kind: Kind::Erhu,
            technique: Technique::Bowed,
            key: 60.0,
            slid: 60.0,
            slide_from: 60.0,
            slide_to: 60.0,
            slide_age: 0,
            finger: 60.0,
            pitch: 60.0,
            open: 293.66,
            velocity: 0.0,
            evened: 1.0,
            evening: 1.0,
            lift: 1.0,
            lifted: 1.0,
            position: 0.11,
            sounding: false,
            held: false,
            pan: 0.0,
            pan_now: 0.0,
            declick_mid: Declick::default(),
            declick_side: Declick::default(),
            declick_body: 0,
            last_mid: 0.0,
            last_side: 0.0,
            mute: Mute::default(),
            bow: Bow::default(),
            age: 0,
            slur_age: 0,
            coup_age: 0,
            coup_standing: false,
            vibrato: 0.0,
            vib_rate: 5.5,
            vib_depth: 1.0,
            vib_delay: 0.18,
            tremolo: 0.0,
            tremolo_rate: 0.5 * TREMOLO_HZ,
            agility: 0.0,
            damped_release: None,
            level: 0.0,
        }
    }
}

/// Where the player's bow was when they last let a note go, and which way it was going.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct Arm {
    along: f32,
    stroke: f32,
}

impl Arm {
    /// Where the next note starts: the other way, from where the last one ended, unless that
    /// leaves too little of `hair` to draw.
    fn next(self, hair: f32) -> Self {
        let along = self.along.clamp(0.0, hair);
        let back = if self.stroke > 0.0 {
            along
        } else {
            hair - along
        };
        let stroke = if back < LEAST_LEFT * hair {
            self.stroke
        } else {
            -self.stroke
        };
        Self { along, stroke }
    }
}

/// The folk bowed strings.
pub(super) struct EasternBowed {
    rate: f32,
    settings: Settings,
    performance: Performance,
    voices: Vec<Voice>,
    bodies: [Radiator; 3],
    pan_step: f32,
    /// Expression as the bow follows it.
    expression: f32,
    /// Where the bow was left, how long the last note was held in seconds, which voice it
    /// was on, and the control ticks rested since; nothing before the first note.
    arm: Arm,
    last_hold: f32,
    last_voice: Option<usize>,
    rested: Option<u32>,
    /// How briskly the line has lately been going.
    agility: f32,
    /// Where the hurdy-gurdy's wheel is in its turn.
    wheel: f32,
}

impl EasternBowed {
    pub(super) fn new() -> Self {
        Self {
            rate: 48_000.0,
            settings: Settings::default(),
            performance: Performance::default(),
            voices: Vec::new(),
            bodies: Default::default(),
            pan_step: 1.0,
            expression: 1.0,
            arm: Arm::default(),
            last_hold: 0.0,
            last_voice: None,
            rested: None,
            agility: 0.0,
            wheel: 0.0,
        }
    }

    /// The player lets the note on voice `index` go, with the bow where it is.
    fn leave(&mut self, index: usize) {
        let tick = TICK as f32 / self.rate.max(1.0);
        if let Some(voice) = self.voices.get(index)
            && voice.sounding
            && voice.held
            && voice.technique != Technique::Pizzicato
        {
            self.arm = Arm {
                along: voice.wire.along,
                stroke: voice.wire.stroke,
            };
            self.last_hold = voice.age as f32 * tick;
            self.last_voice = Some(index);
            self.rested = Some(0);
        }
    }

    /// Where the bow is drawn: the control's place, moved by controller 74 toward the bridge
    /// above its middle and away from it below.
    fn bowed_at(&self) -> f32 {
        let toward = (self.performance.brightness.clamp(0.0, 1.0) - 0.5) * 2.0;
        let moved = if toward >= 0.0 {
            TOWARD_BRIDGE.powf(-toward)
        } else {
            TOWARD_FINGERBOARD.powf(-toward)
        };
        (self.settings.position * moved).clamp(NEAREST_BOW, FURTHEST_BOW)
    }

    /// How much lighter than the control a player bows away from the bridge.
    fn lightened(&self) -> f32 {
        let away = ((0.5 - self.performance.brightness) * 2.0).clamp(0.0, 1.0);
        TASTO_LIGHTER * away
    }

    /// How many times the host's rate a string is run at: twice an ordinary rate, so that
    /// stick turning to slip is out of hearing, and twice that again where a kink is back
    /// from the bridge within a handful of samples.
    fn oversampling(&self, quality: Quality, hz: f32, position: f32) -> usize {
        if quality == Quality::Draft {
            return 1;
        }
        let base = if self.rate >= 88_200.0 { 1 } else { 2 };
        if position * base as f32 * self.rate / hz < FINEST {
            base * 2
        } else {
            base
        }
    }

    /// How much a player evens out a note at `hz` on the body of `kind`.
    fn evened(&self, kind: Kind, hz: f32) -> f32 {
        self.bodies
            .get(kind.index())
            .map_or(1.0, |body| body.favour(hz).powf(-EVENING).clamp(0.6, 1.5))
    }

    /// Works out what the bow or the wheel does to voice `index` for the coming tick, and
    /// every string's length.
    fn conduct(&mut self, index: usize, start: bool) {
        let (settings, rate, performance) = (self.settings, self.rate, self.performance);
        let (expression, lightened, wheel) = (self.expression, self.lightened(), self.wheel);
        let Some(voice) = self.voices.get_mut(index) else {
            return;
        };
        let maker = voice.kind.maker();
        let wheeled = voice.kind == Kind::HurdyGurdy;
        let internal = rate * voice.oversampling as f32;
        let ticks_per_second = rate / TICK as f32;
        let tick = 1.0 / ticks_per_second;
        let steps = (TICK * voice.oversampling) as f32;
        let (plucked, tremolo) = (
            voice.technique == Technique::Pizzicato,
            voice.technique == Technique::Tremolo,
        );
        // A slur moves the finger and not the bow. On a string with nothing under it the
        // finger slides, in the time the control gives it; a tangent is simply there.
        if start {
            voice.slid = voice.key;
            voice.finger = voice.key;
            voice.slide_from = voice.key;
            voice.slide_to = voice.key;
            voice.slide_age = 0;
            voice.pitch = voice.key + performance.bend;
        } else {
            super::slide(&mut voice.slid, voice.key, &performance, ticks_per_second);
            if performance.portamento_seconds().is_some() {
                // A portamento is the slide, and the finger keeps to it.
                voice.finger = voice.slid;
                voice.slide_to = voice.slid;
                voice.slide_from = voice.slid;
            } else {
                if voice.slid != voice.slide_to {
                    // Sent somewhere new, from wherever it has got to.
                    voice.slide_from = voice.finger;
                    voice.slide_to = voice.slid;
                    voice.slide_age = 0;
                }
                voice.slide_age = voice.slide_age.saturating_add(1);
                let seconds = if wheeled {
                    KEYED
                } else {
                    settings.glide.max(KEYED)
                };
                // It sets off as gently as it arrives, and it arrives when it was asked to.
                let along = (voice.slide_age as f32 * tick / seconds).min(1.0);
                let along = along * along * (3.0 - 2.0 * along);
                voice.finger = voice.slide_from + (voice.slide_to - voice.slide_from) * along;
            }
            let target = voice.finger + performance.bend;
            voice.pitch += (target - voice.pitch) * (1.0 - (-tick / 0.005).exp());
        }
        let sliding = (voice.key - voice.finger).abs() > SLIDING;
        if sliding {
            // A shake waits for the finger to arrive.
            voice.slur_age = voice.slur_age.min((0.06 * ticks_per_second) as usize);
        }
        let seconds = voice.age as f32 * tick;
        let since_pitch = voice.slur_age as f32 * tick;
        let agility = voice.agility;
        let transient = (-seconds / 0.022).exp();
        let fundamental = hertz(voice.pitch).max(LOWEST_HZ);
        let reach = stopped(voice.open, fundamental);
        // A thin string keeps its top longer than a thick one, a harder stroke turns a
        // sharper corner, and a quick one opens it a little further as it bites.
        let register = (fundamental / 440.0).powf(if fundamental > 440.0 { 0.45 } else { 0.25 });
        let vel_bright = 2.0_f32.powf(1.05 * (voice.velocity - 0.76).min(0.24));
        let ponticello = ((performance.brightness - 0.5) * 2.0).clamp(0.0, 1.0);
        let attack_bright = 1.0 + 0.22 * agility * maker.bite * transient;
        let damped = 0.5_f32.powf(settings.damping);
        let corner = maker.corner
            * damped
            * register
            * vel_bright
            * (1.0 + 0.3 * ponticello)
            * attack_bright;
        let bridge_pole = lowpass_pole(corner.clamp(700.0, 16_000.0), internal);
        let (position, lean, free) = if plucked {
            (voice.position, 1.0, 0.0)
        } else {
            // A player draws nearer the bridge to play loud and further from it to play
            // soft; a wheel is where it is.
            let dynamic = if wheeled {
                1.0
            } else {
                1.0 + 0.42 * (0.9 - voice.velocity).clamp(0.0, 0.75)
            };
            let asked = (voice.position * dynamic * reach).min(0.3);
            let held = asked.max(NEAREST_HELD);
            let free = 1.0 - ((held / asked).ln() / TOWARD_BRIDGE.ln()).clamp(0.0, 1.0);
            (held, (held / asked).powf(LEAN), free)
        };
        // The crank: uneven rosin round the wheel, and the wrist.
        let (crank, gritty) = if wheeled && !plucked {
            let turn = TAU * wheel;
            let rosin: f32 = ROSIN_ROUND
                .iter()
                .enumerate()
                .map(|(order, (size, phase))| size * ((order + 1) as f32 * turn + phase).sin())
                .sum();
            let rise = if voice.coup_standing {
                COUP_RISES.1
            } else {
                COUP_RISES.0
            };
            let flick = ((voice.velocity - COUP_FROM) / (1.0 - COUP_FROM)).clamp(0.0, 1.0);
            let flick = COUP * flick.powf(1.3) * coup(voice.coup_age as f32 * tick, rise);
            let (wrist, kept) = if tremolo {
                let along = (COUPS_A_TURN * wheel).fract();
                let stroke = if along < COUP_SHARE {
                    (PI * along / COUP_SHARE).sin().powi(2)
                } else {
                    0.0
                };
                (COUP_STROKE * stroke, COUP_BETWEEN)
            } else {
                (0.0, 1.0)
            };
            let burst = flick + CRANKED * performance.modulation + wrist;
            ((1.0 + burst) * (1.0 + rosin) * kept, 1.0 + 4.0 * rosin)
        } else {
            (1.0, 1.0)
        };
        let shaken = tremolo && !wheeled;
        let vel_attack = (1.6 - 1.05 * voice.velocity).clamp(0.55, 1.45);
        let response = if shaken {
            maker.response.min(TREMOLO_TURN)
        } else {
            (maker.response * vel_attack * (1.0 - 0.66 * agility)).max(0.005)
        };
        // An S-shaped start: enough speed at once to catch the string, and no jerk.
        let attack_shape = if plucked || shaken {
            1.0
        } else {
            let onset = ((1.25 - 0.45 * agility) * response).max(0.005);
            let u = (seconds / onset).clamp(0.0, 1.0);
            let smooth = u * u * (3.0 - 2.0 * u);
            let floor = ((0.14 + 0.18 * voice.velocity) + agility * (0.2 + 0.08 * voice.velocity))
                .min(0.65);
            let impulse = 1.0 + 0.08 * agility * maker.bite * transient;
            (floor + (1.0 - floor) * smooth) * impulse
        };
        // The vibrato comes in once the note has settled, and the bow with it.
        let bloomed = ((since_pitch - voice.vib_delay) / BLOOM_SECONDS).clamp(0.0, 1.0);
        let bloomed = bloomed * bloomed * (3.0 - 2.0 * bloomed);
        let wheel_cents = if wheeled {
            0.0
        } else {
            WHEEL_CENTS * performance.modulation
        };
        let depth = (settings.vibrato * VIBRATO_CENTS * maker.vibrato + wheel_cents) * bloomed;
        let pressing = (depth / (0.8 * VIBRATO_CENTS)).min(1.5) * maker.pressed / 0.32;
        // The bow comes round to what evens the note out as far as a bow goes, and the rest is
        // made up after the string; a plucked note was evened by how far it was pulled. A
        // wheel is not a bow: it turns as fast as it is cranked, and the dog is cut for the
        // string it finds at that speed.
        voice.evening += 0.2 * (voice.evened - voice.evening);
        let vel_speed = stroke_speed(voice.velocity);
        let (stroke, lift) = if wheeled {
            (vel_speed * voice.evening, 1.0)
        } else {
            evened_stroke(vel_speed, voice.evening)
        };
        let evening = stroke / vel_speed;
        voice.lift = if plucked { 1.0 } else { lift };
        if start {
            voice.lifted = voice.lift;
        }
        let ordinary = (0.05 + 0.55 * settings.speed) * vel_speed * expression.sqrt();
        let speed = if voice.held && !plucked {
            ordinary * attack_shape * evening * crank * (1.0 + BLOOM * pressing)
        } else {
            0.0
        };
        // The most force a string takes at this speed and place before the bow crushes the
        // note, by Schelleng's account, and the share of it the bow is at.
        let limit = speed.max(0.02) / (position * (GRIP - SLIDE));
        let vel_press = 0.1 + 0.06 * ((fundamental - 250.0) / 350.0).clamp(0.0, 1.0);
        let pressure =
            (settings.weight() + vel_press * (voice.velocity - 0.5) - lightened).clamp(0.0, 1.0);
        let asked = (LIGHTEST * (HEAVIEST / LIGHTEST).powf(pressure) * lean).min(HEAVIEST);
        let ease = (EASE_PERIODS / fundamental).clamp(0.05, 0.4) * (1.0 - 0.5 * agility);
        let catch = (CATCH_SOFT + (CATCH - CATCH_SOFT) * voice.velocity + 0.04 * agility)
            .min(HEAVIEST)
            .max(asked);
        let share = if shaken {
            asked
        } else {
            asked + (catch - asked).max(0.0) * (-seconds / ease.max(0.015)).exp()
        };
        // Bowed, a string loses the same part of itself each period; let go, it rings for as
        // long as the release says, or less when the player has already gone on.
        let release = voice
            .damped_release
            .map_or(settings.release, |damped| settings.release.min(damped));
        let held = voice.held;
        let ring = |hz: f32| {
            if held {
                maker.ring
            } else {
                release.max(0.01) * hz
            }
        };
        let filter_share = if plucked { 1.0 } else { FILTER_SHARE };
        let take_up = 1.0 + TAKE_UP * ((fundamental - FREE_HZ) / TAKEN_UP_HZ).clamp(0.0, 1.0);
        let turn = (TURN_PERIODS / fundamental).max(TURN);
        // The rosin bites as still hair first grips the string, and then lets it sing.
        let bite = if plucked || shaken {
            1.0
        } else {
            let gain = (1.45 + 0.35 * agility) * maker.bite;
            1.0 + gain * (-seconds / (0.045 - 0.015 * agility)).exp()
        };
        let rough = if wheeled {
            (0.04 + 0.05 * settings.buzz) * maker.grit * gritty.max(0.2)
        } else {
            (0.025 + 0.1 * settings.buzz + 0.5 * settings.buzz * settings.buzz) * maker.grit
        } * bite;
        let ramp_time = if shaken {
            response
        } else {
            (0.7 - 0.18 * agility) * response
        };
        let ramp = 1.0 - (-1.0 / (ramp_time.max(0.001) * internal)).exp();
        let rough_pole = lowpass_pole(maker.rosin_hz, internal);
        let rolls = |hz: f32| {
            TWIST * ((TWIST_NONE_HZ - hz) / (TWIST_NONE_HZ - TWIST_FULL_HZ)).clamp(0.0, 1.0)
        };
        let rung = ring(fundamental);
        voice.bow = Bow {
            speed,
            force: if voice.held && !plucked {
                limit * share
            } else {
                0.0
            },
            ramp,
            turn: 1.0 - (-1.0 / (turn * internal)).exp(),
            rough,
            rough_pole,
            roll: if plucked { 0.0 } else { rolls(fundamental) },
            twist: lowpass_pole(TWIST_BELOW * fundamental, internal),
            pole: bridge_pole,
            // A bow puts back what the bridge's filter takes from the fundamental; nothing
            // does for a plucked string, and the bridge gives that much back and no more.
            bridge: if plucked {
                ((-6.907_755 / rung).exp()
                    / lowpass_gain(bridge_pole, TAU * fundamental / internal))
                .min(0.999_9)
            } else {
                (-6.907_755 / rung).exp()
            },
            nut: maker.nut,
            strands: maker.strands,
        };
        let wire = &mut voice.wire;
        // The arm: a bow shaken back and forth, or drawn to its end and turned round.
        if shaken {
            voice.tremolo = (voice.tremolo + voice.tremolo_rate * tick).fract();
            let stroke = if voice.tremolo < 0.5 { 1.0 } else { -1.0 };
            if !start && stroke != wire.stroke {
                wire.turning = TREMOLO_TURN.min(0.45 * turn);
            } else {
                wire.turning = (wire.turning - tick).max(0.0);
            }
            wire.stroke = stroke;
        } else if !wheeled && held && !plucked && !start {
            wire.draw(tick, maker.hair, TURN_LONG * turn, take_up);
        }
        // Its speed sways through the stroke and the hand's weight goes with it, once the
        // stroke is under way.
        let under_way = ((seconds - WANDER_FROM) / WANDER_OVER).clamp(0.0, 1.0);
        let under_way = under_way * under_way * (3.0 - 2.0 * under_way) * maker.sway;
        if !plucked && !shaken && !start {
            let swaying = (-tick / SWAY_SECONDS).exp();
            let trembling = (-tick / TREMOR_SECONDS).exp();
            wire.hurry =
                wire.hurry * swaying + 1.732 * (1.0 - swaying * swaying).sqrt() * wire.arm.next();
            wire.pressing = wire.pressing * trembling
                + 1.732 * (1.0 - trembling * trembling).sqrt() * wire.arm.next();
        }
        wire.haste = (1.0 + under_way * free * SWAY * wire.hurry).clamp(0.6, 1.4);
        let lightest = LIGHTEST / share.max(LIGHTEST);
        wire.heft = ((1.0 + under_way * PRESS_TREMOR * wire.pressing) * wire.haste).clamp(
            lightest,
            // The most a string takes falls with the bow's speed.
            ((HEAVIEST / share.max(LIGHTEST)).max(1.0) * wire.haste.min(1.0)).max(lightest),
        );
        // No hand holds a pitch still, and no shake is quite the same twice.
        wire.drift += (wire.noise.next() * 1.8 - wire.drift) * 0.03;
        let rate_sway = 1.0 + (0.04 * wire.drift).clamp(-0.08, 0.08);
        let depth_sway = 1.0 + (0.08 * wire.drift).clamp(-0.15, 0.15);
        voice.vibrato = (voice.vibrato + voice.vib_rate * rate_sway * tick).fract();
        let shaking = shake(TAU * voice.vibrato, maker.pressed);
        let cents = wire.drift + depth * voice.vib_depth * depth_sway * shaking;
        let hz = hertz(voice.pitch + cents / 100.0).max(LOWEST_HZ);
        let whole = internal / fundamental
            - lowpass_delay(bridge_pole, TAU * fundamental / internal) * filter_share;
        wire.aim(&Aim {
            hz,
            internal,
            pole: bridge_pole,
            filter_share,
            aimed: position * whole,
            nearest: NEAREST_HELD * whole,
            whole,
            stretch: maker.stretch,
            strands: maker.strands,
            steps,
            share,
            held,
            plucked,
            start,
            judged: !sliding,
        });
        // The dog stands under the trompette where the wheel is sounding one, and under the
        // melody string where it is not.
        voice.dog_hold = settings.dog_hold();
        let dog_hz = if voice.droning {
            voice.drone_hz[0]
        } else {
            fundamental
        };
        // What the string pulls with is known from the crank, unhurried: a flick of the wrist
        // is felt against that, and a string simply played louder is not a flick.
        let place = if voice.droning { DRONE_AT } else { position };
        let evening = if voice.droning { 1.0 } else { evening };
        let pull = DOG_EXPECTS * ordinary * evening / place;
        voice.chien.fit(dog_hz, internal, pull);
        if start {
            voice.chien.rest(internal);
        }
        if !voice.droning {
            return;
        }
        // The drones: the same wheel, at their own place, and never a finger on them.
        voice.drone_goal = if held { settings.drones() } else { 0.0 };
        let drone_speed = if held {
            ordinary * attack_shape * crank
        } else {
            0.0
        };
        let drone_limit = drone_speed.max(0.02) / (DRONE_AT * (GRIP - SLIDE));
        for ((drone, bow), hz) in voice
            .drones
            .iter_mut()
            .zip(voice.drone_bows.iter_mut())
            .zip(voice.drone_hz)
        {
            let register = (hz / 440.0).powf(0.25);
            let pole = lowpass_pole(
                (maker.corner * damped * register).clamp(700.0, 16_000.0),
                internal,
            );
            *bow = Bow {
                speed: drone_speed,
                force: if held { drone_limit * share } else { 0.0 },
                ramp,
                turn: ramp,
                rough,
                rough_pole,
                roll: rolls(hz),
                twist: lowpass_pole(TWIST_BELOW * hz, internal),
                pole,
                bridge: (-6.907_755 / ring(hz)).exp(),
                nut: maker.nut,
                strands: 0.0,
            };
            drone.drift += (drone.noise.next() * 1.2 - drone.drift) * 0.03;
            let sounding = hertz_of(hz, drone.drift);
            let whole = internal / hz - lowpass_delay(pole, TAU * hz / internal) * FILTER_SHARE;
            drone.aim(&Aim {
                hz: sounding,
                internal,
                pole,
                filter_share: FILTER_SHARE,
                aimed: DRONE_AT * whole,
                nearest: NEAREST_HELD * whole,
                whole,
                stretch: 0.0,
                strands: 0.0,
                steps,
                share,
                held,
                plucked: false,
                start,
                judged: true,
            });
        }
    }
}

/// `hz` moved by `cents`.
fn hertz_of(hz: f32, cents: f32) -> f32 {
    (hz * 2.0_f32.powf(cents / 1200.0)).max(LOWEST_HZ)
}

impl Engine for EasternBowed {
    fn prepare(&mut self, rate: f32, voices: usize) {
        self.rate = rate;
        let internal = if rate >= 88_200.0 { rate } else { rate * 2.0 };
        let longest = (internal / LOWEST_HZ).ceil() as usize;
        self.voices = (0..voices)
            .map(|_| {
                let mut voice = Voice::default();
                voice.wire.prepare(longest);
                for drone in &mut voice.drones {
                    drone.prepare(longest);
                }
                voice
            })
            .collect();
        for (body, spec) in self.bodies.iter_mut().zip(BODIES) {
            body.prepare(spec, 1.0, rate);
        }
        self.pan_step = 1.0 - (-1.0 / (0.010 * rate)).exp();
        self.reset();
    }

    fn reset(&mut self) {
        for voice in &mut self.voices {
            voice.wire.clear();
            for drone in &mut voice.drones {
                drone.clear();
            }
            voice.halo = Halo::default();
            voice.sounding = false;
            voice.held = false;
            voice.droning = false;
            voice.barking = false;
            voice.declick_mid = Declick::default();
            voice.declick_side = Declick::default();
            voice.declick_body = 0;
            voice.last_mid = 0.0;
            voice.last_side = 0.0;
            voice.mute.open();
            voice.agility = 0.0;
            voice.damped_release = None;
            voice.level = 0.0;
        }
        for body in &mut self.bodies {
            body.reset();
        }
        self.arm = Arm::default();
        self.last_hold = 0.0;
        self.last_voice = None;
        self.rested = None;
        self.agility = 0.0;
        self.wheel = 0.0;
        self.expression = self.performance.expression;
    }

    fn configure(&mut self, params: &ParamBank) {
        self.settings = Settings {
            kind: Kind::from_value(params.at(P_INSTRUMENT)),
            pressure: params.at(P_PRESSURE),
            speed: params.at(P_SPEED),
            position: params.at(P_POSITION),
            damping: params.at(P_DAMPING),
            body: params.at(P_BODY),
            buzz: params.at(P_BUZZ),
            drone: params.at(P_DRONE),
            vibrato: params.at(P_VIBRATO),
            glide: params.at(P_GLIDE),
            release: params.at(P_RELEASE),
            technique: Technique::from_value(params.at(P_TECHNIQUE)),
        };
        let at = self.bowed_at();
        for voice in self.voices.iter_mut().filter(|voice| voice.sounding) {
            // The bow moves along the string at once; a plucked string was plucked where it
            // was, and a wheel is where it was built.
            if voice.technique != Technique::Pizzicato {
                voice.position = at;
            }
        }
    }

    fn start(&mut self, index: usize, note: &Note, quality: Quality) {
        let (rate, settings) = (self.rate, self.settings);
        let width = self.performance.width;
        let (kind, technique) = (settings.kind, settings.technique);
        let maker = kind.maker();
        let wheeled = kind == Kind::HurdyGurdy;
        let plucked = technique == Technique::Pizzicato;
        let key = note.pitch;
        let sounding = hertz(key + self.performance.bend).max(LOWEST_HZ);
        let open = maker.string_for(sounding);
        let reach = stopped(open, sounding);
        // The plucking hand stays where it is while the other shortens the string, so it is
        // further along what is left.
        let position = match (plucked, note.touch) {
            (true, Some(at)) => touch_position(at),
            (true, None) => (PLUCKED_AT * reach * reach).min(0.45),
            (false, Some(at)) => touch_position(at).clamp(0.03, 0.4),
            (false, None) => self.bowed_at(),
        };
        // Stick and slip are what the doubled rate is for, and a plucked string has neither.
        let oversampling = if plucked {
            1
        } else {
            self.oversampling(quality, sounding, (position * reach).min(0.3))
        };
        let evened = self.evened(kind, sounding);
        self.leave(index);
        // How briskly the line is going: a note soon after the last is bowed with the arm
        // already moving, and the last one is not left to ring under it.
        let tick = TICK as f32 / rate;
        let rested = self.rested.map(|ticks| ticks as f32 * tick);
        let mut agility = 0.0_f32;
        if technique == Technique::Bowed && !wheeled {
            if let Some(rest) = rested
                && rest < RETAKE
            {
                let between = (self.last_hold + rest).max(0.03);
                let pace = ((0.36 - between) / (0.36 - 0.14)).clamp(0.0, 1.0);
                let detached = ((0.14 - self.last_hold) / (0.14 - 0.045)).clamp(0.0, 1.0)
                    * ((0.35 - rest) / 0.22).clamp(0.0, 1.0);
                let instant = pace.max(detached * 0.9);
                let toward = if instant > self.agility { 0.85 } else { 0.45 };
                agility = self.agility + (instant - self.agility) * toward;
            }
            self.agility = agility;
        }
        if let Some(last) = self.last_voice
            && last != index
            && let Some(ringing) = self.voices.get_mut(last)
            && ringing.sounding
            && !ringing.held
        {
            if (ringing.key - key).abs() < 0.5 {
                ringing.damped_release = Some(0.022);
            } else if agility > 0.12 {
                ringing.damped_release = Some(0.028 + 0.082 * (1.0 - agility));
            }
        }
        self.last_voice = Some(index);
        // Where the bow starts: the other way from where the last stroke ended, or from the
        // frog after a rest. A wheel only ever goes one way.
        let arm = match rested {
            Some(rest) if !wheeled && rest < RETAKE && self.arm.stroke != 0.0 => {
                self.arm.next(maker.hair)
            }
            _ => Arm {
                along: 0.0,
                stroke: 1.0,
            },
        };
        self.rested = None;
        let droning = wheeled && !plucked && settings.drones() > 0.0;
        let Some(voice) = self.voices.get_mut(index) else {
            return;
        };
        if note.stolen && voice.sounding {
            voice.declick_mid = Declick::from(voice.last_mid, rate);
            voice.declick_side = Declick::from(voice.last_side, rate);
            voice.declick_body = voice.kind.index();
        } else {
            voice.declick_mid = Declick::default();
            voice.declick_side = Declick::default();
            voice.declick_body = kind.index();
        }
        voice.last_mid = 0.0;
        voice.last_side = 0.0;
        voice.kind = kind;
        voice.technique = technique;
        voice.key = key;
        voice.open = open;
        voice.evened = evened;
        voice.evening = evened;
        voice.velocity = note.velocity;
        voice.position = position;
        voice.oversampling = oversampling;
        voice.sounding = true;
        voice.held = true;
        voice.pan = note.pan;
        voice.pan_now = note.pan * width;
        voice.mute.open();
        voice.age = 0;
        voice.slur_age = 0;
        voice.coup_age = 0;
        voice.coup_standing = false;
        voice.agility = agility;
        voice.damped_release = None;
        voice.level = 1.0;
        voice.decimator.reset();
        voice.halver.reset();
        voice.blocker = DcBlocker::new(8.0, rate);
        voice.spread.reset(sounding, rate);
        let near = |salt: u32| 2.0 * seeded(note.seed, salt) - 1.0;
        voice.vib_rate = maker.vibrato_hz * (1.0 + 0.06 * near(1));
        voice.vib_depth = 1.0 + 0.12 * near(2);
        voice.vibrato = seeded(note.seed, 3);
        voice.vib_delay = 0.18;
        voice.tremolo = seeded(note.seed, 6);
        voice.tremolo_rate = 0.5 * TREMOLO_HZ * (1.0 + TREMOLO_SPREAD * near(7));
        voice.wire.clear();
        // A string is taken up as a note begins as it is after a turn, and what that takes
        // is not what the note takes.
        voice.wire.taking_up = TAKING_UP;
        voice.wire.noise.seed(note.seed ^ 0x51ED_270B);
        voice.wire.arm.seed(note.seed ^ 0x2C1B_3C6D);
        voice.wire.along = arm.along;
        voice.wire.stroke = arm.stroke;
        // The strings nobody bows: the one beside the bowed one, or on a hurdy-gurdy a pair
        // tuned to the note the phrase begins on and its octave below.
        let free = if wheeled {
            [hertz(key - 12.0), hertz(key)]
        } else {
            [maker.beside(open), 0.0]
        };
        voice.halo.tune(free, maker.halo, rate);
        // The drones take their note from the key the phrase begins on, in their own octave.
        voice.droning = droning;
        voice.barking = wheeled && !plucked;
        voice.drone_now = 0.0;
        voice.drone_goal = 0.0;
        if droning {
            let trompette = TROMPETTE_FROM + (key - TROMPETTE_FROM).rem_euclid(12.0);
            voice.drone_hz = [hertz(trompette), hertz(trompette - MOUCHE_UNDER)];
            voice.drone_now = settings.drones();
            for (number, drone) in voice.drones.iter_mut().enumerate() {
                drone.clear();
                drone.taking_up = TAKING_UP;
                let salt = 0x7A3B_9E15_u32.wrapping_mul(number as u32 + 2);
                drone.noise.seed(note.seed ^ salt);
                drone.arm.seed(note.seed ^ salt.rotate_left(9));
            }
        }
        self.conduct(index, true);
        if plucked && let Some(voice) = self.voices.get_mut(index) {
            let amount = voice.velocity * voice.evened;
            let let_go = LET_GO * rate * voice.oversampling as f32;
            let bow = voice.bow;
            voice.wire.pluck(&bow, amount, let_go);
        }
    }

    fn glide(&mut self, index: usize, note: &Note) -> bool {
        let Some(voice) = self.voices.get(index) else {
            return false;
        };
        // A plucked note cannot be slurred to: the next one is plucked.
        if !voice.sounding || voice.technique == Technique::Pizzicato {
            return false;
        }
        let kind = voice.kind;
        let maker = kind.maker();
        let apart = note.pitch - voice.key;
        let hz = hertz(note.pitch).max(LOWEST_HZ);
        let evened = self.evened(kind, hz);
        let hold = (0.06 * self.rate / TICK as f32) as usize;
        let Some(voice) = self.voices.get_mut(index) else {
            return false;
        };
        voice.key = note.pitch;
        voice.velocity = note.velocity;
        voice.held = true;
        voice.evened = evened;
        // A finger slides up its string as far as it likes, and goes over to the lower one
        // only for a note the string it is on cannot reach.
        if hz < voice.open * 0.97 {
            voice.open = maker.string_for(hz);
        }
        if apart.abs() >= 0.5 {
            // The shake is stilled as the hand arrives; and a key struck under a turning
            // wheel is a flick of the wrist that the string answers at once.
            voice.slur_age = voice.slur_age.min(hold);
            voice.coup_age = 0;
            voice.coup_standing = true;
        }
        true
    }

    fn stop(&mut self, index: usize) {
        self.leave(index);
        if let Some(voice) = self.voices.get_mut(index) {
            voice.held = false;
        }
    }

    fn silence(&mut self, index: usize) {
        self.leave(index);
        let rate = self.rate;
        if let Some(voice) = self.voices.get_mut(index) {
            voice.held = false;
            voice.mute.close(rate);
        }
    }

    fn perform(&mut self, performance: &Performance) {
        let moved = performance.brightness != self.performance.brightness;
        self.performance = *performance;
        if moved {
            let at = self.bowed_at();
            for voice in self.voices.iter_mut().filter(|voice| voice.sounding) {
                if voice.technique != Technique::Pizzicato {
                    voice.position = at;
                }
            }
        }
    }

    fn render(&mut self, mid: &mut [f32], side: &mut [f32], tick: bool) {
        let frames = mid.len().min(side.len()).min(TICK);
        let width = self.performance.width;
        if tick {
            let ticks_per_second = self.rate / TICK as f32;
            // The bow arm follows the expression pedal in its own time.
            self.expression += (self.performance.expression - self.expression)
                * (1.0 - (-1.0 / (0.06 * ticks_per_second)).exp());
            let turns = WHEEL_HZ + WHEEL_FASTER * self.settings.speed;
            self.wheel = (self.wheel + turns / ticks_per_second).fract();
            if let Some(rested) = &mut self.rested {
                *rested = rested.saturating_add(1);
            }
            for body in &mut self.bodies {
                body.tick();
            }
            for index in 0..self.voices.len() {
                let voice = &mut self.voices[index];
                if !voice.sounding {
                    continue;
                }
                voice.age += 1;
                voice.slur_age += 1;
                voice.coup_age += 1;
                // A plucked note is over when it has died away, whether or not its key is.
                let free = !voice.held || voice.technique == Technique::Pizzicato;
                if voice.mute.is_closed() || (free && voice.level < 2.0e-5) {
                    voice.sounding = false;
                    continue;
                }
                // Falls a tenth of the way to nothing each tick unless the string refills it.
                voice.level *= 0.9;
                self.conduct(index, false);
            }
        }
        let halo = HALO * self.settings.drone.clamp(0.0, 1.0);
        let drone_step = 1.0 - (-1.0 / (0.02 * self.rate)).exp();
        let mut buses = [[[0.0_f32; TICK]; 2]; 3];
        for voice in self.voices.iter_mut().filter(|voice| voice.sounding) {
            let maker = voice.kind.maker();
            let target = voice.pan * width;
            let scale = if voice.technique == Technique::Pizzicato {
                PLUCK_DRIVE * maker.pluck
            } else {
                // A bow moves the bridge further the nearer it is drawn, and is heard evenly
                // by that much: from where it is drawn, which is not always where it was
                // asked.
                let reach = stopped(voice.open, hertz(voice.pitch).max(LOWEST_HZ));
                let drawn = voice.position.max(NEAREST_HELD / reach);
                DRIVE * maker.level * (drawn / 0.09).sqrt()
            };
            let (bow, drone_bows) = (voice.bow, voice.drone_bows);
            let hold = voice.dog_hold;
            let barking = voice.barking && hold.is_finite();
            let slot = voice.kind.index();
            let last_slot = voice.declick_body.min(2);
            for frame in 0..frames {
                // What the bow could not be drawn fast enough to give comes round as the pan
                // does, to the bowed string and to a dog standing under it. Nobody evens out
                // a drone.
                voice.lifted += (voice.lift - voice.lifted) * self.pan_step;
                let lifted = voice.lifted;
                let mut subs = [0.0_f32; 4];
                for sub in subs.iter_mut().take(voice.oversampling) {
                    let melody = voice.wire.step(&bow);
                    let mut wave = melody * lifted;
                    if voice.droning {
                        let trompette = voice.drones[0].step(&drone_bows[0]);
                        let mouche = voice.drones[1].step(&drone_bows[1]);
                        let dog = if barking {
                            voice.chien.step(trompette, hold)
                        } else {
                            0.0
                        };
                        wave += voice.drone_now * (trompette + dog + MOUCHE * mouche);
                    } else if barking {
                        wave += voice.chien.step(melody, hold) * lifted;
                    }
                    *sub = wave;
                }
                if voice.oversampling == 4 {
                    let first = voice.halver.process(subs[0], subs[1]);
                    let second = voice.halver.process(subs[2], subs[3]);
                    subs[0] = first;
                    subs[1] = second;
                }
                let bridge = if voice.oversampling >= 2 {
                    voice.decimator.process(subs[0], subs[1])
                } else {
                    subs[0]
                };
                voice.drone_now += (voice.drone_goal - voice.drone_now) * drone_step;
                // A bow pushes one way for as long as it is drawn; a bridge passes none of it.
                let bridge = voice.spread.next(voice.blocker.next(bridge));
                let answered = voice.halo.ring(bridge);
                let centre = (bridge + halo * answered) * voice.mute.next() * scale;
                voice.pan_now += (target - voice.pan_now) * self.pan_step;
                voice.level = voice.level.max(centre.abs());
                let side_sample = centre * voice.pan_now;
                voice.last_mid = centre;
                voice.last_side = side_sample;
                buses[slot][0][frame] += centre;
                buses[slot][1][frame] += side_sample;
                let (fade_mid, fade_side) = (voice.declick_mid.next(), voice.declick_side.next());
                if fade_mid != 0.0 || fade_side != 0.0 {
                    buses[last_slot][0][frame] += fade_mid;
                    buses[last_slot][1][frame] += fade_side;
                }
            }
        }
        for (body, bus) in self.bodies.iter_mut().zip(buses.iter_mut()) {
            let [bus_mid, bus_side] = bus;
            let (bus_mid, bus_side) = (&mut bus_mid[..frames], &mut bus_side[..frames]);
            // A body nobody is playing still rings out what it was last given.
            body.process(bus_mid, bus_side, self.settings.body, width);
            for frame in 0..frames {
                mid[frame] += bus_mid[frame];
                side[frame] += bus_side[frame];
            }
        }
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
        let wire = &voice.wire;
        picture.level = self.level(index);
        // Where the bow now meets the string, which is not always where it was asked to.
        picture.contact = wire.bridge_delay / (wire.bridge_delay + wire.nut_delay).max(1.0);
        picture.excitation = wire.speed;
        // The string's slope is the wave going one way less the wave going the other; summed
        // along the string that is its shape, the kink of Helmholtz's motion.
        let bridge = wire.bridge_delay;
        let nut = wire.nut_delay.max(4.0);
        let position = (bridge / (bridge + nut)).clamp(0.01, 0.9);
        let count = picture.points.len();
        let mut height = 0.0;
        for (at, point) in picture.points.iter_mut().enumerate() {
            let x = at as f32 / (count - 1) as f32;
            let slope = if x <= position {
                let along = x / position;
                let to_bridge = -wire.bridge.tap((bridge * 0.5 * (1.0 - along)) as usize + 1);
                let to_bow = wire.bridge.tap((bridge * 0.5 * (1.0 + along)) as usize + 1);
                to_bridge - to_bow
            } else {
                let along = (1.0 - x) / (1.0 - position);
                let to_nut = -wire.nut.read(nut * 0.5 * (1.0 - along) + 2.0);
                let to_bow = wire.nut.read(nut * 0.5 * (1.0 + along));
                to_bow - to_nut
            };
            height += slope;
            *point = height;
        }
        // Both ends are fixed: whatever the sum has drifted by is taken out along the length.
        let drift = height;
        let scale = DISPLAY * voice.position.max(0.03) * 64.0 / count as f32;
        for (at, point) in picture.points.iter_mut().enumerate() {
            let x = at as f32 / (count - 1) as f32;
            *point = (*point - drift * x) * scale;
        }
        picture.points[0] = 0.0;
        picture.points[MOTION_POINTS - 1] = 0.0;
        picture.modes = [0.0; auris_core::motion::MOTION_MODES];
        // What the string did under the hair through the last period is still on its way
        // round: the wave it sent toward the stopped end, and the wave that arrived from
        // there to meet it. Together they are the string's speed at the bow.
        let period = (bridge + nut).min(wire.nut.reach() - nut - 2.0).max(4.0);
        let kept = voice.bow.nut.max(0.5);
        let under_the_hair = |back: f32| {
            let sent = -wire.nut.read(back.max(2.0)) / kept;
            sent + wire.nut.read(nut + back)
        };
        let moving = wire.speed.abs().max(0.02);
        for (index, sample) in picture.scope.iter_mut().enumerate() {
            let back = period * (1.0 - index as f32 / MOTION_SCOPE as f32);
            *sample = (under_the_hair(back) / moving).clamp(-24.0, 4.0);
        }
        harmonics(
            |along| under_the_hair(period * (1.0 - along)) * DISPLAY,
            &mut picture.partials,
        );
    }

    fn observe_body(&self, body: &mut [f32; MOTION_BODY]) {
        // Whichever of the three is being played: only one has anything in it at a time.
        let mut each = [0.0_f32; MOTION_BODY];
        for instrument in &self.bodies {
            instrument.observe(&mut each);
            for (mode, part) in body.iter_mut().zip(each) {
                *mode += part * self.settings.body * super::BODY_DISPLAY;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::physical::{Model, Physical};
    use crate::test_support::{Rig, count_allocations, goertzel, peak, rms};
    use auris_core::{
        AudioBuffer, Instrument, NoteEvent, Parameterized, PrepareContext, ProcessContext,
    };

    const RATE: f64 = 48_000.0;
    const ERHU: f32 = 0.0;
    const MORIN_KHUUR: f32 = 1.0;
    const HURDY_GURDY: f32 = 2.0;
    const KINDS: [(f32, &str); 3] = [
        (ERHU, "erhu"),
        (MORIN_KHUUR, "morin khuur"),
        (HURDY_GURDY, "hurdy-gurdy"),
    ];
    const BOWED: f32 = 0.0;
    const PIZZICATO: f32 = 1.0;
    const TREMOLO: f32 = 2.0;

    fn instrument(kind: f32, settings: &[(&str, f32)]) -> Physical {
        let mut instrument = Physical::new(Model::Erhu);
        assert!(instrument.set_param_by_key("instrument", kind));
        for (key, value) in settings {
            assert!(
                instrument.set_param_by_key(key, *value),
                "no control `{key}`"
            );
        }
        instrument
    }

    fn folk(kind: f32, settings: &[(&str, f32)]) -> Rig {
        Rig::new(Box::new(instrument(kind, settings)), RATE, 256, 2)
    }

    fn on(frame: u32, pitch: u8, velocity: f32) -> NoteEvent {
        NoteEvent::note_on(frame, pitch, velocity)
    }

    fn off(frame: u32, pitch: u8) -> NoteEvent {
        NoteEvent::NoteOff { frame, key: pitch }
    }

    fn wheel(frame: u32, value: f32) -> NoteEvent {
        NoteEvent::Controller {
            frame,
            number: 1,
            value,
        }
    }

    fn hz_of(pitch: u8) -> f64 {
        f64::from(hertz(f32::from(pitch)))
    }

    fn db(ratio: f64) -> f64 {
        20.0 * ratio.max(1.0e-12).log10()
    }

    /// How strongly the first four harmonics of `hz` stand in `samples`.
    fn comb(samples: &[f32], hz: f64) -> f64 {
        (1..=4)
            .map(|n| goertzel(samples, RATE, hz * f64::from(n)).powi(2))
            .sum()
    }

    /// Cents by which what is sounding is off `hz`: where the first four harmonics together
    /// are strongest within forty cents, to a tenth of a cent.
    fn cents_off(samples: &[f32], hz: f64) -> f64 {
        let best = |from: f64, step: f64, count: i32| {
            (0..=count)
                .map(|n| from + step * f64::from(n))
                .max_by(|a, b| {
                    let strength = |cents: f64| comb(samples, hz * (cents / 1200.0).exp2());
                    strength(*a).total_cmp(&strength(*b))
                })
                .unwrap()
        };
        let coarse = best(-40.0, 1.0, 80);
        best(coarse - 1.0, 0.1, 20)
    }

    /// The pitch sounding in `samples`, in semitones on the MIDI scale, looked for between
    /// `low` and `high` to a fiftieth of a semitone.
    fn pitch_between(samples: &[f32], low: f64, high: f64) -> f64 {
        let steps = ((high - low) * 50.0).round() as i32;
        (0..=steps)
            .map(|n| low + f64::from(n) / 50.0)
            .max_by(|a, b| {
                let strength = |pitch: f64| comb(samples, 440.0 * ((pitch - 69.0) / 12.0).exp2());
                strength(*a).total_cmp(&strength(*b))
            })
            .unwrap()
    }

    /// The lowest and the highest pitch sounding in `samples`, `width` of them at a time,
    /// looked for between `low` and `high`.
    fn reach_of(samples: &[f32], width: usize, low: f64, high: f64) -> (f64, f64) {
        samples
            .chunks_exact(width)
            .map(|window| pitch_between(window, low, high))
            .fold((f64::MAX, f64::MIN), |(lowest, highest), pitch| {
                (lowest.min(pitch), highest.max(pitch))
            })
    }

    /// Level of `samples`, taken at `rate`, between `from` and `to` hertz: the power of the
    /// Hann-windowed spectrum there, as an amplitude.
    fn band(samples: &[f32], rate: f64, from: f64, to: f64) -> f64 {
        let length = samples.len().min(8_192);
        let windowed: Vec<f32> = samples[..length]
            .iter()
            .enumerate()
            .map(|(n, sample)| {
                let turn = std::f64::consts::TAU * n as f64 / length as f64;
                (f64::from(*sample) * 0.5 * (1.0 - turn.cos())) as f32
            })
            .collect();
        let bin = rate / length as f64;
        let (first, last) = ((from / bin).ceil() as usize, (to / bin).floor() as usize);
        (first..=last)
            .map(|k| goertzel(&windowed, rate, k as f64 * bin).powi(2))
            .sum::<f64>()
            .sqrt()
    }

    /// How loud the chien's band is against everything under it, in decibels.
    fn buzz_of(samples: &[f32]) -> f64 {
        db(band(samples, RATE, 1_200.0, 5_000.0) / band(samples, RATE, 40.0, 1_200.0))
    }

    /// Levels of `samples` over stretches `width` long.
    fn envelope(samples: &[f32], width: usize) -> Vec<f32> {
        samples.chunks_exact(width).map(rms).collect()
    }

    /// Where between `low` and `high` hertz an envelope taken `per_second` times a second
    /// swings most, and how much of its mean level that swing is.
    fn swing(envelope: &[f32], per_second: f64, low: f64, high: f64) -> (f64, f64) {
        let mean = envelope.iter().sum::<f32>() / envelope.len() as f32;
        let about: Vec<f32> = envelope.iter().map(|level| level - mean).collect();
        let steps = ((high - low) / 0.05).round() as i32;
        (0..=steps)
            .map(|n| low + 0.05 * f64::from(n))
            .map(|hz| (hz, goertzel(&about, per_second, hz) / f64::from(mean)))
            .max_by(|a, b| a.1.total_cmp(&b.1))
            .unwrap()
    }

    /// The worst a settled note is off its key over `keys`, in cents.
    fn worst_settled(kind: f32, keys: std::ops::RangeInclusive<u8>) -> (u8, f64) {
        keys.map(|key| {
            let mut rig = folk(kind, &[("vibrato", 0.0)]);
            let audio = rig.render(60_000, &[on(0, key, 0.8)]);
            (key, cents_off(&audio[36_000..], hz_of(key)))
        })
        .max_by(|a, b| a.1.abs().total_cmp(&b.1.abs()))
        .unwrap()
    }

    #[test]
    fn the_controls_are_the_thirteen_in_their_order() {
        let expected: [(&str, &str, f32, f32, f32); 13] = [
            ("instrument", "Instrument", 0.0, 2.0, 0.0),
            ("bow_pressure", "Bow Pressure", 0.0, 1.0, 0.5),
            ("bow_speed", "Bow Speed", 0.0, 1.0, 0.55),
            ("position", "Bow Position", 0.04, 0.25, 0.11),
            ("damping", "Damping", 0.0, 1.0, 0.25),
            ("body", "Body & Skin", 0.0, 1.0, 0.85),
            ("buzz", "Chien & Rosin Grit", 0.0, 1.0, 0.3),
            ("drone", "Sympathetic & Drone", 0.0, 1.0, 0.18),
            ("vibrato", "Vibrato", 0.0, 0.8, 0.28),
            ("glide", "Slide Time", 0.0, 0.6, 0.06),
            ("legato", "Legato", 0.0, 1.0, 1.0),
            ("release", "Release", 0.02, 1.5, 0.18),
            ("technique", "Technique", 0.0, 2.0, 0.0),
        ];
        let controls = descriptors();
        assert_eq!(controls.len(), expected.len());
        for (index, (control, (key, name, min, max, default))) in
            controls.iter().zip(expected).enumerate()
        {
            assert_eq!(control.id.0 as usize, index, "{key} is out of order");
            assert_eq!(control.key, key);
            assert_eq!(control.name, name);
            assert_eq!(
                (control.min, control.max, control.default),
                (min, max, default)
            );
        }
        // The model puts its own three after them.
        let whole = Physical::new(Model::Erhu);
        let keys: Vec<&str> = whole.parameters().iter().map(|p| p.key.as_ref()).collect();
        assert_eq!(&keys[13..], ["level", "width", "quality"]);
        assert_eq!(
            whole.descriptor_for_key("release").unwrap().curve,
            ParamValueCurve::Logarithmic
        );
    }

    #[test]
    fn the_erhu_settles_within_two_cents_from_c3_to_e6() {
        let (key, cents) = worst_settled(ERHU, 48..=88);
        println!("erhu: worst {cents:+.2} cents at {key}");
        assert!(cents.abs() < 2.0, "{cents} cents at {key}");
    }

    #[test]
    fn the_morin_khuur_settles_within_two_cents_from_c2_to_g5() {
        let (key, cents) = worst_settled(MORIN_KHUUR, 36..=79);
        println!("morin khuur: worst {cents:+.2} cents at {key}");
        assert!(cents.abs() < 2.0, "{cents} cents at {key}");
    }

    #[test]
    fn the_hurdy_gurdy_settles_within_two_cents_from_c3_to_e6() {
        let (key, cents) = worst_settled(HURDY_GURDY, 48..=88);
        println!("hurdy-gurdy: worst {cents:+.2} cents at {key}");
        assert!(cents.abs() < 2.0, "{cents} cents at {key}");
    }

    #[test]
    fn a_skin_is_nasal_and_a_wooden_box_is_warm() {
        // Shares of the whole, in decibels: under the skin's formant, in it, and over it.
        let shares = |kind: f32, key: u8| {
            let mut rig = folk(kind, &[("vibrato", 0.0)]);
            let audio = rig.render(72_000, &[on(0, key, 0.8)]);
            let steady = &audio[48_000..];
            let all = band(steady, RATE, 40.0, 20_000.0);
            [(40.0, 900.0), (900.0, 3_000.0), (3_000.0, 12_000.0)]
                .map(|(from, to)| db(band(steady, RATE, from, to) / all))
        };
        for key in [55, 57, 60] {
            let (erhu, morin) = (shares(ERHU, key), shares(MORIN_KHUUR, key));
            println!("{key}: erhu {erhu:.1?} morin khuur {morin:.1?}");
            // The python skin's modes and the tube behind it: most of an erhu is there.
            assert!(
                erhu[1] > -6.0,
                "{key}: the erhu's formant holds {}",
                erhu[1]
            );
            assert!(erhu[1] > erhu[2] + 8.0);
            assert!(
                erhu[1] > morin[1] + 5.0,
                "{key}: {} against {}",
                erhu[1],
                morin[1]
            );
            // A box and a bundle of hair keep the note low and take its top off.
            assert!(
                morin[0] > -2.0,
                "{key}: the morin khuur's low end holds {}",
                morin[0]
            );
            assert!(morin[0] > erhu[0] + 1.0);
            assert!(
                morin[2] < erhu[2] - 6.0,
                "{key}: {} against {}",
                morin[2],
                erhu[2]
            );
        }
    }

    #[test]
    fn the_morin_khuur_is_earthy_from_c2_to_c6() {
        let mut levels = Vec::new();
        for key in [36_u8, 48, 60, 72, 84] {
            let mut rig = folk(MORIN_KHUUR, &[("vibrato", 0.0)]);
            let audio = rig.render(72_000, &[on(0, key, 0.8)]);
            let steady = &audio[36_000..];
            let cents = cents_off(steady, hz_of(key));
            assert!(cents.abs() < 3.0, "{key} is {cents} cents out");
            // The note itself is there, not only what stands over it.
            let low = (1..=3)
                .map(|n| goertzel(steady, RATE, hz_of(key) * f64::from(n)).powi(2))
                .sum::<f64>()
                .sqrt();
            let level = f64::from(rms(steady));
            println!(
                "{key}: level {:.1} dB, lowest three partials {:.1} dB",
                db(level),
                db(low / level)
            );
            assert!(
                low > 0.35 * level,
                "{key} has lost its low partials: {low} of {level}"
            );
            levels.push(db(level));
        }
        let (quietest, loudest) = levels
            .iter()
            .fold((f64::MAX, f64::MIN), |(low, high), level| {
                (low.min(*level), high.max(*level))
            });
        assert!(
            loudest - quietest < 10.0,
            "uneven across the register: {levels:.1?}"
        );
    }

    #[test]
    fn a_bow_runs_out_of_hair_and_a_wheel_never_does() {
        // The quietest a held note gets against how loud it usually is.
        let dip = |kind: f32| {
            let mut rig = folk(kind, &[("vibrato", 0.0), ("buzz", 0.0)]);
            let audio = rig.render(336_000, &[on(0, 62, 0.8)]);
            let mut levels = envelope(&audio[24_000..], 480);
            let quietest = levels.iter().copied().fold(f32::MAX, f32::min);
            levels.sort_by(f32::total_cmp);
            quietest / levels[levels.len() / 2]
        };
        let (erhu, morin, gurdy) = (dip(ERHU), dip(MORIN_KHUUR), dip(HURDY_GURDY));
        println!(
            "quietest of a held note: erhu {erhu:.2} morin khuur {morin:.2} hurdy-gurdy {gurdy:.2}"
        );
        // An arm comes to the end of the hair and turns round; the note dips as it does.
        assert!(erhu < 0.6, "the erhu's bow never turned: {erhu}");
        assert!(morin < 0.6, "the morin khuur's bow never turned: {morin}");
        assert!(gurdy > 0.75, "the wheel faltered: {gurdy}");
    }

    #[test]
    fn the_rosin_goes_round_with_the_wheel() {
        for (speed, turns) in [(0.0_f32, 2.5), (0.55, 3.325), (1.0, 4.0)] {
            let mut rig = folk(
                HURDY_GURDY,
                &[("vibrato", 0.0), ("buzz", 0.0), ("bow_speed", speed)],
            );
            let audio = rig.render(432_000, &[on(0, 62, 0.7)]);
            let levels = envelope(&audio[48_000..], 480);
            let (at, depth) = swing(&levels, 100.0, 1.5, 5.5);
            println!("crank {speed}: swings {:.1}% at {at:.2} Hz", 100.0 * depth);
            assert!(
                (at - turns).abs() < 0.2,
                "crank {speed}: {at} Hz, not {turns}"
            );
            assert!((0.01..0.2).contains(&depth), "crank {speed}: {depth}");
        }
    }

    #[test]
    fn the_chien_waits_for_a_flick_of_the_wrist() {
        // How much more there is in the chien's band than with its string slack, as the note
        // speaks and once it has settled.
        let lift = |velocity: f32| {
            let render = |buzz: f32| {
                let mut rig = folk(HURDY_GURDY, &[("vibrato", 0.0), ("buzz", buzz)]);
                rig.render(72_000, &[on(0, 60, velocity)])
            };
            let (slack, strung) = (render(0.0), render(0.3));
            (
                buzz_of(&strung[4_000..]) - buzz_of(&slack[4_000..]),
                buzz_of(&strung[48_000..]) - buzz_of(&slack[48_000..]),
            )
        };
        let (soft, hard) = (lift(0.5), lift(1.0));
        println!("soft {soft:.1?} hard {hard:.1?} dB over a slack chien, at the start and after");
        assert!(
            soft.0.abs() < 1.0 && soft.1.abs() < 1.0,
            "a soft note buzzed: {soft:?}"
        );
        assert!(hard.0 > 3.0, "a hard note did not buzz: {hard:?}");
        // The flick passes, and the foot stands again.
        assert!(hard.1.abs() < 1.0, "the buzz stayed: {hard:?}");
    }

    #[test]
    fn the_modulation_wheel_cranks_a_wheel_and_shakes_a_finger() {
        let play = |kind: f32, value: f32| {
            let mut rig = folk(kind, &[("vibrato", 0.0)]);
            let audio = rig.render(120_000, &[on(0, 67, 0.4), wheel(24_000, value)]);
            audio[48_000..].to_vec()
        };
        // How far the pitch moves, in cents, a fiftieth of a second at a time.
        let wander = |audio: &[f32]| {
            let (low, high) = reach_of(audio, 960, 66.0, 68.0);
            100.0 * (high - low)
        };
        let (still, cranked) = (play(HURDY_GURDY, 0.0), play(HURDY_GURDY, 1.0));
        let (buzz_still, buzz_cranked) = (buzz_of(&still[24_000..]), buzz_of(&cranked[24_000..]));
        println!(
            "wheel: buzz {buzz_still:.1} -> {buzz_cranked:.1} dB, level {:.4} -> {:.4}, wander {:.0} cents",
            rms(&still),
            rms(&cranked),
            wander(&cranked)
        );
        // On the crank it is a harder turn, for as long as it is held: louder, and the dog up.
        assert!(buzz_cranked > buzz_still + 3.0);
        assert!(rms(&cranked) > 1.3 * rms(&still));
        assert!(wander(&cranked) < 12.0, "a crank shook the pitch");
        assert!(cents_off(&cranked, hz_of(67)).abs() < 2.0);
        // On a finger it is a shake.
        let (plain, shaken) = (play(ERHU, 0.0), play(ERHU, 1.0));
        println!(
            "erhu: wander {:.0} -> {:.0} cents",
            wander(&plain),
            wander(&shaken)
        );
        assert!(wander(&plain) < 12.0);
        assert!(wander(&shaken) > 40.0);
    }

    #[test]
    fn more_chien_buzzes_sooner_and_none_never_does() {
        let settled = |buzz: f32, velocity: f32| {
            let mut rig = folk(HURDY_GURDY, &[("vibrato", 0.0), ("buzz", buzz)]);
            let audio = rig.render(72_000, &[on(0, 60, velocity), wheel(0, 0.0)]);
            buzz_of(&audio[48_000..])
        };
        let (none, some, all) = (settled(0.0, 0.6), settled(0.3, 0.6), settled(1.0, 0.6));
        println!("chien at 0, 0.3 and 1: {none:.1} {some:.1} {all:.1} dB");
        // At its default the dog stands under an ordinary crank; all the way up it never
        // stops.
        assert!((some - none).abs() < 1.0);
        assert!(all > none + 4.0);
        // With the string slack nothing lifts the foot, however the crank is turned.
        let mut slack = Chien::default();
        slack.rest(96_000.0);
        slack.fit(196.0, 96_000.0, 0.1);
        let hold = Settings::default().dog_hold();
        assert!(hold.is_infinite());
        for n in 0..9_600 {
            let wave = 10.0 * (TAU * 196.0 * n as f32 / 96_000.0).sin();
            assert_eq!(slack.step(wave, hold), 0.0);
        }
        assert_eq!(slack.landings, 0);
    }

    /// A chien under a sawtooth `times` its string's ordinary pull, held at `hold`: the rap of
    /// its foot over the second half of a second, without the string's push it keeps from
    /// the board, and the foot.
    fn dog_under(times: f32, hold: f32) -> (Vec<f32>, Chien) {
        let (internal, hz, ordinary) = (96_000.0_f32, 196.0_f32, 0.1_f32);
        let mut chien = Chien::default();
        chien.rest(internal);
        chien.fit(hz, internal, ordinary);
        let mut heard = Vec::new();
        for n in 0..96_000 {
            let along = (n as f32 * hz / internal).fract();
            let wave = ordinary * times * (1.0 - 2.0 * along);
            let out = chien.step(wave, hold);
            if n >= 48_000 {
                heard.push(out - CHIEN_SHARE * chien.lifted * (chien.mean - wave));
            }
        }
        (heard, chien)
    }

    #[test]
    fn the_chien_raps_in_time_with_its_string_between_1200_and_5000_hertz() {
        let (heard, chien) = dog_under(1.6, 1.2);
        assert!(peak(&heard) > 0.0, "the foot never left the board");
        // About once a period, and a bounce or two.
        let periods = 196.0_f32;
        let landings = chien.landings as f32 / periods;
        println!("landings a period: {landings:.2}");
        assert!(
            (0.9..3.1).contains(&landings),
            "{landings} landings a period"
        );
        // What it adds repeats with the string.
        let lag = (96_000.0_f32 / 196.0).round() as usize;
        let (mut same, mut power) = (0.0_f64, 0.0_f64);
        for n in lag..heard.len() {
            same += f64::from(heard[n]) * f64::from(heard[n - lag]);
            power += f64::from(heard[n]) * f64::from(heard[n]);
        }
        assert!(
            same > 0.6 * power,
            "the buzz is not the string's: {}",
            same / power
        );
        // And it is a rap on a soundboard, not a rumble or a hiss.
        let all = band(&heard, 96_000.0, 40.0, 40_000.0);
        let inside = band(&heard, 96_000.0, 1_200.0, 5_000.0);
        println!("in the band: {:.1} dB of the whole", db(inside / all));
        assert!(inside > 0.8 * all, "{inside} of {all}");
    }

    #[test]
    fn the_chien_buzzes_louder_the_harder_it_is_pulled_and_no_louder_than_its_board() {
        let loud = |times: f32| f64::from(rms(&dog_under(times, 1.2).0));
        let levels = [1.1, 1.3, 1.6, 2.0, 3.0, 6.0, 60.0, 6.0e6].map(loud);
        println!("{levels:.4?}");
        assert_eq!(levels[0], 0.0, "the foot left the board under its hold");
        for pair in levels[1..].windows(2) {
            assert!(pair[1] >= 0.98 * pair[0], "{levels:?}");
        }
        assert!(levels[2] > 2.0 * levels[1]);
        // A crank a million times harder is not a louder buzz: the foot is thrown no further
        // than its string lets it go.
        assert!(levels[7] < 1.5 * levels[5], "{levels:?}");
    }

    #[test]
    fn the_chien_is_passive_whatever_drives_it() {
        let (internal, hz, hold) = (96_000.0_f32, 196.0_f32, 0.9_f32);
        let most = 0.5 * DOG_FASTEST * DOG_FASTEST + DOG_PULL * hold * DOG_HIGHEST;
        for size in [0.3_f32, 3.0, 1.0e3, 1.0e9] {
            let mut chien = Chien::default();
            chien.rest(internal);
            chien.fit(hz, internal, 0.1);
            let mut noise = Noise::default();
            noise.seed(7);
            let mut loudest = 0.0_f32;
            for n in 0..48_000 {
                // Half a second of anything at all, a wave that is not a number among it.
                let wave = match n % 4_801 {
                    4_800 => f32::NAN,
                    2_400 => f32::INFINITY,
                    _ => size * noise.next(),
                };
                let out = chien.step(wave, hold);
                assert!(out.is_finite());
                assert!(chien.speed.abs() <= DOG_FASTEST);
                assert!((0.0..=DOG_HIGHEST).contains(&chien.height));
                assert!(chien.energy(hold) <= most);
                loudest = loudest.max(out.abs());
            }
            // The string's own push, and a rap no harder than the board takes.
            assert!(loudest <= size + 1.0e3, "{size}: {loudest}");
            // Left alone in the air, the foot only loses what it has, lands, and is quiet.
            chien.mean = 0.0;
            chien.aloft = true;
            chien.height = 1.0;
            chien.speed = 10.0;
            let mut energy = chien.energy(hold);
            let mut last = 0.0_f32;
            for _ in 0..48_000 {
                last = chien.step(0.0, hold);
                let now = chien.energy(hold);
                assert!(now <= energy * (1.0 + 1.0e-5), "{now} after {energy}");
                energy = now;
            }
            assert!(!chien.aloft && energy == 0.0);
            assert!(last.abs() < 1.0e-6, "the board rang on: {last}");
        }
    }

    #[test]
    fn drones_wait_for_a_quarter_of_the_control_and_sound_root_and_fifth() {
        // The trompette an octave under the key and the mouche a fourth under that, against
        // the melody string, in decibels.
        let drones = |drone: f32| {
            let mut rig = folk(HURDY_GURDY, &[("vibrato", 0.0), ("drone", drone)]);
            let audio = rig.render(96_000, &[on(0, 67, 0.6)]);
            let steady = &audio[48_000..];
            let melody = goertzel(steady, RATE, hz_of(67));
            (
                db(goertzel(steady, RATE, hz_of(55)) / melody),
                db(goertzel(steady, RATE, hz_of(50)) / melody),
                cents_off(steady, hz_of(67)),
                f64::from(rms(steady)),
            )
        };
        let (none, halo, some, full) = (drones(0.0), drones(0.25), drones(0.6), drones(1.0));
        println!("0: {none:.2?}\n0.25: {halo:.2?}\n0.6: {some:.2?}\n1: {full:.2?}");
        // Up to a quarter the wheel sounds one string, and it is in tune.
        for quiet in [none, halo] {
            assert!(quiet.0 < -50.0 && quiet.1 < -50.0, "{quiet:?}");
            assert!(quiet.2.abs() < 2.0);
        }
        // Past it the root and the fifth under it come in, and go on coming.
        assert!(some.0 > -35.0 && some.1 > -35.0, "{some:?}");
        assert!(full.0 > some.0 + 3.0 && full.1 > some.1 + 3.0);
        assert!(full.0 > -20.0 && full.1 > -24.0, "{full:?}");
        assert!(full.3 > 1.5 * halo.3);
        assert!(
            full.2.abs() < 2.0,
            "the melody went out of tune: {}",
            full.2
        );
    }

    #[test]
    fn a_drone_stays_where_the_phrase_began() {
        let mut rig = folk(HURDY_GURDY, &[("vibrato", 0.0), ("drone", 1.0)]);
        // A slur up a tone: the keys move and the drones do not.
        let audio = rig.render(120_000, &[on(0, 67, 0.6), on(48_000, 69, 0.6)]);
        let after = &audio[84_000..];
        let melody = goertzel(after, RATE, hz_of(69));
        let (stayed, moved) = (
            goertzel(after, RATE, hz_of(55)),
            goertzel(after, RATE, hz_of(57)),
        );
        println!(
            "drone at G {:.1} dB, at A {:.1} dB",
            db(stayed / melody),
            db(moved / melody)
        );
        assert!(stayed > 8.0 * moved, "{stayed} at G against {moved} at A");
    }

    #[test]
    fn strings_nobody_bows_ring_on_after_the_one_that_was() {
        for (kind, name) in KINDS {
            // What is left a fifth of a second after the bow has gone and the string with it.
            let tail = |drone: f32| {
                let mut rig = folk(
                    kind,
                    &[("vibrato", 0.0), ("drone", drone), ("release", 0.03)],
                );
                // A d', which the open strings of all three answer.
                let audio = rig.render(72_000, &[on(0, 62, 0.8), off(48_000, 62)]);
                (
                    f64::from(rms(&audio[57_600..67_200])),
                    f64::from(rms(&audio[24_000..48_000])),
                )
            };
            let (none, little, more) = (tail(0.0), tail(0.12), tail(0.25));
            println!(
                "{name}: tails {:.1} {:.1} {:.1} dB under the note",
                db(none.0 / none.1),
                db(little.0 / little.1),
                db(more.0 / more.1)
            );
            assert!(none.0 < 1.0e-5, "{name}: {} rings with no strings", none.0);
            assert!(
                little.0 > 10.0 * none.0.max(1.0e-7),
                "{name}: nothing answered"
            );
            assert!(more.0 > 1.5 * little.0, "{name}");
            // A halo, not a second voice: well under the note it answers.
            assert!(more.0 < 0.1 * more.1, "{name}: {} under {}", more.0, more.1);
            assert!(
                more.1 < 1.25 * none.1,
                "{name}: the halo is louder than the string"
            );
        }
    }

    #[test]
    fn a_finger_slides_to_a_slurred_note_and_a_key_is_simply_there() {
        // The pitch a tenth of a second into a slur up a fifth, and half a second on.
        let slur = |kind: f32, glide: f32| {
            let mut rig = folk(kind, &[("vibrato", 0.0), ("glide", glide)]);
            let audio = rig.render(96_000, &[on(0, 60, 0.7), on(36_000, 67, 0.7)]);
            (
                pitch_between(&audio[40_800..43_200], 59.0, 68.0),
                pitch_between(&audio[62_400..67_200], 59.0, 68.0),
            )
        };
        for (kind, name) in [(ERHU, "erhu"), (MORIN_KHUUR, "morin khuur")] {
            let (slow, quick) = (slur(kind, 0.6), slur(kind, 0.0));
            println!("{name}: slow {slow:.2?}, quick {quick:.2?}");
            assert!(
                slow.0 > 60.3 && slow.0 < 65.5,
                "{name} is at {} mid-slide",
                slow.0
            );
            assert!(
                (slow.1 - 67.0).abs() < 0.3,
                "{name} never arrived: {}",
                slow.1
            );
            assert!((quick.0 - 67.0).abs() < 0.15, "{name}: {}", quick.0);
        }
        let keyed = slur(HURDY_GURDY, 0.6);
        println!("hurdy-gurdy: {keyed:.2?}");
        assert!((keyed.0 - 67.0).abs() < 0.1, "a tangent slid: {}", keyed.0);
        assert!((keyed.1 - 67.0).abs() < 0.05);
    }

    #[test]
    fn a_slide_takes_the_time_it_is_given() {
        // How far from the note a slur of an octave still is after its slide time, in cents.
        for glide in [0.1_f32, 0.3, 0.6] {
            let mut rig = folk(ERHU, &[("vibrato", 0.0), ("glide", glide)]);
            let audio = rig.render(96_000, &[on(0, 62, 0.7), on(24_000, 74, 0.7)]);
            let at = |seconds: f32| {
                let from = 24_000 + (seconds * 48_000.0) as usize;
                100.0 * (pitch_between(&audio[from - 480..from + 480], 61.0, 75.0) - 74.0)
            };
            let (half, there) = (at(0.5 * glide), at(glide + 0.06));
            println!("slide {glide}: {half:.0} cents half-way, {there:.0} cents at the end");
            assert!(half < -150.0, "slide {glide} was over early: {half}");
            assert!(there.abs() < 60.0, "slide {glide} was late: {there}");
        }
    }

    #[test]
    fn separate_notes_begin_afresh_and_only_overlapping_ones_slide() {
        for (kind, name) in KINDS {
            let play = |events: &[NoteEvent]| {
                let mut rig = folk(kind, &[("vibrato", 0.0), ("glide", 0.6)]);
                let audio = rig.render(72_000, events);
                (
                    pitch_between(&audio[40_800..45_600], 59.0, 68.0),
                    f64::from(rms(&audio[35_520..35_990])),
                    f64::from(rms(&audio[24_000..33_000])),
                )
            };
            // Legato is on by default; a note let go before the next is not a slur.
            let apart = play(&[on(0, 60, 0.8), off(33_600, 60), on(36_000, 67, 0.8)]);
            let joined = play(&[on(0, 60, 0.8), on(36_000, 67, 0.8), off(38_400, 60)]);
            println!("{name}: apart {apart:.3?} joined {joined:.3?}");
            assert!(
                (apart.0 - 67.0).abs() < 0.15,
                "{name} slid into a new note: {}",
                apart.0
            );
            // The bow came off the string between them.
            assert!(
                apart.1 < 0.5 * apart.2,
                "{name}: {} of {}",
                apart.1,
                apart.2
            );
            assert!(
                joined.1 > 0.7 * joined.2,
                "{name}: a slur let the string go"
            );
            if kind != HURDY_GURDY {
                assert!(joined.0 < 66.0, "{name} did not slide: {}", joined.0);
            }
        }
    }

    #[test]
    fn a_pressed_vibrato_goes_further_up_than_down() {
        // Rolled, a finger goes as far under the note as over; pressed, it only raises it.
        let swings = |pressed: f32| {
            (0..360)
                .map(|n| shake((n as f32).to_radians(), pressed))
                .fold((f32::MAX, f32::MIN, 0.0), |(low, high, sum), now| {
                    (low.min(now), high.max(now), sum + now / 360.0)
                })
        };
        let (low, high, mean) = swings(0.0);
        assert!((low + 1.0).abs() < 1.0e-3 && (high - 1.0).abs() < 1.0e-3 && mean.abs() < 1.0e-3);
        let (low, high, mean) = swings(MAKERS[0].pressed);
        assert!(
            (low + 1.0).abs() < 1.0e-3,
            "a pressed finger went flatter: {low}"
        );
        assert!(high > 1.5 && mean > 0.2, "{high} {mean}");
        assert!(MAKERS[0].pressed > MAKERS[1].pressed && MAKERS[2].pressed == 0.0);
        // And so it is heard: an erhu's shake leans sharp, a wheel's key hardly moves at all.
        let heard = |kind: f32| {
            let mut rig = folk(kind, &[("vibrato", 0.8)]);
            let audio = rig.render(168_000, &[on(0, 69, 0.7)]);
            let (low, high) = reach_of(&audio[72_000..], 720, 67.5, 70.5);
            (100.0 * (low - 69.0), 100.0 * (high - 69.0))
        };
        let (erhu, gurdy) = (heard(ERHU), heard(HURDY_GURDY));
        println!("erhu {erhu:.0?} cents, hurdy-gurdy {gurdy:.0?} cents");
        assert!(erhu.1 > 35.0, "{erhu:?}");
        assert!(
            erhu.1 > 1.25 * -erhu.0,
            "the erhu's shake is even: {erhu:?}"
        );
        assert!(gurdy.1 - gurdy.0 < 0.6 * (erhu.1 - erhu.0), "{gurdy:?}");
    }

    #[test]
    fn a_vibrato_blooms_once_the_note_has_settled() {
        let mut rig = folk(ERHU, &[("vibrato", 0.8)]);
        let audio = rig.render(96_000, &[on(0, 69, 0.7)]);
        let width = |samples: &[f32]| {
            let (low, high) = reach_of(samples, 720, 67.5, 70.5);
            100.0 * (high - low)
        };
        let (early, late) = (width(&audio[2_880..9_360]), width(&audio[48_000..]));
        println!("{early:.0} cents wide at first, {late:.0} after");
        assert!(early < 0.3 * late, "{early} against {late}");
        assert!(late > 50.0);
    }

    #[test]
    fn a_plucked_string_rings_and_dies_and_is_never_slurred() {
        for (kind, name) in KINDS {
            let mut rig = folk(kind, &[("technique", PIZZICATO)]);
            // Two keys held over one another, as a slur would be.
            let audio = rig.render(120_000, &[on(0, 62, 0.8), on(48_000, 66, 0.8)]);
            let levels = envelope(&audio[..48_000], 4_800);
            println!("{name}: {levels:.4?}");
            assert!(levels[0] > 1.0e-3, "{name} was not plucked");
            // Nothing puts back what the string loses: it only dies away.
            for pair in levels.windows(2) {
                assert!(pair[1] < pair[0], "{name}: {levels:?}");
            }
            assert!(levels[9] < 0.03 * levels[0], "{name} rang on: {levels:?}");
            // The second is plucked as well, and sounds where it was asked from the start.
            let second = &audio[48_000..];
            assert!(
                rms(&second[..4_800]) > 0.5 * levels[0],
                "{name}: the second note was not plucked"
            );
            let pitch = pitch_between(&second[480..5_280], 61.0, 67.0);
            assert!((pitch - 66.0).abs() < 0.2, "{name} slid to {pitch}");
            assert!(rms(&second[57_600..]) < 0.05 * levels[0]);
        }
    }

    #[test]
    fn a_tremolo_shakes_a_bow_and_jerks_a_crank() {
        // A bow goes back and forth eleven times a second or so, and the note with it.
        for (kind, name) in [(ERHU, "erhu"), (MORIN_KHUUR, "morin khuur")] {
            let swings = |technique: f32| {
                let mut rig = folk(kind, &[("vibrato", 0.0), ("technique", technique)]);
                let audio = rig.render(144_000, &[on(0, 64, 0.8)]);
                swing(&envelope(&audio[24_000..], 240), 200.0, 4.0, 16.0)
            };
            let (drawn, shaken) = (swings(BOWED), swings(TREMOLO));
            println!("{name}: drawn {drawn:.3?}, shaken {shaken:.3?}");
            assert!(
                (9.0..13.5).contains(&shaken.0),
                "{name} shakes at {} Hz",
                shaken.0
            );
            assert!(shaken.1 > 0.05 && shaken.1 > 3.0 * drawn.1, "{name}");
        }
        // A wheel cannot turn back: the wrist jerks it on twice a turn, and the dog barks.
        let barks = |technique: f32| {
            let mut rig = folk(HURDY_GURDY, &[("vibrato", 0.0), ("technique", technique)]);
            let audio = rig.render(144_000, &[on(0, 60, 0.6)]);
            let buzzes: Vec<f64> = (0..90)
                .map(|n| buzz_of(&audio[24_000 + n * 1_200..][..2_048]))
                .collect();
            let (low, high) = buzzes.iter().fold((f64::MAX, f64::MIN), |(low, high), b| {
                (low.min(*b), high.max(*b))
            });
            // How often the buzz comes: forty looks a second.
            let linear: Vec<f32> = buzzes
                .iter()
                .map(|b| 10.0_f64.powf(b / 20.0) as f32)
                .collect();
            (high - low, swing(&linear, 40.0, 2.0, 12.0).0)
        };
        let (turned, jerked) = (barks(BOWED), barks(TREMOLO));
        println!("wheel: turned {turned:.2?}, jerked {jerked:.2?}");
        assert!(turned.0 < 2.0, "a steady crank barked: {turned:?}");
        assert!(jerked.0 > 3.0, "the dog did not bark: {jerked:?}");
        let strokes = f64::from(COUPS_A_TURN * (WHEEL_HZ + WHEEL_FASTER * 0.55));
        assert!(
            (jerked.1 - strokes).abs() < 0.4,
            "{} strokes a second",
            jerked.1
        );
    }

    #[test]
    fn a_harder_stroke_is_louder_and_brighter_on_all_three() {
        for (kind, name) in KINDS {
            let play = |velocity: f32| {
                let mut rig = folk(kind, &[("vibrato", 0.0), ("buzz", 0.0)]);
                let audio = rig.render(72_000, &[on(0, 62, velocity)]);
                let steady = &audio[36_000..];
                (
                    f64::from(rms(steady)),
                    db(band(steady, RATE, 2_000.0, 12_000.0) / band(steady, RATE, 40.0, 2_000.0)),
                )
            };
            let (soft, hard) = (play(0.3), play(0.95));
            println!("{name}: soft {soft:.3?} hard {hard:.3?}");
            assert!(
                hard.0 > 1.8 * soft.0,
                "{name}: {} against {}",
                hard.0,
                soft.0
            );
            assert!(
                hard.1 > soft.1 + 1.0,
                "{name}: {} against {} dB",
                hard.1,
                soft.1
            );
        }
    }

    #[test]
    fn rosin_grit_roughens_a_bowed_string() {
        for (kind, name) in [(ERHU, "erhu"), (MORIN_KHUUR, "morin khuur")] {
            // What lies between the note's partials against the partials themselves.
            let rough = |grit: f32| {
                let mut rig = folk(kind, &[("vibrato", 0.0), ("buzz", grit)]);
                let audio = rig.render(72_000, &[on(0, 62, 0.6)]);
                let steady = &audio[48_000..];
                let hz = hz_of(62);
                let between: f64 = (1..=12)
                    .map(|n| {
                        let partial = f64::from(n) * hz;
                        band(steady, RATE, partial + 0.3 * hz, partial + 0.7 * hz).powi(2)
                    })
                    .sum();
                db(between.sqrt() / band(steady, RATE, 40.0, 12_000.0))
            };
            let (smooth, gritty) = (rough(0.0), rough(1.0));
            println!("{name}: {smooth:.1} dB smooth, {gritty:.1} dB gritty");
            assert!(gritty > smooth + 4.0, "{name}: {gritty} against {smooth}");
            assert!(gritty < -12.0, "{name} is more rosin than string: {gritty}");
        }
    }

    #[test]
    fn a_bundle_of_hair_returns_no_more_than_it_was_sent() {
        // The late strands and the early ones are shares of one wave: a plucked bundle only
        // dies away, at every setting of what damps it, and sooner than a steel string.
        let ring = |kind: f32, damping: f32| {
            let mut rig = folk(kind, &[("technique", PIZZICATO), ("damping", damping)]);
            let audio = rig.render(96_000, &[on(0, 48, 1.0)]);
            envelope(&audio, 4_800)
        };
        for damping in [0.0, 0.25, 1.0] {
            let levels = ring(MORIN_KHUUR, damping);
            for pair in levels.windows(2) {
                assert!(pair[1] <= pair[0], "damping {damping}: {levels:?}");
            }
        }
        // Counted in periods, hair loses more of itself than steel.
        assert!(MAKERS[1].ring < MAKERS[0].ring && MAKERS[1].nut < MAKERS[0].nut);
        assert!(MAKERS[1].strands > 0.0 && MAKERS[1].strands < 0.5);
        assert!(MAKERS[0].strands == 0.0 && MAKERS[2].strands == 0.0);
    }

    #[test]
    fn every_instrument_and_technique_is_the_same_at_any_block_size() {
        for (kind, name) in KINDS {
            for technique in [BOWED, PIZZICATO, TREMOLO] {
                let events = [
                    on(73, 62, 0.9),
                    wheel(700, 0.8),
                    on(1_301, 69, 0.5),
                    NoteEvent::PitchBend {
                        frame: 2_000,
                        semitones: -1.5,
                    },
                    off(3_333, 62),
                    wheel(4_000, 0.0),
                    on(5_000, 50, 1.0),
                    off(6_100, 69),
                    off(9_000, 50),
                ];
                let mut renders = Vec::new();
                for block in [32, 250, 1_024] {
                    let instrument = instrument(kind, &[("technique", technique), ("drone", 0.8)]);
                    let mut rig = Rig::new(Box::new(instrument), RATE, block, 2);
                    renders.push(rig.render_stereo(12_000, &events));
                }
                assert!(peak(&renders[0].0) > 0.0);
                assert!(
                    renders[0] == renders[1],
                    "{name} {technique}: 32 and 250 differ"
                );
                assert!(
                    renders[0] == renders[2],
                    "{name} {technique}: 32 and 1024 differ"
                );
            }
        }
    }

    #[test]
    fn nothing_allocates_on_any_instrument_or_technique() {
        for (kind, name) in KINDS {
            for technique in [BOWED, PIZZICATO, TREMOLO] {
                let mut instrument = instrument(kind, &[("technique", technique), ("drone", 1.0)]);
                instrument.prepare(&PrepareContext::new(RATE, 256, 2));
                let mut buffer = AudioBuffer::stereo(256, RATE);
                let ctx = ProcessContext::realtime(RATE, 256, 0, 120.0, true);
                let quality = instrument.descriptor_for_key("quality").unwrap().id;
                let chosen = instrument.descriptor_for_key("instrument").unwrap().id;
                let allocations = count_allocations(|| {
                    for pitch in 30..100_u8 {
                        instrument.set_param(quality, f32::from(pitch % 3));
                        if pitch % 16 == 0 {
                            // The instrument changed under held notes.
                            instrument.set_param(chosen, f32::from(pitch / 16 % 3));
                        }
                        instrument.process(
                            &[
                                wheel(0, f32::from(pitch % 5) / 4.0),
                                on(0, pitch, 0.9),
                                NoteEvent::PitchBend {
                                    frame: 90,
                                    semitones: 0.2,
                                },
                                off(200, pitch - 2),
                            ],
                            &mut buffer,
                            &ctx,
                        );
                    }
                    instrument.process(&[NoteEvent::AllSoundOff { frame: 50 }], &mut buffer, &ctx);
                    instrument.reset();
                });
                assert_eq!(allocations, 0, "{name} {technique} allocated");
            }
        }
    }

    #[test]
    fn every_key_and_bend_is_finite_at_every_rate() {
        for (kind, name) in KINDS {
            for (rate, step) in [
                (8_000.0, 5),
                (11_025.0, 11),
                (22_050.0, 11),
                (44_100.0, 7),
                (48_000.0, 1),
                (96_000.0, 13),
                (192_000.0, 25),
            ] {
                let settings = [("drone", 1.0), ("buzz", 1.0), ("vibrato", 0.8)];
                let mut rig = Rig::new(Box::new(instrument(kind, &settings)), rate, 256, 2);
                let frames = (0.06 * rate) as usize;
                for key in (0..=127_u8).step_by(step).chain([127]) {
                    let bend = if key % 2 == 0 { 24.0 } else { -24.0 };
                    let audio = rig.render(
                        frames,
                        &[
                            on(0, key, 1.0),
                            wheel(0, f32::from(key % 3) / 2.0),
                            NoteEvent::PitchBend {
                                frame: (frames / 3) as u32,
                                semitones: bend,
                            },
                            off((2 * frames / 3) as u32, key),
                        ],
                    );
                    assert!(
                        audio.iter().all(|sample| sample.is_finite()),
                        "{name} at {rate}: key {key} is not a number"
                    );
                    assert!(peak(&audio) < 8.0, "{name} at {rate}: key {key} ran away");
                    rig.render(
                        64,
                        &[NoteEvent::PitchBend {
                            frame: 0,
                            semitones: 0.0,
                        }],
                    );
                }
            }
        }
    }

    #[test]
    fn a_reset_instrument_plays_its_first_note_again() {
        for (kind, name) in KINDS {
            let mut rig = folk(kind, &[("drone", 0.7), ("buzz", 0.8)]);
            let events = [
                on(0, 60, 1.0),
                wheel(4_000, 1.0),
                on(9_600, 64, 0.6),
                off(14_000, 60),
            ];
            let first = rig.render_stereo(24_000, &events);
            rig.instrument.reset();
            let second = rig.render_stereo(24_000, &events);
            assert!(peak(&first.0) > 0.01);
            assert!(first == second, "{name} came back from a reset changed");
        }
    }

    #[test]
    fn the_instrument_is_chosen_when_a_note_begins() {
        // A note under way keeps the instrument it began on; the next one takes the new.
        let mut rig = folk(MORIN_KHUUR, &[("vibrato", 0.0)]);
        let held = rig.render(48_000, &[on(0, 55, 0.8)]);
        rig.set_param("instrument", ERHU);
        let same = rig.render(48_000, &[]);
        let top = |audio: &[f32]| {
            let steady = &audio[24_000..];
            db(band(steady, RATE, 900.0, 3_000.0) / band(steady, RATE, 40.0, 900.0))
        };
        println!(
            "{:.1} dB in the skin's band, then {:.1}",
            top(&held),
            top(&same)
        );
        assert!(
            (top(&held) - top(&same)).abs() < 3.5,
            "{} then {}",
            top(&held),
            top(&same)
        );
        rig.render(24_000, &[off(0, 55)]);
        let next = rig.render(48_000, &[on(0, 55, 0.8)]);
        assert!(
            top(&next) > top(&held) + 5.0,
            "{} then {}",
            top(&held),
            top(&next)
        );
    }

    #[test]
    fn the_controls_map_where_a_player_would_expect() {
        let with = |change: fn(&mut Settings)| {
            let mut settings = Settings::default();
            change(&mut settings);
            settings
        };
        // Bow pressure: the string's steadiest in the middle, the two ends at the ends.
        assert_eq!(with(|s| s.pressure = 0.0).weight(), 0.0);
        assert!((with(|s| s.pressure = 0.5).weight() - PRESSURE_REST).abs() < 1.0e-6);
        assert!((with(|s| s.pressure = 1.0).weight() - 1.0).abs() < 1.0e-6);
        // The chien: never at nothing, readier the further up, and at its default under the
        // pull of an ordinary crank but within a full flick's reach.
        assert!(with(|s| s.buzz = 0.0).dog_hold().is_infinite());
        let holds = [0.05, 0.3, 0.6, 1.0].map(|buzz| {
            Settings {
                buzz,
                ..Settings::default()
            }
            .dog_hold()
        });
        assert!(holds.windows(2).all(|pair| pair[1] < pair[0]), "{holds:?}");
        assert!(holds[1] > 1.1 && holds[1] < 1.0 + COUP, "{holds:?}");
        assert!(holds[1] < 1.0 + CRANKED);
        assert!(holds[3] < 1.0);
        // The drones: none up to a quarter, all of them at the top, and no step between.
        assert_eq!(with(|s| s.drone = 0.0).drones(), 0.0);
        assert_eq!(with(|s| s.drone = 0.18).drones(), 0.0);
        assert_eq!(with(|s| s.drone = DRONES_FROM).drones(), 0.0);
        assert!(with(|s| s.drone = 0.3).drones() < 0.05 * DRONE_LEVEL);
        assert!((with(|s| s.drone = 1.0).drones() - DRONE_LEVEL).abs() < 1.0e-6);
    }

    #[test]
    fn a_flick_of_the_wrist_arrives_and_passes() {
        assert_eq!(coup(0.0, 0.1), 0.0);
        assert!((coup(0.1, 0.1) - 1.0).abs() < 1.0e-6);
        assert!(coup(0.05, 0.1) > 0.4 && coup(0.05, 0.1) < 0.6);
        let after = [0.1, 0.2, 0.4, 0.8].map(|seconds| coup(seconds, 0.1));
        assert!(after.windows(2).all(|pair| pair[1] < pair[0]));
        assert!(after[3] < 0.01, "a flick lingered: {after:?}");
        // Under a wheel already turning it is there at once.
        assert!(coup(0.03, COUP_RISES.1) > coup(0.03, COUP_RISES.0));
    }

    #[test]
    fn a_note_is_stopped_on_the_highest_string_that_reaches_it() {
        for maker in &MAKERS {
            let [low, high] = maker.open;
            assert_eq!(maker.string_for(high), high);
            assert_eq!(maker.string_for(2.0 * high), high);
            assert_eq!(maker.string_for(0.9 * high), low);
            assert_eq!(maker.string_for(0.5 * low), low);
            if low != high {
                assert_eq!(maker.beside(low), high);
                assert_eq!(maker.beside(high), low);
            }
            // An open string is its whole length, and a stopped one is shorter.
            assert_eq!(stopped(high, high), 1.0);
            assert_eq!(stopped(high, 0.5 * high), 1.0);
            assert!((stopped(high, 4.0 * high) - 2.0).abs() < 1.0e-6);
        }
    }

    #[test]
    fn the_halo_is_tuned_to_what_answers_each_instrument() {
        // Unity where a partial of the bowed string falls on one of a free string, and far
        // less anywhere else.
        let answer = |strings: [f32; HALO_STRINGS], hz: f32| {
            let mut halo = Halo::default();
            halo.tune(strings, 1.5, 48_000.0);
            let mut loudest = 0.0_f32;
            for n in 0..96_000 {
                let heard = halo.ring((TAU * hz * n as f32 / 48_000.0).sin());
                if n > 72_000 {
                    loudest = loudest.max(heard.abs());
                }
            }
            loudest
        };
        let on_it = answer([220.0, 0.0], 220.0);
        assert!((on_it - 1.0).abs() < 0.1, "{on_it}");
        assert!((answer([220.0, 0.0], 440.0) - 0.5).abs() < 0.08);
        assert!(answer([220.0, 0.0], 311.0) < 0.02);
        // A string that is not there says nothing, and neither does one over the top.
        assert_eq!(answer([0.0, 0.0], 220.0), 0.0);
        assert_eq!(answer([30_000.0, 0.0], 220.0), 0.0);
        // Left alone it dies away.
        let mut halo = Halo::default();
        halo.tune([220.0, 330.0], 1.5, 48_000.0);
        halo.ring(1.0);
        let mut last = 0.0;
        for _ in 0..96_000 {
            last = halo.ring(0.0);
        }
        assert!(last.abs() < 1.0e-5, "{last}");
    }
}
