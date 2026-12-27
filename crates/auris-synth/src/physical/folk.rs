//! Japanese and folk plucked strings: a koto, a shamisen and a ukulele.
//!
//! The three are the same machine as a guitar, a string held aside and let go over a body, and
//! differ in every part of it. What sets each apart is written here as numbers in a `Build`:
//!
//! * A **koto** has thirteen strings of one gauge at one tension, tuned by where the movable
//!   bridges stand, over a hollowed paulownia log. An ivory *tsume* plucks them hard against
//!   the end bridge, so the note starts bright, scrapes a little, and rings for a long time in
//!   two stages: the plane across the board drains through the bridge, and the plane along it
//!   sings on underneath. The left hand bends a ringing note by pressing the string behind its
//!   bridge, which takes the time a hand takes: *oshi-de*.
//! * A **shamisen** stands on a drum. A wide *bachi* plucks the string and strikes the skin in
//!   the one stroke, the skin barks and is gone, and the string goes on buzzing.
//! * A **ukulele** has soft nylon strings that lose their upper partials within a few
//!   hundredths of a second, plucked by the flesh of a finger far from the bridge.
//!
//! Held aside on its pick, a string pushes on its bridge, and the body is relieved of that push
//! as the string leaves: a step, which rings a board or a skin at its lowest resonances under
//! any note, and is in `preload`. A pick that lands on the body as well does so as the string
//! leaves it, which is when neither can take away from what the other rings.
//!
//! The buzz is *sawari*. Beside the nut the string passes a hair above a shallow ridge, and
//! each time it swings down it grazes it. The ridge can only push, so it is not linear and
//! cannot be put into the partials: it is solved against them sample by sample, for as long as
//! the string can still reach. Each graze takes motion from the low partials, which are what
//! carries the string down there, and gives some of it back to every partial that moves beside
//! the nut, which are the high ones. That is why the shimmer goes on after the pluck's own
//! brightness has died. What the ridge gives back is drawn from what it was given and nothing
//! else, so no setting of it can make a string louder than it was plucked.
//!
//! None of the numbers were fitted to recordings. They are chosen to be plausible for
//! instruments of these sizes and materials, and held by tests to what the instruments do.

use std::borrow::Cow;
use std::f32::consts::{PI, TAU};

use auris_core::motion::{MOTION_BODY, MOTION_PARTIALS, MOTION_POINTS, MOTION_SCOPE, MotionVoice};
use auris_core::{ParamDescriptor, ParamUnit};

use super::bars::Impact;
use super::body::{self, BodySpec, Radiator, seeded};
use super::preload::Preload;
use super::rotors::{Point, Rotor, Rotors, decay_rate, pole};
use super::strings::{Losses, fretted, material, partial_ratio, pluck_share, release_rolloff};
use super::{
    Declick, Engine, Mute, Note, Performance, Quality, TICK, blow_scope, hertz, touch_position,
};
use crate::ParamBank;

const P_INSTRUMENT: u32 = 0;
const P_HARDNESS: u32 = 1;
const P_POSITION: u32 = 2;
const P_DECAY: u32 = 3;
const P_DAMPING: u32 = 4;
const P_SAWARI: u32 = 5;
const P_BODY: u32 = 6;
const P_PICK_NOISE: u32 = 7;
const P_RELEASE: u32 = 8;
const P_TECHNIQUE: u32 = 9;

const INSTRUMENTS: &[Cow<'static, str>] = &[
    Cow::Borrowed("Koto"),
    Cow::Borrowed("Shamisen"),
    Cow::Borrowed("Ukulele"),
];
const TECHNIQUES: &[Cow<'static, str>] = &[
    Cow::Borrowed("Normal"),
    Cow::Borrowed("Harmonics"),
    Cow::Borrowed("Tremolo"),
];

/// Index of the shamisen among the builds: the one whose nut is cut to buzz.
const SHAMISEN: usize = 1;
/// Instruments in the family.
const KINDS: usize = 3;

/// Default damping, at which the decay control means what it says.
const DAMPING: f32 = 0.22;
/// Default level of the pick's own noise, at which a `Build`'s levels are written.
const PICK_NOISE: f32 = 0.35;
/// Where the Sawari control begins to cut a ridge into a koto's or a ukulele's nut, neither of
/// which has one.
const SAWARI_ADDED_FROM: f32 = 0.65;

/// Most partials of the plane across the body, and how many also move along it.
const PARTIALS: usize = 112;
const PAIRED: usize = 40;
const ROTORS: usize = PARTIALS + PAIRED;
/// The highest partial kept, as a share of the sample rate. The ridge drives every one of
/// them, and the top of the band is left clear for what it makes.
const BAND: f32 = 0.38;
/// The highest partial kept at any rate, in hertz.
const TOP_HZ: f32 = 16_000.0;
/// How much of the plane along the body reaches the bridge.
const ALONG: f32 = 0.34;
/// Below this a voice's phasors are taken to have stopped.
const FLOOR: f32 = 3.0e-6;
/// Scale of the picture a frontend draws.
const DISPLAY: f32 = 0.05;
/// How far a player goes toward evening out a note the body favours or refuses.
const EVENING: f32 = 0.6;

/// How long a harmonic's touching finger stays on the string, how fast it stops a partial with
/// all of its motion there, as the time to lose sixty decibels, and how wide it is as a share
/// of the string; all in seconds but the last.
const TOUCH: f32 = 0.06;
const TOUCH_GRIP: f32 = 0.03;
const TOUCH_WIDTH: f32 = 0.02;
/// How fast a string dies once it is plucked again, as the time to lose sixty decibels: the
/// pick rests on it before the new note leaves.
const RESTRIKE: f32 = 0.09;

/// Strokes a second of a tremolo, the slowest and the fastest a note is given, and how far each
/// stroke wanders from its time and its strength.
const TREMOLO_HZ: (f32, f32) = (9.6, 11.4);
const TREMOLO_JITTER: f32 = 0.12;
const TREMOLO_SCATTER: f32 = 0.22;
/// How hard a tremolo's strokes are against a single pluck, and the up strokes against the down.
const TREMOLO_STRENGTH: f32 = 0.72;
const UP_STROKE: f32 = 0.8;
/// How much of the string's motion survives the pick coming back to it.
const PICKED_UP: f32 = 0.45;
/// How much of the noise of a down stroke an up stroke makes: a *sukui* does not reach the skin.
const UP_NOISE: f32 = 0.2;

/// Where the ridge stands, as a share of the sounding length from the nut.
const RIDGE_AT: f32 = 0.032;
/// How far the ideal string held aside by a full pluck near the bridge swings down at the ridge,
/// half a period later, in units of a phasor over its angular frequency: the triangle's height
/// there, `π²/2 · x · (1 - p)`. The ridge's clearance is a share of it.
const RIDGE_REACH: f32 = 0.14;
/// Clearance at the bottom and the top of the control, as shares of that swing. At the bottom
/// even a full pluck passes over.
const GAP: (f32, f32) = (1.2, 0.01);
/// How soft the string lies on the ridge, as the frequency in hertz at which its end would bounce
/// there at [`RIDGE_NOTE`], the power of the note's frequency that rises by, and the most of the
/// sample rate it may be.
///
/// A string laid over a shallow curve is not stopped dead as it is by a fret. Stopped that hard,
/// it gives the most of what it loses to partials past ten kilohertz, which are gone at once:
/// at 3.4 kHz the buzz was no louder than the plain string's own top a third of a second into
/// the note, and the note was nine decibels down. This soft, the band from 1.5 to 5 kHz stands ten
/// to twenty decibels over the plain string's on the lower strings, less higher up, and the note
/// keeps its level to within a few decibels.
const RIDGE_HZ: f32 = 720.0;
const RIDGE_NOTE: f32 = 200.0;
const RIDGE_TRACKING: f32 = 0.2;
const RIDGE_BAND: f32 = 0.1;
/// Length of string that lies on the ridge at once, as a share of the whole: waves much shorter
/// than it are neither felt nor made.
const RIDGE_WIDTH: f32 = 0.008;
/// How much of the energy a graze stores comes back to the string.
const RIDGE_RETURNS: f32 = 0.97;
/// How much of the motion along the body the ridge also meets: it is never quite square to it.
const RIDGE_ALONG: f32 = 0.35;

/// Open strings of a shamisen in *honchoshi*, and of a ukulele with its high G.
const SHAMISEN_STRINGS: [u8; 3] = [48, 53, 60];
const UKULELE_STRINGS: [u8; 4] = [60, 64, 67, 69];

/// What differs between the instruments and is not a control.
struct Build {
    body: &'static BodySpec,
    /// The open strings, or none where each note has a string of its own length.
    strings: &'static [u8],
    /// Inharmonicity at middle C on an open string.
    stiffness: f32,
    /// What multiplies the decay control, and the power of frequency by which higher notes die
    /// sooner.
    sustain: f32,
    tracking: f32,
    /// Factors on the material's internal friction and bending loss, and what the string loses
    /// besides as the square of frequency, in nepers a second at a kilohertz.
    friction: f32,
    bending: f32,
    viscous: f32,
    /// How much faster than the decay control the plane across the body dies, and how much
    /// slower the plane along it: the two stages of the note.
    planes: (f32, f32),
    /// How much the body's own resonances drain the plane across it.
    bridge: f32,
    /// How far along the string the planes are apart in tune.
    split: f32,
    /// The angle the string leaves at, away from straight across the body, in radians.
    angle: f32,
    /// The power that takes the position control to this instrument's own picking place. Every
    /// power leaves the middle of the string at the middle of the string.
    place: f32,
    /// The corner of the release at no hardness, in hertz, and how many times higher at full.
    corner: (f32, f32),
    /// How much of a blow there is in the pluck: the share of the motion that starts as
    /// velocity where the pick is.
    edge: f32,
    /// How long the string takes to leave the softest contact, in seconds.
    leave: f32,
    /// The contact's noise: its level, its band, and how long it lasts.
    scrape: (f32, (f32, f32), f32),
    /// The blow on the body: its force, and how long it takes.
    thump: (f32, f32),
    /// Cents a full pluck pulls the string sharp.
    glide: f32,
    /// How long a bend takes to arrive, in seconds: a left hand leaning on a string behind its
    /// bridge, or a finger pushing one aside.
    press: f32,
    /// Level at the output, so that all three stand where the rest of the instruments do.
    gain: f32,
}

const BUILDS: [Build; KINDS] = [
    Build {
        body: &body::KOTO,
        strings: &[],
        stiffness: 2.0e-5,
        sustain: 1.0,
        tracking: 0.45,
        friction: 1.6,
        bending: 1.0,
        viscous: 0.5,
        planes: (1.6, 0.6),
        bridge: 0.004,
        split: 3.5e-4,
        angle: 0.55,
        place: 1.195,
        corner: (1_100.0, 10.0),
        edge: 0.07,
        leave: 0.000_8,
        scrape: (0.30, (2_200.0, 7_000.0), 0.004),
        thump: (0.05, 0.002_5),
        glide: 4.0,
        press: 0.022,
        gain: 1.0,
    },
    Build {
        body: &body::SHAMISEN,
        strings: &SHAMISEN_STRINGS,
        stiffness: 3.0e-5,
        sustain: 0.36,
        tracking: 0.35,
        friction: 1.4,
        bending: 0.7,
        viscous: 0.35,
        planes: (1.5, 0.8),
        bridge: 0.004,
        split: 5.0e-4,
        angle: 0.3,
        place: 1.1,
        corner: (1_300.0, 8.0),
        edge: 0.10,
        leave: 0.000_7,
        scrape: (0.55, (500.0, 4_200.0), 0.007),
        thump: (0.75, 0.002_2),
        glide: 7.0,
        press: 0.010,
        gain: 1.317,
    },
    Build {
        body: &body::UKULELE,
        strings: &UKULELE_STRINGS,
        stiffness: 6.0e-5,
        sustain: 0.42,
        tracking: 0.5,
        friction: 4.5,
        bending: 1.8,
        viscous: 4.2,
        planes: (1.35, 0.8),
        bridge: 0.006,
        split: 4.0e-4,
        angle: 0.45,
        place: 0.545,
        corner: (470.0, 9.0),
        edge: 0.0,
        leave: 0.002_0,
        scrape: (0.095, (320.0, 2_400.0), 0.005),
        thump: (0.14, 0.003_5),
        glide: 3.0,
        press: 0.010,
        gain: 1.188,
    },
];

pub(super) fn descriptors() -> Vec<ParamDescriptor> {
    vec![
        ParamDescriptor::new(P_INSTRUMENT, "instrument", "Instrument", 0.0, 2.0, 0.0)
            .with_choices(INSTRUMENTS),
        ParamDescriptor::percent(P_HARDNESS, "hardness", "Pluck Hardness", 0.58),
        ParamDescriptor::new(P_POSITION, "position", "Pluck Position", 0.04, 0.5, 0.13)
            .with_unit(ParamUnit::Percent),
        ParamDescriptor::new(P_DECAY, "decay", "Decay", 0.3, 16.0, 6.5)
            .with_unit(ParamUnit::Seconds),
        ParamDescriptor::percent(P_DAMPING, "damping", "Damping", DAMPING),
        ParamDescriptor::percent(P_SAWARI, "sawari", "Sawari Buzz", 0.45).with_description(
            "How closely the string grazes the ridge at the nut. The shamisen's own buzz; \
             above 65% it is added to the koto and the ukulele too.",
        ),
        ParamDescriptor::percent(P_BODY, "body", "Body Resonance", 0.85),
        ParamDescriptor::percent(P_PICK_NOISE, "pick_noise", "Bachi & Pick Click", PICK_NOISE),
        ParamDescriptor::new(P_RELEASE, "release", "Release", 0.02, 2.0, 0.22)
            .with_unit(ParamUnit::Seconds),
        ParamDescriptor::new(P_TECHNIQUE, "technique", "Technique", 0.0, 2.0, 0.0)
            .with_choices(TECHNIQUES)
            .with_description(
                "Normal plucks once, Harmonics touches the middle of a string an octave lower, \
                 Tremolo picks back and forth for as long as the key is held.",
            ),
    ]
}

/// How the right hand plays, and what the left one does.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum Technique {
    #[default]
    Normal,
    Harmonics,
    Tremolo,
}

impl Technique {
    fn from_value(value: f32) -> Self {
        match value.round() as i32 {
            i32::MIN..=0 => Self::Normal,
            1 => Self::Harmonics,
            _ => Self::Tremolo,
        }
    }
}

#[derive(Clone, Copy, Debug, Default)]
struct Settings {
    kind: usize,
    hardness: f32,
    position: f32,
    decay: f32,
    damping: f32,
    sawari: f32,
    body: f32,
    /// The pick's noise as a multiple of a `Build`'s own levels.
    pick_noise: f32,
    release: f32,
    technique: Technique,
}

impl Settings {
    /// How far the ridge is raised toward the string of instrument `kind`: the control itself on
    /// a shamisen, and on the others only the top of its travel.
    fn ridge(&self, kind: usize) -> f32 {
        if kind == SHAMISEN {
            self.sawari
        } else {
            ((self.sawari - SAWARI_ADDED_FROM) / (1.0 - SAWARI_ADDED_FROM)).clamp(0.0, 1.0)
        }
    }
}

/// How much of partial `order` moves under a fingertip at the middle of the string.
pub(super) fn touched(order: f32) -> f32 {
    let across = PI * order * TOUCH_WIDTH;
    let spread = across.sin() / across;
    0.5 * (1.0 - (PI * order).cos() * spread)
}

/// How far partial `order` moves on the ridge, seen from the bridge end that the picking position
/// is measured from.
fn ridge_shape(order: f32) -> f32 {
    let across = PI * order * RIDGE_WIDTH;
    (PI * order * (1.0 - RIDGE_AT)).sin() * (-0.5 * across * across).exp()
}

/// The ridge beside the nut, and the string that grazes it.
///
/// A penalty spring stands in for the ridge, stiffening as the string is pressed onto it. An
/// explicit spring that stiff could pump energy into what it touches, so what it may give is
/// kept in an account: the string pays in as it is slowed, a little is lost, and no push may
/// give the string more than the account holds.
#[derive(Clone, Debug)]
struct Sawari {
    point: Point,
    /// One unit of a [`Point`]'s displacement, as a share of a full pluck's swing at the ridge.
    unit: f32,
    /// Impulse of one sample at unit compression.
    push: f32,
    /// Clearance, as a share of the same swing.
    gap: f32,
    /// What the ridge holds of the string's energy.
    stored: f32,
    /// Whether the string can still reach the ridge.
    armed: bool,
    /// The largest push of each part of the last period, for the picture.
    trace: [f32; MOTION_SCOPE],
    phase: f32,
    step: f32,
}

impl Default for Sawari {
    fn default() -> Self {
        Self {
            point: Point::default(),
            unit: 0.0,
            push: 0.0,
            gap: f32::INFINITY,
            stored: 0.0,
            armed: false,
            trace: [0.0; MOTION_SCOPE],
            phase: 0.0,
            step: 0.0,
        }
    }
}

impl Sawari {
    fn prepare(&mut self, capacity: usize) {
        self.point.prepare(capacity);
        self.rest();
    }

    /// Forgets the string.
    fn rest(&mut self) {
        self.point.clear();
        self.armed = false;
        self.stored = 0.0;
        self.trace = [0.0; MOTION_SCOPE];
        self.phase = 0.0;
    }

    /// Scales the ridge to a string at `fundamental` whose partials have all been given to the
    /// point.
    fn fit(&mut self, fundamental: f32, rate: f32) {
        let mobility = self.point.mobility().max(1.0e-6);
        let bounce = RIDGE_HZ * (fundamental / RIDGE_NOTE).powf(RIDGE_TRACKING);
        let bounce = TAU * bounce.min(RIDGE_BAND * rate);
        self.unit = TAU * fundamental / RIDGE_REACH;
        self.push = bounce * bounce / (self.unit * mobility * rate);
        self.step = fundamental / rate * MOTION_SCOPE as f32;
    }

    /// Raises the ridge by `amount`, from out of reach at zero.
    fn raise(&mut self, amount: f32) {
        self.gap = if amount > 0.0 {
            GAP.0 * (GAP.1 / GAP.0).powf(amount.min(1.0))
        } else {
            f32::INFINITY
        };
    }

    /// One sample of the string against the ridge.
    #[inline]
    fn graze(&mut self, rotors: &mut Rotors) {
        let compression = (-rotors.displacement(&self.point) * self.unit - self.gap).max(0.0);
        let before = self.phase as usize;
        self.phase += self.step;
        if self.phase >= MOTION_SCOPE as f32 {
            self.phase -= MOTION_SCOPE as f32;
        }
        let slot = (self.phase as usize).min(MOTION_SCOPE - 1);
        if slot != before {
            self.trace[slot] = 0.0;
        }
        if compression <= 0.0 {
            self.stored = 0.0;
            return;
        }
        let wanted = self.push * compression * (1.0 + compression);
        let speed = rotors.velocity(&self.point);
        let mobility = self.point.mobility().max(1.0e-6);
        // An impulse `j` gives the string `j v + j² m / 2`. The most it may be is the one that
        // spends what is stored exactly.
        let most = (-speed
            + (speed * speed + 2.0 * mobility * self.stored)
                .max(0.0)
                .sqrt())
            / mobility;
        let impulse = wanted.min(most).max(0.0);
        if impulse > 0.0 && impulse.is_finite() {
            let given = impulse * speed + 0.5 * impulse * impulse * mobility;
            self.stored = if given < 0.0 {
                self.stored - RIDGE_RETURNS * given
            } else {
                (self.stored - given).max(0.0)
            };
            rotors.knock(&self.point, impulse);
        }
        self.trace[slot] = self.trace[slot].max(compression * (1.0 + compression));
    }
}

/// A single smooth push on the body.
#[derive(Clone, Copy, Debug, Default)]
pub(super) struct Thump {
    level: f32,
    phase: f32,
    step: f32,
}

impl Thump {
    pub(super) fn strike(&mut self, level: f32, seconds: f32, rate: f32) {
        *self = Self {
            level,
            phase: 0.0,
            step: 1.0 / (seconds * rate).max(2.0),
        };
    }

    pub(super) fn is_active(&self) -> bool {
        self.level != 0.0
    }

    #[inline]
    pub(super) fn next(&mut self) -> f32 {
        if self.level == 0.0 {
            return 0.0;
        }
        self.phase += self.step;
        if self.phase >= 1.0 {
            self.level = 0.0;
            return 0.0;
        }
        self.level * (0.5 - 0.5 * (TAU * self.phase).cos())
    }
}

/// Samples a string stays on its pick after the blow on the body has begun, for a blow that
/// takes `seconds` and a string that takes `leaving` samples to leave: it is half gone as the
/// blow is at its hardest.
///
/// The blow rings a mode of the body as a cosine from its own middle, and the bridge relieved
/// of the string's push rings it as a sine from the moment that happens. Together, the two
/// are a quarter of a turn apart in every mode whatever its frequency, and neither can take
/// away from what the other rings. A millisecond apart they cancel in the lowest mode of a
/// shamisen's skin, which then barks 9 dB less with the bachi than it did before the string's
/// push was let go of at all.
pub(super) fn dwell(seconds: f32, leaving: f32, rate: f32) -> u32 {
    (0.5 * (seconds * rate - leaving)).max(0.0).round() as u32
}

/// One stroke of a pick or a finger.
#[derive(Clone, Copy, Debug)]
struct Stroke {
    /// How hard, and how hard a thing: the strength, and the contact from flesh to ivory.
    strength: f32,
    hardness: f32,
    contact: f32,
    /// Which way: down at one, up at minus one.
    way: f32,
    /// How much of the string's motion the contact leaves.
    keeps: f32,
    /// How much of the contact's noise is made.
    noise: f32,
}

#[derive(Clone, Debug, Default)]
struct Voice {
    rotors: Rotors,
    hz: Vec<f32>,
    nepers: Vec<f32>,
    /// Which instrument the note was started on; the control may have moved since.
    kind: usize,
    partials: usize,
    paired: usize,
    /// Where the string sounds, and where the note does: an octave higher for a harmonic.
    pitch: f32,
    fundamental: f32,
    stiffness: f32,
    velocity: f32,
    /// What the player's hand has learnt of the body, as a gain.
    evened: f32,
    contact: f32,
    hardness: f32,
    /// The Bachi & Pick Click control as the note was started.
    noise: f32,
    sounding: bool,
    held: bool,
    pan: f32,
    pan_now: f32,
    /// Samples the string still stays on the pick: it leaves as the blow is at its hardest.
    hold: u32,
    /// How far the string has left the pick, from zero to one.
    attack: f32,
    attack_step: f32,
    /// The steady push the string had on the bridge while the pick held it aside, and how much
    /// of it the pick had let go of by the last sample, from none to all.
    preload: f32,
    released: f32,
    declick: Declick,
    /// Takes up the step a tremolo's stroke makes in a string already sounding.
    taken: Declick,
    mute: Mute,
    last: f32,
    moving: f32,
    plucked: f32,
    /// Energy of the lowest partials at the pluck, and cents they pull the string sharp.
    energy: f32,
    glide: f32,
    /// The bend as the hand has got to it, and cents the phasors are tuned from the note.
    bent: f32,
    tuned: f32,
    /// Extra loss since the string was plucked again as another voice.
    restruck: f32,
    /// Control ticks a harmonic's finger still stays, and whether it has just come off.
    touching: u32,
    lift: bool,
    /// Samples to the next stroke of a tremolo, and strokes played.
    next_stroke: f32,
    strokes: u32,
    seed: u32,
    /// Samples since the last stroke.
    since: u32,
    /// The last stroke's length and strength, for the picture.
    blow: (f32, f32),
    scrape: Impact,
    thump: Thump,
    sawari: Sawari,
}

impl Voice {
    /// Index of partial `n` (from zero) in the plane across the body. Its fellow along the body
    /// is the next one, for the first `paired`.
    fn across(&self, n: usize) -> usize {
        if n < self.paired {
            2 * n
        } else {
            self.paired + n
        }
    }

    fn count(&self) -> usize {
        self.partials + self.paired
    }

    fn low_energy(&self) -> f32 {
        (0..self.partials.min(6))
            .map(|n| {
                let (re, im) = self.rotors.at(self.across(n));
                re * re + im * im
            })
            .sum()
    }

    /// Cents the string's own motion stretches it by.
    fn stretch(&self) -> f32 {
        self.glide * (self.low_energy() / self.energy.max(1.0e-12)).min(1.0)
    }

    fn retune(&mut self, cents: f32, rate: f32) {
        let factor = (cents / 1200.0).exp2();
        for (index, (hz, nepers)) in self
            .hz
            .iter()
            .zip(&self.nepers)
            .enumerate()
            .take(self.partials + self.paired)
        {
            let hz = hz * factor;
            if hz >= rate * 0.49 {
                // Bent out of the band: stopped rather than folded back into it.
                self.rotors.turn(index, 0.0, 0.0);
                continue;
            }
            let (cosine, sine) = pole(hz, *nepers, rate);
            self.rotors.turn(index, cosine, sine);
        }
        self.tuned = cents;
    }

    /// Plucks the string, over whatever it is already doing. Returns the step that makes in what
    /// is heard.
    fn pluck(&mut self, stroke: &Stroke, rate: f32) -> f32 {
        let build = &BUILDS[self.kind];
        let hardness = stroke.hardness.clamp(0.0, 1.0);
        let corner = build.corner.0
            * build.corner.1.powf(hardness)
            * (1.0 + 0.16 * (seeded(self.seed, 7 + self.strokes) - 0.5));
        let amplitude = stroke.strength * self.evened * stroke.way;
        let (sine, cosine) =
            (build.angle * (0.75 + 0.5 * seeded(self.seed, 40 + self.strokes))).sin_cos();
        let mut step = 0.0;
        for n in 0..self.partials {
            let order = (n + 1) as f32;
            let across = self.across(n);
            let rolloff = release_rolloff(self.hz[across], corner);
            let aside = amplitude * pluck_share(order, stroke.contact) * rolloff;
            // A pick is moving when it lets go, and leaves some of that in the string.
            let thrown =
                amplitude * build.edge * (PI * order * stroke.contact).sin() * rolloff * rolloff;
            let (re, im) = self.rotors.at(across);
            let (to_re, to_im) = (
                re * stroke.keeps + thrown * cosine,
                im * stroke.keeps + aside * cosine,
            );
            self.rotors.place(across, to_re, to_im);
            step += to_im - im;
            if n < self.paired {
                let (re, im) = self.rotors.at(across + 1);
                let to_im = im * stroke.keeps + aside * sine;
                self.rotors
                    .place(across + 1, re * stroke.keeps + thrown * sine, to_im);
                step += ALONG * (to_im - im);
            }
        }
        let loud = stroke.strength * stroke.noise;
        let (level, band, seconds) = build.scrape;
        self.scrape.trigger(
            self.seed.wrapping_add(self.strokes.wrapping_mul(0x51C4)),
            level * loud * (0.4 + 0.9 * hardness),
            band.0,
            band.1 * (0.6 + 0.6 * hardness),
            seconds,
            rate,
        );
        let (force, seconds) = build.thump;
        // A faster bachi drives the skin harder than in proportion.
        self.thump
            .strike(force * loud * (0.6 + 0.4 * stroke.strength), seconds, rate);
        self.blow = (
            0.000_6 + build.leave * (1.0 - hardness).powi(2) + 0.5 * seconds,
            stroke.strength,
        );
        self.since = 0;
        self.contact = stroke.contact;
        step * build.gain
    }

    /// The next stroke of a tremolo.
    fn repeat(&mut self, rate: f32) {
        self.strokes = self.strokes.wrapping_add(1);
        let salt = 100 + self.strokes.wrapping_mul(4);
        let up = !self.strokes.is_multiple_of(2);
        let scatter = 1.0 + TREMOLO_SCATTER * (seeded(self.seed, salt) - 0.5);
        let stroke = Stroke {
            strength: self.velocity * TREMOLO_STRENGTH * scatter * if up { UP_STROKE } else { 1.0 },
            hardness: self.hardness * if up { 0.85 } else { 1.0 },
            contact: (self.contact * (1.0 + 0.1 * (seeded(self.seed, salt + 1) - 0.5)))
                .clamp(0.02, 0.5),
            way: if up { -1.0 } else { 1.0 },
            keeps: PICKED_UP,
            noise: self.noise * if up { UP_NOISE } else { 1.0 },
        };
        let contact = self.contact;
        let step = self.pluck(&stroke, rate);
        // The hand wanders about its place, not away from it.
        self.contact = contact;
        self.taken = Declick::from(self.taken.value - step, rate);
        self.energy = self.energy.max(self.low_energy());
        let jitter = 1.0 + TREMOLO_JITTER * (seeded(self.seed, salt + 2) - 0.5);
        self.next_stroke += self.stroke_gap(rate) * jitter;
    }

    /// Samples between this note's strokes, before each one's own wander.
    fn stroke_gap(&self, rate: f32) -> f32 {
        let (slow, fast) = TREMOLO_HZ;
        rate / (slow + (fast - slow) * seeded(self.seed, 90))
    }

    /// Works out whether the string can still reach the ridge before it is next asked. Until it
    /// touches, each partial can only shrink, so the sum of their swings there is a bound.
    fn reach(&mut self) {
        if self.sawari.gap.is_infinite() {
            self.sawari.armed = false;
            return;
        }
        let swing: f32 = (0..self.partials)
            .map(|n| {
                let order = (n + 1) as f32;
                let across = self.across(n);
                let (re, im) = self.rotors.at(across);
                let mut size = re.hypot(im);
                if n < self.paired {
                    let (re, im) = self.rotors.at(across + 1);
                    size += RIDGE_ALONG * re.hypot(im);
                }
                size * ridge_shape(order).abs() / order
            })
            .sum();
        self.sawari.armed = swing > self.sawari.gap * RIDGE_REACH;
    }
}

/// The koto, the shamisen and the ukulele.
pub(super) struct Folk {
    rate: f32,
    settings: Settings,
    performance: Performance,
    voices: Vec<Voice>,
    /// A body for each instrument, so that moving the control under a ringing note neither
    /// allocates nor moves the note to another box.
    bodies: [Radiator; KINDS],
    /// The push the strings let go of have taken off each one's bridge.
    preloads: [Preload; KINDS],
    pan_step: f32,
    /// How far a bend moves toward its target each control tick, on each instrument.
    press_step: [f32; KINDS],
}

impl Folk {
    pub(super) fn new() -> Self {
        Self {
            rate: 48_000.0,
            settings: Settings::default(),
            performance: Performance::default(),
            voices: Vec::new(),
            bodies: Default::default(),
            preloads: Default::default(),
            pan_step: 1.0,
            press_step: [1.0; KINDS],
        }
    }

    fn bend_cents(&self) -> f32 {
        self.performance.bend * 100.0
    }

    /// Works out how fast every partial of voice `index` dies from the controls as they stand,
    /// and how near the ridge is.
    fn set_rates(&mut self, index: usize) {
        let settings = self.settings;
        let palm = self.performance.palm();
        let Some(voice) = self.voices.get_mut(index) else {
            return;
        };
        let build = &BUILDS[voice.kind];
        let (friction, bending) = material(settings.damping);
        let target = decay_rate(settings.decay * build.sustain)
            * 4.0_f32.powf(settings.damping - DAMPING)
            * (voice.fundamental / hertz(60.0)).powf(build.tracking);
        let losses = Losses::tuned(
            target,
            voice.fundamental,
            voice.stiffness,
            friction * build.friction,
            bending * build.bending,
        );
        for n in 0..voice.partials {
            let order = (n + 1) as f32;
            let across = voice.across(n);
            let hz = voice.hz[across];
            let string = losses.rate(hz, voice.stiffness * order * order)
                + build.viscous * (hz * 1.0e-3).powi(2);
            let mut hand = voice.restruck;
            if !voice.held {
                // A hand laid on the string takes the top first.
                hand += decay_rate(settings.release) * (1.0 + n as f32 / 6.0);
            }
            if voice.touching > 0 {
                hand += decay_rate(TOUCH_GRIP) * touched(order);
            }
            if palm > 0.0 {
                hand += palm * palm * 40.0 * (1.0 + n as f32 / 4.0);
            }
            let drained =
                settings.body * build.bridge * voice.fundamental * build.body.conductance(hz, 1.0);
            voice.nepers[across] = string * build.planes.0 + drained + hand;
            if n < voice.paired {
                voice.nepers[across + 1] = string * build.planes.1 + hand;
            }
        }
        voice.sawari.raise(settings.ridge(voice.kind));
    }

    /// Takes changed losses up at once, at the pitch the string is at.
    fn refresh(&mut self, index: usize) {
        self.set_rates(index);
        let rate = self.rate;
        let voice = &mut self.voices[index];
        let tuned = voice.tuned;
        voice.retune(tuned, rate);
        voice.reach();
    }

    /// The pick comes to rest on every other voice sounding the string at `pitch`, which is
    /// about to be plucked again.
    fn rest_on(&mut self, index: usize, pitch: f32) {
        let rate = self.rate;
        for (other, voice) in self.voices.iter_mut().enumerate() {
            if other == index || !voice.sounding || (voice.pitch - pitch).abs() >= 0.5 {
                continue;
            }
            let before = voice.restruck;
            voice.restruck = decay_rate(RESTRIKE);
            let more = voice.restruck - before;
            for nepers in voice.nepers.iter_mut().take(voice.partials + voice.paired) {
                *nepers += more;
            }
            voice.rotors.shrink((-more / rate).exp());
        }
    }
}

impl Engine for Folk {
    fn prepare(&mut self, rate: f32, voices: usize) {
        self.rate = rate;
        self.voices = (0..voices)
            .map(|_| {
                let mut voice = Voice::default();
                voice.rotors.prepare(ROTORS);
                voice.sawari.prepare(ROTORS);
                voice.hz = vec![0.0; ROTORS];
                voice.nepers = vec![0.0; ROTORS];
                voice
            })
            .collect();
        for ((body, build), step) in self
            .bodies
            .iter_mut()
            .zip(&BUILDS)
            .zip(self.press_step.iter_mut())
        {
            body.prepare(build.body, 1.0, rate);
            *step = 1.0 - (-(TICK as f32) / (build.press * rate)).exp();
        }
        for preload in &mut self.preloads {
            preload.prepare(rate, 1.0);
        }
        self.pan_step = 1.0 - (-1.0 / (0.010 * rate)).exp();
        self.reset();
    }

    fn reset(&mut self) {
        for voice in &mut self.voices {
            voice.rotors.clear();
            voice.sounding = false;
            voice.held = false;
            voice.declick = Declick::default();
            voice.taken = Declick::default();
            voice.mute.open();
            voice.last = 0.0;
            voice.restruck = 0.0;
            voice.touching = 0;
            voice.lift = false;
            voice.scrape.reset();
            voice.thump = Thump::default();
            voice.sawari.rest();
        }
        for body in &mut self.bodies {
            body.reset();
        }
        for preload in &mut self.preloads {
            preload.reset();
        }
    }

    fn configure(&mut self, params: &ParamBank) {
        self.settings = Settings {
            kind: (params.at(P_INSTRUMENT).round().max(0.0) as usize).min(KINDS - 1),
            hardness: params.at(P_HARDNESS),
            position: params.at(P_POSITION),
            decay: params.at(P_DECAY),
            damping: params.at(P_DAMPING),
            sawari: params.at(P_SAWARI),
            body: params.at(P_BODY),
            pick_noise: params.at(P_PICK_NOISE) / PICK_NOISE,
            release: params.at(P_RELEASE),
            technique: Technique::from_value(params.at(P_TECHNIQUE)),
        };
        for index in 0..self.voices.len() {
            if self.voices[index].sounding {
                self.refresh(index);
            }
        }
    }

    fn start(&mut self, index: usize, note: &Note, quality: Quality) {
        let (rate, settings) = (self.rate, self.settings);
        let kind = settings.kind;
        let build = &BUILDS[kind];
        let harmonic = settings.technique == Technique::Harmonics;
        // A harmonic is the octave of a string twice as long, as on the guitars: the key names
        // the note that is heard.
        let pitch = if harmonic {
            note.pitch - 12.0
        } else {
            note.pitch
        };
        let fundamental = hertz(pitch);
        self.rest_on(index, pitch);
        // A string stopped on a neck is a shorter piece of an open one, and stiffer as the square
        // of that. A koto's strings are all one gauge at one tension, so the same holds of them
        // against the longest.
        let shorter = if build.strings.is_empty() {
            1.0
        } else {
            fretted(pitch, build.strings).1
        };
        let stiffness = if build.strings.is_empty() {
            build.stiffness * (fundamental / hertz(60.0)).powi(2)
        } else {
            build.stiffness * shorter * shorter
        }
        .min(5.0e-3);
        let contact = match note.touch {
            Some(at) => touch_position(at),
            None => {
                let place = 0.5 * (settings.position * 2.0).powf(build.place);
                let wobble = 1.0 + 0.08 * (seeded(note.seed, 0) - 0.5);
                (place * shorter.sqrt() * wobble).clamp(0.02, 0.5)
            }
        };
        let hardness =
            self.performance.hardness(settings.hardness) * (1.0 - 0.4 * (1.0 - note.velocity));
        let evened = self.bodies[kind]
            .favour(hertz(note.pitch))
            .powf(-EVENING * settings.body)
            .clamp(0.6, 1.5);
        let budget = match quality {
            Quality::Draft => PARTIALS / 3,
            Quality::Standard => 80,
            Quality::High => PARTIALS,
        };
        let limit = (rate * BAND).min(TOP_HZ);
        let bend = self.bend_cents();
        let width = self.performance.width;
        let Some(voice) = self.voices.get_mut(index) else {
            return;
        };
        voice.declick = if note.stolen {
            Declick::from(voice.last, rate)
        } else {
            Declick::default()
        };
        voice.taken = Declick::default();
        voice.rotors.clear();
        voice.sawari.rest();
        voice.scrape.reset();
        voice.thump = Thump::default();
        voice.mute.open();
        voice.kind = kind;
        voice.pitch = pitch;
        voice.fundamental = fundamental;
        voice.stiffness = stiffness;
        voice.velocity = note.velocity;
        voice.evened = evened;
        voice.hardness = hardness;
        voice.noise = settings.pick_noise;
        voice.pan = note.pan;
        voice.pan_now = note.pan * width;
        voice.held = true;
        voice.sounding = true;
        voice.seed = note.seed;
        voice.strokes = 0;
        voice.restruck = 0.0;
        voice.lift = false;
        voice.touching = if harmonic {
            (TOUCH * rate / TICK as f32).ceil() as u32
        } else {
            0
        };
        voice.attack = 0.0;
        let leaving = ((0.000_15 + build.leave * (1.0 - hardness).powi(2)) * rate).max(1.0);
        voice.attack_step = 1.0 / leaving;
        voice.hold = dwell(build.thump.1, leaving, rate);
        voice.next_stroke = voice.stroke_gap(rate);
        let mut partials = 0;
        while partials < budget
            && fundamental * partial_ratio((partials + 1) as f32, stiffness) < limit
        {
            partials += 1;
        }
        voice.partials = partials;
        voice.paired = partials.min(PAIRED);
        let split = 1.0 + build.split * (1.0 + seeded(note.seed, 2));
        for n in 0..partials {
            let order = (n + 1) as f32;
            let hz = fundamental * partial_ratio(order, stiffness);
            let across = voice.across(n);
            let ridge = ridge_shape(order);
            voice.hz[across] = hz;
            voice.rotors.set(
                across,
                Rotor {
                    listen_im: build.gain,
                    ..Rotor::default()
                },
            );
            voice.sawari.point.set(across, ridge, hz);
            if n < voice.paired {
                voice.hz[across + 1] = hz * split;
                voice.rotors.set(
                    across + 1,
                    Rotor {
                        listen_im: build.gain * ALONG,
                        ..Rotor::default()
                    },
                );
                voice
                    .sawari
                    .point
                    .set(across + 1, ridge * RIDGE_ALONG, hz * split);
            }
        }
        voice.rotors.set_len(voice.count());
        voice.sawari.fit(fundamental, rate);
        // The step a pluck makes in a string at rest is the push the pick was holding it aside
        // with, and that leaves the bridge as the string leaves the pick.
        voice.preload = voice.pluck(
            &Stroke {
                strength: note.velocity,
                hardness,
                contact,
                way: 1.0,
                keeps: 0.0,
                noise: settings.pick_noise,
            },
            rate,
        );
        voice.released = 0.0;
        voice.energy = voice.low_energy().max(1.0e-12);
        voice.glide = build.glide * note.velocity * note.velocity;
        voice.bent = bend;
        self.set_rates(index);
        let voice = &mut self.voices[index];
        voice.retune(bend + voice.glide, rate);
        voice.reach();
        voice.plucked = voice.rotors.settle(0.0).max(1.0e-9);
        voice.moving = voice.plucked;
    }

    fn stop(&mut self, index: usize) {
        if self.voices.get(index).is_some_and(|voice| voice.held) {
            self.voices[index].held = false;
            self.refresh(index);
        }
    }

    fn silence(&mut self, index: usize) {
        let rate = self.rate;
        if let Some(voice) = self.voices.get_mut(index) {
            voice.held = false;
            voice.mute.close(rate);
        }
    }

    fn perform(&mut self, performance: &Performance) {
        let palmed = performance.palm() != self.performance.palm();
        self.performance = *performance;
        if palmed {
            for index in 0..self.voices.len() {
                if self.voices[index].sounding {
                    self.refresh(index);
                }
            }
        }
    }

    fn render(&mut self, mid: &mut [f32], side: &mut [f32], tick: bool) {
        let frames = mid.len().min(side.len()).min(TICK);
        let (rate, width) = (self.rate, self.performance.width);
        if tick {
            let bend = self.bend_cents();
            let picking = self.settings.technique == Technique::Tremolo;
            for body in &mut self.bodies {
                body.tick();
            }
            for voice in self.voices.iter_mut().filter(|voice| voice.sounding) {
                voice.moving = voice.rotors.settle(FLOOR);
                let picked = picking && voice.held && voice.partials > 0;
                let quiet =
                    voice.moving == 0.0 && !voice.scrape.is_active() && !voice.thump.is_active();
                if (quiet && !picked) || voice.mute.is_closed() {
                    voice.sounding = false;
                    voice.rotors.rest();
                    voice.sawari.rest();
                    voice.scrape.reset();
                    voice.thump = Thump::default();
                    continue;
                }
                if voice.touching > 0 {
                    voice.touching -= 1;
                    voice.lift = voice.touching == 0;
                }
                if picked {
                    voice.next_stroke -= TICK as f32;
                    if voice.next_stroke <= 0.0 {
                        voice.repeat(rate);
                        voice.moving = voice.rotors.settle(FLOOR);
                        voice.plucked = voice.plucked.max(voice.moving);
                    }
                }
                // The hand presses the string to its new pitch; it does not jump there.
                voice.bent += (bend - voice.bent) * self.press_step[voice.kind];
                if (bend - voice.bent).abs() < 0.05 {
                    voice.bent = bend;
                }
                let cents = voice.bent + voice.stretch();
                if (cents - voice.tuned).abs() > 0.25 {
                    voice.retune(cents, rate);
                }
                voice.reach();
            }
            // A harmonic's finger comes off, and what it was holding is free to ring.
            for index in 0..self.voices.len() {
                if std::mem::take(&mut self.voices[index].lift) {
                    self.refresh(index);
                }
            }
        }
        let mut buses = [[[0.0_f32; TICK]; 2]; KINDS];
        // The steady push that comes off each bridge in each sample, as strings are let go.
        let mut lifted = [[[0.0_f32; TICK]; 2]; KINDS];
        let mut string = [0.0_f32; TICK];
        for voice in self.voices.iter_mut().filter(|voice| voice.sounding) {
            let string = &mut string[..frames];
            string.fill(0.0);
            // A string still on the pick does not move.
            let waits = (voice.hold as usize).min(frames);
            voice.hold -= waits as u32;
            let free = &mut string[waits..];
            if voice.sawari.armed {
                for sample in free.iter_mut() {
                    voice.rotors.ring(std::slice::from_mut(sample));
                    voice.sawari.graze(&mut voice.rotors);
                }
            } else {
                voice.rotors.ring(free);
            }
            voice.since = voice.since.saturating_add(frames as u32);
            let gain = BUILDS[voice.kind].gain;
            let target = voice.pan * width;
            let [to_mid, to_side] = &mut buses[voice.kind];
            let [off_mid, off_side] = &mut lifted[voice.kind];
            for (frame, ((sample, to_mid), to_side)) in string
                .iter()
                .zip(to_mid.iter_mut())
                .zip(to_side.iter_mut())
                .enumerate()
            {
                if frame >= waits {
                    voice.attack = (voice.attack + voice.attack_step).min(1.0);
                }
                let let_go = 0.5 - 0.5 * (PI * voice.attack).cos();
                // The push the pick held the string aside with leaves the bridge as it lets go.
                let leaving = voice.preload * (let_go - voice.released);
                voice.released = let_go;
                let contact = (voice.scrape.next() + voice.thump.next()) * gain;
                let heard = (sample * let_go + voice.taken.next() + contact) * voice.mute.next()
                    + voice.declick.next();
                voice.pan_now += (target - voice.pan_now) * self.pan_step;
                voice.last = heard;
                *to_mid += heard;
                *to_side += heard * voice.pan_now;
                off_mid[frame] += leaving;
                off_side[frame] += leaving * voice.pan_now;
            }
        }
        let bridges = self.bodies.iter_mut().zip(self.preloads.iter_mut());
        for ((body, preload), ([bus_mid, bus_side], lifted)) in
            bridges.zip(buses.iter_mut().zip(&lifted))
        {
            let (bus_mid, bus_side) = (&mut bus_mid[..frames], &mut bus_side[..frames]);
            preload.radiate(body, lifted, bus_mid, bus_side, self.settings.body, width);
            for (out, bus) in [(&mut *mid, bus_mid), (&mut *side, bus_side)] {
                for (sample, bus) in out.iter_mut().zip(bus.iter()) {
                    *sample += bus;
                }
            }
        }
    }

    fn level(&self, index: usize) -> f32 {
        self.voices
            .get(index)
            .filter(|voice| voice.sounding)
            .map_or(0.0, |voice| {
                (voice.moving / voice.plucked).clamp(1.0e-6, 1.0)
            })
    }

    fn is_held(&self, index: usize) -> bool {
        self.voices.get(index).is_some_and(|voice| voice.held)
    }

    fn observe(&self, index: usize, picture: &mut MotionVoice) {
        let Some(voice) = self.voices.get(index) else {
            return;
        };
        picture.level = self.level(index);
        picture.contact = voice.contact;
        let picking = voice.since as f32 / self.rate < voice.blow.0;
        picture.excitation = if picking { 1.0 } else { 0.0 };
        // Displacement is the bridge force's share of each partial over its number again.
        let shown = voice.partials.min(24);
        let last = (MOTION_POINTS - 1) as f32;
        for (at, point) in picture.points.iter_mut().enumerate() {
            let x = at as f32 / last;
            *point = (0..shown)
                .map(|n| {
                    let order = (n + 1) as f32;
                    voice.rotors.at(voice.across(n)).1 / order * (PI * order * x).sin()
                })
                .sum::<f32>()
                * DISPLAY;
        }
        picture.points[0] = 0.0;
        picture.points[MOTION_POINTS - 1] = 0.0;
        for n in 0..MOTION_PARTIALS {
            let size = if n < voice.partials {
                let (re, im) = voice.rotors.at(voice.across(n));
                re.hypot(im) * DISPLAY
            } else {
                0.0
            };
            picture.partials[n] = size;
            if let Some(mode) = picture.modes.get_mut(n) {
                *mode = size;
            }
        }
        // The ridge's push over the last period while the string is on it, and otherwise the
        // pick's as it let go.
        if voice.sawari.armed && voice.sawari.trace.iter().any(|push| *push > 0.0) {
            for (sample, push) in picture.scope.iter_mut().zip(voice.sawari.trace) {
                *sample = push.min(1.5);
            }
        } else {
            blow_scope(voice.blow.0, voice.blow.1, &mut picture.scope);
        }
    }

    fn observe_body(&self, body: &mut [f32; MOTION_BODY]) {
        self.bodies[self.settings.kind].observe(body);
        for mode in body.iter_mut() {
            *mode *= self.settings.body * super::BODY_DISPLAY;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::{Model, Physical};
    use super::*;
    use crate::level_reference::{VELOCITY, melody, render};
    use crate::test_support::{Rig, goertzel, max_step, peak, rms};
    use auris_core::{NoteEvent, Parameterized};
    use auris_dsp::loudness::integrated_lufs;

    const NAMES: [&str; KINDS] = ["Koto", "Shamisen", "Ukulele"];
    const RATE: f64 = 48_000.0;

    fn on(frame: u32, pitch: u8, velocity: f32) -> NoteEvent {
        NoteEvent::note_on(frame, pitch, velocity)
    }

    fn off(frame: u32, key: u8) -> NoteEvent {
        NoteEvent::NoteOff { frame, key }
    }

    fn folk(kind: usize, params: &[(&str, f32)]) -> Physical {
        let mut instrument = Physical::new(Model::Koto);
        assert!(instrument.set_param_by_key("instrument", kind as f32));
        for (key, value) in params {
            assert!(instrument.set_param_by_key(key, *value), "{key}");
        }
        instrument
    }

    fn rig(kind: usize, params: &[(&str, f32)]) -> Rig {
        Rig::new(Box::new(folk(kind, params)), RATE, 256, 2)
    }

    fn db(ratio: f64) -> f64 {
        20.0 * ratio.max(1.0e-12).log10()
    }

    /// Root of the summed power between two frequencies, from every partial there of a note at
    /// `hz` read a hair to either side.
    fn band(samples: &[f32], hz: f64, from: f64, to: f64) -> f64 {
        let mut power = 0.0;
        let mut order = (from / hz).ceil();
        while order * hz < to {
            let strongest = (-3..=12)
                .map(|step| goertzel(samples, RATE, order * hz * (1.0 + f64::from(step) * 0.001)))
                .fold(0.0, f64::max);
            power += strongest * strongest;
            order += 1.0;
        }
        power.sqrt()
    }

    /// Integrated loudness and peak of the standard phrase at the default patch.
    fn standing(kind: usize) -> (f32, f32) {
        let out = render(&mut folk(kind, &[]), &melody(60, VELOCITY));
        let top = (0..2)
            .map(|channel| peak(out.channel(channel)))
            .fold(0.0, f32::max);
        (integrated_lufs(&out).unwrap(), 20.0 * top.log10())
    }

    #[test]
    fn all_three_instruments_stand_at_the_reference_level() {
        for (kind, name) in NAMES.iter().enumerate() {
            let (lufs, top) = standing(kind);
            println!("{name:9} {lufs:.2} LUFS, peak {top:.2} dBFS");
            assert!((lufs + 23.0).abs() < 0.4, "{name}: {lufs} LUFS");
            assert!(top < -1.5, "{name} peaks at {top} dBFS");
        }
    }

    #[test]
    fn the_shamisens_ridge_turns_the_note_into_a_lasting_shimmer() {
        for key in [50_u8, 57, 62] {
            let hz = f64::from(hertz(f32::from(key)));
            let take = |sawari: f32| {
                rig(SHAMISEN, &[("sawari", sawari)]).render(48_000, &[on(0, key, 0.8)])
            };
            let (plain, buzzing) = (take(0.0), take(0.8));
            assert!(buzzing.iter().all(|sample| sample.is_finite()));
            assert!(peak(&buzzing) < peak(&plain) * 1.5);
            // Well after the bachi has gone: 0.15 to 0.3 s, and 0.35 to 0.5 s.
            for window in [7_200..14_400, 16_800..24_000] {
                let (plain, buzzing) = (&plain[window.clone()], &buzzing[window]);
                let shimmer = |a: &[f32]| band(a, hz, 1_500.0, 5_000.0);
                let louder = db(shimmer(buzzing) / shimmer(plain));
                assert!(louder > 6.0, "MIDI {key}: the shimmer rose {louder:.1} dB");
                // It is paid for: nothing is made that the string did not already have.
                let whole = db(f64::from(rms(buzzing) / rms(plain)));
                assert!(whole < 1.0, "MIDI {key}: the note grew by {whole:.1} dB");
            }
            let deep = |a: &[f32]| goertzel(&a[24_000..38_400], RATE, hz);
            assert!(
                deep(&buzzing) < deep(&plain) * 0.95,
                "MIDI {key}: the fundamental gave nothing up"
            );
        }
    }

    #[test]
    fn the_ridge_never_gives_a_string_energy() {
        // A string that loses nothing by itself, at the ends of the rates and of the ridge.
        for rate in [8_000.0, 48_000.0, 192_000.0] {
            for amount in [0.2, 1.0] {
                for hz in [40.0, 220.0, 1_400.0] {
                    let (mut rotors, mut sawari) = (Rotors::default(), Sawari::default());
                    rotors.prepare(64);
                    sawari.prepare(64);
                    let count = ((rate * BAND / hz) as usize).clamp(1, 64);
                    for n in 0..count {
                        let order = (n + 1) as f32;
                        let (cosine, sine) = pole(hz * order, 0.0, rate);
                        rotors.set(
                            n,
                            Rotor {
                                cosine,
                                sine,
                                ..Rotor::default()
                            },
                        );
                        sawari.point.set(n, ridge_shape(order), hz * order);
                    }
                    rotors.set_len(count);
                    for n in 0..count {
                        rotors.place(n, 0.0, 3.0 * pluck_share((n + 1) as f32, 0.1));
                    }
                    sawari.fit(hz, rate);
                    sawari.raise(amount);
                    let energy = |rotors: &Rotors| -> f32 {
                        (0..count)
                            .map(|n| {
                                let (re, im) = rotors.at(n);
                                re * re + im * im
                            })
                            .sum()
                    };
                    let given = energy(&rotors);
                    let mut met = false;
                    for _ in 0..20_000 {
                        rotors.ring(&mut [0.0]);
                        sawari.graze(&mut rotors);
                        met |= sawari.stored > 0.0;
                        let now = energy(&rotors);
                        assert!(
                            now <= given * 1.001,
                            "{hz} Hz at {rate}, ridge {amount}: {given} became {now}"
                        );
                    }
                    assert!(met, "{hz} Hz at {rate} never met the ridge at {amount}");
                }
            }
        }
    }

    #[test]
    fn a_koto_and_a_ukulele_buzz_only_when_a_ridge_is_added() {
        for kind in [0, 2] {
            let take =
                |sawari: f32| rig(kind, &[("sawari", sawari)]).render(24_000, &[on(0, 60, 0.8)]);
            let plain = take(0.0);
            assert!(
                plain == take(0.45),
                "{}: the default is not clean",
                NAMES[kind]
            );
            assert!(plain == take(SAWARI_ADDED_FROM));
            assert!(plain != take(1.0), "{}: no ridge was added", NAMES[kind]);
        }
    }

    #[test]
    fn the_three_differ_in_colour_and_in_how_long_they_ring() {
        let hz = f64::from(hertz(60.0));
        let read = |kind: usize| {
            let audio = rig(kind, &[]).render(96_000, &[on(0, 60, 0.8)]);
            let attack = &audio[..4_800];
            let bright = db(band(attack, hz, 1_500.0, 5_000.0) / band(attack, hz, 200.0, 1_500.0));
            let fell = db(f64::from(
                rms(&audio[2_400..7_200]) / rms(&audio[43_200..52_800]),
            ));
            println!("{}: bright {bright:.1} dB, fell {fell:.1} dB", NAMES[kind]);
            (bright, fell)
        };
        let [koto, shamisen, ukulele] = [0, 1, 2].map(read);
        // A nylon string loses its top; ivory and a bachi leave it in.
        assert!(koto.0 > ukulele.0 + 8.0 && shamisen.0 > ukulele.0 + 6.0);
        // A koto rings longest, a skin soonest gives the string away.
        assert!(koto.1 + 6.0 < ukulele.1 && ukulele.1 < shamisen.1 + 3.0);
        assert!(koto.1 + 12.0 < shamisen.1);
    }

    #[test]
    fn a_koto_dies_away_in_two_stages() {
        let audio = rig(0, &[]).render(192_000, &[on(0, 57, 0.8)]);
        let level = |at: usize| db(f64::from(rms(&audio[at..at + 9_600])));
        let early = (level(4_800) - level(28_800)) / 0.5;
        let late = (level(96_000) - level(168_000)) / 1.5;
        assert!(
            early > late * 1.4,
            "{early:.1} dB/s and then {late:.1} dB/s"
        );
    }

    #[test]
    fn a_bachi_strikes_the_skin_as_hard_as_it_is_asked_to() {
        let note = |kind: usize, noise: f32| {
            rig(kind, &[("pick_noise", noise)]).render(2_400, &[on(0, 84, 0.9)])
        };
        // The skin's own lowest modes, under every partial of a high note.
        for hz in [215.0, 375.0] {
            let bark = |audio: &[f32]| crate::test_support::band_amplitude(audio, RATE, hz);
            // The string leaving the bachi rings the skin by itself, and what the bachi adds
            // is whatever differs from that.
            let plain = note(SHAMISEN, 0.0);
            let blow = |noise: f32| {
                let added: Vec<f32> = note(SHAMISEN, noise)
                    .iter()
                    .zip(&plain)
                    .map(|(with, without)| with - without)
                    .collect();
                bark(&added)
            };
            let (alone, struck, hard) = (
                bark(&plain),
                bark(&note(SHAMISEN, 0.35)),
                bark(&note(SHAMISEN, 1.0)),
            );
            // It adds as much again as the control is turned up, ...
            let ratio = blow(1.0) / blow(0.35);
            assert!((ratio - 1.0 / 0.35).abs() < 0.05, "{hz}: {ratio}");
            // ... about as much, where the control stands, as the string does by leaving, ...
            assert!(blow(0.35) > alone * 0.6, "{hz}: {} {alone}", blow(0.35));
            // ... and it never takes away from that: the two are never against each other.
            assert!(struck > alone * 1.05, "{hz}: {struck} {alone}");
            assert!(hard > struck * 1.5, "{hz}: {hard} {struck}");
        }
        // A koto's board answers neither as a skin does.
        let bark = |kind: usize, noise: f32| {
            crate::test_support::band_amplitude(&note(kind, noise), RATE, 375.0)
        };
        assert!(bark(SHAMISEN, 0.0) > bark(0, 0.0) * 2.0);
        assert!(bark(SHAMISEN, 0.35) > bark(0, 0.35) * 2.0);
    }

    #[test]
    fn a_harmonic_is_the_octave_of_its_string_with_a_ghost_of_the_string_under_it() {
        for (kind, name) in NAMES.iter().enumerate() {
            let audio = rig(kind, &[("technique", 1.0)]).render(48_000, &[on(0, 67, 0.8)]);
            let chime = f64::from(hertz(67.0));
            let late = &audio[9_600..24_000];
            let (string, note) = (
                goertzel(late, RATE, chime * 0.5),
                goertzel(late, RATE, chime),
            );
            assert!(note > string * 10.0, "{name}: {note} over {string}");
            // The ghost is there as the finger lands.
            let first = &audio[..2_400];
            assert!(goertzel(first, RATE, chime * 0.5) > string * 2.0, "{name}");
        }
    }

    /// Strokes heard in `samples`: places where the top of the sound, which a ringing string has
    /// lost and a fresh pluck has not, leaps over what it was a moment ago.
    fn strokes(samples: &[f32]) -> usize {
        let edges: Vec<f32> = samples
            .windows(3)
            .map(|w| w[0] - 2.0 * w[1] + w[2])
            .collect();
        let levels: Vec<f32> = edges.chunks(480).map(rms).collect();
        let loudest = levels.iter().copied().fold(0.0, f32::max);
        let (mut count, mut last) = (0, 0);
        for at in 2..levels.len() {
            let leaps = levels[at] > levels[at - 2] * 1.25 && levels[at] > loudest * 0.05;
            if leaps && at > last + 4 {
                count += 1;
                last = at;
            }
        }
        count
    }

    #[test]
    fn a_tremolo_picks_for_as_long_as_the_key_is_held() {
        for (kind, name) in NAMES.iter().enumerate() {
            // The string alone: a bachi's down strokes strike the skin and its up strokes do not.
            let bare = [("technique", 2.0), ("pick_noise", 0.0), ("sawari", 0.0)];
            let mut rig = rig(kind, &bare);
            let audio = rig.render(144_000, &[on(0, 64, 0.8)]);
            let (early, late) = (rms(&audio[24_000..48_000]), rms(&audio[120_000..144_000]));
            let ratio = late / early;
            assert!((0.7..1.4).contains(&ratio), "{name}: {early} then {late}");
            let heard = strokes(&audio[48_000..144_000]);
            println!("{name}: {heard} strokes in two seconds");
            assert!((15..=26).contains(&heard), "{name}: {heard} in two seconds");
            assert!(rig.instrument.active_voices() == 1);
            // Let go, it picks no more and dies as any note does.
            let after = rig.render(96_000, &[off(0, 64)]);
            assert_eq!(strokes(&after), 0, "{name}");
            assert!(rms(&after[48_000..]) < late * 0.01, "{name}");
            assert_eq!(rig.instrument.active_voices(), 0, "{name}");
        }
    }

    #[test]
    fn a_tremolos_strokes_take_the_string_up_without_a_click() {
        for (kind, name) in NAMES.iter().enumerate() {
            let quiet = [("technique", 2.0), ("body", 0.0), ("pick_noise", 0.0)];
            let audio = rig(kind, &quiet).render(96_000, &[on(0, 60, 0.8)]);
            let (first, rest) = (max_step(&audio[..2_400]), max_step(&audio[2_400..]));
            assert!(rest < first * 1.5, "{name}: {first} and then {rest}");
        }
    }

    #[test]
    fn a_string_plucked_again_stops_what_it_was_doing() {
        for (kind, name) in NAMES.iter().enumerate() {
            let two = |second: u8| {
                let mut rig = rig(kind, &[]);
                rig.render(24_000, &[on(0, 60, 0.8), on(4_800, second, 0.8)]);
                rig.instrument.active_voices()
            };
            assert_eq!(two(67), 2, "{name}: another string rings on");
            assert_eq!(two(60), 1, "{name}: the same string rang twice");
        }
    }

    #[test]
    fn a_string_pressed_behind_its_bridge_slides_to_its_new_pitch() {
        let bend = NoteEvent::PitchBend {
            frame: 12_000,
            semitones: 2.0,
        };
        let mut rig = rig(0, &[("damping", 0.0), ("body", 0.0)]);
        rig.render(12_032, &[on(0, 60, 0.6)]);
        let audio = rig.render(48_000, &[bend.with_frame(0)]);
        let cents = |window: &[f32]| {
            let strength =
                |c: f64| goertzel(window, RATE, f64::from(hertz(60.0)) * (c / 1_200.0).exp2());
            (-20..=240)
                .map(f64::from)
                .max_by(|a, b| strength(*a).total_cmp(&strength(*b)))
                .unwrap()
        };
        // On its way for a few hundredths of a second, and then there.
        let moving = cents(&audio[..1_920]);
        let there = cents(&audio[12_000..36_000]);
        assert!((40.0..190.0).contains(&moving), "moving at {moving}");
        assert!((there - 200.0).abs() < 5.0, "arrived at {there}");
    }

    #[test]
    fn each_way_of_playing_each_is_the_same_at_every_block_size_and_allocates_nothing() {
        use crate::test_support::count_allocations;
        use auris_core::{AudioBuffer, Instrument, PrepareContext, ProcessContext};
        let events = [
            on(37, 60, 0.9),
            on(1_300, 60, 0.7),
            on(1_301, 67, 0.5),
            NoteEvent::PitchBend {
                frame: 3_000,
                semitones: 1.5,
            },
            off(9_001, 60),
            off(11_111, 67),
        ];
        for (kind, name) in NAMES.iter().enumerate() {
            for technique in [0.0, 1.0, 2.0] {
                let params = [("technique", technique), ("sawari", 0.9)];
                let take = |block: usize| {
                    Rig::new(Box::new(folk(kind, &params)), RATE, block, 2)
                        .render_stereo(16_000, &events)
                };
                assert!(take(64) == take(1_000), "{} at technique {technique}", name);
                let mut instrument = folk(kind, &params);
                instrument.prepare(&PrepareContext::new(RATE, 256, 2));
                let selector = instrument.descriptor_for_key("instrument").unwrap().id;
                let mut buffer = AudioBuffer::stereo(256, RATE);
                let ctx = ProcessContext::realtime(RATE, 256, 0, 120.0, true);
                let allocations = count_allocations(|| {
                    for key in 40..100_u8 {
                        instrument.set_param(selector, f32::from(key % 3));
                        instrument.process(
                            &[on(3, key, 0.9), off(200, key.wrapping_sub(3))],
                            &mut buffer,
                            &ctx,
                        );
                    }
                });
                assert_eq!(allocations, 0, "{} at {technique}", name);
            }
        }
    }

    #[test]
    fn nothing_asked_of_it_makes_it_anything_but_finite() {
        use auris_core::ParamId;
        for rate in [8_000.0, 44_100.0, 192_000.0, f64::MAX] {
            for (kind, name) in NAMES.iter().enumerate() {
                for technique in [0.0, 1.0, 2.0] {
                    let mut instrument = folk(kind, &[("technique", technique), ("sawari", 1.0)]);
                    for id in 1..13 {
                        for value in [f32::NAN, f32::INFINITY, f32::NEG_INFINITY] {
                            if id != 9 {
                                instrument.set_param(ParamId(id), value);
                            }
                        }
                    }
                    let mut rig = Rig::new(Box::new(instrument), rate, 512, 2);
                    let events: Vec<NoteEvent> = (0..8)
                        .flat_map(|n| {
                            let bend = [24.0, -24.0, f32::NAN, 0.5][n % 4];
                            [
                                on(n as u32 * 300, [0, 127, 60, 24, 108, 72, 90, 1][n], 1.0),
                                NoteEvent::PitchBend {
                                    frame: n as u32 * 300 + 150,
                                    semitones: bend,
                                },
                            ]
                        })
                        .collect();
                    let audio = rig.render(6_000, &events);
                    assert!(
                        audio.iter().all(|sample| sample.is_finite()),
                        "{} at {rate}, technique {technique}",
                        name
                    );
                    assert!(peak(&audio) < 16.0, "{} at {rate}", name);
                }
            }
        }
    }
}
