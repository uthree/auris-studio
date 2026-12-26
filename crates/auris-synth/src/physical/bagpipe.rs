//! Folk double reeds: a Highland bagpipe with its drones, a shanai and a duduk.
//!
//! The three share a reed of folded cane, a valve the breath holds nearly shut, and part ways at
//! everything around it.
//!
//! **The bagpipe** is not blown by its player's lungs but by an arm on a leather bag. The bag is a
//! reservoir: whatever the lungs do, the pressure at the reeds stays where the arm holds it, give
//! or take the little it gives as it squeezes and as the pipes draw. So the notes start at full
//! pressure at once, never stop for a breath and cannot be tongued apart, and a piper separates
//! them the only way left, by flicking an upper finger off its hole for a fiftieth of a second:
//! the *cut*. The same bag feeds three drones over the shoulder, a bass two octaves under the
//! chanter's tonic and two tenors an octave under it. The tenors are never quite in tune with each
//! other, and that slow beating is half of what a set of pipes sounds like.
//!
//! **The shanai** has a quadruple reed held in the lips with no pirouette to stop them, on a short
//! wide cone of hardwood with a flared bell of brass. The lips and half-covered holes carry the
//! pitch anywhere between two notes, and the bell throws the sound forward in three metallic
//! bands. Its drone, the *sur*, holds the tonic an octave below.
//!
//! **The duduk** puts a reed as wide as a thumb, soft and nearly flat, on a *cylinder* of apricot
//! wood. A cylinder closed at the reed sends its wave back upside down, so the note is the one
//! whose quarter wavelength fits, an octave under a cone of its length, and the odd harmonics are
//! nearly all there is. The wood takes the top off every trip and what is left stands in two broad
//! bands where a voice has its own.
//!
//! The two cones are each a long cylinder with a short second one beside it at the reed, standing
//! in for the apex that is missing, as in the other double reeds and the saxophones. The reed is
//! taken to follow the pressure at once; what it pulls the note by is heard by an ear on every
//! pipe, the drones' included, and taken out.

use std::borrow::Cow;
use std::f32::consts::{PI, TAU};

use auris_core::motion::{MOTION_SCOPE, MotionVoice};
use auris_core::{ParamDescriptor, ParamUnit, ParamValueCurve};
use auris_dsp::{Biquad, BiquadCoefficients, DcBlocker};

use super::body::seeded;
use super::keywork::{Fingers, Mechanism};
use super::reeds::admittance;
use super::sax::{STEADY, aperture, reed_flow, threshold};
use super::waveguide::{Decimator, Ear, Line, Noise, lowpass_delay, lowpass_gain, lowpass_pole};
use super::{Declick, Engine, Mute, Note, Performance, Quality, TICK, harmonics, hertz};
use crate::ParamBank;
use crate::lungs::{self, Lungs};

const P_PRESSURE: u32 = 0;
const P_REED: u32 = 1;
const P_NOISE: u32 = 2;
const P_DRONE: u32 = 3;
const P_BELL: u32 = 4;
const P_GLIDE: u32 = 5;
const P_ATTACK: u32 = 6;
const P_RELEASE: u32 = 7;
const P_VIBRATO: u32 = 8;
const P_LEGATO: u32 = 9;
const P_TECHNIQUE: u32 = 10;
const P_INSTRUMENT: u32 = 11;
const P_BREATHING: u32 = 12;
const P_LUNGS: u32 = 13;
const P_KEY_NOISE: u32 = 14;
const P_NOTES_ONLY: u32 = 15;

/// The instruments, in parameter-value order.
const INSTRUMENTS: &[Cow<'static, str>] = &[
    Cow::Borrowed("Bagpipe"),
    Cow::Borrowed("Shanai"),
    Cow::Borrowed("Duduk"),
];

/// The ways of playing, in parameter-value order.
const TECHNIQUES: &[Cow<'static, str>] = &[
    Cow::Borrowed("Normal"),
    Cow::Borrowed("Grace Cut"),
    Cow::Borrowed("Flutter"),
];

/// Which of the three an engine or a sounding note is.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum Kind {
    #[default]
    Bagpipe,
    Shanai,
    Duduk,
}

impl Kind {
    const ALL: [Self; 3] = [Self::Bagpipe, Self::Shanai, Self::Duduk];

    fn from_value(value: f32) -> Self {
        match value.round() as i32 {
            1 => Self::Shanai,
            2 => Self::Duduk,
            _ => Self::Bagpipe,
        }
    }

    const fn index(self) -> usize {
        match self {
            Self::Bagpipe => 0,
            Self::Shanai => 1,
            Self::Duduk => 2,
        }
    }

    const fn maker(self) -> &'static Maker {
        &MAKERS[self.index()]
    }
}

/// How the notes are set apart or shaken.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum Technique {
    #[default]
    Normal,
    /// An upper finger flicked off its hole at the head of every note.
    GraceCut,
    /// The breath rolled against the tongue or the back of the throat.
    Flutter,
}

impl Technique {
    fn from_value(value: f32) -> Self {
        match value.round() as i32 {
            1 => Self::GraceCut,
            2 => Self::Flutter,
            _ => Self::Normal,
        }
    }

    const fn index(self) -> usize {
        match self {
            Self::Normal => 0,
            Self::GraceCut => 1,
            Self::Flutter => 2,
        }
    }
}

/// One reed and the pipe it drives.
#[derive(Clone, Copy, Debug)]
struct Bore {
    /// The note at which a cone's missing apex is a whole period long, or `None` for a cylinder.
    apex_hz: Option<f32>,
    /// Where the open holes or the bell stop sending the sound back.
    lattice_hz: f32,
    /// Where the wall begins to take the top off every trip, or `None` where that is lost
    /// beside what the holes let out.
    wall_hz: Option<f32>,
    /// What a round trip keeps before either.
    keeps: f32,
    /// How wide the reed's gap is at rest, against the bore's impedance, at the middle of the
    /// Reed Stiffness control.
    embouchure: f32,
    /// How gradually the reed closes at the softest breath and at the hardest, in units of the
    /// pressure that would shut a flat one: a stiff narrow blade slaps, a soft wide one folds.
    lay: (f32, f32),
    /// Where the top of what is radiated falls away at the softest breath and at the hardest.
    air_hz: (f32, f32),
}

/// A resonance of the wood or the bell on its way out: where, how sharp, and how many decibels
/// with the Bell & Wood control at its middle and at its top.
#[derive(Clone, Copy, Debug)]
struct Formant {
    hz: f32,
    q: f32,
    middle: f32,
    full: f32,
}

/// One pipe that holds the tonic.
#[derive(Clone, Copy, Debug)]
struct DronePipe {
    /// Semitones under the first note of the phrase, and the cents it stands off that.
    under: f32,
    cents: f32,
    /// Which side of the instrument it stands.
    pan: f32,
    level: f32,
    bore: Bore,
}

/// What sets one of the three instruments apart from the others.
#[derive(Debug)]
struct Maker {
    bore: Bore,
    formants: [Formant; 3],
    drones: &'static [DronePipe],
    /// Where on the drone control the drones come in.
    drones_from: f32,
    /// The middle of the instrument's range, where its level is measured from.
    register_hz: f32,
    /// How far under the loudest a note at no velocity is blown: a bag has one pressure, and a
    /// piper leans on it only so much.
    touch: f32,
    /// How much of the Attack, Slide Time and Vibrato controls this instrument answers.
    attack: f32,
    slides: f32,
    sways: f32,
    /// How rough the breath is through this reed.
    rough: f32,
    /// How far the cut's finger is above the higher of the two notes it parts, in semitones.
    cut: f32,
    /// Litres a second that a unit of flow through the reed is.
    litres: f32,
    /// Gains that bring each technique to the others' loudness.
    levels: [f32; 3],
}

const TENOR: Bore = Bore {
    apex_hz: None,
    lattice_hz: 1_300.0,
    wall_hz: None,
    keeps: 0.965,
    embouchure: 0.42,
    lay: (0.35, 0.12),
    air_hz: (1_100.0, 1_900.0),
};

const BASS: Bore = Bore {
    apex_hz: None,
    lattice_hz: 800.0,
    wall_hz: None,
    keeps: 0.96,
    embouchure: 0.42,
    lay: (0.35, 0.12),
    air_hz: (900.0, 1_500.0),
};

/// How far either tenor stands from true, in cents.
const TENORS_APART: f32 = 1.8;

const HIGHLAND_DRONES: &[DronePipe] = &[
    DronePipe {
        under: 24.0,
        cents: 0.0,
        pan: 0.0,
        level: 1.0,
        bore: BASS,
    },
    DronePipe {
        under: 12.0,
        cents: -TENORS_APART,
        pan: -0.35,
        level: 0.62,
        bore: TENOR,
    },
    DronePipe {
        under: 12.0,
        cents: TENORS_APART,
        pan: 0.35,
        level: 0.62,
        bore: TENOR,
    },
];

const SUR: &[DronePipe] = &[DronePipe {
    under: 12.0,
    cents: 0.0,
    pan: 0.0,
    level: 0.35,
    bore: Bore {
        apex_hz: Some(1_300.0),
        lattice_hz: 2_200.0,
        wall_hz: None,
        keeps: 0.985,
        embouchure: 0.5,
        lay: (0.6, 0.3),
        air_hz: (700.0, 1_100.0),
    },
}];

static MAKERS: [Maker; 3] = [
    // A Highland chanter: a narrow cone, thick-walled, under a small hard reed blown hard.
    Maker {
        bore: Bore {
            apex_hz: Some(2_100.0),
            lattice_hz: 4_600.0,
            wall_hz: None,
            keeps: 0.99,
            embouchure: 0.5,
            lay: (0.12, 0.03),
            air_hz: (3_200.0, 5_200.0),
        },
        formants: [
            Formant {
                hz: 1_050.0,
                q: 1.1,
                middle: 3.0,
                full: 7.0,
            },
            Formant {
                hz: 2_300.0,
                q: 1.5,
                middle: 2.0,
                full: 8.0,
            },
            Formant {
                hz: 3_700.0,
                q: 1.8,
                middle: -1.0,
                full: 5.0,
            },
        ],
        drones: HIGHLAND_DRONES,
        drones_from: 0.0,
        register_hz: 466.0,
        touch: 0.45,
        attack: 0.35,
        slides: 0.12,
        sways: 0.35,
        rough: 0.45,
        cut: 5.0,
        litres: 1.8,
        levels: [1.0, 1.02, 1.50],
    },
    // A shanai: a short steep cone and a flared bell of brass.
    Maker {
        bore: Bore {
            apex_hz: Some(2_500.0),
            lattice_hz: 4_200.0,
            wall_hz: None,
            keeps: 0.99,
            embouchure: 0.54,
            lay: (0.55, 0.06),
            air_hz: (2_400.0, 5_600.0),
        },
        formants: [
            Formant {
                hz: 1_380.0,
                q: 2.4,
                middle: 7.0,
                full: 12.0,
            },
            Formant {
                hz: 2_850.0,
                q: 3.0,
                middle: 7.0,
                full: 12.0,
            },
            Formant {
                hz: 4_600.0,
                q: 3.4,
                middle: 4.0,
                full: 9.0,
            },
        ],
        drones: SUR,
        drones_from: 0.25,
        register_hz: 466.0,
        touch: 0.15,
        attack: 1.0,
        slides: 1.0,
        sways: 1.0,
        rough: 1.0,
        cut: 2.0,
        litres: 1.7,
        levels: [0.800, 0.840, 1.150],
    },
    // A duduk: a cylinder of apricot wood under a reed as wide as a thumb.
    Maker {
        bore: Bore {
            apex_hz: None,
            lattice_hz: 2_450.0,
            wall_hz: Some(4_500.0),
            keeps: 0.966,
            embouchure: 0.46,
            lay: (0.76, 0.31),
            air_hz: (840.0, 1_660.0),
        },
        formants: [
            Formant {
                hz: 620.0,
                q: 1.6,
                middle: 2.5,
                full: 5.5,
            },
            Formant {
                hz: 1_360.0,
                q: 2.2,
                middle: 3.6,
                full: 7.0,
            },
            Formant {
                hz: 2_900.0,
                q: 1.45,
                middle: -10.0,
                full: -6.5,
            },
        ],
        drones: &[],
        drones_from: 1.0,
        register_hz: 330.0,
        touch: 0.15,
        attack: 1.0,
        slides: 0.8,
        sways: 0.9,
        rough: 1.7,
        cut: 2.0,
        litres: 2.4,
        levels: [4.48, 4.48, 8.03],
    },
];

/// The most drones any of them has.
const DRONES: usize = 3;

/// What the open end of the missing apex sends back of a trip along it.
const APEX_KEEPS: f32 = 0.998;
/// The least and the most of a period the missing apex takes.
const APEX_LEAST: f32 = 0.12;
const APEX_MOST: f32 = 0.3;
/// How much of a period's measured error an ear takes out at once as a note begins and once it
/// has settled, and the most it moves the note by, in cents.
const TRIM_QUICK: f32 = 0.35;
const TRIM_STEADY: f32 = 0.08;
const TRIM_SETTLES: f32 = 0.25;
const TRIM_LIMIT: f32 = 150.0;
/// How wide the ear's resonator is, as a share of the note.
const EAR_WIDTH: f32 = 0.12;
/// How far a sliding note may be from where it is going, in semitones, for the ear to be let
/// loose on it: an ear a few periods behind a slide would trim by the slide.
const EAR_WAITS: f32 = 0.3;

/// How far over the pressure a note needs to sound a breath blows: at none, what a full one adds,
/// and the power of the breath it goes as.
const OVER_LEAST: f32 = 0.05;
const OVER: f32 = 0.10;
const OVER_LAW: f32 = 1.5;
/// The least a player blows over the threshold as a note starts, and the seconds that eases over.
const KICK: f32 = 0.10;
const KICK_SECONDS: f32 = 0.08;
/// How far open the lips leave the reed at the softest breath, and the power of the breath it
/// opens as.
const PINCH: f32 = 0.10;
const OPENS: f32 = 1.25;
/// How much of the pressure a note first sounds at is already behind the reed as it is let go.
const POISED: f32 = 0.94;
/// How much of the settled wave a note's start rings the bore with, and in how many harmonics.
const SEED: f32 = 0.6;
const SEED_HARMONICS: usize = 6;
/// How much sooner than the breath reaches its height the reed is heard at its own.
const ONSET: f32 = 0.35;

/// Where the breath's roughness falls away, in hertz, and how rough it is with the Breath Noise
/// control all the way up.
const ROUGH_HZ: f32 = 2_200.0;
const ROUGH: f32 = 1.3;
/// The breath noise control's default, against which a breath drawn in is heard.
const DEFAULT_NOISE: f32 = 0.14;
const INHALE_LEVEL: f32 = 0.012;
/// A fingertip flat on an open hole: there are no keys here, and what is heard is skin on wood.
const FINGERTIP: Mechanism = Mechanism {
    hz: 1_250.0,
    ring: 0.008,
    tick: 0.8,
};
const FINGER_LEVEL: f32 = 0.03;
const FINGER_NOISE: f32 = 0.20;
/// How much of the air the hardest breath takes the softest does.
const EASIEST: f32 = 0.35;

/// The shortest and the longest a cut finger is off its hole, in seconds.
const CUT_SHORTEST: f32 = 0.018;
const CUT_LONGEST: f32 = 0.028;
/// How much louder the opened hole speaks as the finger leaves it and as it lands again, and the
/// seconds that takes to pass.
const SNAP: f32 = 0.45;
const SNAP_SECONDS: f32 = 0.006;
const SNAP_RISE: f32 = 0.0006;

/// How much of what the breath has over the note's threshold a roll of the tongue takes, how much
/// of the loudness, and how much of the threshold itself.
const FLUTTER: f32 = 0.85;
const FLUTTER_GAIN: f32 = 0.55;
const FLUTTER_UNDER: f32 = 0.03;

/// How much the arm's squeeze wavers, and how quickly; how much of the bag's pressure a pipe
/// drawing more than usual lets down; and how soon the arm makes that good.
const SQUEEZE: f32 = 0.012;
const SQUEEZE_SECONDS: f32 = 0.45;
const GIVES: f32 = 0.06;
const ARM_SECONDS: f32 = 0.25;

/// Seconds with every key up after which the next note begins a phrase, and a drone may move to
/// it. The gap a player leaves between two detached notes is not the end of one: a bag does not
/// empty in it, and drones that jumped at every note would be no drones.
const PHRASE_GAP: f32 = 0.25;
/// How soon a sounding drone moves to a new phrase's tonic, in seconds.
const RETUNES: f32 = 0.03;
/// How much slower than the chanter the drones die away once the bag is let down.
const BAG_EMPTIES: f32 = 0.6;
/// How loud the drones are at the top of the control, against the chanter.
const DRONE_LEVEL: f32 = 1.7;
/// The lowest a drone is let sound; one asked for lower stands an octave or more up.
const DRONE_LOWEST_HZ: f32 = 27.0;

/// Lowest note the bores are long enough for.
const LOWEST_HZ: f32 = 20.0;
/// Scale of bore pressure in the picture a frontend draws.
const DISPLAY: f32 = 0.03;
/// Scale of what the instruments radiate.
const DRIVE: f32 = 2.2;

pub(super) fn descriptors() -> Vec<ParamDescriptor> {
    vec![
        ParamDescriptor::percent(P_PRESSURE, "pressure", "Breath Pressure", 0.62)
            .with_description("How hard the reed is blown, by the lungs or by the arm on the bag."),
        ParamDescriptor::percent(P_REED, "reed_stiffness", "Reed Stiffness", 0.50),
        ParamDescriptor::percent(P_NOISE, "breath_noise", "Breath Noise", DEFAULT_NOISE),
        ParamDescriptor::percent(P_DRONE, "drone", "Bag & Shruti Drones", 0.55).with_description(
            "Bagpipe: a bass and two tenor drones on the first note of the phrase. Shanai: above \
             a quarter, a soft tonic drone an octave below. The Duduk has none.",
        ),
        ParamDescriptor::percent(P_BELL, "bell_tone", "Bell & Wood", 0.55).with_description(
            "How strongly the chanter, the shanai's brass bell or the duduk's apricot wood \
             colours the sound.",
        ),
        ParamDescriptor::new(P_GLIDE, "glide", "Slide Time", 0.0, 0.5, 0.04)
            .with_unit(ParamUnit::Seconds)
            .with_curve(ParamValueCurve::Power(2.0))
            .with_description(
                "How long the lips and fingers take to slide to a slurred note. A bagpipe's \
                 fingers leave their holes much faster.",
            ),
        ParamDescriptor::new(P_ATTACK, "attack", "Attack", 0.005, 0.4, 0.030)
            .with_unit(ParamUnit::Seconds)
            .with_curve(ParamValueCurve::Logarithmic),
        ParamDescriptor::new(P_RELEASE, "release", "Release", 0.01, 0.6, 0.09)
            .with_unit(ParamUnit::Seconds)
            .with_curve(ParamValueCurve::Logarithmic),
        ParamDescriptor::new(P_VIBRATO, "vibrato", "Vibrato", 0.0, 0.6, 0.12)
            .with_unit(ParamUnit::Semitones)
            .with_description(
                "How far a held note sways. A piper's comes from a finger shaken over a hole, \
                 and goes a third as far.",
            ),
        ParamDescriptor::toggle(P_LEGATO, "legato", "Legato", true),
        ParamDescriptor::new(P_TECHNIQUE, "technique", "Technique", 0.0, 2.0, 0.0)
            .with_choices(TECHNIQUES)
            .with_description(
                "Grace Cut flicks an upper finger at the head of every note; a bagpipe does so \
                 between slurred notes unless Notes Only is on. Flutter rolls the breath.",
            ),
        ParamDescriptor::new(P_INSTRUMENT, "instrument", "Instrument", 0.0, 2.0, 0.0)
            .with_choices(INSTRUMENTS),
        lungs::breathing(P_BREATHING, false),
        lungs::capacity(P_LUNGS),
        ParamDescriptor::percent(P_KEY_NOISE, "key_noise", "Finger Noise", FINGER_NOISE),
        ParamDescriptor::toggle(P_NOTES_ONLY, "notes_only", "Notes Only", false)
            .with_description("Play only the written notes, without drones or grace cuts."),
    ]
}

#[derive(Clone, Copy, Debug, Default)]
struct Settings {
    pressure: f32,
    reed: f32,
    noise: f32,
    drone: f32,
    notes_only: bool,
    glide: f32,
    attack: f32,
    release: f32,
    /// Semitones the note sways either way.
    vibrato: f32,
    technique: Technique,
    kind: Kind,
    /// Litres a chest holds that a player can use, when they have to breathe.
    lungs: Option<f32>,
    finger_noise: f32,
    /// The bell and the wood of each instrument, as they colour what leaves the bore.
    formants: [[BiquadCoefficients; 3]; 3],
}

impl Settings {
    /// How loud the drones of `kind` stand against its chanter.
    fn drones(&self, kind: Kind) -> f32 {
        let maker = kind.maker();
        if maker.drones.is_empty() {
            return 0.0;
        }
        let over = (self.drone - maker.drones_from) / (1.0 - maker.drones_from);
        DRONE_LEVEL * over.clamp(0.0, 1.0)
    }
}

/// How hard a pipe is asked to sound, and at what note, for one control tick.
#[derive(Clone, Copy, Debug)]
struct Ask {
    hz: f32,
    /// The breath, one being a firm *forte*.
    breath: f32,
    /// Whether there is any breath at all, from none to enough.
    speaking: f32,
    /// The share of the pressure over the threshold that is kept up, and what the bag is at
    /// against what its player means it to be.
    support: f32,
    bag: f32,
    /// How much of the breath a rolled tongue lets past.
    roll: f32,
    blowing: bool,
    reed: f32,
    noise: f32,
    /// Time constants of the pressure rising and falling.
    rise: f32,
    fall: f32,
    /// Seconds since the note began.
    seconds: f32,
    /// Whether the note is standing still enough to be tuned by ear.
    listening: bool,
}

/// What a pipe needs for one control tick.
#[derive(Clone, Copy, Debug, Default)]
struct Wind {
    /// Whether the reed also drives the missing apex of a cone.
    conical: bool,
    /// Pressure behind the reed the player is heading for, as a fraction of what shuts it.
    mouth: f32,
    ramp: f32,
    /// How wide the reed's gap is at rest: half of it for a cone, whose two tubes share the air.
    embouchure: f32,
    lay: f32,
    noise: f32,
    /// Pole of the low-pass the breath's roughness is drawn through, and of the one that takes
    /// its slow part back out.
    rough: f32,
    slow: f32,
    /// What a trip keeps, and the poles of the holes' two stages and of the wall's one.
    keeps: f32,
    pole: f32,
    wall: f32,
    /// Pole of the low-pass on what is radiated.
    air: f32,
    /// The pressure the note first sounds at.
    threshold: f32,
}

/// One reed on one pipe: a chanter or a drone.
#[derive(Clone, Debug, Default)]
struct Pipe {
    /// The wave on its way down the bore and back.
    bore: Line,
    /// The wave on its way along a cone's missing apex.
    apex: Line,
    delay: f32,
    delay_step: f32,
    apex_delay: f32,
    apex_step: f32,
    ear: Ear,
    /// Cents the pipe is played under the note to stay on it, and the note it was last aimed at.
    trim: f32,
    aim: f32,
    /// Two stages of the holes' reflection and one of the wall's, as the reed meets the wave.
    low: [f32; 2],
    soaked: f32,
    /// The two stages where the wave meets the holes, half a trip sooner.
    out: [f32; 2],
    air: [f32; 2],
    /// Signed square root of the pressure across the reed at the last sample.
    across: f32,
    mouth: f32,
    hiss: f32,
    /// The slow part of it, which the player steadies.
    sway: f32,
    noise: Noise,
    wind: Wind,
    /// Flow through the reed summed over the internal samples since it was last taken.
    blown: f32,
}

impl Pipe {
    /// Allocates room for every note at `internal` samples a second.
    fn prepare(&mut self, internal: f32) {
        let longest = internal / LOWEST_HZ;
        self.bore.prepare(longest.ceil() as usize);
        self.apex.prepare((longest * APEX_MOST).ceil() as usize);
    }

    fn clear(&mut self) {
        self.bore.clear();
        self.apex.clear();
        self.delay = 0.0;
        self.delay_step = 0.0;
        self.apex_delay = 0.0;
        self.apex_step = 0.0;
        self.ear.clear();
        self.trim = 0.0;
        self.low = [0.0; 2];
        self.soaked = 0.0;
        self.out = [0.0; 2];
        self.air = [0.0; 2];
        self.across = 0.0;
        self.mouth = 0.0;
        self.hiss = 0.0;
        self.sway = 0.0;
        self.blown = 0.0;
    }

    /// Sets the pipe for what is `ask`ed of it. `steps` internal samples lead to the next control
    /// tick; `None` starts a note, whose length is set at once.
    fn conduct(&mut self, bore: &Bore, ask: &Ask, internal: f32, steps: Option<f32>) {
        let hz = ask.hz.clamp(LOWEST_HZ, internal * 0.1);
        let hard = (ask.breath / 1.2).clamp(0.0, 1.0);
        let turn = TAU * hz / internal;
        // No lower than the note's third harmonic, or the top of the range would not speak.
        let pole = lowpass_pole(bore.lattice_hz.max(2.6 * hz), internal);
        let wall = bore
            .wall_hz
            .map_or(0.0, |wall| lowpass_pole(wall.max(4.0 * hz), internal));
        let returned = bore.keeps * lowpass_gain(pole, turn).powi(2) * lowpass_gain(wall, turn);
        let period = internal / hz;
        let conical = bore.apex_hz.is_some();
        let apex = bore.apex_hz.map_or(0.0, |apex| {
            (internal / apex).clamp(APEX_LEAST * period, APEX_MOST * period)
        });
        // What the pipe loses of the note, which the reed has to give back: of a cone, what is
        // left of its two tubes' admittances where their reactances cancel.
        let needed = if conical {
            let (sine, cosine) = (turn * apex).sin_cos();
            let (long, _) = admittance((-returned * cosine, -returned * sine));
            let (short, _) = admittance((-APEX_KEEPS * cosine, APEX_KEEPS * sine));
            long + short
        } else {
            (1.0 - returned) / (1.0 + returned)
        };
        // A stiff reed stands closer to its other blade and lets less through.
        let embouchure = bore.embouchure * (1.0 + 0.6 * (0.5 - ask.reed));
        let lay = bore.lay.0 + (bore.lay.1 - bore.lay.0) * hard;
        let threshold = threshold(embouchure, lay, needed);
        let over = OVER_LEAST + OVER * ask.breath.min(1.4).powf(OVER_LAW);
        // A note is started with a little more breath than a soft one is held with, and never so
        // much more that it starts with an accent.
        let kick = KICK.min(2.0 * over + 0.02);
        let over = over + (kick - over).max(0.0) * (-ask.seconds / KICK_SECONDS).exp();
        let least = threshold + 0.4 * OVER_LEAST;
        let under = FLUTTER_UNDER * threshold * (1.0 - ask.roll);
        let held = least + (threshold + over * ask.roll - least).max(0.0) * ask.support - under;
        let rough = lowpass_pole(ROUGH_HZ, internal);
        // Drawn through a low-pass, white noise keeps only the part of its power under the
        // corner; the gain gives that back, whatever the rate.
        let rough_kept = ((1.0 - rough) / (1.0 + rough)).sqrt();
        let air_hz = bore.air_hz.0 + (bore.air_hz.1 - bore.air_hz.0) * hard;
        let time = if ask.blowing { ask.rise } else { ask.fall };
        self.wind = Wind {
            conical,
            mouth: if ask.blowing {
                held * ask.bag * ask.speaking
            } else {
                0.0
            },
            ramp: 1.0 - (-1.0 / (time.max(0.001) * internal)).exp(),
            embouchure: if conical {
                0.5 * embouchure
            } else {
                embouchure
            },
            lay,
            noise: ask.noise * ROUGH * (1.4 - 0.4 * hard) / rough_kept,
            rough,
            slow: lowpass_pole(STEADY * hz, internal),
            keeps: bore.keeps,
            pole,
            wall,
            air: lowpass_pole(air_hz.max(1.5 * hz), internal),
            threshold,
        };
        // The reed pulls the note by more than a player would leave; they hear by how much.
        if ask.listening {
            let settled = (ask.seconds / TRIM_SETTLES).min(1.0);
            let gain = TRIM_QUICK + (TRIM_STEADY - TRIM_QUICK) * settled;
            self.ear
                .correct(&mut self.trim, self.aim, gain, TRIM_LIMIT, internal);
        }
        self.aim = hz;
        self.ear.tune(hz, EAR_WIDTH, internal);
        let played = hz * (-self.trim / 1200.0).exp2();
        // A cone sounds the note whose whole period is a trip down the bore and back and one
        // along the missing apex; a cylinder, the one whose *half* period is a trip.
        let trips = if conical { 1.0 } else { 0.5 };
        let apex = apex * hz / played.max(1.0);
        let filters = 2.0 * lowpass_delay(pole, turn) + lowpass_delay(wall, turn);
        let wanted =
            (trips * internal / played - apex - filters).clamp(3.0, self.bore.reach().max(3.0));
        let apex = apex.clamp(2.0, self.apex.reach().max(2.0));
        match steps {
            Some(steps) if self.delay > 0.0 => {
                self.delay_step = (wanted - self.delay) / steps;
                self.apex_step = (apex - self.apex_delay) / steps;
            }
            _ => {
                self.delay = wanted;
                self.delay_step = 0.0;
                self.apex_delay = apex;
                self.apex_step = 0.0;
            }
        }
    }

    /// Lets the reed go with the pressure `poised` behind it, ringing the bore with `strength` of
    /// the wave the note will settle to.
    ///
    /// A reed left to find its own way squeals on whichever harmonic answers first, and a long
    /// pipe takes most of a second to answer at all. Where the pressure at a cone's reed is high
    /// for the long trip and low for the short one, the wave in its bore is a ramp that jumps back
    /// once a period; in a cylinder, a square one that turns over twice. The first few harmonics
    /// of either are enough to start from.
    fn ring(&mut self, poised: f32, strength: f32) {
        self.mouth = poised;
        let conical = self.wind.conical;
        let (period, height) = if conical {
            let period = (self.delay + self.apex_delay).max(4.0);
            let share = (self.apex_delay / period).max(0.05);
            (period, strength * self.wind.mouth / (PI * share))
        } else {
            let period = (2.0 * self.delay).max(4.0);
            (period, strength * self.wind.mouth * 2.0 / PI)
        };
        let samples = (period.ceil() as usize + 4).min(self.bore.reach() as usize);
        let (turn_sine, turn_cosine) = (TAU / period).sin_cos();
        let (mut sine, mut cosine) = (0.0_f32, 1.0_f32);
        for _ in 0..samples {
            // The sines of the harmonics, each from the two below it.
            let (mut below, mut this, mut wave) = (0.0_f32, sine, 0.0_f32);
            for n in 1..=SEED_HARMONICS {
                if conical || n % 2 == 1 {
                    let taper = 1.0 - n as f32 / (SEED_HARMONICS + 1) as f32;
                    wave += taper * this / n as f32;
                }
                (below, this) = (this, 2.0 * cosine * this - below);
            }
            self.bore.write(height * wave);
            (sine, cosine) = (
                sine * turn_cosine + cosine * turn_sine,
                cosine * turn_cosine - sine * turn_sine,
            );
        }
    }

    /// One internal sample. Returns what leaves the pipe.
    #[inline]
    fn step(&mut self) -> f32 {
        let wind = self.wind;
        self.delay += self.delay_step;
        let back = self.bore.read(self.delay);
        // The same wave half a trip sooner, as it reaches the open end.
        let arriving = self.bore.read(self.delay * 0.5);
        let [first, second] = &mut self.low;
        *first += (1.0 - wind.pole) * (back - *first);
        *second += (1.0 - wind.pole) * (*first - *second);
        self.soaked += (1.0 - wind.wall) * (*second - self.soaked);
        // The open end sends the low part of the wave back upside down.
        let returning = -wind.keeps * self.soaked;
        self.mouth += (wind.mouth - self.mouth) * wind.ramp;
        // Air through a narrow slit is turbulent: the breath in the tone.
        self.hiss += (1.0 - wind.rough) * (self.noise.next() - self.hiss);
        self.sway += (1.0 - wind.slow) * (self.hiss - self.sway);
        let gap = wind.embouchure * (1.0 + wind.noise * (self.hiss - self.sway)).max(0.0);
        if wind.conical {
            // The bore and the missing apex meet at the reed, and the air it lets in divides
            // between them: the pressure there is what both send back and half the flow.
            self.apex_delay += self.apex_step;
            let apex = -APEX_KEEPS * self.apex.read(self.apex_delay);
            let unloaded = self.mouth - returning - apex;
            let (half, across) = reed_flow(gap, wind.lay, unloaded, self.across);
            self.across = across;
            self.blown += 2.0 * half;
            self.bore.write(apex + half);
            self.apex.write(returning + half);
            self.ear.hear(returning + apex + half);
        } else {
            let unloaded = self.mouth - 2.0 * returning;
            let (flow, across) = reed_flow(gap, wind.lay, unloaded, self.across);
            self.across = across;
            self.blown += flow;
            self.bore.write(returning + flow);
            self.ear.hear(2.0 * returning + flow);
        }
        // What the open end does not send back it lets out.
        let [first, second] = &mut self.out;
        *first += (1.0 - wind.pole) * (arriving - *first);
        *second += (1.0 - wind.pole) * (*first - *second);
        let mut radiated = arriving - *second;
        for stage in &mut self.air {
            *stage += (1.0 - wind.air) * (radiated - *stage);
            radiated = *stage;
        }
        radiated
    }

    /// How far open the reed stands, of its gap at rest.
    fn open(&self) -> f32 {
        aperture(self.wind.lay, self.across * self.across.abs()).0
    }
}

/// How far open a reed blown at `breath` is let stand, and so how loud everything in its bore is.
fn opening(breath: f32) -> f32 {
    PINCH + (1.0 - PINCH) * breath.clamp(0.0, 1.4).powf(OPENS)
}

/// The leather bag under a piper's arm, which every reed of the instrument is fed from.
#[derive(Clone, Copy, Debug)]
struct Bag {
    /// The pressure in it, against what the player means it to be.
    pressure: f32,
    /// The arm's squeeze wavering, smoothed twice so that it leans rather than jerks.
    squeeze: [f32; 2],
    /// What the pipes have been drawing, as the arm is used to it.
    usual: f32,
    arm: Noise,
}

impl Default for Bag {
    fn default() -> Self {
        let mut arm = Noise::default();
        arm.seed(0x6261_6773);
        Self {
            pressure: 1.0,
            squeeze: [0.0; 2],
            usual: 0.0,
            arm,
        }
    }
}

impl Bag {
    /// A control tick of `seconds` through which the pipes drew `flow`.
    fn tick(&mut self, flow: f32, seconds: f32) {
        let follow = 1.0 - (-seconds / SQUEEZE_SECONDS).exp();
        // Smoothed, white noise loses all but the root of `follow` of itself at each stage.
        let push = self.arm.next() / follow.sqrt().max(1.0e-3);
        self.squeeze[0] += (push - self.squeeze[0]) * follow;
        self.squeeze[1] += (self.squeeze[0] - self.squeeze[1]) * follow;
        self.usual += (flow - self.usual) * (1.0 - (-seconds / ARM_SECONDS).exp());
        let sag = GIVES * (flow - self.usual);
        self.pressure = (1.0 + SQUEEZE * self.squeeze[1] - sag).clamp(0.94, 1.06);
    }
}

#[derive(Clone, Debug)]
struct Voice {
    kind: Kind,
    pipe: Pipe,
    /// How far open the reed has been, for the picture.
    trace: Line,
    oversampling: usize,
    decimator: Decimator,
    blocker: DcBlocker,
    radiation: [Biquad; 3],
    gain: f32,
    gain_goal: f32,
    /// How far the reed has come away from the lips, and how fast it does, a host sample.
    onset: f32,
    onset_step: f32,
    /// What was sounding here when the voice was taken for this note.
    declick: Declick,
    last: f32,
    key: f32,
    /// The key a slurred line is sounding, which portamento slides toward a new one.
    slid: f32,
    pitch: f32,
    /// Seconds a cut finger is still off its hole, and where the pipe sounds meanwhile.
    cut: f32,
    cut_pitch: f32,
    /// The hole speaking as a finger leaves it or lands: what is left of it, and as it is heard.
    snap: [f32; 2],
    velocity: f32,
    /// How hard this note is blown, for the drones, which follow the hardest.
    breath: f32,
    sounding: bool,
    held: bool,
    pan: f32,
    pan_now: f32,
    mute: Mute,
    vibrato: f32,
    vibrato_rate: f32,
    drift: f32,
    wander: Noise,
    /// Control ticks since the note was last started, by its key or after a breath, and since
    /// its pitch was last sent somewhere else.
    spoke: usize,
    moved: usize,
    /// The share of the breath asked for that the player's chest keeps up.
    support: f32,
    agility: f32,
    effort: f32,
    level: f32,
}

impl Default for Voice {
    fn default() -> Self {
        Self {
            kind: Kind::Bagpipe,
            pipe: Pipe::default(),
            trace: Line::default(),
            oversampling: 1,
            decimator: Decimator::default(),
            blocker: DcBlocker::default(),
            radiation: [Biquad::default(); 3],
            gain: 0.0,
            gain_goal: 0.0,
            onset: 0.0,
            onset_step: 1.0,
            declick: Declick::default(),
            last: 0.0,
            key: 60.0,
            slid: 60.0,
            pitch: 60.0,
            cut: 0.0,
            cut_pitch: 60.0,
            snap: [0.0; 2],
            velocity: 0.0,
            breath: 0.0,
            sounding: false,
            held: false,
            pan: 0.0,
            pan_now: 0.0,
            mute: Mute::default(),
            vibrato: 0.0,
            vibrato_rate: 5.0,
            drift: 0.0,
            wander: Noise::default(),
            spoke: 0,
            moved: 0,
            support: 1.0,
            agility: 0.0,
            effort: 0.0,
            level: 0.0,
        }
    }
}

impl Voice {
    fn clear(&mut self) {
        self.pipe.clear();
        self.trace.clear();
        self.radiation = [Biquad::default(); 3];
        self.decimator.reset();
        self.drift = 0.0;
        self.cut = 0.0;
        self.snap = [0.0; 2];
        self.onset = 0.0;
    }

    /// Flicks a finger off a hole above the higher of `from` and the note's own key. `seed`
    /// varies how long it is off.
    fn cut(&mut self, from: f32, seed: u32) {
        self.cut = CUT_SHORTEST + (CUT_LONGEST - CUT_SHORTEST) * seeded(seed, 41);
        self.cut_pitch = from.max(self.key) + self.kind.maker().cut;
        self.snap[0] = SNAP;
    }

    #[inline]
    fn step(&mut self) -> f32 {
        let heard = self.pipe.step();
        self.trace.write(self.pipe.open());
        heard
    }

    /// One host sample, from as many internal ones as the note was started with.
    #[inline]
    fn sample(&mut self) -> f32 {
        if self.oversampling == 2 {
            let (first, second) = (self.step(), self.step());
            self.decimator.process(first, second)
        } else {
            self.step()
        }
    }
}

/// The pipes that hold the tonic: one set, however many notes are played over it.
#[derive(Clone, Debug)]
struct Drones {
    kind: Kind,
    pipes: [Pipe; DRONES],
    /// Whether the pipes are blown at all. A set that is not asked for costs nothing.
    sounding: bool,
    /// The first note of the phrase, and where the pipes are on their way to it.
    root: f32,
    tuned: f32,
    /// Seconds since a key was last down; a phrase is over once that is long enough.
    rested: f32,
    /// Control ticks since the pipes were struck in.
    spoke: usize,
    breath: f32,
    gain: f32,
    gain_goal: f32,
    gain_step: f32,
    oversampling: usize,
    decimators: [Decimator; 2],
    blockers: [DcBlocker; 2],
    mute: Mute,
    declick: [Declick; 2],
    last: [f32; 2],
}

impl Default for Drones {
    fn default() -> Self {
        Self {
            kind: Kind::Bagpipe,
            pipes: Default::default(),
            sounding: false,
            root: 60.0,
            tuned: 60.0,
            rested: f32::INFINITY,
            spoke: 0,
            breath: 0.0,
            gain: 0.0,
            gain_goal: 0.0,
            gain_step: 0.0,
            oversampling: 1,
            decimators: std::array::from_fn(|_| Decimator::default()),
            blockers: [DcBlocker::default(); 2],
            mute: Mute::default(),
            declick: [Declick::default(); 2],
            last: [0.0; 2],
        }
    }
}

impl Drones {
    /// Shuts the pipes off at once, wherever they are.
    fn stop(&mut self) {
        self.sounding = false;
        self.gain = 0.0;
        self.gain_goal = 0.0;
        self.last = [0.0; 2];
        for pipe in &mut self.pipes {
            pipe.clear();
        }
    }

    fn reset(&mut self) {
        self.stop();
        self.rested = f32::INFINITY;
        self.spoke = 0;
        self.breath = 0.0;
        self.mute.open();
        self.declick = [Declick::default(); 2];
        for (index, pipe) in self.pipes.iter_mut().enumerate() {
            pipe.noise
                .seed(0x6472_6F6E_u32.wrapping_add((index as u32).wrapping_mul(0x9E37_79B9)));
        }
    }

    /// A note at `pitch` is played on `kind`. If it begins a phrase the pipes take it for their
    /// tonic, sliding there if they are still sounding.
    fn note(&mut self, pitch: f32, kind: Kind, rate: f32) {
        // A set being shut off, or another instrument's, does not carry over.
        let another = kind != self.kind || self.mute_closing();
        if another || self.rested >= PHRASE_GAP {
            self.root = pitch;
        }
        if another {
            let [mid, side] = self.last;
            self.stop();
            self.declick = [Declick::from(mid, rate), Declick::from(side, rate)];
            self.mute.open();
            self.kind = kind;
        }
        self.rested = 0.0;
    }

    fn mute_closing(&self) -> bool {
        let mut probe = self.mute;
        probe.next() < 1.0
    }

    /// Where pipe `drone` sounds, in hertz: as far under the tonic as it is built to be, or as
    /// many octaves less as keep it from being too low to hear as a note.
    fn hertz(&self, drone: &DronePipe) -> f32 {
        let mut hz = hertz(self.tuned - drone.under + drone.cents / 100.0);
        for _ in 0..8 {
            if hz >= DRONE_LOWEST_HZ {
                break;
            }
            hz *= 2.0;
        }
        hz
    }

    /// One internal sample of the set: what is heard in front of it, and what the right ear
    /// hears more of than the left.
    #[inline]
    fn step(&mut self) -> (f32, f32) {
        let (mut mid, mut side) = (0.0, 0.0);
        for (pipe, drone) in self.pipes.iter_mut().zip(self.kind.maker().drones) {
            let heard = drone.level * pipe.step();
            mid += heard;
            side += heard * drone.pan;
        }
        (mid, side)
    }

    /// One host sample of the set.
    #[inline]
    fn sample(&mut self) -> (f32, f32) {
        if self.oversampling == 2 {
            let (first, second) = (self.step(), self.step());
            let [mid, side] = &mut self.decimators;
            (
                mid.process(first.0, second.0),
                side.process(first.1, second.1),
            )
        } else {
            self.step()
        }
    }
}

/// The bagpipe, the shanai and the duduk.
pub(super) struct FolkReeds {
    rate: f32,
    settings: Settings,
    performance: Performance,
    voices: Vec<Voice>,
    drones: Drones,
    bag: Bag,
    /// The quality the last note was started at, which the drones are struck in at.
    quality: Quality,
    pan_step: f32,
    expression: f32,
    /// What air the players have. A piper's is in the bag.
    lungs: Lungs,
    /// Their fingers on the holes, and their breaths.
    fingers: Fingers,
}

impl FolkReeds {
    pub(super) fn new() -> Self {
        Self {
            rate: 48_000.0,
            settings: Settings::default(),
            performance: Performance::default(),
            voices: Vec::new(),
            drones: Drones::default(),
            bag: Bag::default(),
            quality: Quality::Standard,
            pan_step: 1.0,
            expression: 1.0,
            lungs: Lungs::default(),
            fingers: Fingers::default(),
        }
    }

    fn oversampling(&self, quality: Quality) -> usize {
        if quality == Quality::Draft || self.rate >= 88_200.0 {
            1
        } else {
            2
        }
    }

    /// Takes what voice `index` has blown for a control tick of `seconds` out of its player's
    /// chest. Returns the flow, and `true` when the player has breathed in and is to start the
    /// note again. The bag is what a piper has in place of having to.
    fn blow(&mut self, index: usize, seconds: f32) -> (f32, bool) {
        let capacity = self.settings.lungs;
        let asked = self.performance.speaking() > 0.0;
        let Some(voice) = self.voices.get_mut(index) else {
            return (0.0, false);
        };
        let flow = std::mem::take(&mut voice.pipe.blown) / (TICK * voice.oversampling) as f32;
        let litres = flow * voice.effort * voice.kind.maker().litres * seconds;
        let capacity = capacity.filter(|_| voice.kind != Kind::Bagpipe);
        let air = self.lungs.blow(index, litres, capacity, asked, seconds);
        voice.support = air.support;
        (flow, air.again)
    }

    /// The player's fingers set `note`.
    fn finger(&mut self, index: usize, note: &Note) {
        let level = FINGER_LEVEL * self.settings.finger_noise;
        let player = self.lungs.player(index);
        self.fingers.finger(
            player,
            note.pitch,
            Some(FINGERTIP),
            level,
            note.pan,
            note.seed,
        );
    }

    fn conduct(&mut self, index: usize, start: bool) {
        let (settings, rate, performance) = (self.settings, self.rate, self.performance);
        let (expression, bag) = (self.expression, self.bag.pressure);
        let Some(voice) = self.voices.get_mut(index) else {
            return;
        };
        let maker = voice.kind.maker();
        let bagged = voice.kind == Kind::Bagpipe;
        let internal = rate * voice.oversampling as f32;
        let tick = TICK as f32 / rate;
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
            // A slide has all but arrived once three of its time constants have gone by. The
            // bend wheel is moved by the hand on it and needs no more than its steps taken off.
            let slide = if voice.moved as f32 * tick < 2.0 * settings.glide {
                settings.glide * maker.slides / 3.0
            } else {
                0.0
            };
            let slide = slide.max(if performance.portamento { 0.02 } else { 0.002 });
            voice.pitch += (target - voice.pitch) * (1.0 - (-tick / slide).exp());
        }
        let seconds = voice.spoke as f32 * tick;
        let cutting = voice.cut > 0.0;
        if cutting && !start {
            voice.cut -= tick;
            if voice.cut <= 0.0 || settings.notes_only {
                // The finger lands: the hole shuts, and the ear forgets the note it let out.
                voice.cut = 0.0;
                voice.snap[0] = SNAP;
                voice.pipe.ear.clear();
                voice.moved = 0;
            }
        }
        let cutting = voice.cut > 0.0;
        // The vibrato blooms: a held note is let settle first, and then sways a little wider over
        // half a second. A lip's leans on the breath as it goes; a finger's cannot.
        let settled = ((seconds - 0.2) / 0.45).clamp(0.0, 1.0);
        let settled = settled * settled * (3.0 - 2.0 * settled);
        let sway = maker.sways * (settings.vibrato + 0.4 * performance.modulation) * settled;
        voice.vibrato = (voice.vibrato
            + voice.vibrato_rate * (0.92 + 0.08 * settled) / ticks_per_second)
            .fract();
        let wave = (TAU * voice.vibrato).sin();
        voice.drift += (voice.wander.next() * 1.4 - voice.drift) * 0.02;
        let cents = 100.0 * sway * wave + if bagged { 0.3 } else { 1.0 } * voice.drift;
        let sounding = if cutting {
            voice.cut_pitch + performance.bend
        } else {
            voice.pitch
        };
        let swell = if bagged { 0.0 } else { (0.9 * sway).min(0.3) };
        let breath = (2.0
            * settings.pressure
            * (maker.touch + (1.0 - maker.touch) * voice.velocity)
            * (0.4 + 0.6 * expression)
            * performance.breath.clamp(0.0, 1.0)
            * (1.0 + swell * wave))
            .clamp(0.0, 2.0);
        let brisk = settings.attack * maker.attack * (1.0 - 0.45 * voice.agility);
        let (roll, rise) = if settings.technique == Technique::Flutter {
            let rolls = super::FLUTTER_HZ + 2.0 * (voice.vibrato_rate - 5.0);
            (
                super::flutter(seconds, rolls, FLUTTER),
                brisk.min(super::FLUTTER_TURN),
            )
        } else {
            (1.0, brisk)
        };
        let still = !cutting
            && (voice.pitch - target).abs() < EAR_WAITS
            && (voice.slid - voice.key).abs() < EAR_WAITS;
        let hz = hertz(sounding + cents / 100.0).clamp(LOWEST_HZ, internal * 0.1);
        let ask = Ask {
            hz,
            breath,
            speaking: performance.speaking(),
            support: voice.support,
            bag: if bagged { bag } else { 1.0 },
            roll,
            blowing: voice.held && voice.support > 0.0,
            reed: settings.reed,
            noise: settings.noise * maker.rough,
            rise,
            fall: (settings.release * 0.3).max(0.004),
            seconds: (voice.spoke.min(voice.moved)) as f32 * tick,
            listening: still && voice.level > 1.0e-4,
        };
        let steps = (!start).then_some((TICK * voice.oversampling) as f32);
        voice.pipe.conduct(&maker.bore, &ask, internal, steps);
        for (filter, coefficients) in voice
            .radiation
            .iter_mut()
            .zip(settings.formants[voice.kind.index()])
        {
            filter.set_coefficients(coefficients);
        }
        let rolled = 1.0 - FLUTTER_GAIN * (1.0 - roll) / FLUTTER;
        voice.breath = breath;
        voice.effort = EASIEST + (1.0 - EASIEST) * (breath / 1.2).min(1.0);
        voice.gain_goal = maker.levels[settings.technique.index()]
            * opening(breath)
            * rolled
            * (maker.register_hz / hz).powf(0.35).clamp(0.5, 1.6);
        voice.onset_step = 1.0 - (-1.0 / ((ONSET * brisk).max(0.001) * rate)).exp();
    }

    /// Lets the reed of voice `index` go: at once on a bag, whose pressure is already there, and
    /// at a run of short notes with the breath poised.
    fn speak(&mut self, index: usize) {
        if let Some(voice) = self.voices.get_mut(index) {
            let wind = voice.pipe.wind;
            let poised = if voice.kind == Kind::Bagpipe {
                wind.mouth
            } else {
                (POISED + 0.06 * voice.agility) * wind.threshold
            };
            voice.onset = 0.0;
            voice.pipe.ring(poised.min(wind.mouth), SEED);
        }
    }

    /// Moves the drones on by a control tick, striking them in when they are first asked for.
    fn hold(&mut self) {
        let (settings, rate, performance) = (self.settings, self.rate, self.performance);
        let tick = TICK as f32 / rate;
        let hardest = self
            .voices
            .iter()
            .filter(|voice| voice.sounding && voice.held)
            .map(|voice| voice.breath)
            .fold(None, |most: Option<f32>, breath| {
                Some(most.map_or(breath, |most| most.max(breath)))
            });
        let oversampling = self.oversampling(self.quality);
        let drones = &mut self.drones;
        let kind = drones.kind;
        let held = hardest.is_some();
        let asked = settings.drones(kind);
        drones.rested = if held { 0.0 } else { drones.rested + tick };
        let start = held && asked > 0.0 && !drones.sounding;
        if start {
            drones.sounding = true;
            drones.spoke = 0;
            drones.tuned = drones.root;
            drones.oversampling = oversampling;
            drones.gain = 0.0;
            drones.breath = hardest.unwrap_or(0.0);
            for stage in &mut drones.decimators {
                stage.reset();
            }
            drones.blockers = [DcBlocker::new(12.0, rate); 2];
        }
        if !drones.sounding {
            return;
        }
        drones.spoke += usize::from(!start);
        if let Some(breath) = hardest {
            drones.breath += (breath - drones.breath) * (1.0 - (-tick / 0.03).exp());
        }
        drones.gain_goal = if held {
            asked * opening(drones.breath) * performance.speaking()
        } else {
            0.0
        };
        let time = if held {
            (0.5 * settings.attack * kind.maker().attack).max(0.004)
        } else {
            (BAG_EMPTIES * settings.release).max(0.004)
        };
        drones.gain_step = 1.0 - (-1.0 / (time * rate)).exp();
        if (drones.gain_goal == 0.0 && drones.gain < 1.0e-5 && !start) || drones.mute.is_closed() {
            drones.stop();
            drones.mute.open();
            return;
        }
        drones.tuned += (drones.root - drones.tuned) * (1.0 - (-tick / RETUNES).exp());
        let still = (drones.root - drones.tuned).abs() < 0.02;
        let internal = rate * drones.oversampling as f32;
        let maker = kind.maker();
        for (index, drone) in maker.drones.iter().enumerate().take(DRONES) {
            let hz = drones.hertz(drone);
            let ask = Ask {
                hz,
                breath: drones.breath,
                speaking: performance.speaking(),
                support: 1.0,
                bag: if kind == Kind::Bagpipe {
                    self.bag.pressure
                } else {
                    1.0
                },
                roll: 1.0,
                // The bag holds the reeds open for as long as anything is heard of them; what
                // falls when the keys come up is how much that is.
                blowing: true,
                reed: settings.reed,
                noise: settings.noise * maker.rough * 0.5,
                rise: 0.01,
                fall: 0.01,
                seconds: drones.spoke as f32 * tick,
                listening: still && drones.spoke > 0,
            };
            let steps = (!start).then_some((TICK * drones.oversampling) as f32);
            let pipe = &mut drones.pipes[index];
            pipe.conduct(&drone.bore, &ask, internal, steps);
            if start {
                pipe.ring(pipe.wind.mouth, SEED);
            }
        }
    }

    /// Adds the drones to `mid` and `side`.
    fn render_drones(&mut self, mid: &mut [f32], side: &mut [f32], width: f32) {
        let drones = &mut self.drones;
        if !drones.sounding && drones.last == [0.0; 2] {
            for (to_mid, to_side) in mid.iter_mut().zip(side) {
                let [mid, side] = &mut drones.declick;
                *to_mid += mid.next();
                *to_side += side.next() * width;
            }
            return;
        }
        for (to_mid, to_side) in mid.iter_mut().zip(side) {
            let heard = drones.sample();
            drones.gain += (drones.gain_goal - drones.gain) * drones.gain_step;
            let gain = DRIVE * drones.gain * drones.mute.next();
            let [mid, side] = &mut drones.blockers;
            let now = [mid.next(heard.0) * gain, side.next(heard.1) * gain];
            let [mid, side] = &mut drones.declick;
            drones.last = [now[0] + mid.next(), now[1] + side.next()];
            *to_mid += drones.last[0];
            *to_side += drones.last[1] * width;
        }
    }
}

impl Engine for FolkReeds {
    fn prepare(&mut self, rate: f32, voices: usize) {
        self.rate = rate;
        let internal = rate * self.oversampling(Quality::High) as f32;
        self.voices = (0..voices)
            .map(|_| {
                let mut voice = Voice::default();
                voice.pipe.prepare(internal);
                voice.trace.prepare((internal / LOWEST_HZ).ceil() as usize);
                voice
            })
            .collect();
        for pipe in &mut self.drones.pipes {
            pipe.prepare(internal);
        }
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
            voice.last = 0.0;
            voice.level = 0.0;
        }
        self.drones.reset();
        self.bag = Bag::default();
        self.lungs.reset();
        self.fingers.reset();
        self.expression = self.performance.expression;
    }

    fn configure(&mut self, params: &ParamBank) {
        let bell = params.at(P_BELL);
        let rate = self.rate;
        let formant = |formant: Formant| {
            // Straight lines from nothing at the bottom through the middle to the top.
            let db = if bell < 0.5 {
                formant.middle * 2.0 * bell
            } else {
                formant.middle + (formant.full - formant.middle) * (2.0 * bell - 1.0)
            };
            if formant.hz < 0.42 * rate {
                BiquadCoefficients::peaking(f64::from(rate), formant.hz, formant.q, db)
            } else {
                BiquadCoefficients::identity()
            }
        };
        let notes_only = params.at(P_NOTES_ONLY) >= 0.5;
        let technique = Technique::from_value(params.at(P_TECHNIQUE));
        self.settings = Settings {
            pressure: params.at(P_PRESSURE),
            reed: params.at(P_REED),
            noise: params.at(P_NOISE),
            notes_only,
            drone: if notes_only { 0.0 } else { params.at(P_DRONE) },
            glide: params.at(P_GLIDE),
            attack: params.at(P_ATTACK),
            release: params.at(P_RELEASE),
            vibrato: params.at(P_VIBRATO),
            technique: match technique {
                Technique::GraceCut if notes_only => Technique::Normal,
                other => other,
            },
            kind: Kind::from_value(params.at(P_INSTRUMENT)),
            lungs: (params.at(P_BREATHING) >= 0.5).then(|| params.at(P_LUNGS)),
            finger_noise: params.at(P_KEY_NOISE),
            formants: Kind::ALL.map(|kind| kind.maker().formants.map(formant)),
        };
    }

    fn start(&mut self, index: usize, note: &Note, quality: Quality) {
        let rate = self.rate;
        let oversampling = self.oversampling(quality);
        let (kind, technique) = (self.settings.kind, self.settings.technique);
        let width = self.performance.width;
        self.quality = quality;
        self.drones.note(note.pitch, kind, rate);
        let (support, agility) = self
            .lungs
            .start_paced(index, note.pitch, TICK as f32 / rate);
        self.finger(index, note);
        let Some(voice) = self.voices.get_mut(index) else {
            return;
        };
        let left = if voice.sounding { voice.last } else { 0.0 };
        voice.clear();
        voice.declick = Declick::from(left, rate);
        voice.last = 0.0;
        voice.kind = kind;
        voice.key = note.pitch;
        voice.velocity = note.velocity;
        voice.oversampling = oversampling;
        voice.sounding = true;
        voice.held = true;
        voice.pan = note.pan;
        voice.pan_now = note.pan * width;
        voice.mute.open();
        voice.spoke = 0;
        voice.moved = 0;
        voice.support = if kind == Kind::Bagpipe { 1.0 } else { support };
        voice.agility = agility;
        voice.level = 1.0;
        voice.blocker = DcBlocker::new(12.0, rate);
        voice.pipe.noise.seed(note.seed);
        voice.wander.seed(note.seed.rotate_left(13));
        voice.vibrato = 0.0;
        voice.vibrato_rate = 4.8 + 0.6 * voice.wander.next().abs();
        if technique == Technique::GraceCut {
            voice.cut(note.pitch, note.seed);
        }
        self.conduct(index, true);
        self.speak(index);
        if let Some(voice) = self.voices.get_mut(index) {
            voice.gain = voice.gain_goal;
        }
    }

    fn glide(&mut self, index: usize, note: &Note) -> bool {
        let technique = self.settings.technique;
        let Some(voice) = self.voices.get_mut(index) else {
            return false;
        };
        if !voice.sounding {
            return false;
        }
        let from = voice.key;
        if (note.pitch - from).abs() >= 0.5 {
            voice.pipe.ear.clear();
        }
        voice.key = note.pitch;
        voice.velocity = note.velocity;
        voice.held = true;
        voice.moved = 0;
        // A bag cannot be tongued: without the cut, two notes slurred on it are one note bent.
        if (voice.kind == Kind::Bagpipe && !self.settings.notes_only)
            || technique == Technique::GraceCut
        {
            voice.cut(from, note.seed);
        }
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
        if !self.voices.iter().any(|voice| voice.held) {
            self.drones.mute.close(rate);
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
            let capacity = self
                .settings
                .lungs
                .filter(|_| self.settings.kind != Kind::Bagpipe);
            self.fingers.tick(&self.lungs, capacity, seconds, breath);
            let mut drawn = 0.0;
            for index in 0..self.voices.len() {
                let voice = &mut self.voices[index];
                if !voice.sounding {
                    continue;
                }
                voice.spoke += 1;
                voice.moved = voice.moved.saturating_add(1);
                if voice.mute.is_closed() || (!voice.held && voice.level < 2.0e-5) {
                    voice.sounding = false;
                    voice.held = false;
                    continue;
                }
                voice.level *= 0.9;
                let (flow, again) = self.blow(index, seconds);
                drawn += flow;
                if again {
                    self.voices[index].spoke = 0;
                }
                self.conduct(index, false);
                if again {
                    self.speak(index);
                }
            }
            if self.drones.sounding {
                let samples = (TICK * self.drones.oversampling) as f32;
                for pipe in &mut self.drones.pipes {
                    drawn += std::mem::take(&mut pipe.blown) / samples;
                }
            }
            self.bag.tick(drawn, seconds);
            self.hold();
        }
        let snap_rise = 1.0 - (-1.0 / (SNAP_RISE * self.rate)).exp();
        let snap_keep = (-1.0 / (SNAP_SECONDS * self.rate)).exp();
        for voice in self.voices.iter_mut().filter(|voice| voice.sounding) {
            let target = voice.pan * width;
            for (to_mid, to_side) in mid.iter_mut().zip(side.iter_mut()).take(frames) {
                let mut heard = voice.sample();
                for filter in &mut voice.radiation {
                    heard = filter.process_sample(heard);
                }
                voice.gain += (voice.gain_goal - voice.gain) * self.pan_step;
                voice.onset += (1.0 - voice.onset) * voice.onset_step;
                let [snap, snapped] = &mut voice.snap;
                *snapped += (*snap - *snapped) * snap_rise;
                *snap *= snap_keep;
                let heard = voice.blocker.next(heard)
                    * voice.mute.next()
                    * DRIVE
                    * voice.gain
                    * voice.onset
                    * (1.0 + *snapped)
                    + voice.declick.next();
                voice.last = heard;
                voice.pan_now += (target - voice.pan_now) * self.pan_step;
                voice.level = voice.level.max(heard.abs());
                *to_mid += heard;
                *to_side += heard * voice.pan_now;
            }
        }
        self.render_drones(&mut mid[..frames], &mut side[..frames], width);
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
        let pipe = &voice.pipe;
        let conical = pipe.wind.conical;
        picture.level = self.level(index);
        picture.contact = 0.0;
        // How far the reed is from shut.
        picture.excitation = voice.trace.tap(1).clamp(0.0, 2.0);
        // The wave going down plus the one coming back, turned upside down by the open end. In a
        // cone both thin out as they spread from the apex.
        let delay = pipe.delay.max(4.0);
        let apex = (pipe.apex_delay / delay).max(0.02);
        let count = picture.points.len();
        for (at, point) in picture.points.iter_mut().enumerate() {
            let x = at as f32 / (count - 1) as f32;
            let down = pipe.bore.read(2.0 + x * (delay * 0.5 - 2.0));
            let back = pipe.bore.read(delay - x * delay * 0.5);
            let spread = if conical {
                0.4 + 0.6 * apex / (apex + x)
            } else {
                1.0
            };
            *point = (down - back) * DISPLAY * spread;
        }
        picture.modes = [0.0; auris_core::motion::MOTION_MODES];
        // The reed through one period, as far open as it stood.
        let period = if conical {
            delay + pipe.apex_delay
        } else {
            2.0 * delay
        };
        for (index, sample) in picture.scope.iter_mut().enumerate() {
            let back = period * (1.0 - index as f32 / MOTION_SCOPE as f32);
            *sample = voice.trace.read(back.max(2.0)).clamp(0.0, 2.0);
        }
        harmonics(
            |along| pipe.bore.read((period * (1.0 - along)).max(2.0)) * DISPLAY,
            &mut picture.partials,
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::level_reference::{phrase, render};
    use crate::test_support::{Rig, band_amplitude, count_allocations, goertzel, peak, rms};
    use crate::{Model, Physical};
    use auris_core::{
        AudioBuffer, Instrument, NoteEvent, Parameterized, PrepareContext, ProcessContext,
    };

    const RATE: f64 = 48_000.0;
    const BAGPIPE: f32 = 0.0;
    const SHANAI: f32 = 1.0;
    const DUDUK: f32 = 2.0;
    /// Each instrument, with the lowest and the highest key it is written for.
    const REEDS: [(&str, f32, u8, u8); 3] = [
        ("Bagpipe", BAGPIPE, 55, 86),
        ("Shanai", SHANAI, 58, 86),
        ("Duduk", DUDUK, 52, 81),
    ];

    /// Instrument `kind` with a steady hand and nothing under it, and then `settings`.
    fn instrument(kind: f32, settings: &[(&str, f32)]) -> Physical {
        let mut instrument = Physical::new(Model::Bagpipe);
        let plain = [("instrument", kind), ("vibrato", 0.0), ("drone", 0.0)];
        for (key, value) in plain.iter().chain(settings) {
            assert!(instrument.set_param_by_key(key, *value), "{key}");
        }
        instrument
    }

    fn reed(kind: f32, settings: &[(&str, f32)]) -> Rig {
        Rig::new(Box::new(instrument(kind, settings)), RATE, 256, 2)
    }

    fn on(frame: u32, key: u8) -> NoteEvent {
        NoteEvent::note_on(frame, key, 0.8)
    }

    fn off(frame: u32, key: u8) -> NoteEvent {
        NoteEvent::NoteOff { frame, key }
    }

    /// Half a second of a held note, half a second in.
    fn held(kind: f32, key: u8, settings: &[(&str, f32)]) -> Vec<f32> {
        reed(kind, settings).render(48_000, &[on(0, key)])[24_000..].to_vec()
    }

    fn hz(key: u8) -> f64 {
        440.0 * ((f64::from(key) - 69.0) / 12.0).exp2()
    }

    fn db(ratio: f64) -> f64 {
        20.0 * ratio.max(1.0e-9).log10()
    }

    fn level(samples: &[f32]) -> f64 {
        db(f64::from(rms(samples)))
    }

    /// How much of `samples` is at `hz`, through a Hann window, which keeps a strong harmonic out
    /// of the reading beside it.
    fn at(samples: &[f32], hz: f64) -> f64 {
        let last = (samples.len() - 1) as f64;
        let shaped: Vec<f32> = samples
            .iter()
            .enumerate()
            .map(|(n, sample)| {
                let turn = std::f64::consts::TAU * n as f64 / last;
                (f64::from(*sample) * (1.0 - turn.cos())) as f32
            })
            .collect();
        goertzel(&shaped, RATE, hz)
    }

    /// Cents from `hz` at which a held note peaks, to a twentieth of one.
    fn cents_off(samples: &[f32], hz: f64) -> f64 {
        let best = |from: f64, step: f64, count: i32| {
            (-count..=count)
                .map(|n| from + step * f64::from(n))
                .max_by(|a, b| {
                    let reading =
                        |cents: f64| goertzel(samples, RATE, hz * (cents / 1200.0).exp2());
                    reading(*a).total_cmp(&reading(*b))
                })
                .unwrap()
        };
        best(best(0.0, 2.0, 40), 0.05, 40)
    }

    /// Power of the harmonics of `key` between `low` and `high` hertz.
    fn band(samples: &[f32], key: u8, low: f64, high: f64) -> f64 {
        (1..80)
            .map(|n| hz(key) * f64::from(n))
            .filter(|hz| (low..high).contains(hz))
            .map(|hz| at(samples, hz).powi(2))
            .sum()
    }

    #[test]
    fn the_controls_are_the_fifteen_in_their_order() {
        let instrument = Physical::new(Model::Bagpipe);
        assert_eq!(instrument.descriptor().id, "auris.physical.bagpipe");
        assert_eq!(instrument.descriptor().name, "Physical Folk Reed");
        let expected = [
            ("pressure", "Breath Pressure", 0.0, 1.0, 0.62),
            ("reed_stiffness", "Reed Stiffness", 0.0, 1.0, 0.50),
            ("breath_noise", "Breath Noise", 0.0, 1.0, 0.14),
            ("drone", "Bag & Shruti Drones", 0.0, 1.0, 0.55),
            ("bell_tone", "Bell & Wood", 0.0, 1.0, 0.55),
            ("glide", "Slide Time", 0.0, 0.5, 0.04),
            ("attack", "Attack", 0.005, 0.4, 0.030),
            ("release", "Release", 0.01, 0.6, 0.09),
            ("vibrato", "Vibrato", 0.0, 0.6, 0.12),
            ("legato", "Legato", 0.0, 1.0, 1.0),
            ("technique", "Technique", 0.0, 2.0, 0.0),
            ("instrument", "Instrument", 0.0, 2.0, 0.0),
            ("breathing", "Breathing", 0.0, 1.0, 0.0),
            ("lung_capacity", "Lung Capacity (L)", 1.0, 8.0, 4.0),
            ("key_noise", "Finger Noise", 0.0, 1.0, 0.20),
            ("notes_only", "Notes Only", 0.0, 1.0, 0.0),
        ];
        let own = descriptors();
        assert_eq!(own.len(), expected.len());
        for (index, (param, wanted)) in own.iter().zip(expected).enumerate() {
            assert_eq!(param.id.index(), index);
            let found = (&*param.key, &*param.name, param.min, param.max);
            assert_eq!(found, (wanted.0, wanted.1, wanted.2, wanted.3));
            assert!((param.default - wanted.4).abs() < 1.0e-6, "{}", param.key);
        }
        let choices = |key: &str| instrument.descriptor_for_key(key).unwrap().choices.to_vec();
        assert_eq!(choices("instrument"), REEDS.map(|reed| reed.0));
        assert_eq!(choices("technique"), ["Normal", "Grace Cut", "Flutter"]);
    }

    #[test]
    fn every_reed_settles_within_a_cent_and_a_half_of_its_key() {
        let mut worst = [0.0_f64; 3];
        for (index, (name, kind, low, high)) in REEDS.into_iter().enumerate() {
            for key in (low..=high).step_by(3).chain([high]) {
                let cents = cents_off(&held(kind, key, &[]), hz(key));
                worst[index] = worst[index].max(cents.abs());
                assert!(cents.abs() <= 1.5, "{name} {key}: {cents:.2} cents");
            }
        }
        println!("furthest off the note, in cents: {worst:.2?}");
        assert!(worst[0] <= 1.0, "the bagpipe is {} cents out", worst[0]);
    }

    #[test]
    fn the_pitch_stands_however_hard_or_soft_it_is_blown() {
        for (name, kind, low, high) in REEDS {
            for (pressure, stiffness, velocity) in
                [(0.2, 0.5, 0.9), (1.0, 0.1, 1.0), (0.62, 0.9, 0.3)]
            {
                let key = u8::midpoint(low, high);
                let settings = [("pressure", pressure), ("reed_stiffness", stiffness)];
                let audio =
                    reed(kind, &settings).render(48_000, &[NoteEvent::note_on(0, key, velocity)]);
                let cents = cents_off(&audio[24_000..], hz(key));
                assert!(level(&audio[24_000..]) > -60.0, "{name} is silent");
                assert!(cents.abs() < 2.0, "{name} at {pressure}: {cents:.2} cents");
            }
        }
    }

    #[test]
    fn every_reed_speaks_within_sixty_milliseconds() {
        for (name, kind, low, high) in REEDS {
            for key in (low..=high).step_by(6).chain([high]) {
                let audio = reed(kind, &[]).render(48_000, &[on(0, key)]);
                let settled = rms(&audio[24_000..]);
                let spoke = audio
                    .chunks(240)
                    .position(|chunk| rms(chunk) > 0.7 * settled)
                    .unwrap();
                assert!(spoke * 5 < 60, "{name} {key}: {} ms", spoke * 5);
            }
        }
    }

    #[test]
    fn a_bag_is_already_full_when_a_chanter_starts() {
        // The same slow attack: lips swell into the note, and a bag cannot.
        let spoke = |kind: f32| {
            let audio = reed(kind, &[("attack", 0.2)]).render(48_000, &[on(0, 69)]);
            let settled = rms(&audio[36_000..]);
            audio
                .chunks(48)
                .position(|chunk| rms(chunk) > 0.7 * settled)
                .unwrap()
        };
        let (bag, lips) = (spoke(BAGPIPE), spoke(SHANAI));
        assert!(bag * 2 < lips, "bag {bag} ms, lips {lips} ms");
    }

    #[test]
    fn a_chanter_has_every_harmonic_the_even_as_the_odd() {
        for key in [62_u8, 69, 74] {
            let audio = held(BAGPIPE, key, &[]);
            let levels = [1.0, 2.0, 3.0, 4.0].map(|n| at(&audio, hz(key) * n));
            let loudest = levels.iter().copied().fold(0.0, f64::max);
            for (index, level) in levels.into_iter().enumerate() {
                let under = db(level / loudest);
                assert!(under > -22.0, "{key}: H{} is at {under:.1} dB", index + 1);
            }
        }
    }

    #[test]
    fn a_duduk_is_a_cylinder_and_a_shanai_a_cone() {
        for key in [55_u8, 60, 64, 69] {
            let harmonics = |kind: f32| {
                let audio = held(kind, key, &[]);
                [1.0, 2.0, 3.0, 4.0, 5.0].map(|n| at(&audio, hz(key) * n))
            };
            let [h1, h2, h3, h4, h5] = harmonics(DUDUK);
            assert!(h3 > 3.0 * h2, "duduk {key}: H3 {h3:.5}, H2 {h2:.5}");
            assert!(h1 > 3.0 * h2, "duduk {key}: H1 {h1:.5}, H2 {h2:.5}");
            let (even, odd) = (h2.hypot(h4), h1.hypot(h3).hypot(h5));
            assert!(odd > 5.0 * even, "duduk {key}: {odd:.5} over {even:.5}");
            // Higher up the fifth is where the wood has begun to soak it away.
            if key <= 60 {
                assert!(h5 > 2.0 * h4, "duduk {key}: H5 {h5:.5}, H4 {h4:.5}");
            }
            let [h1, h2, h3, h4, _] = harmonics(SHANAI);
            let (even, odd) = (h2.hypot(h4), h1.hypot(h3));
            assert!(
                (0.3..3.5).contains(&(even / odd)),
                "shanai {key}: even over odd {:.2}",
                even / odd
            );
        }
    }

    #[test]
    fn a_shanais_bell_throws_its_sound_forward_and_a_duduk_is_warm() {
        for key in [64_u8, 69, 72] {
            let share = |kind: f32, bell: f32| {
                let audio = held(kind, key, &[("bell_tone", bell)]);
                band(&audio, key, 1_300.0, 3_000.0) / band(&audio, key, 20.0, 20_000.0)
            };
            let (plain, brass) = (share(SHANAI, 0.0), share(SHANAI, 1.0));
            assert!(brass > 1.2 * plain, "{key}: {plain:.2} to {brass:.2}");
            let (shanai, duduk) = (share(SHANAI, 0.55), share(DUDUK, 0.55));
            assert!(shanai > 0.35, "{key}: only {shanai:.2} from the bell");
            assert!(duduk < 0.6 * shanai, "{key}: {duduk:.2} on a duduk");
        }
        // Apricot wood: next to nothing is left above four kilohertz.
        let audio = held(DUDUK, 60, &[]);
        let top = band(&audio, 60, 4_000.0, 20_000.0) / band(&audio, 60, 20.0, 20_000.0);
        assert!(top < 1.0e-3, "{:.1} dB above 4 kHz", 10.0 * top.log10());
    }

    #[test]
    fn a_shanais_bell_rings_at_its_three_bands() {
        let filters = |bell: f32| {
            let mut engine = FolkReeds::new();
            let mut params = ParamBank::new(descriptors());
            params.set(auris_core::ParamId(P_BELL), bell);
            engine.configure(&params);
            engine.settings.formants[Kind::Shanai.index()]
        };
        let response = |bell: f32, hz: f32| -> f32 {
            filters(bell)
                .iter()
                .map(|filter| filter.magnitude_db(hz, RATE))
                .sum()
        };
        for formant in [1_380.0, 2_850.0, 4_600.0] {
            let (off, middle, full) = (
                response(0.0, formant),
                response(0.5, formant),
                response(1.0, formant),
            );
            assert!(off.abs() < 0.01, "{formant} Hz: {off} dB with no bell");
            assert!(middle > 4.0 && full > middle + 3.0, "{middle} then {full}");
            // Each stands out from what lies under it.
            assert!(full > response(1.0, 500.0) + 6.0);
        }
    }

    /// The level of a drone `under` semitones below `key` against the whole of `samples`.
    fn drone_level(samples: &[f32], key: u8, under: u8) -> f64 {
        db(at(samples, hz(key - under)) / f64::from(rms(samples)))
    }

    #[test]
    fn notes_only_silences_drones_and_cuts_without_losing_the_drone_setting() {
        let mut line = reed(
            BAGPIPE,
            &[
                ("notes_only", 1.0),
                ("drone", 1.0),
                ("technique", 1.0),
                ("key_noise", 0.0),
            ],
        );
        let first = line.render(48_000, &[on(0, 62)]);
        assert_eq!(
            first,
            reed(BAGPIPE, &[("key_noise", 0.0)]).render(48_000, &[on(0, 62)])
        );
        let slur = line.render(48_000, &[on(0, 64)]);
        assert!(at(&slur[100..960], hz(69)) < 0.3 * f64::from(rms(&slur[12_000..])));
        assert!(drone_level(&slur[24_000..], 62, 12) < -50.0);
        line.set_param("notes_only", 0.0);
        let restored = line.render(96_000, &[]);
        assert!(drone_level(&restored[48_000..], 62, 12) > -24.0);
    }

    #[test]
    fn the_bag_feeds_a_bass_and_two_tenors_and_none_when_they_are_stopped() {
        for key in [57_u8, 69] {
            let audio = |drone: f32| {
                let settings = [("drone", drone), ("breath_noise", 0.0)];
                reed(BAGPIPE, &settings).render(144_000, &[on(0, key)])[24_000..].to_vec()
            };
            let (none, some, full) = (audio(0.0), audio(0.55), audio(1.0));
            for under in [24_u8, 12] {
                let [none, some, full] =
                    [&none, &some, &full].map(|audio| drone_level(audio, key, under));
                assert!(none < -70.0, "{key} -{under}: {none:.1} dB with none");
                assert!(some > -24.0, "{key} -{under}: {some:.1} dB at the default");
                assert!(full > some + 2.0, "{key} -{under}: {some:.1} to {full:.1}");
            }
        }
    }

    #[test]
    fn the_two_tenors_beat_and_the_bass_does_not() {
        // 3.6 cents apart at 220 Hz: a beat about every two seconds.
        let settings = [("drone", 1.0), ("breath_noise", 0.0)];
        let audio = reed(BAGPIPE, &settings).render(48_000 * 7, &[on(0, 69)]);
        let settled = &audio[48_000..];
        let over = |hz: f64| -> (f64, f64) {
            settled
                .chunks(9_600)
                .map(|chunk| at(chunk, hz))
                .fold((f64::MAX, 0.0), |(low, high), level| {
                    (low.min(level), high.max(level))
                })
        };
        let (low, high) = over(220.0);
        assert!(high > 3.0 * low, "tenors swing {low:.4} to {high:.4}");
        let (low, high) = over(110.0);
        assert!(high < 1.25 * low, "the bass swings {low:.4} to {high:.4}");
        // Two lines, 3.6 cents apart, either side of true.
        let near = |cents: f64| goertzel(settled, RATE, 220.0 * (cents / 1200.0).exp2());
        assert!(near(f64::from(-TENORS_APART)) > 1.5 * near(0.0));
        assert!(near(f64::from(TENORS_APART)) > 1.5 * near(0.0));
    }

    #[test]
    fn the_tenors_stand_either_side_and_the_bass_between_them() {
        let settings = [("drone", 1.0), ("breath_noise", 0.0)];
        let (left, right) = reed(BAGPIPE, &settings).render_stereo(48_000 * 4, &[on(0, 69)]);
        let side: Vec<f32> = left.iter().zip(&right).map(|(l, r)| r - l).collect();
        let mid: Vec<f32> = left.iter().zip(&right).map(|(l, r)| r + l).collect();
        let share = |hz: f64| at(&side[48_000..], hz) / at(&mid[48_000..], hz);
        assert!(share(110.0) < 0.02, "the bass leans {:.3}", share(110.0));
        let apart = f64::from(TENORS_APART) / 1200.0;
        // The flat tenor on one side and the sharp one on the other.
        let lean =
            |hz: f64| goertzel(&left[48_000..], RATE, hz) / goertzel(&right[48_000..], RATE, hz);
        let (flat, sharp) = (lean(220.0 * (-apart).exp2()), lean(220.0 * apart.exp2()));
        assert!(flat > 1.3 && sharp < 0.77, "{flat:.2} and {sharp:.2}");
    }

    #[test]
    fn a_shanais_drone_waits_for_a_quarter_of_the_control_and_a_duduk_has_none() {
        let level = |kind: f32, drone: f32| {
            let settings = [("drone", drone), ("breath_noise", 0.0)];
            drone_level(&held(kind, 69, &settings), 69, 12)
        };
        assert!(level(SHANAI, 0.25) < -65.0);
        let (gentle, full) = (level(SHANAI, 0.55), level(SHANAI, 1.0));
        assert!((-45.0..-12.0).contains(&gentle), "{gentle:.1} dB");
        assert!(full > gentle + 4.0, "{gentle:.1} to {full:.1} dB");
        assert!(level(DUDUK, 1.0) < -60.0, "{:.1} dB", level(DUDUK, 1.0));
    }

    #[test]
    fn a_drone_stays_where_the_phrase_began_until_the_next_one() {
        let mut pipes = reed(BAGPIPE, &[("drone", 1.0), ("breath_noise", 0.0)]);
        let bass = |audio: &[f32], key: u8| at(audio, hz(key - 24));
        pipes.render(24_000, &[on(0, 57)]);
        // Slurred up a tone, and then tongued up another with the usual gap: still the A's.
        let slurred = pipes.render(48_000, &[on(0, 59)]);
        let apart = pipes.render(48_000, &[off(0, 59), off(0, 57), on(3_000, 61)]);
        for (audio, key) in [(&slurred, 59), (&apart, 61)] {
            let (root, own) = (bass(&audio[14_400..], 57), bass(&audio[14_400..], key));
            assert!(root > 8.0 * own, "{key}: root {root:.5}, own {own:.5}");
        }
        // The bag let down for half a second: another phrase, another tonic.
        let next = pipes.render(96_000, &[off(0, 61), on(24_000, 62)]);
        let (old, new) = (bass(&next[48_000..], 57), bass(&next[48_000..], 62));
        assert!(new > 8.0 * old, "old {old:.5}, new {new:.5}");
    }

    #[test]
    fn a_new_phrase_over_drones_still_dying_away_slides_them_without_a_click() {
        let mut pipes = reed(
            BAGPIPE,
            &[("drone", 1.0), ("release", 0.6), ("key_noise", 0.0)],
        );
        pipes.render(48_000, &[on(0, 57)]);
        let steps = |audio: &[f32]| crate::test_support::max_step(audio);
        let steady = steps(&pipes.render(24_000, &[]));
        pipes.render(16_800, &[off(0, 57)]);
        let next = pipes.render(48_000, &[on(0, 62)]);
        assert!(
            steps(&next) < 3.0 * steady,
            "{} over {steady}",
            steps(&next)
        );
        assert!(at(&next[24_000..], hz(38)) > 8.0 * at(&next[24_000..], hz(33)));
    }

    #[test]
    fn the_drones_die_with_the_bag() {
        let mut pipes = reed(BAGPIPE, &[("drone", 1.0)]);
        let sounding = pipes.render(48_000, &[on(0, 57)]);
        let after = pipes.render(48_000, &[off(0, 57)]);
        let from = level(&sounding[24_000..]);
        let falling: Vec<f64> = after.chunks(4_800).map(level).collect();
        assert!(falling[1] < from - 6.0 && falling[1] > from - 60.0);
        assert!(falling[9] < -100.0, "{falling:.0?}");
        assert_eq!(pipes.instrument.active_voices(), 0);
        // A drone turned up under a held note comes in, and turned down goes.
        pipes.set_param("drone", 0.0);
        let none = pipes.render(48_000, &[on(0, 57)]);
        pipes.set_param("drone", 1.0);
        let some = pipes.render(48_000, &[]);
        assert!(at(&some[24_000..], hz(33)) > 100.0 * at(&none[24_000..], hz(33)));
    }

    /// How much the grace note above a slur from 62 to 64 sounds in the first eighteen
    /// milliseconds of it, against the note itself once it has settled.
    fn cut_heard(kind: f32, technique: f32, above: u8) -> f64 {
        let mut line = reed(kind, &[("technique", technique), ("key_noise", 0.0)]);
        line.render(24_000, &[on(0, 62)]);
        let slur = line.render(24_000, &[on(0, 64)]);
        at(&slur[100..960], hz(64 + above)) / f64::from(rms(&slur[12_000..]))
    }

    #[test]
    fn a_piper_parts_slurred_notes_with_a_cut_and_a_shanai_only_when_asked() {
        let plain = cut_heard(DUDUK, 0.0, 5);
        for technique in [0.0, 1.0, 2.0] {
            let cut = cut_heard(BAGPIPE, technique, 5);
            assert!(cut > 0.3 && cut > 2.0 * plain, "{cut:.2} over {plain:.2}");
        }
        for kind in [SHANAI, DUDUK] {
            let (normal, asked) = (cut_heard(kind, 0.0, 2), cut_heard(kind, 1.0, 2));
            assert!(asked > 1.15 * normal, "{asked:.2} over {normal:.2}");
        }
    }

    #[test]
    fn a_cut_is_over_in_eighteen_to_twenty_eight_milliseconds() {
        let mut lengths = Vec::new();
        for seed in 0..200_u32 {
            let mut voice = Voice {
                key: 64.0,
                ..Voice::default()
            };
            voice.cut(62.0, seed.wrapping_mul(0x9E37_79B9));
            assert_eq!(voice.cut_pitch, 69.0);
            assert!((0.018..=0.028).contains(&voice.cut), "{} s", voice.cut);
            lengths.push(voice.cut);
        }
        lengths.sort_by(f32::total_cmp);
        assert!(lengths[199] - lengths[0] > 0.007, "no two are alike");
        // And the note is on its own pitch straight after.
        let mut pipes = reed(BAGPIPE, &[]);
        pipes.render(24_000, &[on(0, 62)]);
        let slur = pipes.render(24_000, &[on(0, 64)]);
        let after = &slur[2_400..7_200];
        assert!(at(after, hz(64)) > 5.0 * at(after, hz(69)));
        let cents = cents_off(&slur[9_600..], hz(64));
        assert!(cents.abs() < 1.5, "{cents:.2} cents");
    }

    #[test]
    fn a_repeated_note_on_a_bag_is_parted_by_a_cut_too() {
        let mut pipes = reed(BAGPIPE, &[]);
        pipes.render(24_000, &[on(0, 64)]);
        let again = pipes.render(24_000, &[on(0, 64)]);
        assert_eq!(pipes.instrument.active_voices(), 1);
        let (during, after) = (&again[100..960], &again[12_000..12_860]);
        assert!(at(during, hz(69)) > 5.0 * at(after, hz(69)));
    }

    /// Where a slur from 62 to 69 has got to between two frames, in hertz, by its period.
    fn sliding(kind: f32, glide: f32, from: usize, to: usize) -> f64 {
        let mut line = reed(kind, &[("glide", glide), ("breath_noise", 0.0)]);
        line.render(24_000, &[on(0, 62)]);
        let slur = line.render(48_000, &[on(0, 69)]);
        (0..=140)
            .map(|step| hz(60) * (f64::from(step) / 120.0).exp2())
            .max_by(|a, b| {
                let comb = |hz: f64| at(&slur[from..to], hz) + at(&slur[from..to], 2.0 * hz);
                comb(*a).total_cmp(&comb(*b))
            })
            .unwrap()
    }

    #[test]
    fn lips_slide_to_a_slurred_note_in_the_time_they_are_given_and_a_chanters_fingers_jump() {
        // Seventy milliseconds in, of a slide given four tenths of a second.
        let part_way = sliding(SHANAI, 0.4, 2_400, 4_320);
        assert!(
            part_way > hz(62) * 1.03 && part_way < hz(69) * 0.98,
            "a slow slide is at {part_way:.0} Hz"
        );
        for (kind, glide) in [(SHANAI, 0.0), (SHANAI, 0.04), (BAGPIPE, 0.4)] {
            let there = sliding(kind, glide, 2_400, 4_320);
            assert!((there / hz(69) - 1.0).abs() < 0.02, "at {there:.0} Hz");
        }
        let there = sliding(SHANAI, 0.4, 28_800, 38_400);
        assert!((there / hz(69) - 1.0).abs() < 0.01, "ends at {there:.0} Hz");
    }

    #[test]
    fn a_vibrato_blooms_on_the_lips_and_a_finger_shakes_less() {
        let spread = |kind: f32, vibrato: f32, from: usize| {
            let audio = reed(kind, &[("vibrato", vibrato)]).render(96_000, &[on(0, 69)]);
            let sidebands = |samples: &[f32]| {
                let carrier = at(samples, 440.0);
                (45..=60)
                    .map(|tenths| at(samples, 440.0 + f64::from(tenths) * 0.1) / carrier)
                    .fold(0.0, f64::max)
            };
            sidebands(&audio[from..from + 48_000])
        };
        let (still, swayed) = (spread(SHANAI, 0.0, 48_000), spread(SHANAI, 0.4, 48_000));
        assert!(
            swayed > 0.3 && swayed > 10.0 * still,
            "{still:.3} {swayed:.3}"
        );
        assert!(spread(BAGPIPE, 0.4, 48_000) < 0.6 * swayed);
        // The first tenth of a second is straight.
        let audio = reed(SHANAI, &[("vibrato", 0.4)]).render(48_000, &[on(0, 69)]);
        let cents = cents_off(&audio[2_400..9_600], 440.0);
        assert!(cents.abs() < 6.0, "{cents:.1} cents as it starts");
    }

    #[test]
    fn a_flutter_shakes_the_breath_two_dozen_times_a_second() {
        for (name, kind, ..) in REEDS {
            let swing = |technique: f32| {
                let audio = held(kind, 69, &[("technique", technique)]);
                let levels: Vec<f32> = audio.chunks(240).map(rms).collect();
                let mean = levels.iter().sum::<f32>() / levels.len() as f32;
                let level = |hz: f64| {
                    let off: Vec<f32> = levels.iter().map(|level| level / mean - 1.0).collect();
                    goertzel(&off, 200.0, hz)
                };
                (20..=28).map(|hz| level(hz.into())).fold(0.0, f64::max)
            };
            let (plain, fluttered) = (swing(0.0), swing(2.0));
            assert!(
                fluttered > 0.15 && fluttered > 5.0 * plain,
                "{name}: {plain:.3} then {fluttered:.3}"
            );
            let audio = held(kind, 69, &[("technique", 2.0)]);
            let cents = cents_off(&audio, 440.0);
            assert!(cents.abs() < 4.0, "{name}: {cents:.2} cents");
        }
    }

    #[test]
    fn every_reed_and_technique_plays_the_phrase_at_the_packs_loudness() {
        let id = "auris.physical.bagpipe";
        for (name, kind, ..) in REEDS {
            for (technique, way) in TECHNIQUES.iter().enumerate() {
                let mut instrument = Physical::new(Model::Bagpipe);
                instrument.set_param_by_key("instrument", kind);
                instrument.set_param_by_key("technique", technique as f32);
                let audio = render(&mut instrument, &phrase(id));
                let lufs = auris_dsp::loudness::integrated_lufs(&audio).unwrap();
                let top = 20.0 * audio.iter_channels().map(peak).fold(0.0, f32::max).log10();
                println!("{name} {way}: {lufs:.2} LUFS, peak {top:.2} dBFS");
                assert!((lufs + 23.0).abs() < 0.25, "{name} {way}: {lufs:.2} LUFS");
                assert!(top < -1.5, "{name} {way} peaks at {top:.2} dBFS");
            }
        }
    }

    #[test]
    fn a_harder_breath_is_louder_and_brighter() {
        for (name, kind, ..) in REEDS {
            let take = |velocity: f32| {
                let audio = reed(kind, &[]).render(48_000, &[NoteEvent::note_on(0, 64, velocity)]);
                let settled = audio[24_000..].to_vec();
                let slope: Vec<f32> = settled.windows(2).map(|w| w[1] - w[0]).collect();
                (level(&settled), rms(&slope) / rms(&settled))
            };
            let ((soft, dark), (loud, bright)) = (take(0.25), take(1.0));
            assert!(
                (5.0..22.0).contains(&(loud - soft)),
                "{name}: {soft:.1} to {loud:.1} dB"
            );
            assert!(bright > 1.02 * dark, "{name}: {dark:.3} to {bright:.3}");
        }
    }

    #[test]
    fn more_breath_noise_is_more_air_between_the_harmonics() {
        for (name, kind, ..) in REEDS {
            let air = |noise: f32| {
                let audio = held(kind, 72, &[("breath_noise", noise)]);
                let near =
                    [-9.0, -4.0, 0.0, 4.0, 9.0].map(|off| at(&audio, hz(72) * 1.5 + off).powi(2));
                near.iter().sum::<f64>().sqrt() / f64::from(rms(&audio))
            };
            assert!(air(1.0) > 4.0 * air(0.1), "{name}");
        }
    }

    #[test]
    fn a_shanai_player_breathes_and_a_bag_never_has_to() {
        let quietest = |kind: f32| {
            let settings = [("breathing", 1.0), ("lung_capacity", 1.0)];
            let audio = reed(kind, &settings).render(48_000 * 12, &[on(0, 69)]);
            let full = level(&audio[24_000..48_000]);
            let quietest = audio[24_000..].chunks(2_400).map(level).fold(0.0, f64::min);
            quietest - full
        };
        assert!(quietest(SHANAI) < -20.0, "the shanai never breathed");
        let bag = quietest(BAGPIPE);
        assert!(bag > -2.0, "the bag let the note fall by {bag:.1} dB");
    }

    #[test]
    fn the_arm_wavers_a_little_and_never_far() {
        let mut bag = Bag::default();
        let seconds = TICK as f32 / 48_000.0;
        let pressures: Vec<f32> = (0..45_000)
            .map(|_| {
                bag.tick(0.3, seconds);
                bag.pressure
            })
            .collect();
        let settled = &pressures[3_000..];
        let low = settled.iter().copied().fold(f32::MAX, f32::min);
        let high = settled.iter().copied().fold(f32::MIN, f32::max);
        assert!(high - low > 0.004, "{low}..{high}: nobody is squeezing");
        assert!(low > 0.96 && high < 1.04, "{low}..{high}");
        // A pipe that suddenly draws more lets the bag down, until the arm makes it good.
        let before = bag.pressure;
        bag.tick(0.8, seconds);
        assert!(bag.pressure < before - 0.01);
        assert!((0..3_000).any(|_| {
            bag.tick(0.8, seconds);
            bag.pressure > before - 0.005
        }));
    }

    #[test]
    fn nothing_depends_on_the_block_size() {
        for (name, kind, ..) in REEDS {
            for technique in [0.0, 1.0, 2.0] {
                let events = [
                    on(73, 60),
                    on(1_301, 67),
                    NoteEvent::PitchBend {
                        frame: 2_000,
                        semitones: 0.5,
                    },
                    off(3_333, 67),
                    off(5_100, 60),
                    on(20_017, 64),
                ];
                let takes = [32, 250, 1_024].map(|block| {
                    let settings = [("technique", technique), ("drone", 0.9), ("vibrato", 0.3)];
                    let instrument = instrument(kind, &settings);
                    Rig::new(Box::new(instrument), RATE, block, 2).render_stereo(24_000, &events)
                });
                assert!(peak(&takes[0].0) > 0.0);
                assert!(
                    takes[0] == takes[1] && takes[0] == takes[2],
                    "{name} in technique {technique}"
                );
            }
        }
    }

    #[test]
    fn nothing_allocates_while_it_plays() {
        for (name, kind, ..) in REEDS {
            let mut instrument = instrument(kind, &[("drone", 1.0)]);
            instrument.prepare(&PrepareContext::new(RATE, 256, 2));
            let mut buffer = AudioBuffer::stereo(256, RATE);
            let ctx = ProcessContext::realtime(RATE, 256, 0, 120.0, true);
            let id = |key: &str| instrument.descriptor_for_key(key).unwrap().id;
            let [quality, choice, technique, drone, legato] =
                ["quality", "instrument", "technique", "drone", "legato"].map(id);
            let allocations = count_allocations(|| {
                for step in 0..90_u8 {
                    instrument.set_param(quality, f32::from(step % 3));
                    instrument.set_param(technique, f32::from(step % 3));
                    instrument.set_param(drone, f32::from(step % 5) * 0.25);
                    instrument.set_param(legato, f32::from(step / 45));
                    if step % 7 == 0 {
                        instrument.set_param(choice, f32::from(step % 3));
                    }
                    let key = 30 + step;
                    instrument.process(&[on(0, key), off(200, key - 2)], &mut buffer, &ctx);
                }
                instrument.process(&[NoteEvent::AllSoundOff { frame: 50 }], &mut buffer, &ctx);
                instrument.process(&[], &mut buffer, &ctx);
                instrument.reset();
            });
            assert_eq!(allocations, 0, "{name}");
        }
    }

    #[test]
    fn every_key_and_bend_is_finite_and_bounded_at_every_rate() {
        for rate in [8_000.0, 22_050.0, 44_100.0, 96_000.0, 192_000.0] {
            for (name, kind, ..) in REEDS {
                for key in [0_u8, 21, 45, 69, 96, 127] {
                    let settings = [
                        ("drone", 1.0),
                        ("pressure", 1.0),
                        ("bell_tone", 1.0),
                        ("breath_noise", 1.0),
                        ("vibrato", 0.6),
                    ];
                    let bend = |part: f64, semitones: f32| NoteEvent::PitchBend {
                        frame: (rate * part) as u32,
                        semitones,
                    };
                    let mut rig = Rig::new(Box::new(instrument(kind, &settings)), rate, 256, 2);
                    let audio = rig.render(
                        (rate * 0.3) as usize,
                        &[
                            NoteEvent::note_on(0, key, 1.0),
                            bend(0.1, 24.0),
                            bend(0.2, -24.0),
                        ],
                    );
                    assert!(
                        audio.iter().all(|sample| sample.is_finite()) && peak(&audio) < 2.0,
                        "{name} {key} at {rate} Hz peaks at {}",
                        peak(&audio)
                    );
                }
            }
        }
    }

    #[test]
    fn nonsense_from_the_host_is_survived() {
        let keys: Vec<_> = descriptors().iter().map(|p| p.key.to_string()).collect();
        for rate in [8_000.0, 192_000.0] {
            for value in [f32::NAN, f32::INFINITY, f32::NEG_INFINITY, 1.0e30] {
                let mut instrument = Physical::new(Model::Bagpipe);
                instrument.prepare(&PrepareContext::new(rate, 256, 2));
                let mut buffer = AudioBuffer::stereo(256, rate);
                let ctx = ProcessContext::realtime(rate, 256, 0, 120.0, true);
                for key in &keys {
                    instrument.set_param_by_key(key, value);
                    let events = [
                        NoteEvent::PitchBend {
                            frame: 10,
                            semitones: value,
                        },
                        NoteEvent::note_on(20, 72, value),
                        on(30, 60),
                    ];
                    instrument.process(&events, &mut buffer, &ctx);
                    let finite = buffer
                        .iter_channels()
                        .all(|channel| channel.iter().all(|sample| sample.is_finite()));
                    assert!(finite, "{key} at {value}, {rate} Hz");
                }
            }
        }
    }

    #[test]
    fn a_reset_instrument_plays_its_first_phrase_again() {
        for (name, kind, ..) in REEDS {
            let mut rig = reed(kind, &[("drone", 0.8), ("vibrato", 0.3)]);
            let events = [on(0, 60), on(4_000, 64), off(9_000, 64), off(9_000, 60)];
            let first = rig.render_stereo(14_000, &events);
            rig.instrument.reset();
            assert!(first == rig.render_stereo(14_000, &events), "{name}");
        }
    }

    #[test]
    fn a_change_of_instrument_waits_for_the_next_note() {
        let mut line = reed(DUDUK, &[]);
        let before = line.render(24_000, &[on(0, 62)]);
        line.set_param("instrument", SHANAI);
        let kept = line.render(24_000, &[]);
        assert!((level(&kept) - level(&before[12_000..])).abs() < 1.0);
        assert!(at(&kept, hz(62) * 3.0) > 3.0 * at(&kept, hz(62) * 2.0));
        let next = line.render(48_000, &[off(0, 62), on(12_000, 62)]);
        let next = &next[24_000..];
        assert!(at(next, hz(62) * 2.0) > 0.2 * at(next, hz(62) * 3.0));
    }

    #[test]
    fn oversampling_keeps_a_high_note_clean() {
        // Everything between the harmonics of a loud high note is what has folded back.
        let grit = |quality: f32| {
            let settings = [
                ("quality", quality),
                ("breath_noise", 0.0),
                ("pressure", 1.0),
            ];
            let audio = held(BAGPIPE, 86, &settings);
            let between: f64 = (0..5)
                .map(|n| band_amplitude(&audio, RATE, hz(86) * (f64::from(n) + 0.5)).powi(2))
                .sum();
            db(between.sqrt() / f64::from(rms(&audio)))
        };
        let (draft, standard) = (grit(0.0), grit(1.0));
        assert!(
            standard < -50.0 && standard <= draft + 1.0,
            "{draft:.1} dB in draft, {standard:.1} dB standard"
        );
    }
}
