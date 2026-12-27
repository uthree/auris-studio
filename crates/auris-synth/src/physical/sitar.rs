//! Resonant and membrane plucked strings: a sitar, a banjo and an oud.
//!
//! Each is a string let go over a body, and each ends that string on something else. What sets
//! them apart is written here as numbers in a `Build`:
//!
//! * A **sitar**'s string does not end on an edge. It runs out over the *jawari*, a wide bridge
//!   of bone or horn filed to a shallow parabola, and wraps on and off it as it swings. A dozen
//!   thinner strings, the *taraf*, lie under the frets and are never touched: they ring when the
//!   bridge brings them something they are tuned to. A hard stroke catches the *chikari* too,
//!   two high strings that punctuate the rhythm. The left hand pulls the string across the fret
//!   and the note slides with it: *meend*.
//! * A **banjo**'s bridge stands on a drum head. A membrane gives way far more readily than a
//!   plate of wood, so the string hands over what it has at once: a bark, and a short note. Its
//!   fifth string runs high beside the others and rings along with them.
//! * An **oud** has no frets and two strings of gut or nylon to a course, never quite in tune
//!   with one another, struck with a long flexible *risha* over a deep bowl of thin ribs.
//!
//! Held aside on its pick, a string pushes on its bridge, and the body is relieved of that push
//! as the string leaves: a step, which rings a gourd, a head or a bowl at its lowest resonances
//! under any note, and is in `preload`. The pick knocks the body as the string leaves it, which
//! is when neither can take away from what the other rings.
//!
//! The *jawari* is what makes the sitar. The gap between the string and the bridge opens as the
//! square of the distance, so where the two part company depends on how far the string swings: a
//! wide swing rolls the contact out along the curve and a narrow one leaves it near the edge.
//! Every swing takes motion from the low partials, which carry the string down onto the
//! curve, and gives some of it back to all the partials that move there, which are the high
//! ones. Because the parabola meets the string at every amplitude, this does not stop when the
//! pluck's own brightness has gone. It goes on for as long as the note does, the region of
//! contact drawing in as the string quietens, and the band of partials it feeds moves with it.
//!
//! The curve can only push, so it is not linear and cannot be put into the partials. It is
//! solved against them sample by sample at several places along it. What each place gives back
//! is drawn from what it was given and nothing else, so no setting, no pitch and no sample rate
//! can make a string louder than it was plucked.
//!
//! None of the numbers were fitted to recordings. They are chosen to be plausible for
//! instruments of these sizes and materials, and held by tests to what the instruments do.

use std::borrow::Cow;
use std::f32::consts::{PI, TAU};

use auris_core::motion::{MOTION_BODY, MOTION_PARTIALS, MOTION_POINTS, MOTION_SCOPE, MotionVoice};
use auris_core::{ParamDescriptor, ParamUnit};

use super::bars::Impact;
use super::body::{self, BodySpec, Radiator, seeded};
use super::folk::{Thump, dwell, touched};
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
const P_JAWARI: u32 = 5;
const P_SYMPATHY: u32 = 6;
const P_BODY: u32 = 7;
const P_PICK_NOISE: u32 = 8;
const P_RELEASE: u32 = 9;
const P_TECHNIQUE: u32 = 10;

const INSTRUMENTS: &[Cow<'static, str>] = &[
    Cow::Borrowed("Sitar"),
    Cow::Borrowed("Banjo"),
    Cow::Borrowed("Oud"),
];
const TECHNIQUES: &[Cow<'static, str>] = &[
    Cow::Borrowed("Normal"),
    Cow::Borrowed("Harmonics"),
    Cow::Borrowed("Tremolo"),
];

/// Index of the sitar among the builds: the one whose bridge is a *jawari*, and the one with
/// *chikari*.
const SITAR: usize = 0;
/// Instruments in the family.
const KINDS: usize = 3;

/// Default damping, at which the decay control means what it says.
const DAMPING: f32 = 0.22;
/// Default level of the pick's own noise, at which a `Build`'s levels are written.
const PICK_NOISE: f32 = 0.35;
/// Where the Jawari control begins to file a curve into a banjo's or an oud's bridge, neither
/// of which has one.
const JAWARI_ADDED_FROM: f32 = 0.70;

/// Most partials of the first string or plane, and how many its fellow also has.
const PARTIALS: usize = 112;
const PAIRED: usize = 40;
const ROTORS: usize = PARTIALS + PAIRED;
/// The highest partial kept, as a share of the sample rate. The bridge drives every one of
/// them, and the top of the band is left clear for what it makes.
const BAND: f32 = 0.38;
/// The highest partial kept at any rate, in hertz.
const TOP_HZ: f32 = 16_000.0;
/// Below this a voice's phasors are taken to have stopped.
const FLOOR: f32 = 3.0e-6;
/// Scale of the picture a frontend draws.
const DISPLAY: f32 = 0.05;
/// How far a player goes toward evening out a note the body favours or refuses.
const EVENING: f32 = 0.6;

/// How long a harmonic's touching finger stays on the string, and how fast it stops a partial
/// with all of its motion there, as the time to lose sixty decibels; both in seconds.
const TOUCH: f32 = 0.06;
const TOUCH_GRIP: f32 = 0.03;
/// How fast a string dies once it is plucked again, as the time to lose sixty decibels: the
/// pick rests on it before the new note leaves.
const RESTRIKE: f32 = 0.09;

/// How far each stroke of a tremolo wanders from its time and its strength.
const TREMOLO_JITTER: f32 = 0.12;
const TREMOLO_SCATTER: f32 = 0.22;
/// How hard a tremolo's strokes are against a single pluck, and the up strokes against the down.
const TREMOLO_STRENGTH: f32 = 0.72;
const UP_STROKE: f32 = 0.8;
/// How much of the string's motion survives the pick coming back to it.
const PICKED_UP: f32 = 0.45;
/// How much of the noise of a down stroke an up stroke makes.
const UP_NOISE: f32 = 0.45;

/// Places along the *jawari* at which the string is solved against it, as shares of the sounding
/// length from where the string leaves the bridge at rest. The string rolls out from the first
/// to the last as it swings wider.
const CURVE: [f32; CONTACTS] = [0.015, 0.027, 0.040, 0.055];
const CONTACTS: usize = 4;
/// The outer end of the curve, where its clearance is quoted.
const CURVE_END: f32 = CURVE[CONTACTS - 1];
/// How far the ideal string held aside by a full pluck near the bridge swings at the end of the
/// curve, in units of a phasor over its angular frequency: the triangle's height there,
/// `π²/2 · x`. The curve's clearance is a share of it.
const SWING: f32 = 0.5 * PI * PI * CURVE_END;
/// Clearance at the end of the curve at the bottom and the top of the control, as shares of that
/// swing.
const GAP: (f32, f32) = (0.3, 0.002);
/// How soft the string lies on the curve, as the frequency in hertz at which its end would
/// bounce there at [`BOUNCE_NOTE`], the power of the note's frequency that rises by, and the
/// most of the sample rate it may be.
///
/// A string laid over a shallow curve is not stopped dead as it is by a fret: stopped that hard
/// it gives the most of what it loses to partials past ten kilohertz, which are gone at once.
const BOUNCE_HZ: f32 = 1_600.0;
const BOUNCE_NOTE: f32 = 200.0;
const BOUNCE_TRACKING: f32 = 0.3;
const BOUNCE_BAND: f32 = 0.05;
/// Length of string that lies on the curve at each place, as a share of the whole: waves much
/// shorter than it are neither felt nor made.
const CONTACT_WIDTH: f32 = 0.007;
/// How much of the energy a contact stores comes back to the string.
const CONTACT_RETURNS: f32 = 0.985;
/// How much of its fellow's motion the curve also meets: it is never quite square to it.
const CONTACT_FELLOW: f32 = 0.35;

/// Partials of each string that rings in sympathy, and the most strings of an instrument.
const SYMPATHETIC_PARTIALS: usize = 8;
const SYMPATHETIC_STRINGS: usize = 13;
/// How much faster each partial of such a string dies than the one below it.
const SYMPATHETIC_LOSS: f32 = 0.3;
/// Below this a bank's phasors are taken to have stopped.
const SYMPATHETIC_FLOOR: f32 = 1.0e-5;

/// Strings and partials of the *chikari*, the time one of them takes to lose sixty decibels at
/// the default decay, and their level against the melody string's.
const CHIKARI_STRINGS: usize = 2;
const CHIKARI_PARTIALS: usize = 8;
const CHIKARI_SECONDS: f32 = 2.2;
const CHIKARI_LEVEL: f32 = 0.55;
/// The velocity from which a stroke carries on through the *chikari*, all the way at one.
const CHIKARI_FROM: f32 = 0.82;
/// The default of the decay control, at which the times above are written.
const DECAY: f32 = 6.5;

/// Main strings of a sitar, the open *baj tar* on top; of a banjo in open G; and of an oud.
const SITAR_STRINGS: [u8; 4] = [37, 42, 49, 54];
const BANJO_STRINGS: [u8; 4] = [50, 55, 59, 62];
const OUD_STRINGS: [u8; 6] = [36, 41, 45, 50, 55, 60];

/// The strings of an instrument that are not played but ring with those that are.
struct Resonant {
    /// Semitones above the tonic, one for each string.
    strings: &'static [f32],
    /// The lowest pitch the tonic may stand at; it is folded into the octave above.
    tonic: f32,
    /// How long they ring against the decay control.
    sustain: f32,
    /// How fast the bridge drives them, as a share of its own motion each second.
    coupling: f32,
}

/// What differs between the instruments and is not a control.
struct Build {
    body: &'static BodySpec,
    /// The open strings, low to high.
    strings: &'static [u8],
    resonant: Resonant,
    /// Inharmonicity of an open string.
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
    /// The decay of the string and of its fellow against the decay control. On a single string
    /// the fellow is the same string moving along the body, which the bridge drains less; on a
    /// course it is the second string.
    decays: (f32, f32),
    /// How loud the fellow is at the bridge.
    fellow: f32,
    /// How much the body's own resonances drain the string.
    bridge: f32,
    /// How far apart in tune the string and its fellow are, in cents: the least and the most.
    split: (f32, f32),
    /// How the pluck is shared between the string and its fellow, as an angle in radians.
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
    /// The push on the body: its force, and how long it takes.
    thump: (f32, f32),
    /// Strokes a second of a tremolo, the slowest and the fastest a note is given.
    tremolo: (f32, f32),
    /// Cents a full pluck pulls the string sharp.
    glide: f32,
    /// How long a bend takes to arrive, in seconds.
    press: f32,
    /// Level at the output, so that all three stand where the rest of the instruments do.
    gain: f32,
}

const BUILDS: [Build; KINDS] = [
    Build {
        body: &body::SITAR,
        strings: &SITAR_STRINGS,
        // The notes of a mode either side of the tonic, both thirds and both sevenths in it, so
        // that whatever is played finds its unison, its octave and its fifth among them.
        resonant: Resonant {
            strings: &[
                0.0, 2.0, 3.0, 4.0, 5.0, 7.0, 9.0, 10.0, 12.0, 14.0, 16.0, 17.0, 19.0,
            ],
            tonic: 55.0,
            sustain: 1.0,
            coupling: 3.6,
        },
        stiffness: 2.0e-5,
        sustain: 1.0,
        tracking: 0.3,
        friction: 0.8,
        bending: 0.8,
        viscous: 0.08,
        decays: (1.15, 0.6),
        fellow: 0.34,
        bridge: 0.001_5,
        split: (0.6, 1.2),
        angle: 0.5,
        place: 1.1,
        corner: (1_300.0, 9.0),
        edge: 0.08,
        leave: 0.000_7,
        scrape: (0.26, (2_400.0, 7_500.0), 0.003_5),
        thump: (0.06, 0.002_2),
        tremolo: (10.4, 12.4),
        glide: 5.0,
        press: 0.014,
        gain: 0.732,
    },
    Build {
        body: &body::BANJO,
        strings: &BANJO_STRINGS,
        // The fifth string, spiked to the key: the tonic an octave above the third string's.
        resonant: Resonant {
            strings: &[12.0],
            tonic: 50.0,
            sustain: 0.28,
            coupling: 2.4,
        },
        stiffness: 2.6e-5,
        sustain: 0.32,
        tracking: 0.35,
        friction: 1.2,
        bending: 0.7,
        viscous: 0.3,
        decays: (1.5, 0.8),
        fellow: 0.30,
        bridge: 0.005,
        split: (0.8, 1.6),
        angle: 0.32,
        place: 1.0,
        corner: (2_000.0, 7.5),
        edge: 0.10,
        leave: 0.000_6,
        scrape: (0.30, (900.0, 5_200.0), 0.004),
        thump: (0.42, 0.001_9),
        tremolo: (11.2, 13.4),
        glide: 6.0,
        press: 0.010,
        gain: 1.692,
    },
    Build {
        body: &body::OUD,
        strings: &OUD_STRINGS,
        // The open courses below and above, a fourth apart.
        resonant: Resonant {
            strings: &[-7.0, 0.0, 5.0, 10.0],
            tonic: 45.0,
            sustain: 0.4,
            coupling: 1.4,
        },
        stiffness: 5.0e-5,
        sustain: 0.6,
        tracking: 0.4,
        friction: 2.4,
        bending: 1.4,
        viscous: 2.2,
        decays: (1.0, 0.95),
        fellow: 0.92,
        bridge: 0.003,
        split: (1.8, 3.5),
        angle: 0.70,
        place: 0.82,
        corner: (900.0, 8.0),
        edge: 0.04,
        leave: 0.001_4,
        scrape: (0.16, (600.0, 3_200.0), 0.005),
        thump: (0.16, 0.003),
        tremolo: (9.8, 11.8),
        glide: 3.0,
        press: 0.012,
        gain: 0.659,
    },
];

pub(super) fn descriptors() -> Vec<ParamDescriptor> {
    vec![
        ParamDescriptor::new(P_INSTRUMENT, "instrument", "Instrument", 0.0, 2.0, 0.0)
            .with_choices(INSTRUMENTS),
        ParamDescriptor::percent(P_HARDNESS, "hardness", "Pluck Hardness", 0.62),
        ParamDescriptor::new(P_POSITION, "position", "Pluck Position", 0.04, 0.5, 0.12)
            .with_unit(ParamUnit::Percent),
        ParamDescriptor::new(P_DECAY, "decay", "Decay", 0.3, 16.0, DECAY)
            .with_unit(ParamUnit::Seconds),
        ParamDescriptor::percent(P_DAMPING, "damping", "Damping", DAMPING),
        ParamDescriptor::percent(P_JAWARI, "jawari", "Jawari Buzz", 0.52).with_description(
            "How closely the string lies along the curved bridge. The sitar's own buzz; above 70% \
             it is added to the banjo and the oud too.",
        ),
        ParamDescriptor::percent(P_SYMPATHY, "sympathy", "Sympathetic & Drone", 0.48)
            .with_description(
                "How strongly the bridge drives the strings that are not played: the sitar's \
                 taraf, and the chikari a hard stroke catches; the banjo's fifth string; the \
                 oud's open courses.",
            ),
        ParamDescriptor::percent(P_BODY, "body", "Body & Head", 0.85),
        ParamDescriptor::percent(
            P_PICK_NOISE,
            "pick_noise",
            "Mizrab & Pick Click",
            PICK_NOISE,
        ),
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
    jawari: f32,
    sympathy: f32,
    body: f32,
    /// The pick's noise as a multiple of a `Build`'s own levels.
    pick_noise: f32,
    release: f32,
    technique: Technique,
}

impl Settings {
    /// How closely the bridge of instrument `kind` lies under its string: the control itself on
    /// a sitar, and on the others only the top of its travel.
    fn curve(&self, kind: usize) -> f32 {
        if kind == SITAR {
            self.jawari
        } else {
            ((self.jawari - JAWARI_ADDED_FROM) / (1.0 - JAWARI_ADDED_FROM)).clamp(0.0, 1.0)
        }
    }
}

/// How far partial `order` moves at `at` along the string from the bridge, over the length of it
/// that lies on the curve there.
fn curve_shape(order: f32, at: f32) -> f32 {
    let across = PI * order * CONTACT_WIDTH;
    (PI * order * at).sin() * (-0.5 * across * across).exp()
}

/// One place on the *jawari*, and what the string has left there.
#[derive(Clone, Debug, Default)]
struct Contact {
    point: Point,
    /// Impulse of one sample at unit compression.
    push: f32,
    /// How far the curve has fallen away here, as a share of what it has at its end.
    fall: f32,
    /// What this place holds of the string's energy.
    stored: f32,
    /// Whether the string can reach it before the next control tick.
    near: bool,
}

impl Contact {
    /// One sample of the string against this place, `gap` being the clearance at the curve's
    /// end and `unit` what brings a [`Point`]'s displacement to the same measure. Returns how far
    /// the string is pressed in.
    #[inline]
    fn bear(&mut self, rotors: &mut Rotors, unit: f32, gap: f32) -> f32 {
        let compression = -rotors.displacement(&self.point) * unit - gap * self.fall;
        if compression.is_nan() || compression <= 0.0 {
            self.stored = 0.0;
            return 0.0;
        }
        let wanted = self.push * compression * (1.0 + compression);
        let speed = rotors.velocity(&self.point);
        let mobility = self.point.mobility().max(1.0e-9);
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
                self.stored - CONTACT_RETURNS * given
            } else {
                (self.stored - given).max(0.0)
            };
            rotors.knock(&self.point, impulse);
        }
        compression
    }
}

/// The curved bridge, and the string that rolls along it.
///
/// A row of penalty springs under a parabola stands in for the bone, each stiffening as the
/// string is pressed onto it. An explicit spring that stiff could pump energy into what it
/// touches, so what each may give is kept in an account of its own: the string pays in as it is
/// slowed, a little is lost, and no push may give the string more than its account holds. The
/// string and the accounts together can therefore only ever lose.
#[derive(Clone, Debug)]
struct Jawari {
    contacts: [Contact; CONTACTS],
    /// The most each phasor can move each place, for a phasor of unit size, in the measure of
    /// the clearance.
    most: Vec<[f32; CONTACTS]>,
    /// One unit of a [`Point`]'s displacement, as a share of [`SWING`].
    unit: f32,
    /// Clearance at the end of the curve, as a share of the same swing.
    gap: f32,
    /// Whether the string can still reach the curve anywhere.
    armed: bool,
    /// The deepest press of each part of the last period, for the picture.
    trace: [f32; MOTION_SCOPE],
    phase: f32,
    step: f32,
}

impl Default for Jawari {
    fn default() -> Self {
        Self {
            contacts: Default::default(),
            most: Vec::new(),
            unit: 0.0,
            gap: f32::INFINITY,
            armed: false,
            trace: [0.0; MOTION_SCOPE],
            phase: 0.0,
            step: 0.0,
        }
    }
}

impl Jawari {
    fn prepare(&mut self, capacity: usize) {
        for contact in &mut self.contacts {
            contact.point.prepare(capacity);
        }
        self.most = vec![[0.0; CONTACTS]; capacity];
        self.rest();
    }

    /// Forgets the string.
    fn rest(&mut self) {
        for contact in &mut self.contacts {
            contact.point.clear();
            contact.stored = 0.0;
        }
        self.most.fill([0.0; CONTACTS]);
        self.armed = false;
        self.trace = [0.0; MOTION_SCOPE];
        self.phase = 0.0;
    }

    /// Lays partial `order`, which is phasor `index` at `hz`, along the curve, with `share` of
    /// its motion square to it.
    fn lay(&mut self, index: usize, order: f32, hz: f32, share: f32) {
        let Some(most) = self.most.get_mut(index) else {
            return;
        };
        for ((contact, at), most) in self.contacts.iter_mut().zip(CURVE).zip(most) {
            let shape = share * curve_shape(order, at);
            contact.point.set(index, shape, hz);
            *most = shape.abs() / (SWING * order);
        }
    }

    /// Scales the curve to a string at `fundamental` whose partials have all been laid on it.
    fn fit(&mut self, fundamental: f32, rate: f32) {
        let bounce = BOUNCE_HZ * (fundamental / BOUNCE_NOTE).powf(BOUNCE_TRACKING);
        let bounce = TAU * bounce.min(BOUNCE_BAND * rate);
        self.unit = TAU * fundamental / SWING;
        for (contact, at) in self.contacts.iter_mut().zip(CURVE) {
            let mobility = contact.point.mobility().max(1.0e-9);
            contact.push = bounce * bounce / (self.unit * mobility * rate);
            contact.fall = (at / CURVE_END) * (at / CURVE_END);
            contact.near = true;
        }
        self.step = fundamental / rate * MOTION_SCOPE as f32;
    }

    /// Files the curve as close under the string as `amount` says, out of reach at zero.
    fn raise(&mut self, amount: f32) {
        self.gap = if amount > 0.0 {
            GAP.0 * (GAP.1 / GAP.0).powf(amount.min(1.0))
        } else {
            f32::INFINITY
        };
    }

    /// Works out where the string can still reach the curve before it is next asked. Until it
    /// touches, each partial can only shrink, so the sum of their swings is a bound; a push
    /// further in that sends it further out is met a tick later.
    fn arm(&mut self, rotors: &Rotors, count: usize) {
        let mut swing = [0.0_f32; CONTACTS];
        if self.gap.is_finite() {
            for (index, most) in self.most.iter().enumerate().take(count) {
                let (re, im) = rotors.at(index);
                let size = re.hypot(im);
                for (swing, most) in swing.iter_mut().zip(most) {
                    *swing += size * most;
                }
            }
        }
        self.armed = false;
        for (contact, swing) in self.contacts.iter_mut().zip(swing) {
            contact.near = swing > self.gap * contact.fall;
            if !contact.near {
                contact.stored = 0.0;
            }
            self.armed |= contact.near;
        }
    }

    /// One sample of the string against the whole curve, from the bridge's edge outward.
    #[inline]
    fn roll(&mut self, rotors: &mut Rotors) {
        let before = self.phase as usize;
        self.phase += self.step;
        if self.phase >= MOTION_SCOPE as f32 {
            self.phase -= MOTION_SCOPE as f32;
        }
        let slot = (self.phase as usize).min(MOTION_SCOPE - 1);
        if slot != before {
            self.trace[slot] = 0.0;
        }
        let mut deepest = 0.0_f32;
        for contact in &mut self.contacts {
            if contact.near {
                deepest = deepest.max(contact.bear(rotors, self.unit, self.gap));
            }
        }
        self.trace[slot] = self.trace[slot].max(deepest);
    }

    /// Whether the last period pressed on the curve anywhere.
    fn is_pressed(&self) -> bool {
        self.armed && self.trace.iter().any(|press| *press > 0.0)
    }
}

/// The strings that nobody plays: the *taraf*, a fifth string, the open courses. They belong to
/// the instrument and not to a note, and go on ringing when the note that woke them has stopped.
#[derive(Clone, Debug, Default)]
struct Sympathy {
    rotors: Rotors,
    /// Whether every string is at rest, and whether the bridge has moved since the last tick.
    asleep: bool,
    driven: bool,
    /// Closing once everything has been silenced at once.
    mute: Mute,
    closing: bool,
    /// The tonic they are tuned to.
    tonic: f32,
    decay: f32,
}

impl Sympathy {
    fn prepare(&mut self) {
        self.rotors
            .prepare(SYMPATHETIC_STRINGS * SYMPATHETIC_PARTIALS);
        self.reset();
    }

    fn reset(&mut self) {
        self.rotors.rest();
        self.asleep = true;
        self.driven = false;
        self.closing = false;
        self.mute.open();
    }

    /// Tunes the strings to `pitch`, folded into the octave they are made for. Asked for while
    /// they are at rest: a player tunes to the phrase before it starts, not during it.
    fn tune(&mut self, resonant: &Resonant, pitch: f32, decay: f32, rate: f32) {
        self.tonic = resonant.tonic + (pitch - resonant.tonic).rem_euclid(12.0);
        self.decay = decay;
        let limit = (rate * BAND).min(TOP_HZ);
        let shared = decay_rate(decay * resonant.sustain);
        for (string, offset) in resonant
            .strings
            .iter()
            .enumerate()
            .take(SYMPATHETIC_STRINGS)
        {
            let fundamental = hertz(self.tonic + offset);
            for n in 0..SYMPATHETIC_PARTIALS {
                let order = (n + 1) as f32;
                let hz = fundamental * order;
                let rotor = if hz < limit {
                    let (cosine, sine) =
                        pole(hz, shared * (1.0 + SYMPATHETIC_LOSS * n as f32), rate);
                    Rotor {
                        cosine,
                        sine,
                        drive: resonant.coupling / rate,
                        listen_re: 0.0,
                        listen_im: 1.0,
                    }
                } else {
                    Rotor::default()
                };
                self.rotors.set(string * SYMPATHETIC_PARTIALS + n, rotor);
            }
        }
        self.rotors
            .set_len(resonant.strings.len().min(SYMPATHETIC_STRINGS) * SYMPATHETIC_PARTIALS);
    }

    /// Once a control tick: strings that have died away are put to rest.
    fn tick(&mut self) {
        if self.closing && self.mute.is_closed() {
            self.reset();
        }
        if !std::mem::take(&mut self.driven)
            && !self.asleep
            && self.rotors.settle(SYMPATHETIC_FLOOR) == 0.0
        {
            self.asleep = true;
        }
    }

    /// Drives the strings with what the bridge does in `bus`, `amount` of it, and adds what
    /// they give back.
    fn ring(&mut self, bus: &mut [f32], amount: f32) {
        let frames = bus.len().min(TICK);
        let mut force = [0.0_f32; TICK];
        if amount > 0.0 {
            for (force, bridge) in force.iter_mut().zip(bus.iter()) {
                *force = bridge * amount;
            }
            if force.iter().any(|force| *force != 0.0) {
                self.driven = true;
                self.asleep = false;
            }
        }
        if self.asleep {
            return;
        }
        let mut heard = [0.0_f32; TICK];
        self.rotors
            .ring_driven(&force[..frames], &mut heard[..frames]);
        for (bridge, heard) in bus.iter_mut().zip(heard) {
            *bridge += heard * self.mute.next();
        }
    }
}

/// The *chikari*: two high strings the mizrab catches at the end of a hard stroke, tuned here to
/// the octaves of the note so that they are never out of the harmony.
#[derive(Clone, Debug, Default)]
struct Chikari {
    rotors: Rotors,
    hz: [f32; CHIKARI_STRINGS * CHIKARI_PARTIALS],
    moving: f32,
}

impl Chikari {
    fn prepare(&mut self) {
        self.rotors.prepare(CHIKARI_STRINGS * CHIKARI_PARTIALS);
    }

    fn rest(&mut self) {
        self.rotors.rest();
        self.moving = 0.0;
    }

    /// Tunes the pair to a note at `pitch`, at rest.
    fn tune(&mut self, pitch: f32, gain: f32, rate: f32) {
        self.rotors.clear();
        self.moving = 0.0;
        let high = 74.0 + (pitch - 74.0).rem_euclid(12.0);
        let limit = (rate * BAND).min(TOP_HZ);
        for (index, slot) in self.hz.iter_mut().enumerate() {
            let (string, n) = (index / CHIKARI_PARTIALS, index % CHIKARI_PARTIALS);
            let hz = hertz(high + 12.0 * string as f32) * (n + 1) as f32;
            *slot = if hz < limit { hz } else { 0.0 };
            self.rotors.set(
                index,
                Rotor {
                    listen_im: gain,
                    ..Rotor::default()
                },
            );
        }
        self.rotors.set_len(CHIKARI_STRINGS * CHIKARI_PARTIALS);
    }

    /// Sets how fast the pair dies, `hand` being what a hand on the strings adds, in nepers a
    /// second.
    fn damp(&mut self, decay: f32, hand: f32, rate: f32) {
        let shared = decay_rate(CHIKARI_SECONDS * decay / DECAY);
        for (index, hz) in self.hz.iter().enumerate() {
            let n = (index % CHIKARI_PARTIALS) as f32;
            let (cosine, sine) = if *hz > 0.0 {
                pole(*hz, shared * (1.0 + 0.25 * n) + hand, rate)
            } else {
                (0.0, 0.0)
            };
            self.rotors.turn(index, cosine, sine);
        }
    }

    /// Catches both strings with a moving mizrab: they start from where they are, with a speed.
    fn strike(&mut self, strength: f32) {
        for (index, hz) in self.hz.iter().enumerate() {
            if *hz <= 0.0 {
                continue;
            }
            let order = (index % CHIKARI_PARTIALS + 1) as f32;
            let (re, im) = self.rotors.at(index);
            let thrown =
                strength * CHIKARI_LEVEL * pluck_share(order, 0.13) * release_rolloff(*hz, 7_000.0);
            self.rotors.place(index, re + thrown, im);
        }
        self.moving = strength;
    }
}

/// One stroke of a pick or a finger.
#[derive(Clone, Copy, Debug)]
struct Stroke {
    /// How hard, how hard a thing, and where along the string.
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
    /// Where the string sounds: an octave under the note for a harmonic.
    pitch: f32,
    fundamental: f32,
    stiffness: f32,
    velocity: f32,
    /// What the player's hand has learnt of the body, as a gain.
    evened: f32,
    contact: f32,
    hardness: f32,
    /// The Mizrab & Pick Click control as the note was started.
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
    jawari: Jawari,
    chikari: Chikari,
}

impl Voice {
    /// Index of partial `n` (from zero) of the string. Its fellow's is the next one, for the
    /// first `paired`.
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
        let count = self.count();
        for (index, (hz, nepers)) in self.hz.iter().zip(&self.nepers).enumerate().take(count) {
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
            let to_im = im * stroke.keeps + aside * cosine;
            self.rotors
                .place(across, re * stroke.keeps + thrown * cosine, to_im);
            step += to_im - im;
            if n < self.paired {
                let (re, im) = self.rotors.at(across + 1);
                let to_im = im * stroke.keeps + aside * sine;
                self.rotors
                    .place(across + 1, re * stroke.keeps + thrown * sine, to_im);
                step += build.fellow * (to_im - im);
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
        // A faster stroke drives the body harder than in proportion.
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
        // The hand wanders about its place, not away from it.
        let place = self.contact;
        let stroke = Stroke {
            strength: self.velocity * TREMOLO_STRENGTH * scatter * if up { UP_STROKE } else { 1.0 },
            hardness: self.hardness * if up { 0.85 } else { 1.0 },
            contact: (place * (1.0 + 0.1 * (seeded(self.seed, salt + 1) - 0.5))).clamp(0.02, 0.5),
            way: if up { -1.0 } else { 1.0 },
            keeps: PICKED_UP,
            noise: self.noise * if up { UP_NOISE } else { 1.0 },
        };
        let step = self.pluck(&stroke, rate);
        self.contact = place;
        self.taken = Declick::from(self.taken.value - step, rate);
        self.energy = self.energy.max(self.low_energy());
        let jitter = 1.0 + TREMOLO_JITTER * (seeded(self.seed, salt + 2) - 0.5);
        self.next_stroke += self.stroke_gap(rate) * jitter;
    }

    /// Samples between this note's strokes, before each one's own wander.
    fn stroke_gap(&self, rate: f32) -> f32 {
        let (slow, fast) = BUILDS[self.kind].tremolo;
        rate / (slow + (fast - slow) * seeded(self.seed, 90))
    }

    fn arm(&mut self) {
        let count = self.count();
        self.jawari.arm(&self.rotors, count);
    }
}

/// The sitar, the banjo and the oud.
pub(super) struct WorldStrings {
    rate: f32,
    settings: Settings,
    performance: Performance,
    voices: Vec<Voice>,
    /// A body and a set of sympathetic strings for each instrument, so that moving the control
    /// under a ringing note neither allocates nor moves the note to another box.
    bodies: [Radiator; KINDS],
    sympathies: [Sympathy; KINDS],
    /// The push the strings let go of have taken off each one's bridge.
    preloads: [Preload; KINDS],
    pan_step: f32,
    /// How far a bend moves toward its target each control tick, on each instrument.
    press_step: [f32; KINDS],
}

impl WorldStrings {
    pub(super) fn new() -> Self {
        Self {
            rate: 48_000.0,
            settings: Settings::default(),
            performance: Performance::default(),
            voices: Vec::new(),
            bodies: Default::default(),
            sympathies: Default::default(),
            preloads: Default::default(),
            pan_step: 1.0,
            press_step: [1.0; KINDS],
        }
    }

    fn bend_cents(&self) -> f32 {
        self.performance.bend * 100.0
    }

    /// Works out how fast every partial of voice `index` dies from the controls as they stand,
    /// and how near the curve of the bridge is.
    fn set_rates(&mut self, index: usize) {
        let (settings, rate) = (self.settings, self.rate);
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
        // What a hand laid on the strings takes from all of them alike.
        let mut resting = voice.restruck + palm * palm * 40.0;
        if !voice.held {
            resting += decay_rate(settings.release);
        }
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
            voice.nepers[across] = string * build.decays.0 + drained + hand;
            if n < voice.paired {
                voice.nepers[across + 1] = string * build.decays.1 + hand;
            }
        }
        voice.jawari.raise(settings.curve(voice.kind));
        voice.chikari.damp(settings.decay, resting, rate);
    }

    /// Takes changed losses up at once, at the pitch the string is at.
    fn refresh(&mut self, index: usize) {
        self.set_rates(index);
        let rate = self.rate;
        let voice = &mut self.voices[index];
        let tuned = voice.tuned;
        voice.retune(tuned, rate);
        voice.arm();
    }

    /// The pick comes to rest on every other voice sounding the string at `pitch`, which is
    /// about to be plucked again.
    fn rest_on(&mut self, index: usize, pitch: f32) {
        let rate = self.rate;
        for (other, voice) in self.voices.iter_mut().enumerate() {
            if other == index || !voice.sounding || (voice.pitch - pitch).abs() >= 0.5 {
                continue;
            }
            let more = decay_rate(RESTRIKE) - voice.restruck;
            voice.restruck = decay_rate(RESTRIKE);
            let count = voice.count();
            for nepers in voice.nepers.iter_mut().take(count) {
                *nepers += more;
            }
            let shrink = (-more / rate).exp();
            voice.rotors.shrink(shrink);
            voice.chikari.rotors.shrink(shrink);
        }
    }

    /// Tunes the strings of instrument `kind` that ring by themselves to `pitch`, if they are at
    /// rest to be tuned.
    fn tune_to(&mut self, kind: usize, pitch: f32) {
        let sympathy = &mut self.sympathies[kind];
        if sympathy.asleep {
            sympathy.tune(
                &BUILDS[kind].resonant,
                pitch,
                self.settings.decay,
                self.rate,
            );
        }
    }
}

impl Engine for WorldStrings {
    fn prepare(&mut self, rate: f32, voices: usize) {
        self.rate = rate;
        self.voices = (0..voices)
            .map(|_| {
                let mut voice = Voice::default();
                voice.rotors.prepare(ROTORS);
                voice.jawari.prepare(ROTORS);
                voice.chikari.prepare();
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
        for sympathy in &mut self.sympathies {
            sympathy.prepare();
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
            voice.jawari.rest();
            voice.chikari.rest();
        }
        for body in &mut self.bodies {
            body.reset();
        }
        for sympathy in &mut self.sympathies {
            sympathy.reset();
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
            jawari: params.at(P_JAWARI),
            sympathy: params.at(P_SYMPATHY),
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
        for (sympathy, build) in self.sympathies.iter_mut().zip(&BUILDS) {
            if !sympathy.asleep && sympathy.decay != self.settings.decay {
                let tonic = sympathy.tonic;
                sympathy.tune(&build.resonant, tonic, self.settings.decay, self.rate);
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
        self.tune_to(kind, note.pitch);
        // A string stopped on a neck is a shorter piece of an open one, and stiffer as the
        // square of that.
        let shorter = fretted(pitch, build.strings).1;
        let stiffness = (build.stiffness * shorter * shorter).min(5.0e-3);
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
        voice.jawari.rest();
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
        // The note is midway between the string and its fellow.
        let apart = build.split.0 + (build.split.1 - build.split.0) * seeded(note.seed, 2);
        let half = (apart / 2400.0).exp2();
        for n in 0..partials {
            let order = (n + 1) as f32;
            let hz = fundamental * partial_ratio(order, stiffness);
            let across = voice.across(n);
            let paired = n < voice.paired;
            let lower = if paired { hz / half } else { hz };
            voice.hz[across] = lower;
            voice.rotors.set(
                across,
                Rotor {
                    listen_im: build.gain,
                    ..Rotor::default()
                },
            );
            voice.jawari.lay(across, order, lower, 1.0);
            if paired {
                voice.hz[across + 1] = hz * half;
                voice.rotors.set(
                    across + 1,
                    Rotor {
                        listen_im: build.gain * build.fellow,
                        ..Rotor::default()
                    },
                );
                voice
                    .jawari
                    .lay(across + 1, order, hz * half, CONTACT_FELLOW);
            }
        }
        voice.rotors.set_len(voice.count());
        voice.jawari.fit(fundamental, rate);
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
        voice.chikari.tune(note.pitch, build.gain, rate);
        if kind == SITAR {
            let caught = ((note.velocity - CHIKARI_FROM) / (1.0 - CHIKARI_FROM)).clamp(0.0, 1.0);
            if caught * settings.sympathy > 0.0 {
                voice.chikari.strike(caught * settings.sympathy);
            }
        }
        voice.energy = voice.low_energy().max(1.0e-12);
        voice.glide = build.glide * note.velocity * note.velocity;
        voice.bent = bend;
        self.set_rates(index);
        let voice = &mut self.voices[index];
        voice.retune(bend + voice.glide, rate);
        voice.arm();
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

    fn hush(&mut self) {
        for sympathy in &mut self.sympathies {
            if !sympathy.asleep {
                sympathy.closing = true;
                sympathy.mute.close(self.rate);
            }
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
            for sympathy in &mut self.sympathies {
                sympathy.tick();
            }
            for voice in self.voices.iter_mut().filter(|voice| voice.sounding) {
                voice.moving = voice.rotors.settle(FLOOR);
                if voice.chikari.moving > 0.0 {
                    voice.chikari.moving = voice.chikari.rotors.settle(FLOOR);
                }
                let picked = picking && voice.held && voice.partials > 0;
                let quiet = voice.moving == 0.0
                    && voice.chikari.moving == 0.0
                    && !voice.scrape.is_active()
                    && !voice.thump.is_active();
                if (quiet && !picked) || voice.mute.is_closed() {
                    voice.sounding = false;
                    voice.rotors.rest();
                    voice.jawari.rest();
                    voice.chikari.rest();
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
                // The hand pulls the string to its new pitch; it does not jump there.
                voice.bent += (bend - voice.bent) * self.press_step[voice.kind];
                if (bend - voice.bent).abs() < 0.05 {
                    voice.bent = bend;
                }
                let cents = voice.bent + voice.stretch();
                if (cents - voice.tuned).abs() > 0.25 {
                    voice.retune(cents, rate);
                }
                voice.arm();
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
        let mut high = [0.0_f32; TICK];
        for voice in self.voices.iter_mut().filter(|voice| voice.sounding) {
            let string = &mut string[..frames];
            string.fill(0.0);
            // A string still on the pick does not move.
            let waits = (voice.hold as usize).min(frames);
            voice.hold -= waits as u32;
            let free = &mut string[waits..];
            if voice.jawari.armed {
                for sample in free.iter_mut() {
                    voice.rotors.ring(std::slice::from_mut(sample));
                    voice.jawari.roll(&mut voice.rotors);
                }
            } else {
                voice.rotors.ring(free);
            }
            let high = &mut high[..frames];
            high.fill(0.0);
            if voice.chikari.moving > 0.0 {
                voice.chikari.rotors.ring(high);
            }
            voice.since = voice.since.saturating_add(frames as u32);
            let gain = BUILDS[voice.kind].gain;
            let target = voice.pan * width;
            let [to_mid, to_side] = &mut buses[voice.kind];
            let [off_mid, off_side] = &mut lifted[voice.kind];
            for (frame, (((sample, high), to_mid), to_side)) in string
                .iter()
                .zip(high.iter())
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
                let heard = (sample * let_go + high + voice.taken.next() + contact)
                    * voice.mute.next()
                    + voice.declick.next();
                voice.pan_now += (target - voice.pan_now) * self.pan_step;
                voice.last = heard;
                *to_mid += heard;
                *to_side += heard * voice.pan_now;
                off_mid[frame] += leaving;
                off_side[frame] += leaving * voice.pan_now;
            }
        }
        let bridges = self
            .bodies
            .iter_mut()
            .zip(self.sympathies.iter_mut())
            .zip(self.preloads.iter_mut());
        for (((body, sympathy), preload), ([bus_mid, bus_side], lifted)) in
            bridges.zip(buses.iter_mut().zip(&lifted))
        {
            let (bus_mid, bus_side) = (&mut bus_mid[..frames], &mut bus_side[..frames]);
            sympathy.ring(bus_mid, self.settings.sympathy);
            // The strings that ring in sympathy are moved by what the played ones do; only the
            // body gives under what they no longer push it with.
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
        // The bridge's push over the last period while the string is on it, and otherwise the
        // pick's as it let go.
        if voice.jawari.is_pressed() {
            for (sample, press) in picture.scope.iter_mut().zip(voice.jawari.trace) {
                *sample = press.min(1.5);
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
    use crate::level_reference::{phrase, render};
    use crate::test_support::{
        Rig, band_amplitude, count_allocations, goertzel, max_step, peak, rms,
    };
    use auris_core::{
        AudioBuffer, Instrument, NoteEvent, ParamId, Parameterized, PrepareContext, ProcessContext,
    };
    use auris_dsp::loudness::integrated_lufs;

    const NAMES: [&str; KINDS] = ["Sitar", "Banjo", "Oud"];
    const BANJO: usize = 1;
    const OUD: usize = 2;
    const RATE: f64 = 48_000.0;

    fn on(frame: u32, pitch: u8, velocity: f32) -> NoteEvent {
        NoteEvent::note_on(frame, pitch, velocity)
    }

    fn off(frame: u32, key: u8) -> NoteEvent {
        NoteEvent::NoteOff { frame, key }
    }

    fn bend(frame: u32, semitones: f32) -> NoteEvent {
        NoteEvent::PitchBend { frame, semitones }
    }

    fn world(kind: usize, params: &[(&str, f32)]) -> Physical {
        let mut instrument = Physical::new(Model::Sitar);
        assert!(instrument.set_param_by_key("instrument", kind as f32));
        for (key, value) in params {
            assert!(instrument.set_param_by_key(key, *value), "{key}");
        }
        instrument
    }

    fn rig(kind: usize, params: &[(&str, f32)]) -> Rig {
        Rig::new(Box::new(world(kind, params)), RATE, 256, 2)
    }

    fn db(ratio: f64) -> f64 {
        20.0 * ratio.max(1.0e-12).log10()
    }

    fn level(samples: &[f32]) -> f64 {
        db(f64::from(rms(samples)))
    }

    fn key_hz(key: u8) -> f64 {
        f64::from(hertz(f32::from(key)))
    }

    /// Root of the summed power between two frequencies, from every partial there of a note at
    /// `hz` read a hair to either side.
    fn band(samples: &[f32], rate: f64, hz: f64, from: f64, to: f64) -> f64 {
        let mut power = 0.0;
        let mut order = (from / hz).ceil();
        while order * hz < to {
            let strongest = (-3..=12)
                .map(|step| goertzel(samples, rate, order * hz * (1.0 + f64::from(step) * 0.001)))
                .fold(0.0, f64::max);
            power += strongest * strongest;
            order += 1.0;
        }
        power.sqrt()
    }

    /// Cents from `hz` at which the spectrum peaks, within `reach` of it.
    fn cents(samples: &[f32], hz: f64, reach: i32) -> f64 {
        let strength = |c: f64| goertzel(samples, RATE, hz * (c / 1_200.0).exp2());
        (-reach..=reach)
            .map(f64::from)
            .max_by(|a, b| strength(*a).total_cmp(&strength(*b)))
            .unwrap()
    }

    /// A string at `hz` that loses nothing by itself, plucked at `size`, over a curve `amount`
    /// of the way up.
    fn lossless(hz: f32, rate: f32, size: f32, amount: f32) -> (Rotors, Jawari, usize) {
        let (mut rotors, mut jawari) = (Rotors::default(), Jawari::default());
        rotors.prepare(64);
        jawari.prepare(64);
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
            jawari.lay(n, order, hz * order, 1.0);
        }
        rotors.set_len(count);
        for n in 0..count {
            rotors.place(n, 0.0, size * pluck_share((n + 1) as f32, 0.12));
        }
        jawari.fit(hz, rate);
        jawari.raise(amount);
        (rotors, jawari, count)
    }

    fn energy(rotors: &Rotors, count: usize) -> f64 {
        (0..count)
            .map(|n| {
                let (re, im) = rotors.at(n);
                0.5 * (f64::from(re) * f64::from(re) + f64::from(im) * f64::from(im))
            })
            .sum()
    }

    #[test]
    fn all_three_instruments_stand_at_the_reference_level() {
        for (kind, name) in NAMES.iter().enumerate() {
            let out = render(&mut world(kind, &[]), &phrase("auris.physical.sitar"));
            let top = 20.0 * peak(out.channel(0)).max(peak(out.channel(1))).log10();
            let lufs = integrated_lufs(&out).unwrap();
            println!("{name:6} {lufs:.3} LUFS, peak {top:.2} dBFS");
            assert!((lufs + 23.0).abs() < 0.25, "{name}: {lufs} LUFS");
            assert!(top < -1.5, "{name} peaks at {top} dBFS");
        }
    }

    #[test]
    fn the_controls_are_in_the_order_they_are_stored_in() {
        let instrument = world(SITAR, &[]);
        assert_eq!(instrument.descriptor().id, "auris.physical.sitar");
        assert_eq!(instrument.descriptor().name, "Physical Sitar & Banjo");
        let expected: [(&str, f32); 14] = [
            ("instrument", 0.0),
            ("hardness", 0.62),
            ("position", 0.12),
            ("decay", 6.5),
            ("damping", 0.22),
            ("jawari", 0.52),
            ("sympathy", 0.48),
            ("body", 0.85),
            ("pick_noise", 0.35),
            ("release", 0.22),
            ("technique", 0.0),
            ("level", -12.0),
            ("width", 1.0),
            ("quality", 1.0),
        ];
        let params = instrument.parameters();
        assert_eq!(params.len(), expected.len());
        for (index, (param, (key, default))) in params.iter().zip(expected).enumerate() {
            assert_eq!(param.id, ParamId(index as u32));
            assert_eq!(param.key, key);
            assert_eq!(param.default, default, "{key}");
        }
        let choices = |key: &str| instrument.descriptor_for_key(key).unwrap().choices.to_vec();
        assert_eq!(choices("instrument"), INSTRUMENTS);
        assert_eq!(choices("technique"), TECHNIQUES);
    }

    #[test]
    fn the_curve_and_the_string_together_never_gain_energy() {
        for rate in [8_000.0, 44_100.0, 48_000.0, 192_000.0] {
            for amount in [0.2, 0.52, 1.0] {
                for (hz, size) in [(40.0, 3.0), (220.0, 1.0), (220.0, -8.0), (1_400.0, 1.0)] {
                    let (mut rotors, mut jawari, count) = lossless(hz, rate, size, amount);
                    let given = energy(&rotors, count);
                    let mut met = false;
                    for _ in 0..20_000 {
                        rotors.ring(&mut [0.0]);
                        jawari.roll(&mut rotors);
                        let held: f32 = jawari.contacts.iter().map(|contact| contact.stored).sum();
                        met |= held > 0.0;
                        let now = energy(&rotors, count) + f64::from(held);
                        assert!(
                            now <= given * 1.001,
                            "{hz} Hz at {rate}, curve {amount}: {given} became {now}"
                        );
                    }
                    assert!(met, "{hz} Hz at {rate} never met the curve at {amount}");
                }
            }
        }
    }

    #[test]
    fn a_wider_swing_rolls_further_out_along_the_curve() {
        // How many of the places along the bridge a string of each size ever presses on.
        let reached = |size: f32| {
            let (mut rotors, mut jawari, _) = lossless(147.0, 48_000.0, size, 0.52);
            let mut pressed = [false; CONTACTS];
            for _ in 0..2_000 {
                rotors.ring(&mut [0.0]);
                for (contact, pressed) in jawari.contacts.iter_mut().zip(&mut pressed) {
                    *pressed |= contact.bear(&mut rotors, jawari.unit, jawari.gap) > 0.0;
                }
            }
            pressed.iter().filter(|pressed| **pressed).count()
        };
        let counts = [1.0_f32, 0.1, 0.06, 0.02, 0.001].map(reached);
        println!("places reached {counts:?}");
        assert_eq!(counts[0], CONTACTS);
        assert_eq!(counts[4], 0);
        assert!(counts.windows(2).all(|pair| pair[0] >= pair[1]));
        assert!(
            counts.iter().any(|count| (1..CONTACTS).contains(count)),
            "the contact never drew in: {counts:?}"
        );
    }

    #[test]
    fn a_string_out_of_reach_of_the_curve_is_told_so_and_one_within_it_is_not() {
        for (size, reaches) in [(1.0, true), (1.0e-5, false)] {
            let (mut rotors, mut jawari, count) = lossless(220.0, 48_000.0, size, 0.52);
            jawari.arm(&rotors, count);
            assert_eq!(jawari.armed, reaches, "at {size}");
            if !reaches {
                let before = energy(&rotors, count);
                for _ in 0..4_000 {
                    rotors.ring(&mut [0.0]);
                    jawari.roll(&mut rotors);
                }
                assert!((energy(&rotors, count) / before - 1.0).abs() < 1.0e-3);
            }
        }
        let (rotors, mut jawari, count) = lossless(220.0, 48_000.0, 1.0, 0.0);
        jawari.arm(&rotors, count);
        assert!(!jawari.armed, "a flat edge is no curve");
    }

    #[test]
    fn the_jawari_blooms_between_two_and_six_kilohertz_and_is_paid_for() {
        for key in [45_u8, 52, 60, 64] {
            let hz = key_hz(key);
            let take = |jawari: f32| {
                rig(SITAR, &[("jawari", jawari), ("sympathy", 0.0)])
                    .render(60_000, &[on(0, key, 0.8)])
            };
            let (plain, buzzing) = (take(0.0), take(0.8));
            assert!(peak(&buzzing) < peak(&plain) * 1.5);
            // Long after the mizrab has gone: 0.2 to 0.4 s, and half a second to a whole one.
            // The longer the note has gone on, the more of its top is the bridge's doing: a low
            // string still has some of the pluck's own in the first of these.
            for (window, least) in [(9_600..19_200, 2.0), (24_000..48_000, 6.0)] {
                let (plain, buzzing) = (&plain[window.clone()], &buzzing[window]);
                let halo = |a: &[f32]| band(a, RATE, hz, 2_000.0, 6_000.0);
                let louder = db(halo(buzzing) / halo(plain));
                println!("MIDI {key}: the halo rose {louder:.1} dB");
                assert!(louder > least, "MIDI {key}: the halo rose {louder:.1} dB");
                let whole = level(buzzing) - level(plain);
                assert!(whole < 1.0, "MIDI {key}: the note grew by {whole:.1} dB");
            }
            let deep = |a: &[f32]| goertzel(&a[24_000..38_400], RATE, hz);
            assert!(
                deep(&buzzing) < deep(&plain) * 0.9,
                "MIDI {key}: the fundamental gave nothing up"
            );
        }
    }

    #[test]
    fn the_halo_moves_down_through_the_partials_as_the_note_goes_on() {
        let hz = key_hz(49);
        let audio = rig(SITAR, &[("jawari", 0.8), ("sympathy", 0.0), ("body", 0.0)])
            .render(144_000, &[on(0, 49, 0.9)]);
        let centre = |window: &[f32]| {
            let (mut weighted, mut total) = (0.0, 0.0);
            for step in 0..12 {
                let from = 1_000.0 + 500.0 * f64::from(step);
                let power = band(window, RATE, hz, from, from + 500.0).powi(2);
                weighted += power * (from + 250.0);
                total += power;
            }
            weighted / total
        };
        let [early, middle, late] =
            [2_400, 24_000, 96_000].map(|at| centre(&audio[at..at + 14_400]));
        println!("halo centred at {early:.0}, {middle:.0} and {late:.0} Hz");
        assert!(early > middle && middle > late, "{early} {middle} {late}");
        assert!(early > late * 1.25, "{early} to {late}");
    }

    #[test]
    fn the_jawari_buzzes_alike_at_every_sample_rate() {
        let halo = |rate: f64| {
            let audio = Rig::new(
                Box::new(world(SITAR, &[("jawari", 0.8), ("sympathy", 0.0)])),
                rate,
                256,
                2,
            )
            .render(rate as usize / 2, &[on(0, 57, 0.8)]);
            db(band(
                &audio[(rate * 0.15) as usize..(rate * 0.4) as usize],
                rate,
                key_hz(57),
                1_500.0,
                5_000.0,
            ))
        };
        let [low, middle, high] = [44_100.0, 48_000.0, 96_000.0].map(halo);
        println!("halo {low:.1}, {middle:.1} and {high:.1} dB");
        assert!((low - middle).abs() < 3.0 && (high - middle).abs() < 3.0);
    }

    #[test]
    fn a_string_on_the_curve_stays_in_tune() {
        for jawari in [0.0, 0.52, 1.0] {
            for key in [43_u8, 55, 67, 79] {
                let audio = rig(SITAR, &[("jawari", jawari), ("sympathy", 0.0)])
                    .render(33_600, &[on(0, key, 0.8)]);
                let off = cents(&audio[9_600..], key_hz(key), 60);
                assert!(off.abs() < 10.0, "MIDI {key} at {jawari}: {off} cents");
            }
        }
    }

    #[test]
    fn a_banjo_and_an_oud_buzz_only_when_a_curve_is_added() {
        for kind in [BANJO, OUD] {
            let take =
                |jawari: f32| rig(kind, &[("jawari", jawari)]).render(24_000, &[on(0, 60, 0.8)]);
            let plain = take(0.0);
            assert!(plain == take(0.52), "{}: not clean", NAMES[kind]);
            assert!(plain == take(JAWARI_ADDED_FROM), "{}", NAMES[kind]);
            assert!(plain != take(1.0), "{}: no curve was added", NAMES[kind]);
        }
    }

    /// Seconds a note takes to lose sixty decibels, from how fast it falls between two and
    /// seven tenths of a second.
    fn t60(kind: usize, key: u8) -> f64 {
        let audio =
            rig(kind, &[("jawari", 0.0), ("sympathy", 0.0)]).render(48_000, &[on(0, key, 0.8)]);
        let fell = level(&audio[4_800..14_400]) - level(&audio[28_800..38_400]);
        60.0 * 0.5 / fell
    }

    #[test]
    fn a_banjo_dies_away_soonest_and_a_sitar_last() {
        for key in [55_u8, 60, 64] {
            let [sitar, banjo, oud] = [SITAR, BANJO, OUD].map(|kind| t60(kind, key));
            println!("MIDI {key}: sitar {sitar:.2} s, banjo {banjo:.2} s, oud {oud:.2} s");
            assert!(banjo < sitar * 0.5, "{banjo} against a sitar's {sitar}");
            assert!(banjo < oud * 0.85, "{banjo} against an oud's {oud}");
            assert!(oud < sitar, "{oud} against a sitar's {sitar}");
        }
    }

    #[test]
    fn a_banjos_bridge_stands_on_a_circular_membrane() {
        // The zeros of the Bessel functions, not of a plate or a string.
        let head = &body::BANJO.signature[..6];
        for (mode, ratio) in head.iter().zip([1.0, 1.594, 2.136, 2.296, 2.653, 2.918]) {
            assert!((mode.hz / head[0].hz - ratio).abs() < 1.0e-3);
            // A light head hands over what it has at once; wood holds on to it.
            assert!(mode.q < 12.0);
        }
        // A string far above them sets the head's first two modes off as it is let go, a
        // head giving way more readily than wood, and the pick's own blow adds to that.
        let note = |kind: usize, noise: f32| {
            rig(kind, &[("pick_noise", noise), ("sympathy", 0.0)]).render(2_400, &[on(0, 86, 0.9)])
        };
        for hz in [245.0, 390.5] {
            let struck = |kind: usize, noise: f32| band_amplitude(&note(kind, noise), RATE, hz);
            // What the pick adds is whatever differs from the note without it.
            let blow = |kind: usize| {
                let added: Vec<f32> = note(kind, 0.35)
                    .iter()
                    .zip(&note(kind, 0.0))
                    .map(|(with, without)| with - without)
                    .collect();
                band_amplitude(&added, RATE, hz)
            };
            let alone = struck(BANJO, 0.0);
            for kind in [SITAR, OUD] {
                let name = NAMES[kind];
                assert!(alone > struck(kind, 0.0) * 1.5, "{name} at {hz}");
                assert!(blow(BANJO) > blow(kind) * 2.0, "{name} at {hz}");
            }
            // The blow never takes away from what the string rings by leaving.
            assert!(struck(BANJO, 0.35) > alone * 0.95, "at {hz}");
            assert!(struck(BANJO, 1.0) > alone * 1.3, "at {hz}");
        }
    }

    #[test]
    fn a_banjo_barks_where_an_oud_is_warm() {
        let hz = key_hz(55);
        let bright = |kind: usize| {
            let audio = rig(kind, &[]).render(7_200, &[on(0, 55, 0.8)]);
            db(band(&audio, RATE, hz, 800.0, 3_800.0) / band(&audio, RATE, hz, 150.0, 800.0))
        };
        let [sitar, banjo, oud] = [SITAR, BANJO, OUD].map(bright);
        println!("bark: sitar {sitar:.1}, banjo {banjo:.1}, oud {oud:.1} dB");
        assert!(banjo > oud + 5.0, "banjo {banjo}, oud {oud}");
        assert!(sitar > oud + 5.0, "sitar {sitar}, oud {oud}");
    }

    #[test]
    fn an_ouds_bowl_answers_lower_than_the_others() {
        let mut bodies = [
            Radiator::default(),
            Radiator::default(),
            Radiator::default(),
        ];
        for (radiator, build) in bodies.iter_mut().zip(&BUILDS) {
            radiator.prepare(build.body, 1.0, 48_000.0);
        }
        let [sitar, banjo, oud] = bodies.each_ref().map(|body| body.response_db(96.0));
        assert!(oud > sitar && oud > banjo + 12.0, "{sitar} {banjo} {oud}");
        // Its air and its belly stand over the trough between them.
        let bowl = |hz: f32| bodies[OUD].response_db(hz);
        assert!(bowl(96.0) > bowl(140.0) + 4.0 && bowl(205.0) > bowl(140.0) + 4.0);
        assert!(bowl(3_800.0) < bowl(390.0) - 9.0);
    }

    #[test]
    fn an_ouds_courses_beat_and_a_single_string_does_not() {
        // The fourth partial of A4, whose beats are four times as quick as the course's.
        let hz = key_hz(69) * 4.0;
        let swell = |kind: usize| {
            let settings = [
                ("jawari", 0.0),
                ("sympathy", 0.0),
                ("body", 0.0),
                ("damping", 0.0),
                ("decay", 16.0),
                ("position", 0.09),
            ];
            let audio = rig(kind, &settings).render(96_000, &[on(0, 69, 0.8)]);
            let levels: Vec<f64> = (0..36)
                .map(|step| {
                    let window = &audio[4_800 + step * 2_400..][..2_400];
                    db(goertzel(window, RATE, hz * 1.000_4))
                })
                .collect();
            // How far the partial ever climbs back after falling: a free string only falls.
            let mut lowest = f64::MAX;
            levels.iter().fold(0.0_f64, |climb, level| {
                lowest = lowest.min(*level);
                climb.max(level - lowest)
            })
        };
        let [sitar, banjo, oud] = [SITAR, BANJO, OUD].map(swell);
        println!("climbs back: sitar {sitar:.1}, banjo {banjo:.1}, oud {oud:.1} dB");
        assert!(oud > 4.0, "the course does not beat: {oud} dB");
        assert!(oud > sitar + 3.0 && oud > banjo + 3.0);
        let split = BUILDS[OUD].split;
        assert_eq!(split, (1.8, 3.5));
    }

    /// What still sounds a second after a short note at `key` has been let go.
    fn afterglow(kind: usize, sympathy: f32, keys: &[u8]) -> f64 {
        let mut events: Vec<NoteEvent> = Vec::new();
        for (index, key) in keys.iter().enumerate() {
            events.push(on(index as u32 * 24_000, *key, 0.8));
            events.push(off(index as u32 * 24_000 + 19_200, *key));
        }
        let end = keys.len() * 24_000;
        let audio =
            rig(kind, &[("sympathy", sympathy), ("release", 0.05)]).render(end + 48_000, &events);
        level(&audio[end + 14_400..end + 38_400])
    }

    #[test]
    fn the_strings_that_are_not_played_go_on_ringing_with_the_note() {
        for (kind, name) in NAMES.iter().enumerate() {
            let [none, half, full] =
                [0.0, 0.48, 1.0].map(|sympathy| afterglow(kind, sympathy, &[62]));
            println!("{name}: {none:.1}, {half:.1} and {full:.1} dB");
            assert!(half > none + 12.0, "{name}: {none} then {half}");
            assert!(
                (3.0..10.0).contains(&(full - half)),
                "{name}: {half} {full}"
            );
        }
        // The taraf ring longest.
        assert!(afterglow(SITAR, 0.48, &[62]) > afterglow(BANJO, 0.48, &[62]) + 6.0);
    }

    #[test]
    fn the_taraf_answer_the_notes_they_are_tuned_to() {
        // Tuned to a phrase on D: its fifth is among them, its flat ninth is not.
        let glow = |offset: f32| {
            let mut sympathy = Sympathy::default();
            sympathy.prepare();
            sympathy.tune(&BUILDS[SITAR].resonant, 62.0, DECAY, 48_000.0);
            let hz = hertz(62.0 + offset);
            let mut out = Vec::new();
            for block in 0..1_500_usize {
                let mut bus = [0.0; TICK];
                if block < 750 {
                    for (n, sample) in bus.iter_mut().enumerate() {
                        let seconds = (block * TICK + n) as f32 / 48_000.0;
                        *sample = (TAU * hz * seconds).sin();
                    }
                }
                sympathy.tick();
                sympathy.ring(&mut bus, 1.0);
                if block >= 900 {
                    out.extend_from_slice(&bus);
                }
            }
            level(&out)
        };
        let (unison, fifth, foreign) = (glow(0.0), glow(7.0), glow(1.0));
        println!("unison {unison:.1}, fifth {fifth:.1}, flat ninth {foreign:.1} dB");
        assert!(unison > foreign + 15.0 && fifth > foreign + 15.0);
    }

    #[test]
    fn a_hard_stroke_catches_the_chikari_and_a_gentle_one_does_not() {
        let mut chikari = Chikari::default();
        chikari.prepare();
        chikari.tune(50.0, 1.0, 48_000.0);
        chikari.damp(DECAY, 0.0, 48_000.0);
        // An octave of the note, and the octave over that.
        assert!((chikari.hz[0] / hertz(74.0) - 1.0).abs() < 1.0e-4);
        assert!((chikari.hz[CHIKARI_PARTIALS] / hertz(86.0) - 1.0).abs() < 1.0e-4);
        chikari.strike(0.5);
        let mut out = vec![0.0; 9_600];
        chikari.rotors.ring(&mut out);
        assert!(goertzel(&out, RATE, key_hz(74)) > 0.02);
        // It starts from rest: no step at all where it is caught.
        assert!(out[0].abs() < peak(&out) * 0.5);

        let engine = |kind: f32, velocity: f32, sympathy: f32| {
            let mut engine = WorldStrings::new();
            let instrument = world(kind as usize, &[("sympathy", sympathy)]);
            engine.prepare(48_000.0, 2);
            engine.configure(&bank(&instrument));
            let note = Note {
                key: 50,
                pitch: 50.0,
                velocity,
                pan: 0.0,
                touch: None,
                stolen: false,
                seed: 1,
            };
            engine.start(0, &note, Quality::Standard);
            engine.voices[0].chikari.moving
        };
        assert_eq!(engine(0.0, 0.8, 0.48), 0.0);
        assert!(engine(0.0, 1.0, 0.48) > engine(0.0, 0.9, 0.48));
        assert!(engine(0.0, 0.9, 0.48) > 0.0);
        assert_eq!(engine(0.0, 1.0, 0.0), 0.0);
        assert_eq!(engine(1.0, 1.0, 1.0), 0.0, "a banjo has none");
    }

    /// The controls of `instrument` as the engine reads them.
    fn bank(instrument: &Physical) -> ParamBank {
        let mut bank = ParamBank::new(descriptors());
        for param in descriptors() {
            bank.set(param.id, instrument.param(param.id));
        }
        bank
    }

    #[test]
    fn everything_silenced_at_once_takes_the_taraf_with_it() {
        let mut rig = rig(
            SITAR,
            &[("sympathy", 1.0), ("release", 0.05), ("body", 0.0)],
        );
        // Let go long enough ago that no voice is left, and only the taraf ring.
        let ringing = rig.render(72_000, &[on(0, 60, 0.9), off(12_000, 60)]);
        assert_eq!(rig.instrument.active_voices(), 0);
        assert!(peak(&ringing[67_200..]) > 1.0e-3);
        let hushed = rig.render(4_800, &[NoteEvent::AllSoundOff { frame: 0 }]);
        assert!(peak(&hushed[240..]) < 1.0e-6, "{}", peak(&hushed[240..]));
        assert!(max_step(&hushed) <= max_step(&ringing[67_200..]) * 1.5);
        // And they are there again for the next note.
        let again = rig.render(72_000, &[on(0, 60, 0.9), off(12_000, 60)]);
        assert!(peak(&again[67_200..]) > 1.0e-3);
    }

    #[test]
    fn a_harmonic_is_the_octave_of_its_string_with_a_ghost_of_the_string_under_it() {
        for (kind, name) in NAMES.iter().enumerate() {
            let audio = rig(kind, &[("technique", 1.0)]).render(48_000, &[on(0, 67, 0.8)]);
            let chime = key_hz(67);
            let late = &audio[9_600..24_000];
            let (string, note) = (
                goertzel(late, RATE, chime * 0.5),
                goertzel(late, RATE, chime),
            );
            assert!(note > string * 8.0, "{name}: {note} over {string}");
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
            let bare = [
                ("technique", 2.0),
                ("pick_noise", 0.0),
                ("jawari", 0.0),
                ("sympathy", 0.0),
                // Well damped, so that each stroke stands out of the ones before it.
                ("damping", 0.8),
            ];
            let mut rig = rig(kind, &bare);
            let audio = rig.render(144_000, &[on(0, 64, 0.8)]);
            let (early, late) = (rms(&audio[24_000..48_000]), rms(&audio[120_000..144_000]));
            let ratio = late / early;
            assert!((0.65..1.5).contains(&ratio), "{name}: {early} then {late}");
            let heard = strokes(&audio[48_000..144_000]);
            println!("{name}: {heard} strokes in two seconds");
            assert!((14..=29).contains(&heard), "{name}: {heard} in two seconds");
            assert_eq!(rig.instrument.active_voices(), 1);
            // Let go, it picks no more and dies as any note does.
            let after = rig.render(96_000, &[off(0, 64)]);
            assert_eq!(strokes(&after), 0, "{name}");
            assert!(rms(&after[48_000..]) < late * 0.01, "{name}");
            assert_eq!(rig.instrument.active_voices(), 0, "{name}");
        }
    }

    #[test]
    fn a_tremolos_strokes_are_uneven_and_take_the_string_up_without_a_click() {
        for (kind, name) in NAMES.iter().enumerate() {
            let quiet = [("technique", 2.0), ("body", 0.0), ("pick_noise", 0.0)];
            let audio = rig(kind, &quiet).render(96_000, &[on(0, 60, 0.8)]);
            let (first, rest) = (max_step(&audio[..2_400]), max_step(&audio[2_400..]));
            assert!(rest < first * 1.6, "{name}: {first} and then {rest}");
        }
        // The hand's own wander: no two gaps alike, and up strokes lighter than down.
        let mut voice = Voice {
            velocity: 0.8,
            hardness: 0.6,
            contact: 0.12,
            evened: 1.0,
            seed: 7,
            ..Voice::default()
        };
        let mut gaps = Vec::new();
        let mut hits = Vec::new();
        for _ in 0..8 {
            voice.next_stroke = 0.0;
            voice.repeat(48_000.0);
            gaps.push(voice.next_stroke);
            hits.push(voice.blow.1);
        }
        assert!(gaps.windows(2).all(|pair| (pair[0] - pair[1]).abs() > 1.0));
        let mean = |from: usize| hits.iter().skip(from).step_by(2).sum::<f32>();
        assert!(mean(1) > mean(0) * 1.1, "up {} down {}", mean(0), mean(1));
    }

    #[test]
    fn a_string_plucked_again_is_taken_up_without_a_click() {
        for (kind, name) in NAMES.iter().enumerate() {
            let settings = [("body", 0.0), ("pick_noise", 0.0), ("sympathy", 0.0)];
            let two = |second: u8| {
                let mut rig = rig(kind, &settings);
                let audio = rig.render(24_000, &[on(0, 60, 0.8), on(4_800, second, 0.8)]);
                (rig.instrument.active_voices(), audio)
            };
            assert_eq!(two(67).0, 2, "{name}: another string rings on");
            let (voices, audio) = two(60);
            assert_eq!(voices, 1, "{name}: the same string rang twice");
            let (first, again) = (max_step(&audio[..2_400]), max_step(&audio[4_700..7_200]));
            assert!(again < first * 1.5, "{name}: {first} and then {again}");
            assert!(
                peak(&audio[4_800..]) < peak(&audio[..4_800]) * 1.7,
                "{name}"
            );
        }
    }

    #[test]
    fn a_meend_slides_two_octaves_either_way_and_arrives() {
        for (kind, name) in NAMES.iter().enumerate() {
            for (key, semitones) in [(60_u8, 5.0_f32), (48, 24.0), (74, -24.0), (62, -0.5)] {
                let settings = [
                    ("damping", 0.0),
                    ("body", 0.0),
                    ("decay", 16.0),
                    ("sympathy", 0.0),
                ];
                let mut rig = rig(kind, &settings);
                rig.render(9_600, &[on(0, key, 0.7)]);
                let audio = rig.render(48_000, &[bend(0, semitones)]);
                let there = f64::from(hertz(f32::from(key) + semitones));
                let arrived = cents(&audio[9_600..28_800], there, 60);
                assert!(
                    arrived.abs() < 10.0,
                    "{name}: {semitones} from {key} came {arrived} cents off"
                );
                // It is pulled there, not cut there.
                assert!(max_step(&audio) < 0.2, "{name}: {}", max_step(&audio));
            }
        }
    }

    #[test]
    fn a_sitar_string_dies_away_in_two_stages() {
        let audio =
            rig(SITAR, &[("jawari", 0.0), ("sympathy", 0.0)]).render(240_000, &[on(0, 57, 0.8)]);
        let at = |frame: usize| level(&audio[frame..frame + 9_600]);
        let early = (at(4_800) - at(28_800)) / 0.5;
        let late = (at(144_000) - at(216_000)) / 1.5;
        assert!(
            early > late * 1.2,
            "{early:.1} dB/s and then {late:.1} dB/s"
        );
    }

    #[test]
    fn the_pluck_answers_its_controls() {
        for (kind, name) in NAMES.iter().enumerate() {
            let clean = |settings: &[(&str, f32)]| {
                let mut all = vec![
                    ("jawari", 0.0),
                    ("sympathy", 0.0),
                    ("body", 0.0),
                    ("pick_noise", 0.0),
                ];
                all.extend_from_slice(settings);
                rig(kind, &all).render(24_000, &[on(0, 52, 0.8)])
            };
            let hz = key_hz(52);
            let bright = |audio: &[f32]| {
                db(band(&audio[..7_200], RATE, hz, 2_000.0, 6_000.0)
                    / band(&audio[..7_200], RATE, hz, 100.0, 1_000.0))
            };
            assert!(
                bright(&clean(&[("hardness", 0.9)])) > bright(&clean(&[("hardness", 0.1)])) + 6.0,
                "{name}: hardness"
            );
            // Plucked at its middle a string has no even partials.
            let middle = clean(&[("position", 0.5)]);
            let part = |n: f64| goertzel(&middle[2_400..], RATE, hz * n);
            assert!(part(2.0) < part(1.0) * 0.12, "{name}: position");
            let tail = |audio: &[f32]| level(&audio[14_400..]);
            assert!(
                tail(&clean(&[("decay", 0.5)])) < tail(&clean(&[("decay", 12.0)])) - 12.0,
                "{name}: decay"
            );
            assert!(
                bright(&clean(&[("damping", 1.0)])) < bright(&clean(&[("damping", 0.0)])) - 4.0,
                "{name}: damping"
            );
        }
    }

    #[test]
    fn a_note_let_go_ends_in_the_time_its_release_gives() {
        for (kind, name) in NAMES.iter().enumerate() {
            let settings = |release: f32| [("release", release), ("sympathy", 0.0), ("body", 0.0)];
            let tail = |release: f32| {
                let mut rig = rig(kind, &settings(release));
                rig.render(9_600, &[on(0, 60, 0.8)]);
                level(&rig.render(9_600, &[off(0, 60)])[4_800..])
            };
            assert!(tail(0.05) < tail(1.5) - 25.0, "{name}");
            let mut rig = rig(kind, &settings(0.1));
            rig.render(24_000, &[on(0, 60, 0.8), off(9_600, 60)]);
            assert_eq!(rig.instrument.active_voices(), 0, "{name}");
        }
    }

    #[test]
    fn every_quality_plays_the_same_note() {
        for (kind, name) in NAMES.iter().enumerate() {
            let [draft, standard, high] = [0.0, 1.0, 2.0].map(|quality| {
                let audio = rig(kind, &[("quality", quality)]).render(24_000, &[on(0, 48, 0.8)]);
                level(&audio)
            });
            assert!((draft - standard).abs() < 1.5, "{name}: {draft} {standard}");
            assert!((high - standard).abs() < 1.0, "{name}: {high} {standard}");
        }
    }

    #[test]
    fn a_player_can_lay_a_palm_on_the_strings() {
        for (kind, name) in NAMES.iter().enumerate() {
            let take = |decay: f32| {
                let palm = NoteEvent::Controller {
                    frame: 0,
                    number: 75,
                    value: decay,
                };
                let audio = rig(kind, &[("sympathy", 0.0)]).render(24_000, &[palm, on(0, 55, 0.8)]);
                level(&audio[9_600..])
            };
            assert!(take(0.0) < take(0.5) - 20.0, "{name}");
        }
    }

    /// Notes, a bend and releases that touch every path: a string plucked again, a hard stroke,
    /// a meend, and the taraf left alone.
    fn busy() -> [NoteEvent; 7] {
        [
            on(37, 60, 0.95),
            on(1_300, 60, 0.7),
            on(1_301, 67, 0.5),
            bend(3_000, 1.5),
            off(9_001, 60),
            off(9_101, 67),
            NoteEvent::AllSoundOff { frame: 14_003 },
        ]
    }

    #[test]
    fn a_render_is_the_same_at_every_block_size() {
        for (kind, name) in NAMES.iter().enumerate() {
            for technique in [0.0, 1.0, 2.0] {
                let params = [("technique", technique), ("jawari", 0.9), ("sympathy", 0.9)];
                let take = |block: usize| {
                    Rig::new(Box::new(world(kind, &params)), RATE, block, 2)
                        .render_stereo(16_000, &busy())
                };
                let whole = take(1_024);
                assert!(peak(&whole.0) > 0.0);
                for block in [1, 37, 64] {
                    assert!(
                        take(block) == whole,
                        "{name} at technique {technique} in blocks of {block}"
                    );
                }
            }
        }
    }

    #[test]
    fn the_audio_thread_allocates_nothing() {
        for (kind, name) in NAMES.iter().enumerate() {
            for technique in [0.0, 1.0, 2.0] {
                let params = [("technique", technique), ("jawari", 0.9), ("sympathy", 1.0)];
                let mut instrument = world(kind, &params);
                instrument.prepare(&PrepareContext::new(RATE, 256, 2));
                let selector = instrument.descriptor_for_key("instrument").unwrap().id;
                let decay = instrument.descriptor_for_key("decay").unwrap().id;
                let mut buffer = AudioBuffer::stereo(256, RATE);
                let ctx = ProcessContext::realtime(RATE, 256, 0, 120.0, true);
                let allocations = count_allocations(|| {
                    for key in 40..100_u8 {
                        instrument.set_param(selector, f32::from(key % 3));
                        instrument.set_param(decay, 1.0 + f32::from(key % 5));
                        instrument.process(
                            &[
                                on(3, key, 1.0),
                                bend(90, f32::from(key % 7) - 3.0),
                                off(200, key.wrapping_sub(3)),
                            ],
                            &mut buffer,
                            &ctx,
                        );
                    }
                    let silence = NoteEvent::AllSoundOff { frame: 7 };
                    instrument.process(&[silence], &mut buffer, &ctx);
                    instrument.process(&[], &mut buffer, &ctx);
                });
                assert_eq!(allocations, 0, "{name} at {technique}");
            }
        }
    }

    #[test]
    fn the_mono_downmix_does_not_depend_on_the_width() {
        for (kind, name) in NAMES.iter().enumerate() {
            let take = |width: f32, channels: usize| {
                Rig::new(
                    Box::new(world(kind, &[("width", width), ("sympathy", 1.0)])),
                    RATE,
                    256,
                    channels,
                )
                .render(14_000, &busy())
            };
            let centred = take(0.0, 2);
            for other in [take(1.0, 2), take(2.0, 2), take(1.0, 1)] {
                let error: Vec<f32> = other.iter().zip(&centred).map(|(a, b)| a - b).collect();
                assert!(
                    peak(&error) < peak(&centred) * 1.0e-4,
                    "{name}: off by {}",
                    peak(&error)
                );
            }
        }
    }

    #[test]
    fn nothing_asked_of_it_makes_it_anything_but_finite() {
        for rate in [8_000.0, 44_100.0, 192_000.0, f64::MAX, f64::NAN] {
            for (kind, name) in NAMES.iter().enumerate() {
                for technique in [0.0, 1.0, 2.0] {
                    let mut instrument = world(
                        kind,
                        &[
                            ("technique", technique),
                            ("jawari", 1.0),
                            ("sympathy", 1.0),
                            ("decay", 16.0),
                        ],
                    );
                    for id in (0..14).map(ParamId) {
                        let before = instrument.param(id);
                        for value in [f32::NAN, f32::INFINITY, f32::NEG_INFINITY] {
                            instrument.set_param(id, value);
                            assert!(instrument.param(id).is_finite());
                        }
                        instrument.set_param(id, before);
                    }
                    let mut rig = Rig::new(Box::new(instrument), rate, 512, 2);
                    let events: Vec<NoteEvent> = (0..8)
                        .flat_map(|n| {
                            let semitones = [24.0, -24.0, f32::NAN, f32::INFINITY][n % 4];
                            [
                                on(n as u32 * 300, [0, 127, 60, 24, 108, 72, 90, 1][n], 1.0),
                                bend(n as u32 * 300 + 150, semitones),
                            ]
                        })
                        .collect();
                    let audio = rig.render(6_000, &events);
                    assert!(
                        audio.iter().all(|sample| sample.is_finite()),
                        "{name} at {rate}, technique {technique}"
                    );
                    assert!(peak(&audio) < 16.0, "{name} at {rate}: {}", peak(&audio));
                }
            }
        }
    }
}
