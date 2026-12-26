//! Bowed strings: a section of players, each a string under a bow, on the body of its register.
//!
//! A bow does not push a string; it catches it and lets it go. Rosin grips while the string
//! moves with the hair and gives way when the string is pulled back hard enough, and it grips
//! far better standing still than sliding — which is the whole mechanism. Once a period the
//! kink that travels round the string arrives at the bow, breaks the grip, and the string
//! flies back until the kink has been to the bridge and returned to catch it again. That is
//! Helmholtz's motion, and the bridge feels it as a sawtooth.
//!
//! The friction is solved exactly, sample by sample, against the two waves arriving at the bow
//! from either side: the string is stuck if the force that would hold it there is within what
//! rosin can give, and otherwise slides at the one speed where the falling friction curve and
//! the string's own impedance agree. Where both are possible the string keeps doing what it
//! was doing, which is the hysteresis that flattens a hard-pressed note.
//!
//! A bowed string does not have to move as Helmholtz said. Pressed too lightly it slips twice
//! or three times a period and whistles an octave up; too hard and it never lets go on time.
//! Between the two is the range a player works in, and three things here keep a note inside
//! it, each of them something a player does. The bow's force is set as a share of the most
//! the string takes at this bow speed and place, so the pressure control moves within the
//! range and not off its end. A note is caught firmly and eased to the pressure it is played
//! at, because a string that is already moving properly goes on doing so under a bow too
//! light to have started it. And each player listens: one whose string is slipping more than
//! once a period leans into it until it stops, draws nearer the bridge if leaning does not stop
//! it, and lets the weight off again once a note that was only being started has settled; and
//! one whose note the bow has pulled flat — which a firm bow does, more the higher the note —
//! moves the finger until it is in tune.
//!
//! A bow is only so long. Each player's hair is drawn past the string as fast as the bow moves,
//! and where it ends the bow is turned round: the weight comes off as it slows, and the string
//! is caught again the other way. A slur is one bow for as long as it lasts and a new note is a
//! new stroke, taken from wherever the last one ended; the desks of a section start at different
//! places, so they turn at different times.
//!
//! The same string can be played without drawing a bow along it. **Pizzicato** is a finger
//! that holds the string aside over the fingerboard and lets go: held, the string is two
//! straight pieces, which is a constant wave in each of the two lines, and the finger's force
//! is what keeps them so until it is taken away. A **tremolo** is the bow drawn back and forth
//! a dozen times a second, each player in their own time, and the string caught afresh on
//! every stroke.
//!
//! The other hand is heard too. Under a slur the bow goes on and only a finger moves: going up,
//! a finger comes down on the string and knocks it against the fingerboard; going down, the
//! finger that stopped it comes off, and pulls the string a little aside as it goes, which is
//! a small pluck. Both are a short push on the string at the finger's end, and the string
//! answers them at its new length. **Finger Noise** is how hard.
//!
//! One string is a soloist. A section is several, and no two players have the same vibrato,
//! bow or tuning, so each player here is a string of their own, a few cents and a few
//! milliseconds from the next, a seat apart. And a section is not one instrument: a low note
//! is played on a cello or a bass and sounds through that body, whose resonances are a
//! violin's scaled down.

use std::borrow::Cow;
use std::f32::consts::{PI, TAU};

use auris_core::motion::{MOTION_BODY, MOTION_POINTS, MOTION_SCOPE, MotionVoice};
use auris_core::{ParamDescriptor, ParamUnit};
use auris_dsp::{Biquad, BiquadCoefficients, DcBlocker};

use super::body::{self, Radiator, seeded};
use super::calibration::dial;
use super::dials;
use super::waveguide::{Decimator, Line, Noise, lowpass_delay, lowpass_gain, lowpass_pole};
use super::{
    Declick, Engine, Mute, Note, Performance, Quality, TICK, harmonics, hertz, touch_position,
};
use crate::ParamBank;
use crate::players::Players;

const P_POSITION: u32 = 0;
const P_DAMPING: u32 = 1;
const P_BODY: u32 = 2;
const P_RELEASE: u32 = 3;
const P_PRESSURE: u32 = 4;
const P_SPEED: u32 = 5;
const P_RESPONSE: u32 = 6;
const P_LEGATO: u32 = 7;
const P_VIBRATO: u32 = 8;
const P_PLAYERS: u32 = 9;
const P_INSTRUMENT: u32 = 10;
const P_TECHNIQUE: u32 = 11;
const P_CHANGES: u32 = 12;
const P_FINGER_NOISE: u32 = 13;

/// How hard a finger coming down under a slur knocks the string, and one coming off plucks
/// it, at the Finger Noise control's middle, in the string's units of velocity. Not measured.
const FINGER_TAP: f32 = 0.3;
const FINGER_LIFT: f32 = 0.2;
/// How long each pushes on the string, in seconds: a fingertip meeting the fingerboard is
/// stopped at once, and one coming off rolls away over a millisecond.
const TAP_SECONDS: f32 = 4.0e-4;
const LIFT_SECONDS: f32 = 1.0e-3;
/// How far apart, at most, the players of a section move their fingers, in seconds.
const FINGER_SPREAD: f32 = 0.008;

/// Most players on one note.
const PLAYERS: usize = 4;
/// Per-desk complementary body-colour offsets (low corpus peak, upper bridge-hill peak) at
/// violin scale: `(hz, gain_db)` pairs that give each player in a section a distinct wooden
/// instrument without shifting the ensemble's average spectral balance.
const DESK_FORMANTS: [((f32, f32), (f32, f32)); PLAYERS] = [
    ((460.0, 2.0), (2_750.0, 1.8)),
    ((540.0, -2.5), (3_400.0, -2.2)),
    ((390.0, 2.4), (2_150.0, -2.0)),
    ((630.0, -2.0), (3_900.0, 2.2)),
];
/// Frequency scaling of [`DESK_FORMANTS`] for violin, viola, cello and contrabass.
const DESK_SCALE: [f32; 4] = [1.0, 0.72, 0.42, 0.24];
/// Friction of rosin at rest and in a fast slide, and the sliding speed at which it has fallen
/// half-way from one to the other.
pub(super) const GRIP: f32 = 0.8;
pub(super) const SLIDE: f32 = 0.3;
const KNEE: f32 = 0.05;
/// The lightest and the heaviest bow the pressure control asks for, as shares of the most a
/// string takes at the bow's speed and place. Measured on this string: under the first it
/// will not hold Helmholtz's motion anywhere on the instrument, and over the second the top
/// strings go a tenth of a semitone flat.
const LIGHTEST: f32 = 0.12;
const HEAVIEST: f32 = 0.6;
/// The nearest the bridge, as a share of the sounding string, that this string holds
/// Helmholtz's motion under any bow. The least force that holds it grows as the square of how
/// near the bow is, and the most the string takes was measured not to grow at all nearer than
/// the place a bow is usually drawn: nearer than this there is no force that does both. A
/// player asked for more goes this far and leans on the bow for the rest, which is the
/// greater part of what playing by the bridge is.
const NEAREST_HELD: f32 = 0.09;
/// How much of the way a bow could not go becomes weight: the power of how many times nearer
/// the bridge it was asked to be that the force is multiplied by.
const LEAN: f32 = 0.5;
/// The share a note is caught at on a full-velocity stroke, eased downward for softer dynamics.
const CATCH: f32 = 0.55;
/// Softest initial catch share for pianissimo strokes, keeping Helmholtz motion reliable without
/// a hard bite on gentle entries.
const CATCH_SOFT: f32 = 0.34;
/// Relative bow-response scaling by instrument size: heavier strings accelerate more slowly.
const BODY_RESPONSE: [f32; 4] = [1.05, 1.05, 1.10, 1.25];
/// Per-instrument scaling of rapid-articulation bite so heavier cello/bass strings keep a
/// clean, woody attack without excess click or scrape on rapid passages.
const BODY_BITE: [f32; 4] = [1.0, 0.9, 0.65, 0.55];
/// One-pole corner frequency of rosin friction roughness by instrument, in hertz.
/// Finite bow-hair width and rosin grain contact naturally roll off friction noise above a few
/// kilohertz; shaping it removes excessive 3–10 kHz hiss while keeping woody 0.5–2 kHz rosin.
const ROSIN_HZ: [f32; 4] = [1_750.0, 1_350.0, 1_050.0, 750.0];
/// Periods over which that first firmness eases to the pressure asked for.
const EASE_PERIODS: f32 = 16.0;
/// Periods a bowed string takes to lose sixty decibels of what it has: its own damping and a
/// stopping finger's, about what a plucked note on the same string lasts.
const RING_PERIODS: f32 = 310.0;
/// Fewest internal samples a kink may take from the bow to the bridge and back before the
/// string is run at twice the rate again: fewer, and whether it is stuck or sliding is known
/// too coarsely for the two to alternate cleanly.
const FINEST: f32 = 9.0;
/// Periods a player listens for before deciding the string is not moving as it should, and
/// the least time that takes, in seconds.
const LISTEN_PERIODS: f32 = 5.0;
const LISTEN_SECONDS: f32 = 0.025;
/// The shortest slide that counts as a slip, as a share of the time a kink takes to reach the
/// bridge and return. A string sounding its octave slides twice a period for about half as
/// long each time as it does on the note: a cello's F♯2 was measured at 0.35 and 0.5 of that
/// time, and at four tenths the shorter of the two went unheard and the octave with it. The
/// hair catching for a sample or two in the middle of a slide is far shorter than this.
pub(super) const SLIP: f32 = 0.25;
/// Slides a period, however close together, past which a slide is coming in two pieces; and
/// the listenings running it has to before a player takes it for the string slipping twice.
///
/// A slide breaks up for a moment while a note is being started, and that is nothing. One
/// that goes on breaking up is a motion of its own, the string sliding again a trip or two to
/// the bridge after it was caught: a morin khuur's F♯4 and a bass's F3 were found holding it
/// for as long as the note lasted, two or three decibels down. Under any bow the Bow Pressure
/// control asks for it was heard in one note in a hundred, and almost only while the note was
/// starting.
pub(super) const SPLIT: f32 = 1.6;
pub(super) const SPLIT_LISTENINGS: u8 = 3;
/// How hard a player is leaning, as a multiple of the weight asked for, before they also draw
/// nearer the bridge; how much nearer each time the string is heard still slipping twice; and
/// the nearest that ever takes them, as shares of where the bow was.
///
/// High on a short string the bow is a fifth of the way along it, and there a string can go on
/// sounding its octave under the heaviest bow there is: an erhu's D6 did, for the whole note.
/// A fifteenth nearer the bridge it cannot, and the same stroke came right within two
/// listenings. Three leanings come first, which is what a note that was only slow to start
/// takes.
pub(super) const NEARER_FROM: f32 = 1.9;
pub(super) const NEARER: f32 = 0.93;
pub(super) const NEAREST_DRAWN: f32 = 0.5;
/// How much of the pitch error heard in one listening the finger takes out; the most it moves
/// at once, and ever, as shares of the string's length; and the error past which what was
/// heard is taken for a string not yet settled rather than a note out of tune.
const INTONATION: f32 = 0.4;
const NUDGE: f32 = 0.003;
const REACH: f32 = 0.012;
const MISHEARD: f32 = 0.02;
/// Lowest note a string is long enough for: just under a five-string bass's low B.
const LOWEST_HZ: f32 = 24.0;
/// How much of the loss filter's delay the loop is shortened by. A bowed string turns on a
/// corner, not a sinusoid, and feels the filter's delay at many frequencies at once; this is
/// what keeps the played pitch on the note across the range.
const FILTER_SHARE: f32 = 0.9;
const DISPLAY: f32 = 0.012;
/// Scale of a string's wave at the bridge before the body.
const DRIVE: f32 = 0.35;
/// How far a stiff string spreads the corner of Helmholtz's motion on its way to the bridge, as
/// a share of the period: what was one instant when the string let go arrives as a sweep, its
/// top first. Without it the corner reaches the bridge as a click, and a low string, whose
/// clicks come far apart, is heard as a crackle over its note rather than as a bowed tone.
const SPREAD: f32 = 0.27;
/// Seconds by which one stage of that spread holds back the lowest frequencies, and the most
/// stages a note is given.
const SPREAD_STAGE: f32 = 1.28e-4;
const SPREAD_STAGES: usize = 64;
/// How much more readily a gripped string gives under the hair than it is carried sideways.
///
/// This is an effective damping, shaped after a string's torsion but not a measurement of it.
/// The hair holds the string's surface, not its centre, so what the stick asks beyond the
/// motion the string is already making goes partly into twisting it. Helmholtz's motion asks
/// almost nothing of the stick and is left as it is; what is not that motion — the old
/// stroke's wave fighting the new one after the bow turns, the bursts of chatter before a note
/// has settled — is what the stick has to resist, and here it is soaked up within a few
/// periods. Without it a note low on the instrument took half a second to more than a second
/// to come right after its attack and after every turn of the bow: ten to sixty of its
/// periods, against a dozen or two high up.
///
/// A real string does far less this way. Woodhouse's cello D string has a ratio of about 0.31,
/// a sixth of this, and its twist comes back from the bridge and the finger with a Q of 34
/// rather than vanishing here. Modelled like that the low notes stayed nearly as slow (2.6 s
/// and 8.4 s where this gives 0.8 s and 2.4 s in the measure `docs/physical-instruments.md`
/// describes), and so did they with a thermal friction model or with the bow turned and
/// started differently. What does a real string's work here is not known; this value stands in
/// for it.
const TWIST: f32 = 2.0;
/// The multiple of the note's frequency below which the string does not roll. A string is
/// stiff against twisting slowly: let it roll at every frequency and a bow drags it aside and
/// never lets it go.
const TWIST_BELOW: f32 = 2.0;
/// The note at and below which a string rolls by all of [`TWIST`], and the one from which it
/// no longer does. Higher notes came right within a dozen or two periods without it, and
/// rolling them brightened their upper middle past what the voicing allows.
///
/// Stopped at middle C, it left the notes just above that as the ones a hard stroke could not
/// start: a violin's D4 at *fortissimo* slipped twice a period for a tenth of a second and was
/// six tenths in coming right, where it now takes sixty milliseconds. Rolling as far as this A
/// brightens those notes by half a decibel between one and five kilohertz.
const TWIST_FULL_HZ: f32 = 131.0;
const TWIST_NONE_HZ: f32 = 440.0;

/// Where a plucking finger is along an open string, from the bridge: over the end of the
/// fingerboard.
const PLUCKED_AT: f32 = 0.22;
/// Seconds a fingertip takes to let a string go.
const LET_GO: f32 = 1.5e-3;
/// Scale of a plucked string's wave at the bridge before the body, at full velocity. Set so
/// that a plucked note starts about as loud as the same note bowed at the same velocity.
const PLUCK_DRIVE: f32 = 1.5;
/// Strokes a second of a tremolo, there and back counting as two, and how far from that each
/// player may be.
const TREMOLO_HZ: f32 = 11.0;
const TREMOLO_SPREAD: f32 = 0.12;
/// The longest a bow takes to turn round in a tremolo, in seconds.
const TREMOLO_TURN: f32 = 0.006;
/// Hair a player has to draw, in metres: a violin's, a viola's, a cello's and a bass's bow,
/// less what the hand keeps off the string at either end.
const HAIR: [f32; 4] = [0.60, 0.60, 0.57, 0.50];
/// Metres a second the hair moves when the string's own unit of speed is one. At the default
/// speed control a *fortissimo* draws about 0.23 m/s and a *pianissimo* about 0.1: a whole bow
/// in two and a half seconds, or in six.
const METRES: f32 = 0.6;
/// The time constant of a bow turning round at its end: the quickest, in seconds, and the
/// fewest periods of the note. Turned within a period or two a low string is jerked to the
/// other side of its rest, and that is heard as a thump. And how many of those the arm is at
/// it before it is drawing in its ordinary way again.
const TURN: f32 = 0.012;
const TURN_PERIODS: f32 = 3.0;
const TURN_LONG: f32 = 6.0;
/// Seconds from the start of a note or of a turn in which the string is being taken up, and
/// what is left of the extra weight that took, each time the string is heard to be moving as
/// it should.
///
/// A note's own start counts, since a player who has leaned into a slow start would otherwise
/// go on leaning for as long as the note lasted: a violin's D4 at *fortissimo* was held at
/// twice its weight, and sounded nearly twice as bright as the same note a shade softer.
const TAKING_UP: f32 = 0.6;
const LET_OFF: f32 = 0.9;
/// How much harder a player leans as the bow comes round, at and above [`TAKEN_UP_HZ`] over
/// [`FREE_HZ`], and less in proportion below: a light string is lost for a tenth of a second
/// without it, and the lowest of a bass crunches under it.
const TAKE_UP: f32 = 0.6;
const FREE_HZ: f32 = 10.0;
const TAKEN_UP_HZ: f32 = 200.0;
/// How much of the bow a stroke wants ahead of it. A note that would start with less goes on
/// the way the last one went.
const LEAST_LEFT: f32 = 0.25;
/// Seconds of rest after which a player has lifted the bow and starts from its frog again.
const RETAKE: f32 = 0.5;
/// How much of the bow the desks of a section are spread over as they start, so that they do
/// not all come to its end together: from the first to the last, and by chance.
const STAGGER: f32 = 0.45;
const STAGGER_CHANCE: f32 = 0.1;
/// How far from the period it is meant to have the time between two lettings-go may be and
/// still be taken for a period of the note.
const EVEN: f32 = 0.06;

/// The sounding length of a violin's, a viola's, a cello's and a bass's open strings, in metres.
const SCALE: [f32; 4] = [0.325, 0.37, 0.69, 1.06];
/// How far off square to the string a bow is drawn, at most: the metres its contact walks
/// along the string for each metre of hair drawn past it. Nobody draws a bow quite parallel to
/// the bridge, and the hand that holds it is a long way from the string, so as the hair goes by
/// the place it meets the string creeps toward the bridge or away from it, and the other way
/// once the bow is turned. Not measured: a degree or two, which is what an arm drawing a long
/// stroke by eye is off by.
const SKEW: f32 = 0.035;
/// Seconds in which a player steers a wandering contact back to where they mean to draw.
const STEER: f32 = 0.45;
/// How far the arm trembles the contact about that, as a share of where it is, and how quickly
/// a tremble comes and goes, in seconds.
const TREMOR: f32 = 0.04;
const TREMOR_SECONDS: f32 = 0.25;
/// How much the weight of the hand on the bow wavers with it, as a share of the weight: the arm
/// that moves the contact presses unevenly as it does. Never past the lightest and the heaviest
/// bow the pressure control asks for: a player hears the string go and does not.
const PRESS_TREMOR: f32 = 0.1;
/// How far from the place asked each desk of a section draws, at most, as a share of it.
const DESKS: f32 = 0.12;
/// Seconds into a stroke after which the arm starts to wander, and over which it comes to do so
/// fully. A player sets the bow down where they mean to and starts the stroke there; and the
/// first few tenths of a second of a high note are where this string is least forgiving of
/// where it is bowed.
const WANDER_FROM: f32 = 0.15;
const WANDER_OVER: f32 = 0.35;
/// How much a player's bow speed sways within a stroke, as a share of it, and how quickly a
/// sway comes and goes, in seconds. Nobody draws a bow at one speed: the arm opens at the elbow
/// and then the shoulder, and the ear asks for a little more or less of the note as it goes.
/// The level of a note follows its bow. The Iowa violin's sustains move by 1.7 dB about their
/// trend, mostly slower than three times a second, where a bow at one speed moved them by
/// half a decibel; eight per cent takes that to two thirds of one. Half as much again went only
/// to three quarters, and larger sways began to blur what the bow's place and weight are heard
/// to do, so the rest of what a player's level does is not this.
const SWAY: f32 = 0.075;
const SWAY_SECONDS: f32 = 0.55;
/// How much of a sway in speed the hand's weight goes with, as the power of the speed's
/// factor. At one it goes all the way, and the bow stays where it was between the least and the
/// most the string takes: a player drawing faster leans in to keep the tone, and the level is
/// what moves. Less, and every quicker stretch of the stroke drifts toward the lightest bow,
/// which the pressure and place contrasts heard as a blur.
const FOLLOW: f32 = 1.0;

/// How the strings are played.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum Technique {
    /// With the bow.
    #[default]
    Arco,
    /// Plucked with a finger.
    Pizzicato,
    /// With the bow, in strokes as short and fast as the arm makes them.
    Tremolo,
}

const TECHNIQUES: &[Cow<'static, str>] = &[
    Cow::Borrowed("Arco"),
    Cow::Borrowed("Pizzicato"),
    Cow::Borrowed("Bowed tremolo"),
];

impl Technique {
    fn from_value(value: f32) -> Self {
        match value.round() as i32 {
            i32::MIN..=0 => Self::Arco,
            1 => Self::Pizzicato,
            _ => Self::Tremolo,
        }
    }
}

const INSTRUMENTS: &[Cow<'static, str>] = &[
    Cow::Borrowed("Section"),
    Cow::Borrowed("Violin"),
    Cow::Borrowed("Viola"),
    Cow::Borrowed("Cello"),
    Cow::Borrowed("Contrabass"),
];

/// Body spec and frequency scale for violin, viola, cello and contrabass.
const BODIES: [(&body::BodySpec, f32); 4] = [
    (&body::VIOLIN, 1.0),
    (&body::VIOLA, 1.0),
    (&body::CELLO, 1.0),
    (&body::CONTRABASS, 1.0),
];

/// The open strings of a violin, a viola, a cello and a bass, in hertz.
const OPEN_STRINGS: [[f32; 4]; 4] = [
    [196.0, 293.66, 440.0, 659.26],
    [130.81, 196.0, 293.66, 440.0],
    [65.41, 98.0, 146.83, 220.0],
    [41.2, 55.0, 73.42, 98.0],
];

/// How many times higher than a note's pitch alone would have it the bridge's loss sets in on
/// each of those strings.
///
/// A violin's top string is plain steel and keeps its top; the ones under it are wound, the
/// more heavily the lower, and lose theirs. With one loss for all four the E string was seven
/// decibels under a recorded violin's between five and ten kilohertz and the G and D strings
/// six over it; with these the E is two or three under and they are four over. The other
/// instruments' strings are as they were, for want of recordings to set them by.
const STRING_CORNER: [[f32; 4]; 4] = [[0.75, 0.85, 1.2, 1.55], [1.0; 4], [1.0; 4], [1.0; 4]];
/// Semitones either side of an open string over which the string below it turns into it.
const CROSSING: f32 = 2.0;

/// How many times higher the bridge's loss sets in for a note at `hz` than its pitch alone
/// would have it, for the string it is stopped on.
///
/// A note is taken on the highest string that reaches it, so the string changes at each open
/// one; what is heard of that is spread over [`CROSSING`] semitones either side, as a player
/// crossing strings matches the one they are leaving. It allocates nothing and is asked once
/// a control tick.
fn string_corner(body: usize, hz: f32) -> f32 {
    let body = body.min(3);
    let (strings, factors) = (OPEN_STRINGS[body], STRING_CORNER[body]);
    let mut octaves = factors[0].log2();
    for string in 1..4 {
        let above = 12.0 * (hz / strings[string]).log2();
        let across = ((above + CROSSING) / (2.0 * CROSSING)).clamp(0.0, 1.0);
        let across = across * across * (3.0 - 2.0 * across);
        octaves += across * (factors[string] / factors[string - 1]).log2();
    }
    let factor = 2.0_f32.powf(octaves);
    if factor > 1.0 {
        // Upper positions already open the loop corner via `register`; taper the plain-string
        // boost above C6 so extreme treble notes keep their bow-turn stability at 44.1 kHz.
        let keep = ((1_500.0 - hz) / 400.0).clamp(0.0, 1.0);
        let keep = keep * keep * (3.0 - 2.0 * keep);
        1.0 + (factor - 1.0) * keep
    } else {
        factor
    }
}

/// How much further along the sounding string a bow is than along the open one.
///
/// The bow stays where it is while a finger shortens the string, so the same bow is a larger
/// share of what is left; a player moves it toward the bridge in the high positions, and
/// makes up about half of that. A note is taken on the highest string that reaches it.
fn stopped(body: usize, hz: f32) -> f32 {
    let strings = OPEN_STRINGS[body.min(3)];
    let open = strings
        .iter()
        .rev()
        .find(|open| **open <= hz * 1.03)
        .unwrap_or(&strings[0]);
    (hz / open).max(1.0).sqrt()
}

/// The sounding length of the string a note at `hz` is stopped on, in metres.
fn sounding_length(body: usize, hz: f32) -> f32 {
    let body = body.min(3);
    let strings = OPEN_STRINGS[body];
    let open = strings
        .iter()
        .rev()
        .find(|open| **open <= hz * 1.03)
        .unwrap_or(&strings[0]);
    SCALE[body] * (open / hz).min(1.0)
}

/// How many times nearer the bridge controller 74 moves the bow at the top of its travel, and
/// how many times further at the bottom. The end of a violin's fingerboard is about twice as
/// far from the bridge as the bow is usually drawn.
const TOWARD_BRIDGE: f32 = 3.0;
const TOWARD_FINGERBOARD: f32 = 2.0;
/// How much lighter, on the Bow Pressure control's scale, a stroke over the fingerboard is.
const TASTO_LIGHTER: f32 = 0.3;
/// The nearest the bow comes to the bridge and the furthest it goes from it, as the Bow
/// Position control's own range has them.
const NEAREST_BOW: f32 = 0.03;
const FURTHEST_BOW: f32 = 0.25;

/// How far a player goes toward evening out a note the body favours or refuses, as the power
/// of how much it does: they bow such a note more gently, or more firmly, by ear.
const EVENING: f32 = 0.7;

/// How fast a stroke at `velocity` is drawn, as a multiple of what the Bow speed control asks
/// for.
pub(super) fn stroke_speed(velocity: f32) -> f32 {
    0.18 + 0.87 * velocity.powf(1.65)
}

/// The fastest any stroke is drawn, on that scale: a full-velocity one, of a note nobody has to
/// even out.
pub(super) const FASTEST_STROKE: f32 = 1.05;

/// Shares what evens a note out between the bow and what is heard of the string.
///
/// `stroke` is the speed the note's velocity asks for and `evening` what a player multiplies it
/// by to even the note out against its neighbours. Returned are the speed the bow is drawn at,
/// never past [`FASTEST_STROKE`], and the gain that makes up the rest after the string.
///
/// The bridge moves in proportion to the bow's speed, so a gain there is heard as the faster
/// bow would have been, and the notes stay as even as they were. What it spares the string is
/// the speed itself. A note its body refuses used to be bowed half as fast again whatever its
/// velocity, and rosin grips a fast string more abruptly than a slow one: past the fastest
/// stroke the notes a player was leaning hardest on to even out were the ones that would not
/// start.
pub(super) fn evened_stroke(stroke: f32, evening: f32) -> (f32, f32) {
    let asked = stroke * evening;
    let drawn = asked.min(FASTEST_STROKE);
    (drawn, asked / drawn.max(1.0e-6))
}

pub(super) fn descriptors() -> Vec<ParamDescriptor> {
    vec![
        ParamDescriptor::new(P_POSITION, "position", "Bow Position", 0.03, 0.25, 0.09)
            .with_unit(ParamUnit::Percent),
        ParamDescriptor::percent(P_DAMPING, "damping", "Damping", 0.3),
        ParamDescriptor::percent(P_BODY, "body", "Body Resonance", 1.0),
        ParamDescriptor::new(P_RELEASE, "release", "Release", 0.01, 3.0, 0.35)
            .with_unit(ParamUnit::Seconds),
        ParamDescriptor::percent(P_PRESSURE, "bow_pressure", "Bow Pressure", 0.3),
        ParamDescriptor::percent(P_SPEED, "bow_speed", "Bow speed", 0.6),
        ParamDescriptor::new(
            P_RESPONSE,
            "bow_response",
            "Bow response",
            0.002,
            0.12,
            0.08,
        )
        .with_unit(ParamUnit::Seconds),
        // A section plays chords, which a slur would fold into one line: off unless asked.
        ParamDescriptor::toggle(P_LEGATO, "legato", "Legato", false),
        ParamDescriptor::percent(P_VIBRATO, "vibrato", "Vibrato", 0.35),
        ParamDescriptor::new(P_PLAYERS, "players", "Players", 1.0, PLAYERS as f32, 3.0)
            .with_steps(PLAYERS as u32)
            .with_description(
                "Number of simultaneous string players (1 for solo, higher for ensemble section).",
            ),
        ParamDescriptor::new(P_INSTRUMENT, "instrument", "Instrument", 0.0, 4.0, 0.0)
            .with_choices(INSTRUMENTS)
            .with_description(
                "Bowed string body model (Auto by register, Violin, Viola, Cello, or Contrabass).",
            ),
        ParamDescriptor::new(P_TECHNIQUE, "technique", "Technique", 0.0, 2.0, 0.0)
            .with_choices(TECHNIQUES)
            .with_description("Playing technique: Arco (bowed), Pizzicato (plucked), or Tremolo."),
        ParamDescriptor::toggle(P_CHANGES, "bow_changes", "Bow Changes", true)
            .with_description("Adds realistic bow-direction reversals on held or repeated notes."),
        ParamDescriptor::percent(P_FINGER_NOISE, "finger_noise", "Finger Noise", 0.5)
            .with_description(
                "Left-hand finger tap and string contact noise on slurred note changes.",
            ),
    ]
}

#[derive(Clone, Copy, Debug, Default)]
struct Settings {
    position: f32,
    damping: f32,
    body: f32,
    release: f32,
    pressure: f32,
    speed: f32,
    response: f32,
    vibrato: f32,
    players: usize,
    /// Zero for a section seated by register; otherwise one more than the body's index.
    instrument: usize,
    technique: Technique,
    changes: bool,
    /// How hard a finger knocks or plucks the string under a slur, as its tap's push.
    finger: f32,
}

/// The force rosin puts on a string, in the string's own units of velocity.
///
/// `wanted` is how much faster the bow is moving than the string would be without it, and
/// `force` the bow's normal force over twice the string's impedance. Sticking, the friction is
/// exactly what brings the string up to the bow, `wanted` itself, for as long as that is within
/// `GRIP * force`. Sliding, it is where the friction curve — falling from `GRIP` toward `SLIDE`
/// as the slide quickens — meets the string, which is the root of a quadratic. Between the two
/// thresholds both are possible, and the string goes on doing whichever it was.
pub(super) fn friction(wanted: f32, force: f32, stuck: &mut bool, rough: f32) -> f32 {
    if force <= 0.0 {
        *stuck = false;
        return 0.0;
    }
    let (size, sign) = (wanted.abs(), wanted.signum());
    let hold = GRIP * force;
    let b = KNEE - size + force * SLIDE;
    let c = KNEE * (hold - size);
    if size <= hold {
        if *stuck {
            return wanted;
        }
        // Still sliding, if a slide is still a solution.
        let discriminant = b * b - 4.0 * c;
        if b < 0.0 && discriminant >= 0.0 {
            let slide = 0.5 * (-b + discriminant.sqrt());
            return sign * (size - slide) * (1.0 + rough);
        }
        *stuck = true;
        return wanted;
    }
    *stuck = false;
    let slide = 0.5 * (-b + (b * b - 4.0 * c).max(0.0).sqrt());
    sign * ((size - slide) * (1.0 + rough)).clamp(0.0, size)
}

/// One player: a string in two pieces either side of the bow.
#[derive(Clone, Debug, Default)]
struct Player {
    /// Waves on their way to the bridge and back, and to the nut and back.
    bridge: Line,
    nut: Line,
    /// State of the bridge's loss filter.
    low: f32,
    /// One-pole low-pass state for band-shaped rosin friction roughness.
    rough_low: f32,
    stuck: bool,
    /// How fast the string's surface is rolling under the hair, and the friction that rolled
    /// it a sample ago; whether the hair has gripped the string yet, and let it go since. A
    /// string rolls only once it has slipped: before that the whole of the bow's pull goes
    /// into the first slip, and the note speaks when it would have.
    rolling: f32,
    rubbed: f32,
    caught: bool,
    slipped: bool,
    /// How much harder than asked this player has found the string needs, and how much nearer
    /// the bridge than asked they have found it has to be bowed, as a share of where that was.
    press: f32,
    nearer: f32,
    /// How far the finger has moved to bring the note into tune, as a share of the string.
    trim: f32,
    /// What the player has heard since last making up their mind: internal samples listened
    /// to; times the string let go, and when it first and last did; and the periods the note
    /// was meant to have, summed over the control ticks counted beside them. And every slide
    /// long enough to be a slip, however soon after the last, with the listenings running in
    /// which there were two of those a period.
    watched: u32,
    pieces: u32,
    split: u8,
    slips: u32,
    first: u32,
    last: u32,
    meant: f32,
    ticks: u32,
    /// Samples the string has now been sliding, and gripped, without a break worth the name;
    /// how long each has to last to count as a slip or to end one; and how long ago the last
    /// slip began, with how soon after it another counts as a slip of its own.
    run: u32,
    gap: u32,
    real: u32,
    chatter: u32,
    since: u32,
    apart: u32,
    /// Listenings still to sit out after leaning into the string, while it settles.
    patience: u8,
    /// How fast this player's bow is moving now.
    speed: f32,
    /// Vibrato phase in turns, its rate in hertz, its depth relative to the section's, and
    /// seconds into a note before this player's vibrato blooms.
    vibrato: f32,
    rate: f32,
    depth: f32,
    vib_delay: f32,
    /// Relative bow-acceleration speed for this player in a section.
    ramp_scale: f32,
    /// Two lightweight peaking filters giving each desk of a section its own subtle body
    /// individuality (bypassed for solo playing).
    desk_body: [Biquad; 2],
    has_desk_body: bool,
    /// How far this player sits from the section's pitch, in cents, and wanders from it.
    detune: f32,
    drift: f32,
    /// Seat, as an offset to the note's place; and how hard this player bows.
    seat: f32,
    drive: f32,
    /// Internal samples before this player comes in.
    wait: usize,
    /// How far the place this player's bow meets the string has wandered from where it is
    /// meant to be, and trembles about that, as shares of it; how the hand's weight wavers, in
    /// units of the most it does; how far off square this player's bow goes, as a share of
    /// the skew; and how far from the place asked this desk draws, as a factor.
    wander: f32,
    tremble: f32,
    pressing: f32,
    skew: f32,
    desk: f32,
    /// How much heavier than the player means it the bow now bears on the string, and what the
    /// arm's wandering is drawn from.
    heft: f32,
    /// How far this player's bow speed has swayed, in units of the most it does, and the
    /// factor it draws at for it.
    hurry: f32,
    haste: f32,
    arm: Noise,
    /// The waves' delay from the bow to the bridge and back, and how much it moves each
    /// internal sample on its way to where the bow now is.
    bridge_delay: f32,
    bridge_step: f32,
    nut_delay: f32,
    nut_step: f32,
    noise: Noise,
    /// What a plucking finger is still holding the string aside with, in the string's units
    /// of velocity, and how much of it goes each internal sample once the finger lets go.
    hold: f32,
    let_go: f32,
    /// The period the note is meant to have, in internal samples; and the times between one
    /// letting-go and the next that were near it, summed and counted. A bow that turns round
    /// breaks the string's motion, and the gap it leaves is not a period of anything.
    expect: f32,
    even: f32,
    evens: u32,
    /// Which way this player's bow is going, one or minus one; where in a tremolo's stroke
    /// and back the arm is, in turns; and how many of those it makes a second.
    stroke: f32,
    tremolo: f32,
    tremolo_rate: f32,
    /// How far along the hair the string is, in metres from the frog.
    along: f32,
    /// Seconds left of turning the bow round, and of the moment after it in which leaning into
    /// the string is only to take it up again.
    turning: f32,
    taking_up: f32,
    /// How hard the player leans when nothing has just been turned: what `press` comes back to.
    settled: f32,
    /// A finger of the other hand landing on the string or leaving it: internal samples before
    /// it does, how many it pushes for and how many of those are gone, and how hard.
    finger_wait: u32,
    finger_length: u32,
    finger_at: u32,
    finger: f32,
}

impl Player {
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
        self.nearer = 1.0;
        self.split = 0;
        self.trim = 0.0;
        self.forget();
        self.run = 0;
        self.gap = 0;
        self.since = 0;
        self.patience = 0;
        self.speed = 0.0;
        self.drift = 0.0;
        self.nut_delay = 0.0;
        self.bridge_step = 0.0;
        self.wander = 0.0;
        self.tremble = 0.0;
        self.pressing = 0.0;
        self.heft = 1.0;
        self.hurry = 0.0;
        self.haste = 1.0;
        self.even = 0.0;
        self.evens = 0;
        self.hold = 0.0;
        self.let_go = 0.0;
        self.stroke = 1.0;
        self.along = 0.0;
        self.turning = 0.0;
        self.taking_up = 0.0;
        self.settled = 1.0;
        self.finger = 0.0;
        self.finger_wait = 0;
        self.finger_at = 0;
        self.finger_length = 0;
        self.vib_delay = 0.18;
        self.ramp_scale = 1.0;
        self.has_desk_body = false;
        for filter in &mut self.desk_body {
            filter.reset();
        }
    }

    /// What the finger is pushing the string with this internal sample: half a sine, from
    /// when it lands until it is done.
    fn finger_push(&mut self) -> f32 {
        if self.finger == 0.0 {
            return 0.0;
        }
        if self.finger_wait > 0 {
            self.finger_wait -= 1;
            return 0.0;
        }
        let at = self.finger_at;
        if at >= self.finger_length {
            self.finger = 0.0;
            return 0.0;
        }
        self.finger_at += 1;
        self.finger * (PI * (at as f32 + 0.5) / self.finger_length as f32).sin()
    }

    /// Draws the bow for a control tick of `seconds`, and turns it round where `hair` ends.
    ///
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
            // What was heard up to here is no guide to how the next stroke goes; what is heard
            // from here on is, and a string that has been lost is leaned into at once.
            self.press *= lean;
            self.forget();
            self.split = 0;
            self.patience = 0;
        }
    }

    /// Starts listening afresh.
    fn forget(&mut self) {
        self.watched = 0;
        self.pieces = 0;
        self.slips = 0;
        self.first = 0;
        self.last = 0;
        self.meant = 0.0;
        self.ticks = 0;
    }

    /// One internal sample. Returns the wave reaching the bridge.
    #[inline]
    fn step(&mut self, bow: &Bow) -> f32 {
        self.nut_delay += self.nut_step;
        self.bridge_delay += self.bridge_step;
        let from_bridge = self.bridge.read(self.bridge_delay);
        let from_nut = self.nut.read(self.nut_delay);
        let (target, force) = if self.wait > 0 {
            self.wait -= 1;
            (0.0, 0.0)
        } else {
            // A finger that has waited its turn lets go, over a moment.
            self.hold = (self.hold - self.let_go).max(0.0);
            (bow.speed * self.drive * self.haste * self.stroke, bow.force)
        };
        let (ramp, force) = if self.turning > 0.0 {
            // The weight comes off the bow as it slows, and goes back on as it gathers speed:
            // a bow stopped on the string with its weight on it would stop the string.
            let moving = (self.speed.abs() / target.abs().max(1.0e-4)).min(1.0);
            (bow.turn, force * moving)
        } else {
            ((bow.ramp * self.ramp_scale).min(0.95), force)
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
        // bridge and return. The hair catching for a sample or two in the middle of one does
        // not make it two, and neither does a slide that comes in pieces, as it does under
        // a heavy bow low on the instrument: what makes two is a second one well into the
        // period, which is the string sounding its octave. The pieces are counted beside the
        // slips all the same, for the slide that goes on coming in two.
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
                if self.slips == 0 {
                    self.first = self.watched;
                } else {
                    // The time since the last letting-go, where it is a period of the note
                    // and not the gap a turning bow leaves.
                    let apart = (self.watched - self.last) as f32;
                    if (apart - self.expect).abs() < EVEN * self.expect {
                        self.even += apart;
                        self.evens += 1;
                    }
                }
                self.last = self.watched;
                self.slips += 1;
                self.since = 0;
            }
        }
        let to_bridge = from_nut + push;
        let to_nut = from_bridge + push;
        // Both ends send a wave back upside down; the bridge takes the top off it as well.
        self.low += (1.0 - bow.pole) * (to_bridge - self.low);
        self.bridge.write(-bow.bridge * self.low);
        // A finger of the other hand pushes at the string's far end, toward which this wave
        // is going.
        let finger = self.finger_push();
        self.nut.write(-bow.nut * to_nut + finger);
        if self.has_desk_body {
            let coloured = self.desk_body[0].process_sample(to_bridge);
            self.desk_body[1].process_sample(coloured)
        } else {
            to_bridge
        }
    }
}

/// First-order allpasses in a row: they hold the low frequencies back more than the high ones,
/// and change no frequency's level.
#[derive(Clone, Debug)]
pub(super) struct Spread {
    states: [f32; SPREAD_STAGES],
    stages: usize,
    coefficient: f32,
}

impl Default for Spread {
    fn default() -> Self {
        Self {
            states: [0.0; SPREAD_STAGES],
            stages: 0,
            coefficient: 0.0,
        }
    }
}

impl Spread {
    /// Spreads a note at `hz` over its share of the period, at `rate`.
    pub(super) fn reset(&mut self, hz: f32, rate: f32) {
        // A stage that holds the lowest frequencies back `d` samples has the coefficient
        // (1 - d) / (1 + d).
        let delay = SPREAD_STAGE * rate;
        self.coefficient = (1.0 - delay) / (1.0 + delay);
        self.stages = ((SPREAD / hz / SPREAD_STAGE).round() as usize).min(SPREAD_STAGES);
        self.states = [0.0; SPREAD_STAGES];
    }

    #[inline]
    pub(super) fn next(&mut self, mut sample: f32) -> f32 {
        let a = self.coefficient;
        for state in self.states.iter_mut().take(self.stages) {
            let out = a * sample + *state;
            *state = sample - a * out;
            sample = out;
        }
        sample
    }
}

/// What every player of a note shares for one control tick.
#[derive(Clone, Copy, Debug, Default)]
struct Bow {
    speed: f32,
    force: f32,
    ramp: f32,
    /// The ramp a bow being turned round follows instead.
    turn: f32,
    rough: f32,
    /// One-pole low-pass pole for rosin friction roughness.
    rough_pole: f32,
    /// How readily the string rolls under the hair, and the pole of the high-pass that keeps
    /// it from rolling at the note's own pace.
    roll: f32,
    twist: f32,
    pole: f32,
    bridge: f32,
    nut: f32,
}

#[derive(Clone, Debug)]
struct Voice {
    players: [Player; PLAYERS],
    count: usize,
    /// Internal samples to one output sample.
    oversampling: usize,
    decimators: [Decimator; 2],
    /// The stage before those, for a string run at four times the rate.
    halvers: [Decimator; 2],
    blockers: [DcBlocker; 2],
    spreads: [Spread; 2],
    key: f32,
    /// How this note is played: a note keeps the technique it was started with.
    technique: Technique,
    /// The pitch being played now, which glides to the key under a slur.
    /// The key a slurred line is sounding, which portamento slides toward a new one.
    slid: f32,
    pitch: f32,
    velocity: f32,
    /// What the bow's speed is multiplied by to even this note out against its neighbours, and
    /// what it is multiplied by now, on its way there.
    evened: f32,
    evening: f32,
    /// The part of that the bow cannot draw, made up after the string: the gain it is on its
    /// way to, and the gain it is at.
    lift: f32,
    lifted: f32,
    position: f32,
    body: usize,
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
    /// Control ticks since the note began.
    age: usize,
    /// Control ticks since the note began or slurred to a new pitch, for vibrato bloom.
    slur_age: usize,
    /// How briskly this note is articulated (0 = stationary sustained entry, 1 = rapid passage).
    agility: f32,
    /// Shortened release time applied when the same desk starts its next note while this tail rings.
    damped_release: Option<f32>,
    level: f32,
}

impl Default for Voice {
    fn default() -> Self {
        Self {
            players: Default::default(),
            count: 1,
            oversampling: 1,
            decimators: Default::default(),
            halvers: Default::default(),
            blockers: Default::default(),
            spreads: Default::default(),
            key: 60.0,
            technique: Technique::Arco,
            pitch: 60.0,
            slid: 60.0,
            velocity: 0.0,
            evened: 1.0,
            evening: 1.0,
            lift: 1.0,
            lifted: 1.0,
            position: 0.1,
            body: 0,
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
            agility: 0.0,
            damped_release: None,
            level: 0.0,
        }
    }
}

/// The body a note at `pitch` sounds through when the section seats itself.
fn register(pitch: f32) -> usize {
    match pitch as i32 {
        55.. => 0,
        48..=54 => 1,
        36..=47 => 2,
        _ => 3,
    }
}

/// Where a player's bow was when they last let a note go, and which way it was going.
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

/// Recent phrasing pace of one desk, used to tighten articulation and damp stale tails
/// automatically during rapid detached passages while keeping sustained entries unhurried.
#[derive(Clone, Copy, Debug, Default)]
struct Cadence {
    /// Voice index most recently started by this desk.
    last_voice: Option<usize>,
    /// Seconds the desk's previous note was held before release.
    last_hold: f32,
    /// Running agility in `[0, 1]`: 0 from rest, approaching 1 in fast passages.
    agility: f32,
}

/// The bowed strings.
pub(super) struct Bowed {
    rate: f32,
    settings: Settings,
    performance: Performance,
    voices: Vec<Voice>,
    bodies: [Radiator; 4],
    pan_step: f32,
    /// Expression as the bows follow it.
    expression: f32,
    /// Who is playing, and where each desk's bows are.
    desks: Players,
    arms: Vec<[Arm; PLAYERS]>,
    cadences: Vec<Cadence>,
}

impl Bowed {
    pub(super) fn new() -> Self {
        Self {
            rate: 48_000.0,
            settings: Settings::default(),
            performance: Performance::default(),
            voices: Vec::new(),
            bodies: Default::default(),
            pan_step: 1.0,
            expression: 1.0,
            desks: Players::default(),
            arms: Vec::new(),
            cadences: Vec::new(),
        }
    }

    /// The desk that was playing voice `index` lets its note go, with its bows where they are.
    fn leave(&mut self, index: usize) {
        let tick = TICK as f32 / self.rate.max(1.0);
        if let Some(desk) = self.desks.on(index)
            && let Some(voice) = self.voices.get(index)
        {
            if let Some(arms) = self.arms.get_mut(desk) {
                for (arm, player) in arms.iter_mut().zip(&voice.players) {
                    *arm = Arm {
                        along: player.along,
                        stroke: player.stroke,
                    };
                }
            }
            if let Some(cadence) = self.cadences.get_mut(desk) {
                cadence.last_hold = voice.age as f32 * tick;
                cadence.last_voice = Some(index);
            }
        }
        self.desks.release(index);
    }

    /// Where the bow is drawn: the control's place, moved by controller 74 toward the bridge
    /// (sul ponticello) above its middle, as near as a third of the way, and over the end of
    /// the fingerboard (sul tasto) below it, as far as twice as far — never off the control's
    /// own range.
    fn bowed_at(&self) -> f32 {
        let toward = (self.performance.brightness.clamp(0.0, 1.0) - 0.5) * 2.0;
        let moved = if toward >= 0.0 {
            TOWARD_BRIDGE.powf(-toward)
        } else {
            TOWARD_FINGERBOARD.powf(-toward)
        };
        (self.settings.position * moved).clamp(NEAREST_BOW, FURTHEST_BOW)
    }

    /// How much lighter than the control a player bows over the fingerboard, on the scale of
    /// the Bow Pressure control: the light, airy stroke sul tasto is played with.
    fn lightened(&self) -> f32 {
        let toward_fingerboard = ((0.5 - self.performance.brightness) * 2.0).clamp(0.0, 1.0);
        TASTO_LIGHTER * toward_fingerboard
    }

    /// How many times the host's rate a string is run at.
    ///
    /// Stick and slip turn into one another at an instant, and what that does to a sampled
    /// string is put out of hearing by running the string at twice an ordinary rate. A note
    /// high on the instrument and bowed near the bridge needs twice that again: its kink is
    /// back from the bridge within a handful of samples.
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

    /// Works out what the bows of `voice` do for the coming tick, and each player's string
    /// length.
    fn conduct(&mut self, index: usize, start: bool) {
        let (settings, rate, performance) = (self.settings, self.rate, self.performance);
        let (expression, lightened) = (self.expression, self.lightened());
        let Some(voice) = self.voices.get_mut(index) else {
            return;
        };
        let internal = rate * voice.oversampling as f32;
        let ticks_per_second = rate / TICK as f32;
        // A slur moves the finger, not the bow: portamento is handled by `super::slide`, while
        // ordinary finger changes settle within ~7 ms so rapid slurred runs stay crisp and in tune.
        if start {
            voice.slid = voice.key;
        } else {
            super::slide(&mut voice.slid, voice.key, &performance, ticks_per_second);
        }
        let target = voice.slid + performance.bend;
        if start {
            voice.pitch = target;
        } else {
            voice.pitch +=
                (target - voice.pitch) * (1.0 - (-1.0 / (0.007 * ticks_per_second)).exp());
        }
        let seconds = voice.age as f32 / ticks_per_second;
        let since_pitch = voice.slur_age as f32 / ticks_per_second;
        let agility = voice.agility;
        let body_index = voice.body.min(3);
        let body_bite = BODY_BITE[body_index];
        let transient = (-seconds / 0.022).exp();
        let vib_base = settings.vibrato * 28.0 + performance.modulation * 45.0;
        let fundamental = hertz(voice.pitch).max(LOWEST_HZ);
        // A thin string keeps its top longer than a thick one, and harder strokes excite sharper
        // Helmholtz corners with brighter upper partials than pianissimo strokes. Fast detached
        // strokes open the corner slightly brighter during the first ~22 ms of articulation bite.
        let register = (fundamental / 440.0).powf(if fundamental > 440.0 { 0.45 } else { 0.25 });
        let vel_bright = 2.0_f32.powf(1.05 * (voice.velocity - 0.76).min(0.24));
        let ponticello = ((performance.brightness - 0.5) * 2.0).clamp(0.0, 1.0);
        let attack_bright = 1.0 + 0.22 * agility * body_bite * transient;
        let corner = 5_100.0
            * 0.5_f32.powf(settings.damping)
            * register
            * string_corner(voice.body, fundamental)
            * vel_bright
            * (1.0 + 0.30 * ponticello)
            * attack_bright;
        let pole = lowpass_pole(corner.clamp(800.0, 16_000.0), internal);
        let (plucked, tremolo) = (
            voice.technique == Technique::Pizzicato,
            voice.technique == Technique::Tremolo,
        );
        let (position, lean, free) = if plucked {
            (voice.position, 1.0, 0.0)
        } else {
            // Players draw closer to the bridge for fortissimo and further toward the fingerboard
            // for softer dynamics, widening both dynamic range and brightness contrast.
            let dyn_pos = 1.0 + 0.42 * (0.90 - voice.velocity).clamp(0.0, 0.75);
            let asked = (voice.position * dyn_pos * stopped(voice.body, fundamental)).min(0.3);
            let held = asked.max(dial(dials::BOW_NEAREST, NEAREST_HELD));
            // A player asked to go nearer the bridge than the string holds keeps the bow pressed
            // to that edge and lets it wander the less, the harder they are pushing for it.
            let free = 1.0 - ((held / asked).ln() / TOWARD_BRIDGE.ln()).clamp(0.0, 1.0);
            (held, (held / asked).powf(dial(dials::BOW_LEAN, LEAN)), free)
        };
        let vel_attack = (1.60 - 1.05 * voice.velocity).clamp(0.55, 1.45);
        let body_response = 1.0 + (BODY_RESPONSE[body_index] - 1.0) * (1.0 - 0.70 * agility);
        let agility_scale = 1.0 - 0.66 * agility;
        let response = if tremolo {
            settings.response.min(TREMOLO_TURN)
        } else {
            (settings.response * body_response * vel_attack * agility_scale).max(0.005)
        };
        // Smooth S-shaped acceleration at note start avoids the abrupt initial slope of a single
        // first-order lag while keeping enough initial velocity to establish Helmholtz motion.
        // In rapid passages the bow already carries momentum into the next stroke, so onset
        // tightens and initial velocity starts higher with a subtle articulation edge.
        let attack_shape = if plucked || tremolo {
            1.0
        } else {
            let onset = ((1.25 - 0.45 * agility) * response).max(0.005);
            let u = (seconds / onset).clamp(0.0, 1.0);
            let smooth = u * u * (3.0 - 2.0 * u);
            let floor = ((0.14 + 0.18 * voice.velocity) + agility * (0.20 + 0.08 * voice.velocity))
                .min(0.65);
            let impulse = 1.0 + 0.08 * agility * body_bite * transient;
            (floor + (1.0 - floor) * smooth) * impulse
        };
        // The bow comes round to what evens the note out over a few hundredths of a second, as
        // far as a bow goes; the rest is made up after the string. A plucked note was evened
        // by how far the finger pulled it.
        voice.evening += 0.2 * (voice.evened - voice.evening);
        let (stroke, lift) = evened_stroke(stroke_speed(voice.velocity), voice.evening);
        voice.lift = if plucked { 1.0 } else { lift };
        if start {
            voice.lifted = voice.lift;
        }
        let speed = if voice.held && !plucked {
            (0.05 + 0.55 * settings.speed) * stroke * attack_shape * expression.sqrt()
        } else {
            0.0
        };
        // The most force a string takes at this speed and place before the bow crushes the
        // note, by Schelleng's account. Low and middle registers ease the velocity-to-pressure
        // slope so fortissimo stays bright instead of crushing, while upper positions keep full
        // grip on the string.
        let limit = speed.max(0.02) / (position * (GRIP - SLIDE));
        let vel_press = 0.10 + 0.06 * ((fundamental - 250.0) / 350.0).clamp(0.0, 1.0);
        let pressure =
            (settings.pressure + vel_press * (voice.velocity - 0.5) - lightened).clamp(0.0, 1.0);
        let asked = (LIGHTEST * (HEAVIEST / LIGHTEST).powf(pressure) * lean).min(HEAVIEST);
        let ease = (EASE_PERIODS / fundamental).clamp(0.05, 0.4) * (1.0 - 0.50 * agility);
        let catch = (CATCH_SOFT + (CATCH - CATCH_SOFT) * voice.velocity + 0.04 * agility)
            .min(HEAVIEST)
            .max(asked);
        // A tremolo's strokes are too short to ease into: each is played at the pressure asked
        // for from its start.
        let share = if tremolo {
            asked
        } else {
            asked + (catch - asked).max(0.0) * (-seconds / ease.max(0.015)).exp()
        };
        // Bowed, a string loses the same part of itself each period wherever it is stopped;
        // let go, it rings for as long as the release says (shortened if the same desk moves
        // immediately into another note).
        let release = voice
            .damped_release
            .map_or(settings.release, |damped| settings.release.min(damped));
        let stopped_damping = if plucked {
            0.65 + 0.35 * stopped(voice.body, fundamental)
        } else {
            1.0
        };
        let ring = (if voice.held {
            RING_PERIODS
        } else {
            release.max(0.01) * fundamental
        }) * stopped_damping;
        // A string nobody is bowing turns freely, and each of its partials feels the whole of
        // the filter's delay at its own frequency.
        let filter_share = if plucked { 1.0 } else { FILTER_SHARE };
        let lean = 1.0 + TAKE_UP * ((fundamental - FREE_HZ) / TAKEN_UP_HZ).clamp(0.0, 1.0);
        let turn = (TURN_PERIODS / fundamental).max(TURN);
        // A brief rosin bite as stationary hair first grips the string, settling into clean sustain;
        // rapid detached strokes focus this bite into the first ~30 ms without sounding harsh.
        let bite = if plucked || tremolo {
            1.0
        } else {
            let gain = 1.45 + 0.35 * agility * body_bite;
            let tau = 0.045 - 0.015 * agility;
            1.0 + gain * (-seconds / tau).exp()
        };
        let ramp_time = if tremolo {
            response
        } else {
            (0.70 - 0.18 * agility) * response
        };
        voice.bow = Bow {
            speed,
            force: if voice.held && !plucked {
                limit * share
            } else {
                0.0
            },
            ramp: 1.0 - (-1.0 / (ramp_time.max(0.001) * internal)).exp(),
            turn: 1.0 - (-1.0 / (turn * internal)).exp(),
            rough: 0.065 * bite,
            rough_pole: lowpass_pole(ROSIN_HZ[body_index], internal),
            roll: if plucked || tremolo {
                0.0
            } else {
                TWIST
                    * ((TWIST_NONE_HZ - fundamental) / (TWIST_NONE_HZ - TWIST_FULL_HZ))
                        .clamp(0.0, 1.0)
            },
            twist: lowpass_pole(TWIST_BELOW * fundamental, internal),
            pole,
            // A bow puts back what the bridge's filter takes from the fundamental. Nothing does
            // for a plucked string, which would lose its note to the filter long before the
            // time it is meant to ring; the bridge gives that much back, and no more than all.
            bridge: if plucked {
                ((-6.907_755 / ring).exp() / lowpass_gain(pole, TAU * fundamental / internal))
                    .min(0.999_9)
            } else {
                (-6.907_755 / ring).exp()
            },
            nut: 0.997,
        };
        let (changes, hair) = (settings.changes, HAIR[voice.body.min(3)]);
        let (held, steps) = (voice.held, (TICK * voice.oversampling) as f32);
        // Where the players mean the bow to meet the string, in internal samples of the waves'
        // trip from there to the bridge and back; and how many of those a metre of the sounding
        // string is.
        let whole = internal / fundamental
            - lowpass_delay(pole, TAU * fundamental / internal) * filter_share;
        let aimed = position * whole;
        let per_metre = whole / sounding_length(voice.body, fundamental);
        let nearest = dial(dials::BOW_NEAREST, NEAREST_HELD) * whole;
        let tick = 1.0 / ticks_per_second;
        let pressing = dial(dials::BOW_PRESS_TREMOR, PRESS_TREMOR);
        let (sway, follow) = (dial(dials::BOW_SWAY, SWAY), dial(dials::BOW_FOLLOW, FOLLOW));
        let swaying = (-tick / dial(dials::BOW_SWAY_SECONDS, SWAY_SECONDS).max(0.005)).exp();
        let (skew, steer, tremor) = (
            dial(dials::BOW_SKEW, SKEW),
            dial(dials::BOW_STEER, STEER).max(0.01),
            dial(dials::BOW_TREMOR, TREMOR),
        );
        // The arm wanders once the stroke is under way.
        let under_way = ((seconds - WANDER_FROM) / WANDER_OVER).clamp(0.0, 1.0);
        let under_way = under_way * under_way * (3.0 - 2.0 * under_way);
        let trembling = (-tick / dial(dials::BOW_TREMOR_SECONDS, TREMOR_SECONDS).max(0.005)).exp();
        for player in voice.players.iter_mut().take(voice.count) {
            if tremolo {
                player.tremolo = (player.tremolo + player.tremolo_rate / ticks_per_second).fract();
                let next_stroke = if player.tremolo < 0.5 { 1.0 } else { -1.0 };
                if !start && next_stroke != player.stroke {
                    player.stroke = next_stroke;
                    player.turning = TREMOLO_TURN.min(0.45 * turn);
                } else {
                    player.stroke = next_stroke;
                }
            } else if changes && held && !plucked && !start {
                player.draw(tick, hair, TURN_LONG * turn, lean);
            }
            if tremolo {
                player.turning = (player.turning - tick).max(0.0);
            }
            // A string is taken up for so long and no longer, whether or not the bow turns.
            if !start {
                player.taking_up = (player.taking_up - tick).max(0.0);
            }
            // The bow's speed sways through the stroke, and the hand's weight goes with it; the less
            // so the harder a player is pushing toward the bridge, where the string holds least.
            if !plucked && !tremolo && !start {
                player.hurry = player.hurry * swaying
                    + 1.732 * (1.0 - swaying * swaying).sqrt() * player.arm.next();
            }
            player.haste = (1.0 + under_way * free * sway * player.hurry).clamp(0.6, 1.4);
            player.heft =
                ((1.0 + under_way * pressing * player.pressing) * player.haste.powf(follow)).clamp(
                    LIGHTEST / share.max(LIGHTEST),
                    // The most a string takes falls with the bow's speed, and a player slowing
                    // down hears the string go before it does.
                    ((HEAVIEST / share.max(LIGHTEST)).max(1.0) * player.haste.min(1.0))
                        .max(LIGHTEST / share.max(LIGHTEST)),
                );
            // A bow drawn a little off square walks its contact along the string as it goes, the
            // other way once it is turned, and the player steers it back; the arm trembles too.
            if !plucked && !start {
                let walked = skew * player.skew * player.speed * METRES * tick * per_metre;
                player.wander += walked / aimed.max(1.0) - player.wander * tick / steer;
                player.tremble = player.tremble * trembling
                    + tremor * 1.732 * (1.0 - trembling * trembling).sqrt() * player.arm.next();
                player.pressing = player.pressing * trembling
                    + 1.732 * (1.0 - trembling * trembling).sqrt() * player.arm.next();
            }
            // No hand holds a pitch still: a cent or two of slow wander, which also gently
            // breathes life into vibrato rate and depth so it does not sound like a fixed LFO.
            player.drift += (player.noise.next() * 1.8 - player.drift) * 0.03;
            let rate_sway = 1.0 + (0.04 * player.drift).clamp(-0.08, 0.08);
            let depth_sway = 1.0 + (0.08 * player.drift).clamp(-0.15, 0.15);
            player.vibrato = (player.vibrato + player.rate * rate_sway / ticks_per_second).fract();
            // Vibrato comes in once each player has settled on the note, staggered across a section.
            let settled = ((since_pitch - player.vib_delay) / 0.32).clamp(0.0, 1.0);
            let settled = settled * settled * (3.0 - 2.0 * settled);
            let depth = vib_base * settled;
            let phase = TAU * player.vibrato;
            let wave = phase.sin() - 0.07 * (2.0 * phase).sin();
            let cents = player.detune + player.drift + depth * player.depth * depth_sway * wave;
            let hz = hertz(voice.pitch + cents / 100.0).max(LOWEST_HZ);
            let period = internal / hz - lowpass_delay(pole, TAU * hz / internal) * filter_share;
            // A plucked string was plucked where it was; a bow meets it where it now is.
            let bridge = if plucked {
                if start {
                    (position * period).round().max(2.0)
                } else {
                    player.bridge_delay
                }
            } else {
                // Set down on a whole sample, as the string has always been bowed at, and moved
                // from there by the arm and to the desk's own place as the stroke gets under way.
                // A player who has had to draw nearer the bridge to hold the note stays there,
                // and goes no nearer than the string holds one.
                let set = (aimed * player.nearer).max(nearest.min(aimed)).round();
                let away = player.desk - 1.0 + player.wander + player.tremble;
                let drawn = set * (1.0 + under_way * free * away);
                // Nearer the bridge than the string holds its note, a heavy bow crushes it: a
                // player who feels the bow get there draws it back as far again, and a bow set
                // there wanders only away from it.
                let floor = nearest.min(set).max(2.0);
                let drawn = if drawn < floor {
                    2.0 * floor - drawn
                } else {
                    drawn
                };
                drawn.clamp(floor, (0.3 * whole).max(floor))
            };
            if start {
                player.bridge_delay = bridge;
                player.bridge_step = 0.0;
            } else {
                player.bridge_step = (bridge - player.bridge_delay) / steps;
            }
            player.real = ((SLIP * bridge) as u32).max(2);
            player.chatter = (0.16 * bridge) as u32;
            player.meant += internal / hz;
            player.expect = internal / hz;
            player.ticks += 1;
            // Pieces of one slide come a trip to the bridge and back apart, or two.
            player.apart = (2.6 * bridge).min(0.42 * period) as u32;
            let listened = (LISTEN_PERIODS * period).max(LISTEN_SECONDS * internal);
            if held && player.watched as f32 >= listened {
                let meant = player.meant / player.ticks as f32;
                let slips = player.slips as f32 * meant / player.watched as f32;
                // A slide that has come in two pieces for this long is the string slipping
                // twice, however close together the two are.
                let pieces = player.pieces as f32 * meant / player.watched as f32;
                player.split =
                    if !plucked && !tremolo && bridge >= 12.0 && slips <= 1.4 && pieces > SPLIT {
                        player.split.saturating_add(1)
                    } else {
                        0
                    };
                let slips = if player.split >= SPLIT_LISTENINGS {
                    pieces
                } else {
                    slips
                };
                if plucked {
                    // Nothing to judge: nobody is bowing.
                } else if player.patience > 0 {
                    player.patience -= 1;
                } else if tremolo {
                    // A turning bow leaves no run of periods to time from end to end, so the
                    // ear goes by the ones that were whole, wherever in the strokes they fell.
                    // Low on the instrument a stroke holds only a few, and they are kept from
                    // one listening to the next until there are enough to go by.
                    if player.evens >= 6 {
                        let flat = player.even / player.evens as f32 / meant - 1.0;
                        let nudge = (INTONATION * flat).clamp(-NUDGE, NUDGE);
                        player.trim = (player.trim - nudge).clamp(-REACH, REACH);
                        player.even = 0.0;
                        player.evens = 0;
                    }
                } else if slips > 1.4 {
                    // Slipping more than once a period: a firmer bow, a little at a time,
                    // kept once it is found, and given a moment to take. A string that goes
                    // on doing it under a bow already that firm, or as firm as a bow gets, is
                    // being bowed too far from the bridge to hold its note, and the player
                    // draws nearer.
                    let most = (HEAVIEST / share).max(1.0);
                    if player.taking_up <= 0.0 && player.press >= NEARER_FROM.min(most) {
                        player.nearer = (player.nearer * NEARER).max(NEAREST_DRAWN);
                    }
                    player.press = (player.press * 1.25).min(most);
                    player.patience = 1;
                    if player.taking_up <= 0.0 {
                        player.settled = player.press;
                    }
                } else if slips > 0.7 && player.slips >= 4 {
                    // Moving as it should: whatever it took to take the string up, as the
                    // note began or after a turn, is let off again.
                    player.press = (player.press * LET_OFF).max(player.settled);
                    // The time from one letting-go to the next is the
                    // period being played, and the finger takes out part of how far that is
                    // from the period meant.
                    let heard = (player.last - player.first) as f32 / (player.slips - 1) as f32;
                    let flat = heard / meant - 1.0;
                    if flat.abs() < MISHEARD {
                        let nudge = (INTONATION * flat).clamp(-NUDGE, NUDGE);
                        player.trim = (player.trim - nudge).clamp(-REACH, REACH);
                    }
                }
                if !tremolo {
                    player.even = 0.0;
                    player.evens = 0;
                }
                player.forget();
            }
            let wanted = (period * (1.0 + player.trim) - bridge).clamp(3.0, player.nut.reach());
            if start || player.nut_delay == 0.0 {
                player.nut_delay = wanted;
                player.nut_step = 0.0;
            } else {
                player.nut_step = (wanted - player.nut_delay) / steps;
            }
        }
    }
}

impl Bowed {
    /// Holds every string of voice `index` aside where its finger is, ready to be let go.
    ///
    /// A string held aside is straight either side of the finger, and a straight string is a
    /// constant wave: the two that make up each piece are equal and opposite, so nothing
    /// moves. The finger's force is what makes the two pieces' waves agree where they meet,
    /// and taking it away lets the corner between them go. A finger that pulls with the same
    /// force wherever it is makes the slope of each piece as steep as the other is long.
    fn pluck(&mut self, index: usize) {
        let rate = self.rate;
        let Some(voice) = self.voices.get_mut(index) else {
            return;
        };
        let (bow, strength) = (voice.bow, voice.velocity * voice.evened);
        let let_go = (LET_GO * rate * voice.oversampling as f32).max(1.0);
        for player in voice.players.iter_mut().take(voice.count) {
            let bridge = player.bridge_delay;
            let at = bridge / (bridge + player.nut_delay).max(1.0);
            let amount = strength * player.drive;
            let (toward_bridge, toward_nut) = (amount * (1.0 - at), amount * at);
            player.bridge.fill(-bow.bridge * toward_bridge);
            player.nut.fill(-bow.nut * toward_nut);
            player.low = toward_bridge;
            player.hold = toward_bridge + toward_nut;
            player.let_go = player.hold / let_go;
        }
    }
}

impl Engine for Bowed {
    fn prepare(&mut self, rate: f32, voices: usize) {
        self.rate = rate;
        let internal = if rate >= 88_200.0 { rate } else { rate * 2.0 };
        let longest = (internal / LOWEST_HZ).ceil() as usize;
        self.voices = (0..voices)
            .map(|_| {
                let mut voice = Voice::default();
                for player in &mut voice.players {
                    player.nut.prepare(longest);
                    player.bridge.prepare(longest / 2);
                }
                voice
            })
            .collect();
        self.desks.prepare(voices);
        self.arms = vec![[Arm::default(); PLAYERS]; voices];
        self.cadences = vec![Cadence::default(); voices];
        for (body, (spec, scale)) in self.bodies.iter_mut().zip(BODIES) {
            body.prepare(spec, scale, rate);
        }
        self.pan_step = 1.0 - (-1.0 / (0.010 * rate)).exp();
        self.reset();
    }

    fn reset(&mut self) {
        for voice in &mut self.voices {
            for player in &mut voice.players {
                player.clear();
            }
            voice.sounding = false;
            voice.held = false;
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
        self.desks.reset();
        self.cadences.fill(Cadence::default());
        for body in &mut self.bodies {
            body.reset();
        }
        self.expression = self.performance.expression;
    }

    fn configure(&mut self, params: &ParamBank) {
        self.settings = Settings {
            position: params.at(P_POSITION),
            damping: params.at(P_DAMPING),
            body: params.at(P_BODY),
            release: params.at(P_RELEASE),
            pressure: params.at(P_PRESSURE),
            speed: params.at(P_SPEED),
            response: params.at(P_RESPONSE),
            vibrato: params.at(P_VIBRATO),
            players: (params.at(P_PLAYERS).round() as usize).clamp(1, PLAYERS),
            instrument: params.at(P_INSTRUMENT).round().clamp(0.0, 4.0) as usize,
            technique: Technique::from_value(params.at(P_TECHNIQUE)),
            changes: params.at(P_CHANGES) >= 0.5,
            finger: {
                let control = 2.0 * params.at(P_FINGER_NOISE);
                FINGER_TAP * control * control
            },
        };
        let at = self.bowed_at();
        for voice in self.voices.iter_mut().filter(|voice| voice.sounding) {
            // The bow moves along the string at once; everything else is read every tick. A
            // plucked string was plucked where it was.
            if voice.technique != Technique::Pizzicato {
                voice.position = at;
            }
        }
    }

    fn start(&mut self, index: usize, note: &Note, quality: Quality) {
        let (rate, settings) = (self.rate, self.settings);
        let width = self.performance.width;
        let key = note.pitch;
        let position = match note.touch {
            Some(at) => touch_position(at).clamp(0.03, 0.4),
            None => self.bowed_at(),
        };
        let body = match settings.instrument {
            0 => register(key),
            chosen => chosen - 1,
        };
        let sounding = hertz(key + self.performance.bend).max(LOWEST_HZ);
        let technique = settings.technique;
        let plucked = technique == Technique::Pizzicato;
        // The plucking hand stays over the end of the fingerboard while the other shortens
        // the string, so it is further along what is left.
        let position = if plucked {
            match note.touch {
                Some(at) => touch_position(at),
                None => (PLUCKED_AT * stopped(body, sounding).powi(2)).min(0.45),
            }
        } else {
            position
        };
        let reach = (position * stopped(body, sounding)).min(0.3);
        // Stick and slip are what the doubled rate is for, and a plucked string has neither.
        let oversampling = if plucked {
            1
        } else {
            self.oversampling(quality, sounding, reach)
        };
        let evened = self.bodies.get(body).map_or(1.0, |body| {
            body.favour(sounding).powf(-EVENING).clamp(0.6, 1.5)
        });
        self.leave(index);
        let desk = if technique == Technique::Arco {
            let tick = TICK as f32 / rate;
            let desk = self.desks.take(index, key);
            desk.map(|(desk, rested)| (desk, rested.map(|ticks| ticks as f32 * tick)))
        } else {
            None
        };
        let mut agility = 0.0_f32;
        if let Some((desk, rested)) = desk
            && let Some(cadence) = self.cadences.get_mut(desk)
        {
            if let Some(rest_sec) = rested
                && rest_sec < RETAKE
            {
                let ioi = (cadence.last_hold + rest_sec).max(0.03);
                // Rapid passages start below ~0.36 s IOI and reach full agility around 0.14 s
                // (sixteenth notes at ~110 BPM or faster).
                let pace = ((0.36 - ioi) / (0.36 - 0.14)).clamp(0.0, 1.0);
                // Short detached strokes (spiccato / staccato) keep the arm agile even with
                // slightly wider gaps between notes.
                let detached = ((0.14 - cadence.last_hold) / (0.14 - 0.045)).clamp(0.0, 1.0)
                    * ((0.35 - rest_sec) / 0.22).clamp(0.0, 1.0);
                let instant = pace.max(detached * 0.9);
                agility = if instant > cadence.agility {
                    cadence.agility + (instant - cadence.agility) * 0.85
                } else {
                    cadence.agility + (instant - cadence.agility) * 0.45
                };
            }
            // Damp the same desk's previous ringing voice when playing rapidly or re-bowing the
            // same pitch, so fast runs stay crisp without smearing previous tails together.
            if let Some(prev) = cadence.last_voice
                && prev != index
                && let Some(prev_voice) = self.voices.get_mut(prev)
                && prev_voice.sounding
                && !prev_voice.held
            {
                let same_pitch = (prev_voice.key - key).abs() < 0.5;
                if same_pitch {
                    prev_voice.damped_release = Some(0.022);
                } else if agility > 0.12 {
                    prev_voice.damped_release = Some(0.028 + 0.082 * (1.0 - agility));
                }
            }
            cadence.agility = agility;
            cadence.last_voice = Some(index);
        }
        // Explicitly short bow_response settings produce crisp articulation from the first note.
        let crisp = if technique == Technique::Arco {
            ((0.05 - settings.response) / 0.042).clamp(0.0, 1.0)
        } else {
            0.0
        };
        let agility = agility.max(crisp * 0.85);
        let Some(voice) = self.voices.get_mut(index) else {
            return;
        };
        if note.stolen && voice.sounding {
            voice.declick_mid = Declick::from(voice.last_mid, rate);
            voice.declick_side = Declick::from(voice.last_side, rate);
            voice.declick_body = voice.body.min(3);
        } else {
            voice.declick_mid = Declick::default();
            voice.declick_side = Declick::default();
            voice.declick_body = body.min(3);
        }
        voice.last_mid = 0.0;
        voice.last_side = 0.0;
        // An auto-seated section places high and low desks across the stage; an explicitly chosen
        // solo instrument stays near centre rather than walking across the stage with pitch.
        let pan = if settings.instrument == 0 {
            note.pan
        } else {
            note.pan * 0.15
        };
        voice.key = key;
        voice.technique = technique;
        voice.evened = evened;
        voice.evening = evened;
        voice.velocity = note.velocity;
        voice.position = position;
        voice.body = body;
        voice.oversampling = oversampling;
        voice.count = settings.players;
        voice.sounding = true;
        voice.held = true;
        voice.pan = pan;
        voice.pan_now = pan * width;
        voice.mute.open();
        voice.age = 0;
        voice.slur_age = 0;
        voice.agility = agility;
        voice.damped_release = None;
        voice.level = 1.0;
        for decimator in voice.decimators.iter_mut().chain(&mut voice.halvers) {
            decimator.reset();
        }
        voice.blockers = [DcBlocker::new(8.0, rate), DcBlocker::new(8.0, rate)];
        for spread in &mut voice.spreads {
            spread.reset(sounding, rate);
        }
        let count = voice.count;
        let internal = rate * oversampling as f32;
        for (number, player) in voice.players.iter_mut().enumerate().take(count) {
            let seat = number as u32 * 8;
            player.clear();
            // A string is taken up as a note begins as it is after a turn, and what that
            // takes is not what the note takes.
            player.taking_up = TAKING_UP;
            player
                .noise
                .seed(note.seed ^ (0x51ED_270B_u32.wrapping_mul(number as u32 + 1)));
            // The first desk plays the note; the others are near it.
            let spread = if count > 1 { 1.0 } else { 0.0 };
            let near = |salt: u32| 2.0 * seeded(note.seed, seat + salt) - 1.0;
            player.detune = if number == 0 { 0.0 } else { 8.5 * near(0) };
            player.rate = 5.4 * (1.0 + 0.14 * near(1));
            player.depth = 1.0 + 0.25 * near(2);
            player.vibrato = seeded(note.seed, seat + 3);
            player.vib_delay = if count > 1 {
                0.14 + 0.20 * seeded(note.seed, seat + 11)
            } else {
                0.18
            };
            player.ramp_scale = if count > 1 {
                1.0 + (0.18 - 0.10 * agility) * near(12)
            } else {
                1.0
            };
            if count > 1 {
                let (low, high) = DESK_FORMANTS[number % PLAYERS];
                let scale = DESK_SCALE[body.min(3)];
                let low_hz = (low.0 * scale * (1.0 + 0.08 * near(13))).clamp(60.0, internal * 0.4);
                let high_hz =
                    (high.0 * scale * (1.0 + 0.08 * near(14))).clamp(180.0, internal * 0.4);
                player.desk_body = [
                    Biquad::new(BiquadCoefficients::peaking(
                        f64::from(internal),
                        low_hz,
                        2.4,
                        low.1,
                    )),
                    Biquad::new(BiquadCoefficients::peaking(
                        f64::from(internal),
                        high_hz,
                        2.4,
                        high.1,
                    )),
                ];
                player.has_desk_body = true;
            }
            player.drive = 1.0 + 0.1 * near(4) * spread;
            player.seat = spread * 0.3 * (2.0 * number as f32 / (count - 1).max(1) as f32 - 1.0);
            let max_wait = if plucked {
                0.018
            } else {
                let response_scale = (settings.response / 0.08).clamp(0.35, 1.2);
                (0.036 * response_scale * (1.0 - 0.72 * agility)).max(0.008)
            };
            player.wait = if number == 0 {
                0
            } else {
                (max_wait * seeded(note.seed, seat + 5) * internal) as usize
            };
            player.tremolo = seeded(note.seed, seat + 6);
            // Each player's bow is off square their own way, and each desk but the first draws a
            // little away from the place asked.
            player
                .arm
                .seed(note.seed ^ (0x2C1B_3C6D_u32.wrapping_mul(number as u32 + 1)));
            // Off by between half the most and the most, either way.
            player.skew = (0.75 + 0.25 * near(8)).copysign(near(10));
            player.desk = if number == 0 {
                1.0
            } else {
                1.0 + dial(dials::BOW_DESKS, DESKS) * near(9)
            };
            player.tremolo_rate = 0.5 * TREMOLO_HZ * (1.0 + TREMOLO_SPREAD * near(7));
            if settings.changes
                && let Some((desk, rested)) = desk
            {
                let hair = HAIR[body.min(3)];
                let from_frog = STAGGER * number as f32 / count as f32
                    + STAGGER_CHANCE * seeded(note.seed, seat + 4);
                let last = self.arms.get(desk).and_then(|arms| arms.get(number));
                let arm = match (rested, last) {
                    (Some(rested), Some(arm)) if rested < RETAKE && arm.stroke != 0.0 => {
                        arm.next(hair)
                    }
                    _ => Arm {
                        along: spread * from_frog * hair,
                        stroke: 1.0,
                    },
                };
                player.along = arm.along;
                player.stroke = arm.stroke;
            }
        }
        self.conduct(index, true);
        if plucked {
            self.pluck(index);
        }
    }

    fn glide(&mut self, index: usize, note: &Note) -> bool {
        let Some(voice) = self.voices.get_mut(index) else {
            return false;
        };
        // A plucked note cannot be slurred to: the next one is plucked.
        if !voice.sounding || voice.technique == Technique::Pizzicato {
            return false;
        }
        // Going up a finger comes down on the string; going down one comes off it and plucks
        // it, more gently. Each player moves theirs in their own time.
        let apart = note.pitch - voice.key;
        let level = self.settings.finger;
        if apart.abs() >= 0.5 && level > 0.0 {
            let (seconds, push) = if apart > 0.0 {
                (TAP_SECONDS, level)
            } else {
                (LIFT_SECONDS, -level * FINGER_LIFT / FINGER_TAP)
            };
            let internal = self.rate * voice.oversampling as f32;
            let push = push * (0.5 + 0.5 * note.velocity);
            for (number, player) in voice.players.iter_mut().enumerate().take(voice.count) {
                let salt = 90 + 4 * number as u32;
                player.finger_wait = (seeded(note.seed, salt) * FINGER_SPREAD * internal) as u32;
                player.finger_length = ((seconds * internal) as u32).max(1);
                player.finger_at = 0;
                player.finger = push * (0.8 + 0.4 * seeded(note.seed, salt + 1));
            }
        }
        voice.key = note.pitch;
        voice.velocity = note.velocity;
        voice.held = true;
        if apart.abs() >= 0.5 {
            // Briefly steady the vibrato as the left hand arrives on the new pitch.
            voice.slur_age = ((0.06 * self.rate / TICK as f32) as usize).min(voice.slur_age);
        }
        self.desks.slur(index, note.pitch);
        let (body, sounding) = (voice.body, hertz(voice.key).max(LOWEST_HZ));
        let evened = self.bodies.get(body).map_or(1.0, |body| {
            body.favour(sounding).powf(-EVENING).clamp(0.6, 1.5)
        });
        if let Some(voice) = self.voices.get_mut(index) {
            voice.evened = evened;
        }
        true
    }

    fn stop(&mut self, index: usize) {
        if let Some(voice) = self.voices.get_mut(index) {
            voice.held = false;
        }
        self.leave(index);
    }

    fn silence(&mut self, index: usize) {
        let rate = self.rate;
        if let Some(voice) = self.voices.get_mut(index) {
            voice.held = false;
            voice.mute.close(rate);
        }
        self.leave(index);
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
            // The bow arm follows the expression pedal in its own time.
            let follow =
                1.0 - (-1.0 / (self.settings.response.max(0.004) * self.rate / TICK as f32)).exp();
            self.expression += (self.performance.expression - self.expression) * follow;
            self.desks.rest(1);
            for body in &mut self.bodies {
                body.tick();
            }
            for index in 0..self.voices.len() {
                if !self.voices[index].sounding {
                    continue;
                }
                let voice = &mut self.voices[index];
                voice.age += 1;
                voice.slur_age += 1;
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
        let mut buses = [[[0.0_f32; TICK]; 2]; 4];
        let mut used = [false; 4];
        for voice in self.voices.iter_mut().filter(|voice| voice.sounding) {
            let target = voice.pan * width;
            let scale = if voice.technique == Technique::Pizzicato {
                PLUCK_DRIVE
            } else {
                // A bow moves the bridge further the nearer it is drawn, and is heard evenly
                // by that much: from where it is drawn, which is not always where it was asked.
                let reach = stopped(voice.body, hertz(voice.pitch).max(LOWEST_HZ));
                let drawn = voice
                    .position
                    .max(dial(dials::BOW_NEAREST, NEAREST_HELD) / reach);
                DRIVE * (drawn / 0.09).sqrt()
            } / (voice.count as f32).sqrt();
            let bow = voice.bow;
            let body_slot = voice.body.min(3);
            let prev_slot = voice.declick_body.min(3);
            used[body_slot] = true;
            for frame in 0..frames {
                let mut subs = [[0.0_f32; 2]; 4];
                for sub in subs.iter_mut().take(voice.oversampling) {
                    for player in voice.players.iter_mut().take(voice.count) {
                        let wave = player.step(&bow);
                        sub[0] += wave;
                        sub[1] += wave * player.seat;
                    }
                }
                if voice.oversampling == 4 {
                    for (channel, halver) in voice.halvers.iter_mut().enumerate() {
                        let first = halver.process(subs[0][channel], subs[1][channel]);
                        let second = halver.process(subs[2][channel], subs[3][channel]);
                        subs[0][channel] = first;
                        subs[1][channel] = second;
                    }
                }
                let (centre, seated) = if voice.oversampling >= 2 {
                    (
                        voice.decimators[0].process(subs[0][0], subs[1][0]),
                        voice.decimators[1].process(subs[0][1], subs[1][1]),
                    )
                } else {
                    (subs[0][0], subs[0][1])
                };
                // What the bow could not be drawn fast enough to give comes round as the pan does.
                voice.lifted += (voice.lift - voice.lifted) * self.pan_step;
                // A bow pushes one way for as long as it is drawn; a bridge passes none of it.
                let gate = voice.mute.next() * scale * voice.lifted;
                let centre = voice.spreads[0].next(voice.blockers[0].next(centre)) * gate;
                let seated = voice.spreads[1].next(voice.blockers[1].next(seated)) * gate;
                voice.pan_now += (target - voice.pan_now) * self.pan_step;
                voice.level = voice.level.max(centre.abs());
                let side_sample = centre * voice.pan_now + seated * width;
                voice.last_mid = centre;
                voice.last_side = side_sample;
                buses[body_slot][0][frame] += centre;
                buses[body_slot][1][frame] += side_sample;
                let (fade_mid, fade_side) = (voice.declick_mid.next(), voice.declick_side.next());
                if fade_mid != 0.0 || fade_side != 0.0 {
                    used[prev_slot] = true;
                    buses[prev_slot][0][frame] += fade_mid;
                    buses[prev_slot][1][frame] += fade_side;
                }
            }
        }
        for ((body, bus), used) in self.bodies.iter_mut().zip(buses.iter_mut()).zip(used) {
            let [bus_mid, bus_side] = bus;
            let (bus_mid, bus_side) = (&mut bus_mid[..frames], &mut bus_side[..frames]);
            // A body nobody is playing still rings out what it was last given.
            let _ = used;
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
        let Some(player) = voice.players.first() else {
            return;
        };
        picture.level = self.level(index);
        // Where the bow now meets the string, which is not always where it was asked to.
        picture.contact = player.bridge_delay / (player.bridge_delay + player.nut_delay).max(1.0);
        picture.excitation = player.speed;
        // The string's slope is the wave going one way less the wave going the other; summed
        // along the string that is its shape, the kink of Helmholtz's motion.
        let bridge = player.bridge_delay;
        let nut = player.nut_delay.max(4.0);
        let position = (bridge / (bridge + nut)).clamp(0.01, 0.9);
        let count = picture.points.len();
        let mut height = 0.0;
        for (at, point) in picture.points.iter_mut().enumerate() {
            let x = at as f32 / (count - 1) as f32;
            let slope = if x <= position {
                let along = x / position;
                let to_bridge = -player
                    .bridge
                    .tap((bridge * 0.5 * (1.0 - along)) as usize + 1);
                let to_bow = player
                    .bridge
                    .tap((bridge * 0.5 * (1.0 + along)) as usize + 1);
                to_bridge - to_bow
            } else {
                let along = (1.0 - x) / (1.0 - position);
                let to_nut = -player.nut.read(nut * 0.5 * (1.0 - along) + 2.0);
                let to_bow = player.nut.read(nut * 0.5 * (1.0 + along));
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
        // round: the wave it sent toward the nut, and the wave that arrived from there to
        // meet it. Together they are the string's speed at the bow, which in Helmholtz's
        // motion is the bow's own for most of the period and a quick flight back for the
        // rest.
        let period = (bridge + nut).min(player.nut.reach() - nut - 2.0).max(4.0);
        let kept = voice.bow.nut.max(0.5);
        let under_the_hair = |back: f32| {
            let sent = -player.nut.read(back.max(2.0)) / kept;
            sent + player.nut.read(nut + back)
        };
        let moving = player.speed.abs().max(0.02);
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
        // Whichever bodies are being played, together: a section is all of them at once.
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

    fn a_note(velocity: f32) -> Note {
        Note {
            key: 69,
            pitch: 69.0,
            velocity,
            pan: 0.0,
            touch: None,
            stolen: false,
            seed: 7,
        }
    }

    #[test]
    fn a_new_note_is_a_stroke_the_other_way_unless_too_little_bow_is_left_for_one() {
        let next = |along: f32, stroke: f32| Arm { along, stroke }.next(0.6);
        let arm = |along: f32, stroke: f32| Arm { along, stroke };
        assert_eq!(next(0.4, 1.0), arm(0.4, -1.0));
        assert_eq!(next(0.2, -1.0), arm(0.2, 1.0));
        assert_eq!(
            next(0.1, 1.0),
            arm(0.1, 1.0),
            "a short stroke from the frog goes on"
        );
        assert_eq!(next(0.55, -1.0), arm(0.55, -1.0), "and one from the tip");
    }

    #[test]
    fn a_bow_drawn_faster_comes_to_its_end_sooner() {
        let turns = |velocity: f32| {
            let mut bowed = Bowed::new();
            bowed.prepare(48_000.0, 1);
            bowed.settings.players = 1;
            bowed.settings.changes = true;
            bowed.settings.speed = 0.6;
            bowed.settings.response = 0.08;
            bowed.start(0, &a_note(velocity), Quality::Standard);
            let (mut mid, mut side) = ([0.0; TICK], [0.0; TICK]);
            let (mut turns, mut stroke) = (0, 1.0);
            for _ in 0..48_000 * 12 / TICK {
                bowed.render(&mut mid, &mut side, true);
                let now = bowed.voices[0].players[0].stroke;
                turns += usize::from(now != stroke);
                stroke = now;
            }
            turns
        };
        let (soft, loud) = (turns(0.2), turns(1.0));
        assert!((1..=2).contains(&soft), "softly: {soft}");
        assert!((3..=5).contains(&loud), "loudly: {loud}");
    }

    #[test]
    fn the_desks_of_a_section_start_at_different_places_on_the_bow() {
        let mut bowed = Bowed::new();
        bowed.prepare(48_000.0, 2);
        bowed.settings.players = PLAYERS;
        bowed.settings.changes = true;
        bowed.settings.speed = 0.6;
        let note = a_note(0.7);
        bowed.start(0, &note, Quality::Standard);
        let mut at: Vec<f32> = bowed.voices[0].players.iter().map(|p| p.along).collect();
        assert!(at.iter().all(|along| (0.0..0.4).contains(along)), "{at:?}");
        at.sort_by(f32::total_cmp);
        // Never so near one another that their turns would be one.
        let apart = at
            .windows(2)
            .map(|pair| pair[1] - pair[0])
            .fold(1.0, f32::min);
        assert!(apart > 0.02, "{at:?}");
        // Alone, a player starts at the frog.
        bowed.settings.players = 1;
        bowed.start(1, &note, Quality::Standard);
        assert_eq!(bowed.voices[1].players[0].along, 0.0);
    }

    #[test]
    fn rosin_lets_go_gently_under_a_light_bow_and_all_at_once_under_a_heavy_one() {
        let release = |force: f32| {
            let hold = GRIP * force;
            let mut stuck = true;
            let before = friction(hold - 1.0e-5, force, &mut stuck, 0.0);
            assert!(stuck);
            let after = friction(hold + 1.0e-5, force, &mut stuck, 0.0);
            assert!(!stuck, "the string should have let go");
            after / before
        };
        // Under a light bow friction falls more gently than the string's own line rises, the
        // two only ever meet once, and a slide begins from nothing.
        assert!((release(0.05) - 1.0).abs() < 0.02, "{}", release(0.05));
        // Under a heavy one they meet three times, and a string that lets go has nowhere to
        // go but the far one: friction drops at once to near its sliding value. That jump is
        // the corner of Helmholtz's motion.
        for force in [0.5, 2.0, 4.0] {
            let kept = release(force);
            assert!((SLIDE / GRIP..0.6).contains(&kept), "force {force}: {kept}");
        }
    }

    #[test]
    fn friction_never_pushes_a_string_past_the_bow_or_against_it() {
        for force in [0.0, 0.3, 2.0] {
            for wanted in [-3.0, -0.4, -0.01, 0.0, 0.01, 0.4, 3.0] {
                for was in [true, false] {
                    let mut stuck = was;
                    let push = friction(wanted, force, &mut stuck, 0.0);
                    assert!(push * wanted >= 0.0, "{push} against {wanted}");
                    assert!(push.abs() <= wanted.abs() + 1.0e-6);
                    assert!(push.abs() <= GRIP * force + 1.0e-6);
                }
            }
        }
    }

    #[test]
    fn a_sliding_string_is_not_caught_until_it_has_slowed_well_below_the_grip() {
        // Friction falls as the slide quickens, so a string already sliding keeps sliding at
        // forces that would have held it had it been stuck: the hysteresis of the bow.
        let force = 2.0;
        let hold = GRIP * force;
        let mut stuck = false;
        let sliding = friction(hold * 0.9, force, &mut stuck, 0.0);
        assert!(!stuck);
        assert!(sliding < hold * 0.9 * 0.8, "{sliding}");
        let mut stuck = true;
        assert_eq!(friction(hold * 0.9, force, &mut stuck, 0.0), hold * 0.9);
        // Slowed far enough, it is caught.
        let mut stuck = false;
        friction(hold * 0.2, force, &mut stuck, 0.0);
        assert!(stuck);
    }

    #[test]
    fn each_register_has_the_body_that_plays_it() {
        assert_eq!(register(76.0), 0);
        assert_eq!(register(55.0), 0);
        assert_eq!(register(50.0), 1);
        assert_eq!(register(40.0), 2);
        assert_eq!(register(30.0), 3);
    }

    #[test]
    fn fortissimo_is_louder_and_brighter_than_pianissimo() {
        let render = |velocity: f32| {
            let mut bowed = Bowed::new();
            bowed.prepare(48_000.0, 1);
            bowed.settings.players = 1;
            bowed.settings.instrument = 1;
            bowed.settings.body = 1.0;
            bowed.settings.position = 0.09;
            bowed.settings.damping = 0.3;
            bowed.settings.pressure = 0.3;
            bowed.settings.speed = 0.6;
            bowed.settings.response = 0.08;
            bowed.settings.vibrato = 0.0;
            bowed.settings.changes = false;
            let mut note = a_note(velocity);
            note.key = 62;
            note.pitch = 62.0;
            bowed.start(0, &note, Quality::Standard);
            let mut out = Vec::with_capacity(48_000);
            for _ in 0..(48_000 / TICK) {
                let (mut mid, mut side) = ([0.0; TICK], [0.0; TICK]);
                bowed.render(&mut mid, &mut side, true);
                out.extend_from_slice(&mid);
            }
            out
        };
        let (pp, ff) = (render(0.25), render(0.92));
        let rms = |slice: &[f32]| {
            (slice
                .iter()
                .map(|s| f64::from(*s) * f64::from(*s))
                .sum::<f64>()
                / slice.len() as f64)
                .sqrt()
        };
        let (pp_sustain, ff_sustain) = (&pp[24_000..], &ff[24_000..]);
        let level_diff_db = 20.0 * (rms(ff_sustain) / rms(pp_sustain).max(1.0e-12)).log10();
        assert!(
            level_diff_db > 7.0,
            "expected ff to be well louder than pp, got {level_diff_db:+.2} dB"
        );
        // High-frequency share via first-difference RMS divided by signal RMS.
        let bright = |slice: &[f32]| {
            let diff = (slice
                .windows(2)
                .map(|w| {
                    let d = f64::from(w[1] - w[0]);
                    d * d
                })
                .sum::<f64>()
                / (slice.len() - 1) as f64)
                .sqrt();
            diff / rms(slice).max(1.0e-12)
        };
        assert!(
            bright(ff_sustain) > bright(pp_sustain) * 1.05,
            "expected ff ({:.4}) to be brighter than pp ({:.4})",
            bright(ff_sustain),
            bright(pp_sustain)
        );
    }

    #[test]
    fn each_desk_in_a_section_has_its_own_body_colour_and_solo_bypasses_it() {
        let mut bowed = Bowed::new();
        bowed.prepare(48_000.0, 2);
        bowed.settings.speed = 0.6;
        bowed.settings.response = 0.08;
        bowed.settings.players = 1;
        bowed.start(0, &a_note(0.7), Quality::Standard);
        assert!(!bowed.voices[0].players[0].has_desk_body);
        assert_eq!(bowed.voices[0].players[0].ramp_scale, 1.0);

        bowed.settings.players = PLAYERS;
        bowed.start(1, &a_note(0.7), Quality::Standard);
        let players = &bowed.voices[1].players;
        assert!(players.iter().all(|p| p.has_desk_body));
        let delays: Vec<f32> = players.iter().map(|p| p.vib_delay).collect();
        let spread = delays.iter().copied().fold(f32::MIN, f32::max)
            - delays.iter().copied().fold(f32::MAX, f32::min);
        assert!(
            spread > 0.02,
            "expected staggered vibrato bloom: {delays:?}"
        );
    }

    #[test]
    fn rapid_detached_passages_speak_promptly_and_tighten_section_timing() {
        let mut bowed = Bowed::new();
        bowed.prepare(48_000.0, 4);
        bowed.settings.players = PLAYERS;
        bowed.settings.instrument = 1;
        bowed.settings.body = 1.0;
        bowed.settings.position = 0.09;
        bowed.settings.damping = 0.3;
        bowed.settings.pressure = 0.3;
        bowed.settings.speed = 0.6;
        bowed.settings.response = 0.08;
        bowed.settings.release = 0.35;
        bowed.settings.vibrato = 0.0;
        bowed.settings.changes = true;

        let step_ticks = (0.10 * 48_000.0 / TICK as f32).round() as usize;
        let hold_ticks = (0.08 * 48_000.0 / TICK as f32).round() as usize;
        let pitches = [62.0_f32, 64.0, 65.0, 67.0, 69.0, 67.0];
        let mut first_wait = 0usize;
        let mut fast_wait = 0usize;
        let mut note_rms = Vec::new();

        for (i, &pitch) in pitches.iter().enumerate() {
            let voice = i % 4;
            let mut note = a_note(0.85);
            note.key = pitch as u8;
            note.pitch = pitch;
            note.seed = 100 + i as u32;
            bowed.start(voice, &note, Quality::Standard);
            let max_wait = bowed.voices[voice]
                .players
                .iter()
                .map(|p| p.wait)
                .max()
                .unwrap_or(0);
            if i == 0 {
                assert_eq!(bowed.voices[voice].agility, 0.0);
                first_wait = max_wait;
            } else if i == pitches.len() - 1 {
                assert!(
                    bowed.voices[voice].agility > 0.85,
                    "expected high agility in 16th-note run, got {}",
                    bowed.voices[voice].agility
                );
                fast_wait = max_wait;
                // Previous ringing voice from the same desk should have a damped release.
                let prev = (i - 1) % 4;
                assert!(
                    bowed.voices[prev].damped_release.is_some_and(|r| r < 0.05),
                    "expected damped previous tail, got {:?}",
                    bowed.voices[prev].damped_release
                );
            }
            let mut samples = Vec::with_capacity(step_ticks * TICK);
            for t in 0..step_ticks {
                if t == hold_ticks {
                    bowed.stop(voice);
                }
                let (mut mid, mut side) = ([0.0; TICK], [0.0; TICK]);
                bowed.render(&mut mid, &mut side, true);
                samples.extend_from_slice(&mid);
            }
            let rms = (samples
                .iter()
                .map(|s| f64::from(*s) * f64::from(*s))
                .sum::<f64>()
                / samples.len() as f64)
                .sqrt();
            note_rms.push(20.0 * rms.max(1.0e-12).log10());
        }

        let fast_avg = note_rms[2..].iter().sum::<f64>() / (note_rms.len() - 2) as f64;
        assert!(
            fast_avg > note_rms[0] + 2.5,
            "expected rapid passage notes ({fast_avg:+.2} dB) to speak much fuller than stationary 100 ms entry ({:+.2} dB): {note_rms:.2?}",
            note_rms[0]
        );
        // Rapid passages tighten section entry spread below ~14 ms (at 2x oversampling = 96 kHz).
        let fast_wait_ms = fast_wait as f32 / (48_000.0 * 2.0) * 1000.0;
        assert!(
            fast_wait_ms < 14.0 && fast_wait <= first_wait,
            "expected tightened section wait in fast run: first={first_wait}, fast={fast_wait} ({fast_wait_ms:.1} ms)"
        );
    }

    #[test]
    fn rapid_slurs_settle_on_each_target_pitch_quickly() {
        let mut bowed = Bowed::new();
        bowed.prepare(48_000.0, 1);
        bowed.settings.players = 1;
        bowed.settings.instrument = 1;
        bowed.settings.body = 1.0;
        bowed.settings.position = 0.09;
        bowed.settings.damping = 0.3;
        bowed.settings.pressure = 0.3;
        bowed.settings.speed = 0.6;
        bowed.settings.response = 0.08;
        bowed.settings.vibrato = 0.0;

        let mut note = a_note(0.8);
        note.key = 69;
        note.pitch = 69.0;
        bowed.start(0, &note, Quality::Standard);
        let (mut mid, mut side) = ([0.0; TICK], [0.0; TICK]);
        for _ in 0..(48_000 / 4 / TICK) {
            bowed.render(&mut mid, &mut side, true);
        }
        // Slur up a fifth (7 semitones) and check that pitch arrives within 30 ms.
        note.key = 76;
        note.pitch = 76.0;
        assert!(bowed.glide(0, &note));
        let settle_ticks = (0.030 * 48_000.0 / TICK as f32).round() as usize;
        for _ in 0..settle_ticks {
            bowed.render(&mut mid, &mut side, true);
        }
        let error_cents = (bowed.voices[0].pitch - 76.0).abs() * 100.0;
        assert!(
            error_cents < 12.0,
            "expected slurred pitch within 12 cents after 30 ms, got {error_cents:.1} cents (pitch={:.3})",
            bowed.voices[0].pitch
        );
    }

    #[test]
    fn short_bow_response_gives_crisp_articulation_from_the_first_note() {
        let mut bowed = Bowed::new();
        bowed.prepare(48_000.0, 1);
        bowed.settings.players = 1;
        bowed.settings.speed = 0.6;
        bowed.settings.response = 0.012;
        bowed.start(0, &a_note(0.85), Quality::Standard);
        assert!(
            bowed.voices[0].agility > 0.7,
            "expected high first-note agility with 12 ms bow_response, got {}",
            bowed.voices[0].agility
        );
    }
}
