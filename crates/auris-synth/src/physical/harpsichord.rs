//! The harpsichord: a jack for every string, and a quill in every jack.
//!
//! A key does not strike anything. It lifts a slip of wood, the *jack*, whose tongue carries a
//! plectrum of crow quill or Delrin. The plectrum comes up under a thin brass wire and bends,
//! the wire goes up with it, and then the quill is past and the wire is let go. Nothing a player
//! does to the key changes how far the wire was lifted by much: that is the quill's stiffness.
//! A faster key only bends it faster, so a hard note is a little louder, a little brighter and a
//! good deal crisper, and the range from the softest to the loudest is a few decibels.
//!
//! The bridge feels the wire being lifted before it hears anything ring, and that is how a note
//! begins here: a push that grows as the quill bends and stands, as the quill slips, at exactly
//! what the partials of the released string add up to. The one hands over to the other, so
//! nothing steps, and the edge that is heard is the wave's own.
//!
//! An instrument has several *choirs* of strings and a row of jacks for each. Two sound the
//! written pitch, the *eight-foot* ones, plucked at different places and so of different
//! colours, and never in quite the same tune; one sounds the octave, the *four-foot*. A key
//! that lifts several jacks meets their strings one after the other, a few thousandths of a
//! second apart, less the faster it goes. The *lute* or buff stop slides a pad of felt against
//! one choir beside the nut, where only the upper partials move enough to mind it.
//!
//! Let the key go and the jack drops. The tongue swings back, the quill ticks past the wire,
//! the jack lands, and the cloth in its side stops the string. There is no pedal: a harpsichord's
//! notes are held by the fingers that play them, and controller 64 does nothing here.
//!
//! None of the numbers were fitted to recordings. They are chosen to be plausible for a
//! two-manual instrument strung in brass, and held by tests to what such an instrument does.
//! What a voice is — its choirs, its quill, where it is plucked — is settled as its note starts;
//! decay, damping, release and the soundboard are followed as they move.

use std::borrow::Cow;
use std::f32::consts::{PI, TAU};

use auris_core::motion::{MOTION_BODY, MOTION_PARTIALS, MOTION_POINTS, MOTION_SCOPE, MotionVoice};
use auris_core::param::ParamValueCurve;
use auris_core::{ParamDescriptor, ParamUnit};

use super::bars::Impact;
use super::body::{self, Radiator, seeded};
use super::rotors::{Rotor, Rotors, decay_rate, pole};
use super::strings::{Losses, material, partial_ratio, pluck_share, release_rolloff};
use super::{
    BLOW_WINDOW, Declick, Engine, Mute, Note, Performance, Quality, TICK, hertz, touch_position,
};
use crate::ParamBank;

const P_REGISTRATION: u32 = 0;
const P_QUILL: u32 = 1;
const P_POSITION: u32 = 2;
const P_DECAY: u32 = 3;
const P_DAMPING: u32 = 4;
const P_DETUNE: u32 = 5;
const P_BODY: u32 = 6;
const P_RELEASE: u32 = 7;
const P_JACK_NOISE: u32 = 8;

const REGISTRATIONS: &[Cow<'static, str>] = &[
    Cow::Borrowed("Double 8' + 8'"),
    Cow::Borrowed("Full 8' + 8' + 4'"),
    Cow::Borrowed("Single 8'"),
    Cow::Borrowed("Lute Stop"),
];

/// Default damping, at which the decay control means what it says.
const DAMPING: f32 = 0.22;
/// Middle C, where the decay and position controls mean what they say.
const REFERENCE_HZ: f32 = 261.63;

/// Most choirs a key plays.
const CHOIRS: usize = 3;
/// Most partials of an eight-foot string and of a four-foot one, and how many of each also move
/// along the board, at each [`Quality`].
const EIGHT_FOOT: [usize; 3] = [36, 104, 160];
const FOUR_FOOT: [usize; 3] = [20, 56, 96];
const PAIRED: [usize; 3] = [12, 28, 40];
/// Phasors a voice has room for: every choir at the finest quality.
const ROTORS: usize = 2 * EIGHT_FOOT[2] + FOUR_FOOT[2] + CHOIRS * PAIRED[2];
/// The highest partial sounded, as a share of the sample rate and in hertz. The bend is counted:
/// a partial bent past this is stopped, not folded back.
const BAND: f32 = 0.42;
const TOP_HZ: f32 = 18_000.0;

/// How much of the plane along the board reaches the bridge, and how much faster than the decay
/// control the plane across it dies and slower the plane along it: the two stages of a note.
const ALONG: f32 = 0.32;
const PLANES: (f32, f32) = (1.5, 0.6);
/// How far apart in tune the two planes of one string are.
const SPLIT: f32 = 2.5e-4;
/// The angle a quill lifts the string at, away from straight up from the board, in radians.
const ANGLE: f32 = 0.42;
/// How much of the pluck is already moving as the quill slips.
const EDGE: f32 = 0.08;
/// The power of a note's frequency by which it dies sooner.
const TRACKING: f32 = 0.45;
/// Thin brass: factors on the internal friction and the bending loss of [`material`], and what
/// the air takes besides, in nepers a second at a kilohertz, rising as the square of frequency.
const FRICTION: f32 = 1.8;
const BENDING: f32 = 0.8;
const VISCOUS: f32 = 0.12;
/// How strongly the board's own resonances drain a string that falls on them.
const BRIDGE: f32 = 0.004;
/// The power of a note's frequency by which it is plucked further along its string. The jacks
/// stand in a straight row and the strings shorten under them.
const PLACE_TRACKING: f32 = 0.22;

/// The corner of the release for the softest quill, in hertz, and how many times higher the
/// stiffest one's is.
const CORNER: (f32, f32) = (1_500.0, 7.0);
/// Width of the tip in the string's hands, as a share of a middle C string: of a stiff quill
/// voiced to a point, and what a soft broad one adds.
const TIP: (f32, f32) = (0.003, 0.006);
/// The power of velocity that loudness follows. A piano's is nearer two.
const TOUCH: f32 = 0.6;
/// How long the quill takes to bend and slip, in seconds, at the gentlest and at the hardest.
const BEND: (f32, f32) = (0.002_2, 0.000_8);
/// How long after one eight-foot choir the other speaks, likewise, and how much that wanders.
const STAGGER: (f32, f32) = (0.004_2, 0.001_6);
const STAGGER_JITTER: f32 = 0.06;
/// The snap of the quill off the wire: its level, its band in hertz and what a stiffer quill
/// adds to the top of it, and how long it lasts.
const SNAP: f32 = 0.55;
const SNAP_BAND: (f32, f32, f32) = (2_000.0, 5_000.0, 5_000.0);
const SNAP_SECONDS: f32 = 0.002;

/// Where the middle of the lute stop's pad lies and how much of the string it covers, as shares
/// of the string from the nut, and how fast it stops a partial with all of its motion there, as
/// the time to lose sixty decibels.
const PAD_AT: f32 = 0.03;
const PAD_WIDTH: f32 = 0.03;
const PAD: f32 = 0.075;

/// How fast a string dies under the quill that comes back to it, as the time to lose sixty
/// decibels.
const RESTRIKE: f32 = 0.07;
/// The jack falling: the level of the quill's tick past the wire, its band and its length; and
/// the jack's landing, how long after, how hard, and how long it takes.
const TICK_LEVEL: f32 = 0.55;
const TICK_BAND: (f32, f32) = (900.0, 3_400.0);
const TICK_SECONDS: f32 = 0.003;
const LANDING_AFTER: f32 = 0.007;
const LANDING_LEVEL: f32 = 0.22;
const LANDING_SECONDS: f32 = 0.003_5;

/// How far a maker goes in voicing out a note the soundboard favours or refuses.
const EVENING: f32 = 0.6;
/// Below this a voice's phasors are taken to have stopped.
const FLOOR: f32 = 3.0e-6;
/// Scale of the picture a frontend draws.
const DISPLAY: f32 = 0.05;

/// A row of jacks and the choir it plays.
#[derive(Debug)]
struct Row {
    /// The string's own pitch over the key's.
    octave: f32,
    /// Where it plucks, over the position control.
    place: f32,
    /// How hard it plucks against the others.
    strength: f32,
    /// How many staggers after the first row it speaks.
    after: f32,
    /// Where in the detune control's spread it is tuned.
    detune: f32,
    /// What multiplies the decay control.
    sustain: f32,
    /// Inharmonicity of its wire at middle C.
    stiffness: f32,
}

/// The front eight-foot: plucked nearest the nut, and nasal for it.
const FRONT: Row = Row {
    octave: 1.0,
    place: 0.85,
    strength: 1.0,
    after: 0.0,
    detune: -0.5,
    sustain: 1.0,
    stiffness: 1.4e-5,
};

/// The back eight-foot: plucked further in, and rounder.
const BACK: Row = Row {
    place: 1.45,
    strength: 0.92,
    after: 1.0,
    detune: 0.5,
    ..FRONT
};

/// The four-foot: strings half as long, of thinner wire, on a bridge of their own. It is tuned a
/// little further off than the octave of either eight-foot, or its fundamental would stand still
/// against their second partial, and on some keys against it.
const FOUR: Row = Row {
    octave: 2.0,
    place: 0.7,
    strength: 2.0,
    after: 1.6,
    detune: 1.0,
    sustain: 0.7,
    stiffness: 1.0e-5,
};

/// One eight-foot on its own, which there is nothing to be out of tune with.
const LONE: Row = Row {
    place: 1.0,
    detune: 0.0,
    ..FRONT
};

/// Which rows of jacks the player has drawn.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum Registration {
    #[default]
    Double,
    Full,
    Single,
    Lute,
}

impl Registration {
    fn from_value(value: f32) -> Self {
        match value.round() as i32 {
            i32::MIN..=0 => Self::Double,
            1 => Self::Full,
            2 => Self::Single,
            _ => Self::Lute,
        }
    }

    const fn rows(self) -> &'static [Row] {
        match self {
            Self::Double => &[FRONT, BACK],
            Self::Full => &[FRONT, BACK, FOUR],
            Self::Single | Self::Lute => &[LONE],
        }
    }

    /// Brings each registration to the crate's loudness reference. Measured.
    const fn gain(self) -> f32 {
        match self {
            Self::Double => 1.0,
            Self::Full => 0.753,
            Self::Single => 1.324,
            Self::Lute => 2.166,
        }
    }
}

pub(super) fn descriptors() -> Vec<ParamDescriptor> {
    vec![
        ParamDescriptor::new(
            P_REGISTRATION,
            "registration",
            "Registration",
            0.0,
            3.0,
            0.0,
        )
        .with_choices(REGISTRATIONS)
        .with_description(
            "Which strings a key plucks: two at the written pitch, those and one an octave \
                 up, one alone, or one with a felt pad laid against it.",
        ),
        ParamDescriptor::percent(P_QUILL, "quill", "Quill Stiffness", 0.55),
        ParamDescriptor::new(P_POSITION, "position", "Pluck Position", 0.04, 0.35, 0.10)
            .with_unit(ParamUnit::Percent),
        ParamDescriptor::new(P_DECAY, "decay", "Decay", 0.4, 16.0, 5.5)
            .with_unit(ParamUnit::Seconds)
            .with_curve(ParamValueCurve::Logarithmic),
        ParamDescriptor::percent(P_DAMPING, "damping", "Damping", DAMPING),
        ParamDescriptor::new(P_DETUNE, "coupler_detune", "Choir Detune", 0.0, 12.0, 3.2)
            .with_description("Cents between the two eight-foot choirs, which beat by it."),
        ParamDescriptor::percent(P_BODY, "body", "Soundboard", 0.80),
        ParamDescriptor::new(P_RELEASE, "release", "Release", 0.02, 1.2, 0.09)
            .with_unit(ParamUnit::Seconds)
            .with_curve(ParamValueCurve::Logarithmic),
        ParamDescriptor::percent(P_JACK_NOISE, "jack_noise", "Jack Noise", 0.25),
    ]
}

#[derive(Clone, Copy, Debug, Default)]
struct Settings {
    registration: Registration,
    quill: f32,
    position: f32,
    decay: f32,
    damping: f32,
    detune: f32,
    body: f32,
    release: f32,
    jack_noise: f32,
}

/// What lies between the gentlest key and the hardest, geometrically.
fn between(ends: (f32, f32), velocity: f32) -> f32 {
    ends.0 * (ends.1 / ends.0).powf(velocity.clamp(0.0, 1.0).sqrt())
}

/// How much of partial `order` moves under the lute stop's pad, over all of its width: no partial
/// has a node everywhere there.
fn padded(order: f32) -> f32 {
    let across = PI * order * PAD_WIDTH;
    0.5 - 0.5 * (TAU * order * PAD_AT).cos() * across.sin() / across
}

/// One partial of one choir in one plane.
#[derive(Clone, Copy, Debug, Default)]
struct Mode {
    choir: usize,
    /// Number of the partial on its own string, and of the key's harmonic it lies on.
    order: f32,
    harmonic: usize,
    along: bool,
    hz: f32,
    nepers: f32,
    /// What the board drains of it with the soundboard control all the way up.
    drained: f32,
    /// Where the quill leaves it: velocity and displacement.
    left: (f32, f32),
}

/// One string of the key as its quill works on it.
#[derive(Clone, Copy, Debug, Default)]
struct Choir {
    /// Samples until the quill slips; it has slipped at zero.
    until: u32,
    /// Samples the quill bends for before that.
    bending: u32,
    /// The push on the bridge as it slips, which is what the released partials add up to.
    height: f32,
    /// Size of the motion the pluck will leave, for the voice's level.
    swing: f32,
    /// Seconds from the key to the quill meeting the wire and to its slipping, for the picture.
    span: (f32, f32),
}

impl Choir {
    /// The push on the bridge of a quill still bending, `ahead` samples from now.
    #[inline]
    fn push(&self, ahead: u32) -> f32 {
        let left = self.until.saturating_sub(ahead);
        if left == 0 || left >= self.bending {
            return 0.0;
        }
        let bent = 1.0 - left as f32 / self.bending as f32;
        self.height * (0.5 - 0.5 * (PI * bent).cos())
    }
}

/// A single smooth push on the case, after a wait: a jack landing on its rail.
#[derive(Clone, Copy, Debug, Default)]
struct Landing {
    level: f32,
    wait: u32,
    phase: f32,
    step: f32,
}

impl Landing {
    fn drop(level: f32, rate: f32) -> Self {
        Self {
            level,
            wait: (LANDING_AFTER * rate) as u32,
            phase: 0.0,
            step: 1.0 / (LANDING_SECONDS * rate).max(2.0),
        }
    }

    fn is_active(&self) -> bool {
        self.level != 0.0
    }

    #[inline]
    fn next(&mut self) -> f32 {
        if self.level == 0.0 {
            return 0.0;
        }
        if self.wait > 0 {
            self.wait -= 1;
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

#[derive(Clone, Debug, Default)]
struct Voice {
    rotors: Rotors,
    /// Every partial of every choir, from the lowest up, so that what dies first is last.
    modes: Vec<Mode>,
    registration: Registration,
    choirs: [Choir; CHOIRS],
    pitch: f32,
    fundamental: f32,
    velocity: f32,
    strength: f32,
    quill: f32,
    contact: f32,
    sounding: bool,
    held: bool,
    pan: f32,
    pan_now: f32,
    declick: Declick,
    mute: Mute,
    last: f32,
    moving: f32,
    plucked: f32,
    /// Extra loss since the string was plucked again as another voice.
    restruck: f32,
    seed: u32,
    snap: Impact,
    tick: Impact,
    landing: Landing,
}

impl Voice {
    /// Tunes every partial `cents` from its own frequency, stopping those that leaves above
    /// `limit`.
    fn retune(&mut self, cents: f32, limit: f32, rate: f32) {
        let factor = (cents / 1200.0).exp2();
        for (index, mode) in self.modes.iter().enumerate() {
            let hz = mode.hz * factor;
            let (cosine, sine) = if hz < limit {
                pole(hz, mode.nepers, rate)
            } else {
                (0.0, 0.0)
            };
            self.rotors.turn(index, cosine, sine);
        }
    }

    fn is_plucking(&self) -> bool {
        self.choirs.iter().any(|choir| choir.until > 0)
    }

    /// The quill of `choir` slips: its string is let go from where it was lifted to.
    fn let_go(&mut self, choir: usize, rate: f32) {
        for (index, mode) in self.modes.iter().enumerate() {
            if mode.choir == choir {
                self.rotors.place(index, mode.left.0, mode.left.1);
            }
        }
        let strength = self
            .registration
            .rows()
            .get(choir)
            .map_or(0.0, |row| row.strength);
        self.snap.trigger(
            self.seed.wrapping_add((choir as u32).wrapping_mul(0x51C4)),
            SNAP * self.strength * strength * (0.35 + self.quill) * (0.5 + 0.5 * self.velocity),
            SNAP_BAND.0,
            SNAP_BAND.1 + SNAP_BAND.2 * self.quill,
            SNAP_SECONDS,
            rate,
        );
    }

    /// Adds the strings to `out`, and with them whatever the quills are doing: bending, or
    /// snapping off the wire. A quill slips on its own sample, wherever that falls in the block.
    fn sound(&mut self, out: &mut [f32], rate: f32) {
        let mut done = 0;
        while done < out.len() {
            let stretch = self
                .choirs
                .iter()
                .filter(|choir| choir.until > 0)
                .map(|choir| choir.until as usize)
                .fold(out.len() - done, usize::min);
            let part = &mut out[done..done + stretch];
            self.rotors.ring(part);
            for choir in self.choirs.iter().filter(|choir| choir.until > 0) {
                for (ahead, sample) in part.iter_mut().enumerate() {
                    *sample += choir.push(ahead as u32);
                }
            }
            for sample in part.iter_mut() {
                *sample += self.snap.next();
            }
            for index in 0..CHOIRS {
                if self.choirs[index].until > 0 {
                    self.choirs[index].until -= stretch as u32;
                    if self.choirs[index].until == 0 {
                        self.let_go(index, rate);
                    }
                }
            }
            done += stretch;
        }
    }

    /// Everything to rest at once.
    fn rest(&mut self) {
        self.rotors.rest();
        self.choirs = [Choir::default(); CHOIRS];
        self.snap.reset();
        self.tick.reset();
        self.landing = Landing::default();
        self.sounding = false;
        self.held = false;
        self.moving = 0.0;
    }
}

/// The harpsichord.
pub(super) struct Harpsichord {
    rate: f32,
    settings: Settings,
    performance: Performance,
    voices: Vec<Voice>,
    board: Radiator,
    pan_step: f32,
}

impl Harpsichord {
    pub(super) fn new() -> Self {
        Self {
            rate: 48_000.0,
            settings: Settings::default(),
            performance: Performance::default(),
            voices: Vec::new(),
            board: Radiator::default(),
            pan_step: 1.0,
        }
    }

    /// The highest frequency a partial may have.
    fn limit(&self) -> f32 {
        (self.rate * BAND).min(TOP_HZ)
    }

    /// Works out how fast every partial of voice `index` dies from the controls as they stand,
    /// and takes it up at once.
    fn refresh(&mut self, index: usize) {
        let settings = self.settings;
        let (cents, limit, rate) = (self.performance.bend * 100.0, self.limit(), self.rate);
        let Some(voice) = self.voices.get_mut(index) else {
            return;
        };
        let (friction, bending) = material(settings.damping);
        let felt = 4.0_f32.powf(settings.damping - DAMPING);
        let register = voice.fundamental / REFERENCE_HZ;
        let mut losses = [(Losses::tuned(1.0, 1.0, 0.0, 0.0, 0.0), 0.0); CHOIRS];
        for (slot, row) in losses.iter_mut().zip(voice.registration.rows()) {
            let hz = voice.fundamental * row.octave;
            let stiffness = stiffness(row, hz);
            let target = decay_rate(settings.decay * row.sustain)
                * felt
                * (hz / REFERENCE_HZ).powf(TRACKING);
            *slot = (
                Losses::tuned(
                    target,
                    hz,
                    stiffness,
                    friction * FRICTION,
                    bending * BENDING,
                ),
                stiffness,
            );
        }
        let pad = if voice.registration == Registration::Lute {
            decay_rate(PAD) * register.sqrt()
        } else {
            0.0
        };
        let damper = if voice.held {
            0.0
        } else {
            decay_rate(settings.release)
        };
        for mode in &mut voice.modes {
            let (losses, stiffness) = losses[mode.choir];
            let string = losses.rate(mode.hz, stiffness * mode.order * mode.order)
                + VISCOUS * (mode.hz * 1.0e-3).powi(2);
            // Cloth laid on a string takes the top first.
            let touched = voice.restruck
                + damper * (1.0 + (mode.order - 1.0) / 6.0)
                + pad * padded(mode.order);
            mode.nepers = touched
                + if mode.along {
                    string * PLANES.1
                } else {
                    string * PLANES.0 + settings.body * mode.drained
                };
        }
        voice.retune(cents, limit, rate);
    }

    /// The quill comes to rest on every other voice sounding the strings at `pitch`, which are
    /// about to be plucked again. Their poles draw in; the motion carries on from where it is.
    fn rest_on(&mut self, index: usize, pitch: f32) {
        for other in 0..self.voices.len() {
            let voice = &mut self.voices[other];
            if other == index
                || !voice.sounding
                || voice.restruck > 0.0
                || (voice.pitch - pitch).abs() >= 0.5
            {
                continue;
            }
            voice.restruck = decay_rate(RESTRIKE);
            self.refresh(other);
        }
    }
}

/// Inharmonicity of the wire of `row` sounding `hz`. Strings shorten nearly as fast as their
/// pitch rises and thin much less, so the short ones are the stiffer.
fn stiffness(row: &Row, hz: f32) -> f32 {
    (row.stiffness * (hz / REFERENCE_HZ).powf(1.4)).clamp(1.0e-6, 2.0e-3)
}

impl Engine for Harpsichord {
    fn prepare(&mut self, rate: f32, voices: usize) {
        self.rate = rate;
        self.voices = (0..voices)
            .map(|_| {
                let mut voice = Voice::default();
                voice.rotors.prepare(ROTORS);
                voice.modes = Vec::with_capacity(ROTORS);
                voice
            })
            .collect();
        self.board.prepare(&body::HARPSICHORD, 1.0, rate);
        self.pan_step = 1.0 - (-1.0 / (0.010 * rate)).exp();
        self.reset();
    }

    fn reset(&mut self) {
        for voice in &mut self.voices {
            voice.rest();
            voice.rotors.clear();
            voice.modes.clear();
            voice.declick = Declick::default();
            voice.mute.open();
            voice.last = 0.0;
            voice.restruck = 0.0;
        }
        self.board.reset();
    }

    fn configure(&mut self, params: &ParamBank) {
        self.settings = Settings {
            registration: Registration::from_value(params.at(P_REGISTRATION)),
            quill: params.at(P_QUILL),
            position: params.at(P_POSITION),
            decay: params.at(P_DECAY),
            damping: params.at(P_DAMPING),
            detune: params.at(P_DETUNE),
            body: params.at(P_BODY),
            release: params.at(P_RELEASE),
            jack_noise: params.at(P_JACK_NOISE),
        };
        for index in 0..self.voices.len() {
            if self.voices[index].sounding {
                self.refresh(index);
            }
        }
    }

    fn start(&mut self, index: usize, note: &Note, quality: Quality) {
        let (rate, settings, limit) = (self.rate, self.settings, self.limit());
        self.rest_on(index, note.pitch);
        // A tuning may ask for anything; a string has its limits.
        let fundamental = hertz(note.pitch).clamp(4.0, 1.0e5);
        let register = fundamental / REFERENCE_HZ;
        let velocity = note.velocity;
        let registration = settings.registration;
        let rows = registration.rows();
        // Quills are cut to the same shape, but no two of them.
        let quill = self.performance.hardness(settings.quill);
        let corner = CORNER.0
            * CORNER.1.powf(quill)
            * (0.7 + 0.5 * velocity)
            * (1.0 + 0.1 * (seeded(note.seed, 7) - 0.5));
        let tip = (TIP.0 + TIP.1 * (1.0 - quill)) / REFERENCE_HZ;
        let place = match note.touch {
            Some(at) => touch_position(at),
            None => settings.position * register.powf(PLACE_TRACKING),
        };
        let evened = self
            .board
            .favour(fundamental)
            .powf(-EVENING * settings.body)
            .clamp(0.6, 1.5);
        let strength = velocity.powf(TOUCH) * evened;
        let (sine, cosine) = (ANGLE * (0.8 + 0.4 * seeded(note.seed, 40))).sin_cos();
        let stagger = between(STAGGER, velocity)
            * (1.0 + 2.0 * STAGGER_JITTER * (seeded(note.seed, 11) - 0.5));
        // A soft quill bends further before it slips.
        let bending = between(BEND, velocity) * (1.25 - 0.45 * quill);
        let bend = (self.performance.bend / 12.0).exp2();
        let level = quality as usize;
        let gain = registration.gain();
        let width = self.performance.width;
        let Some(voice) = self.voices.get_mut(index) else {
            return;
        };
        voice.declick = if note.stolen {
            Declick::from(voice.last, rate)
        } else {
            Declick::default()
        };
        voice.rest();
        voice.rotors.clear();
        voice.modes.clear();
        voice.mute.open();
        voice.registration = registration;
        voice.pitch = note.pitch;
        voice.fundamental = fundamental;
        voice.velocity = velocity;
        voice.strength = strength * gain;
        voice.quill = quill;
        voice.contact = place.clamp(0.02, 0.46);
        voice.restruck = 0.0;
        voice.seed = note.seed;
        voice.sounding = true;
        voice.held = true;
        voice.pan = note.pan;
        voice.pan_now = note.pan * width;
        for (choir, row) in voice.choirs.iter_mut().zip(rows) {
            let from = stagger * row.after;
            let bending_samples = ((bending * rate) as u32).max(2);
            *choir = Choir {
                until: (from * rate) as u32 + bending_samples,
                bending: bending_samples,
                height: 0.0,
                swing: 0.0,
                span: (from, from + bending),
            };
        }
        // Laid out by the harmonic of the key each partial lies on, which is nearly by
        // frequency: the pool stops advancing its end as the top of the note dies.
        for harmonic in 1..=EIGHT_FOOT[level].max(2 * FOUR_FOOT[level]) {
            for (index, row) in rows.iter().enumerate() {
                let octave = row.octave as usize;
                let most = if octave == 1 { EIGHT_FOOT } else { FOUR_FOOT }[level];
                let number = harmonic / octave;
                if harmonic % octave != 0 || number > most {
                    continue;
                }
                let order = number as f32;
                let open =
                    fundamental * row.octave * (row.detune * settings.detune / 1200.0).exp2();
                let hz = open * partial_ratio(order, stiffness(row, fundamental * row.octave));
                if hz >= limit {
                    continue;
                }
                let across = PI * hz * tip;
                let let_go = if hz * bend < limit {
                    strength
                        * row.strength
                        * release_rolloff(hz, corner)
                        * (across.sin() / across.max(1.0e-6))
                } else {
                    0.0
                };
                let contact = (place * row.place).clamp(0.02, 0.46);
                let aside = let_go * pluck_share(order, contact);
                let thrown =
                    let_go * EDGE * (PI * order * contact).sin() * release_rolloff(hz, corner);
                let planes = [(cosine, 1.0, 1.0), (sine, ALONG, 1.0 + SPLIT)];
                let paired = if number <= PAIRED[level] { 2 } else { 1 };
                for (plane, (share, heard, split)) in planes.into_iter().take(paired).enumerate() {
                    let along = plane == 1;
                    let left = (thrown * share, aside * share);
                    voice.rotors.set(
                        voice.modes.len(),
                        Rotor {
                            listen_im: gain * heard,
                            ..Rotor::default()
                        },
                    );
                    voice.modes.push(Mode {
                        choir: index,
                        order,
                        harmonic,
                        along,
                        hz: hz * split,
                        nepers: 0.0,
                        drained: BRIDGE * open * body::HARPSICHORD.conductance(hz, 1.0),
                        left,
                    });
                    voice.choirs[index].height += gain * heard * left.1;
                    voice.choirs[index].swing += left.0.abs() + left.1.abs();
                }
            }
        }
        voice.rotors.set_len(voice.modes.len());
        voice.plucked = voice
            .choirs
            .iter()
            .map(|choir| choir.swing)
            .sum::<f32>()
            .max(1.0e-9);
        voice.moving = voice.plucked;
        self.refresh(index);
    }

    fn stop(&mut self, index: usize) {
        let (rate, noise) = (self.rate, self.settings.jack_noise);
        let Some(voice) = self.voices.get_mut(index).filter(|voice| voice.held) else {
            return;
        };
        voice.held = false;
        if noise > 0.0 {
            // More jacks are more noise, though not in proportion.
            let level = noise
                * voice.registration.gain()
                * (voice.registration.rows().len() as f32).sqrt()
                * (0.6 + 0.4 * voice.velocity);
            voice.tick.trigger(
                voice.seed ^ 0x3C6E_F372,
                level * TICK_LEVEL * (0.6 + 0.8 * voice.quill),
                TICK_BAND.0,
                TICK_BAND.1,
                TICK_SECONDS,
                rate,
            );
            voice.landing = Landing::drop(level * LANDING_LEVEL, rate);
        }
        self.refresh(index);
    }

    fn silence(&mut self, index: usize) {
        let rate = self.rate;
        if let Some(voice) = self.voices.get_mut(index) {
            voice.held = false;
            voice.mute.close(rate);
        }
    }

    fn perform(&mut self, performance: &Performance) {
        let bent = performance.bend != self.performance.bend;
        self.performance = *performance;
        if bent {
            let (cents, limit, rate) = (performance.bend * 100.0, self.limit(), self.rate);
            for voice in self.voices.iter_mut().filter(|voice| voice.sounding) {
                voice.retune(cents, limit, rate);
            }
        }
    }

    fn render(&mut self, mid: &mut [f32], side: &mut [f32], tick: bool) {
        let frames = mid.len().min(side.len()).min(TICK);
        let (rate, width) = (self.rate, self.performance.width);
        if tick {
            self.board.tick();
            for voice in self.voices.iter_mut().filter(|voice| voice.sounding) {
                let waiting: f32 = voice
                    .choirs
                    .iter()
                    .filter(|choir| choir.until > 0)
                    .map(|choir| choir.swing)
                    .sum();
                voice.moving = voice.rotors.settle(FLOOR) + waiting;
                let quiet = voice.moving == 0.0
                    && !voice.is_plucking()
                    && !voice.snap.is_active()
                    && !voice.tick.is_active()
                    && !voice.landing.is_active();
                if quiet || voice.mute.is_closed() {
                    voice.rest();
                }
            }
        }
        let (mut bus_mid, mut bus_side) = ([0.0_f32; TICK], [0.0_f32; TICK]);
        let (bus_mid, bus_side) = (&mut bus_mid[..frames], &mut bus_side[..frames]);
        let mut strings = [0.0_f32; TICK];
        for voice in self.voices.iter_mut().filter(|voice| voice.sounding) {
            let strings = &mut strings[..frames];
            strings.fill(0.0);
            voice.sound(strings, rate);
            let target = voice.pan * width;
            for ((sample, to_mid), to_side) in strings
                .iter()
                .zip(bus_mid.iter_mut())
                .zip(bus_side.iter_mut())
            {
                let jack = voice.tick.next() + voice.landing.next();
                let heard = (sample + jack) * voice.mute.next() + voice.declick.next();
                voice.pan_now += (target - voice.pan_now) * self.pan_step;
                voice.last = heard;
                *to_mid += heard;
                *to_side += heard * voice.pan_now;
            }
        }
        self.board
            .process(bus_mid, bus_side, self.settings.body, width);
        for (out, bus) in [(mid, bus_mid), (side, bus_side)] {
            for (sample, bus) in out.iter_mut().zip(bus.iter()) {
                *sample += bus;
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
        picture.excitation = if voice.is_plucking() { 1.0 } else { 0.0 };
        // The key's strings drawn as one: what each adds to every harmonic of the note.
        let mut swing = [0.0_f32; MOTION_PARTIALS];
        let mut size = [0.0_f32; MOTION_PARTIALS];
        for (index, mode) in voice.modes.iter().enumerate() {
            if mode.harmonic > MOTION_PARTIALS {
                break;
            }
            if !mode.along {
                let (re, im) = voice.rotors.at(index);
                swing[mode.harmonic - 1] += im;
                size[mode.harmonic - 1] += re.hypot(im);
            }
        }
        // Displacement is the bridge force's share of each partial over its number again.
        let last = (MOTION_POINTS - 1) as f32;
        for (at, point) in picture.points.iter_mut().enumerate() {
            let x = at as f32 / last;
            *point = swing
                .iter()
                .enumerate()
                .map(|(n, swing)| {
                    let order = (n + 1) as f32;
                    swing / order * (PI * order * x).sin()
                })
                .sum::<f32>()
                * DISPLAY;
        }
        picture.points[0] = 0.0;
        picture.points[MOTION_POINTS - 1] = 0.0;
        for (to, size) in picture.partials.iter_mut().zip(size) {
            *to = size * DISPLAY;
        }
        let modes = picture.modes.len();
        picture.modes.copy_from_slice(&picture.partials[..modes]);
        // Each quill's push as it bends, and the drop as it slips.
        for (at, sample) in picture.scope.iter_mut().enumerate() {
            let seconds = (at as f32 + 0.5) / MOTION_SCOPE as f32 * BLOW_WINDOW;
            *sample = voice
                .choirs
                .iter()
                .filter(|choir| (choir.span.0..choir.span.1).contains(&seconds))
                .map(|choir| {
                    let bent = (seconds - choir.span.0) / (choir.span.1 - choir.span.0);
                    voice.velocity * (0.5 - 0.5 * (PI * bent).cos())
                })
                .fold(0.0, f32::max);
        }
    }

    fn observe_body(&self, body: &mut [f32; MOTION_BODY]) {
        self.board.observe(body);
        for mode in body.iter_mut() {
            *mode *= self.settings.body * super::BODY_DISPLAY;
        }
    }
}

#[cfg(test)]
mod tests {
    use auris_core::{
        AudioBuffer, Instrument, NoteEvent, ParamId, Parameterized, PrepareContext, ProcessContext,
    };

    use super::super::{Model, Physical};
    use super::*;
    use crate::test_support::{Rig, count_allocations, goertzel, max_step, peak, rms};

    const RATE: f64 = 48_000.0;
    const NAMES: [&str; 4] = ["Double", "Full", "Single", "Lute"];

    fn on(frame: u32, pitch: u8, velocity: f32) -> NoteEvent {
        NoteEvent::note_on(frame, pitch, velocity)
    }

    fn off(frame: u32, key: u8) -> NoteEvent {
        NoteEvent::NoteOff { frame, key }
    }

    fn bend(frame: u32, semitones: f32) -> NoteEvent {
        NoteEvent::PitchBend { frame, semitones }
    }

    fn drawn(registration: usize, params: &[(&str, f32)]) -> Physical {
        let mut instrument = Physical::new(Model::Harpsichord);
        assert!(instrument.set_param_by_key("registration", registration as f32));
        for (key, value) in params {
            assert!(instrument.set_param_by_key(key, *value), "{key}");
        }
        instrument
    }

    fn rig(registration: usize, params: &[(&str, f32)]) -> Rig {
        Rig::new(Box::new(drawn(registration, params)), RATE, 256, 2)
    }

    fn hz(pitch: u8) -> f64 {
        f64::from(hertz(f32::from(pitch)))
    }

    fn db(ratio: f64) -> f64 {
        20.0 * ratio.max(1.0e-12).log10()
    }

    fn level(samples: &[f32]) -> f64 {
        db(f64::from(rms(samples)))
    }

    /// The strongest reading of harmonic `n` of `pitch`, which stiffness and the choirs' tuning
    /// put a little to either side.
    fn harmonic(samples: &[f32], pitch: u8, n: f64) -> f64 {
        (-4..=8)
            .map(|step| {
                goertzel(
                    samples,
                    RATE,
                    hz(pitch) * n * (1.0 + f64::from(step) * 0.001),
                )
            })
            .fold(0.0, f64::max)
    }

    /// Power of the harmonics between two frequencies, as an amplitude.
    fn band(samples: &[f32], pitch: u8, from: f64, to: f64) -> f64 {
        let first = (from / hz(pitch)).ceil() as u32;
        (first..)
            .map(f64::from)
            .take_while(|n| n * hz(pitch) < to)
            .map(|n| harmonic(samples, pitch, n).powi(2))
            .sum::<f64>()
            .sqrt()
    }

    /// The engine by itself, at its default controls.
    fn engine(rate: f32) -> Harpsichord {
        let mut engine = Harpsichord::new();
        engine.prepare(rate, 2);
        engine.configure(&ParamBank::new(descriptors()));
        engine
    }

    /// Starts `note` on its first voice, on the strings `registration` plays.
    fn pluck(engine: &mut Harpsichord, registration: usize, note: Note) {
        engine.settings.registration = Registration::from_value(registration as f32);
        engine.start(0, &note, Quality::High);
    }

    fn wheel(engine: &mut Harpsichord, bend: f32) {
        engine.perform(&Performance {
            bend,
            ..Performance::default()
        });
    }

    fn note(pitch: f32, velocity: f32, seed: u32) -> Note {
        Note {
            key: pitch as u8,
            pitch,
            velocity,
            pan: 0.0,
            touch: None,
            stolen: false,
            seed,
        }
    }

    #[test]
    fn the_controls_are_the_ones_a_project_stores() {
        let expected = [
            ("registration", 0.0, 3.0, 0.0),
            ("quill", 0.0, 1.0, 0.55),
            ("position", 0.04, 0.35, 0.10),
            ("decay", 0.4, 16.0, 5.5),
            ("damping", 0.0, 1.0, 0.22),
            ("coupler_detune", 0.0, 12.0, 3.2),
            ("body", 0.0, 1.0, 0.80),
            ("release", 0.02, 1.2, 0.09),
            ("jack_noise", 0.0, 1.0, 0.25),
        ];
        let instrument = Physical::new(Model::Harpsichord);
        for (descriptor, (key, min, max, default)) in instrument.parameters().iter().zip(expected) {
            assert_eq!(descriptor.key, key);
            assert_eq!(
                (descriptor.min, descriptor.max, descriptor.default),
                (min, max, default),
                "{key}"
            );
        }
        assert_eq!(instrument.parameters()[9].key, "level");
        // Registrations are one instrument's stops, not several instruments.
        assert!(Model::Harpsichord.instrument_selector().is_none());
    }

    #[test]
    fn a_quill_hands_the_string_over_without_a_step() {
        let mut engine = engine(48_000.0);
        for (registration, name) in NAMES.iter().enumerate() {
            for velocity in [0.05, 0.5, 1.0] {
                pluck(&mut engine, registration, note(60.0, velocity, 5));
                let voice = &mut engine.voices[0];
                let height: f32 = voice.choirs.iter().map(|choir| choir.height.abs()).sum();
                let slips = voice.choirs[0].bending as usize;
                let mut audio = vec![0.0; 960];
                for sample in &mut audio {
                    voice.sound(std::slice::from_mut(sample), 48_000.0);
                }
                assert!(peak(&audio) > height * 0.2);
                // The bridge is pushed smoothly up, and what steps after that is the wave.
                let across = max_step(&audio[..slips + 1]);
                assert!(
                    across < height * 0.12,
                    "{} at {velocity}: {across} of {height}",
                    name
                );
            }
        }
    }

    #[test]
    fn a_faster_key_draws_the_choirs_together() {
        let mut engine = engine(48_000.0);
        let mut apart = |velocity: f32, seed: u32| {
            pluck(&mut engine, 1, note(60.0, velocity, seed));
            let until = engine.voices[0]
                .choirs
                .map(|choir| choir.until as f32 / 48.0);
            (until[1] - until[0], until[2] - until[0])
        };
        for seed in 0..50 {
            for step in 0..=20 {
                let (back, four) = apart(0.01 + 0.99 * step as f32 / 20.0, seed);
                assert!((1.45..4.55).contains(&back), "{back} ms");
                assert!(four > back, "{four} ms after {back} ms");
            }
            assert!(apart(1.0, seed).0 < apart(0.2, seed).0 * 0.8);
        }
    }

    #[test]
    fn the_four_foot_adds_an_octave() {
        // Where the two meet, they add on one key and take away on the next: over an octave of
        // keys what the four-foot brings is an octave.
        let even = |registration: usize| {
            let keys = (54..=66).step_by(2);
            let total: f64 = keys
                .map(|key| {
                    let audio = rig(registration, &[]).render(14_400, &[on(0, key, 0.8)]);
                    let power = |orders: [f64; 3]| -> f64 {
                        orders
                            .map(|n| harmonic(&audio[480..], key, n).powi(2))
                            .iter()
                            .sum()
                    };
                    db((power([2.0, 4.0, 6.0]) / power([1.0, 3.0, 5.0])).sqrt())
                })
                .sum();
            total / 7.0
        };
        let (double, full) = (even(0), even(1));
        println!("even over odd: {double:.1} dB, with the four-foot {full:.1} dB");
        assert!(full > double + 2.0, "{double:.1} then {full:.1} dB");
    }

    #[test]
    fn the_eight_foot_choirs_beat_as_far_as_they_are_apart() {
        // Twelve cents at middle C is 1.8 beats a second: the fundamental swings. In tune, it
        // only falls.
        let swing = |detune: f32| {
            let audio = rig(0, &[("coupler_detune", detune)]).render(96_000, &[on(0, 60, 0.8)]);
            let levels: Vec<f64> = audio[4_800..]
                .chunks(4_800)
                .map(|part| db(goertzel(part, RATE, hz(60))))
                .collect();
            levels
                .windows(2)
                .map(|pair| pair[1] - pair[0])
                .fold(f64::MIN, f64::max)
        };
        let (tuned, beating) = (swing(0.0), swing(12.0));
        assert!(tuned < 0.3, "in tune it rose {tuned:.1} dB");
        assert!(beating > 1.0, "it beat by only {beating:.1} dB");
    }

    #[test]
    fn the_lute_stop_takes_the_top_and_leaves_the_note() {
        for pitch in [43_u8, 55, 67] {
            let read = |registration: usize| {
                let audio = rig(registration, &[]).render(48_000, &[on(0, pitch, 0.8)]);
                let later = &audio[9_600..19_200];
                db(band(later, pitch, 1_500.0, 6_000.0) / band(later, pitch, 20.0, 700.0))
            };
            let (open, padded) = (read(2), read(3));
            assert!(
                padded < open - 15.0,
                "{pitch}: {open:.1} dB, padded {padded:.1} dB"
            );
            let audio = rig(3, &[]).render(48_000, &[on(0, pitch, 0.8)]);
            let kept = level(&audio[2_400..7_200]) - level(&audio[21_600..26_400]);
            assert!(kept < 24.0, "{pitch}: the note itself fell {kept:.1} dB");
        }
    }

    #[test]
    fn a_note_dies_away_in_two_stages() {
        // One choir, so that no beat is taken for a stage.
        let audio = rig(2, &[]).render(240_000, &[on(0, 60, 0.8)]);
        let at = |from: usize| level(&audio[from..from + 9_600]);
        let early = (at(2_400) - at(26_400)) / 0.5;
        let late = (at(144_000) - at(216_000)) / 1.5;
        assert!(
            early > late * 1.3,
            "{early:.1} dB/s and then {late:.1} dB/s"
        );
    }

    #[test]
    fn a_harder_key_is_crisper_and_only_a_little_louder() {
        for (registration, name) in NAMES.iter().enumerate() {
            let read = |velocity: f32| {
                let audio = rig(registration, &[]).render(9_600, &[on(0, 60, velocity)]);
                let bright = band(&audio, 60, 2_500.0, 9_000.0) / band(&audio, 60, 200.0, 1_500.0);
                (level(&audio), db(bright))
            };
            let (soft, hard) = (read(0.2), read(1.0));
            let louder = hard.0 - soft.0;
            // A string that answered velocity in proportion would rise fourteen.
            assert!((5.0..11.0).contains(&louder), "{}: {louder:.1} dB", name);
            assert!(hard.1 > soft.1 + 0.7, "{}: {soft:?} {hard:?}", name);
        }
    }

    #[test]
    fn no_key_answers_a_harder_touch_by_getting_quieter() {
        // How far apart two choirs speak moves with the touch, and where their partials meet
        // moves with it; that may shade a key's dynamics and never turn them round.
        for (registration, name) in NAMES.iter().enumerate() {
            let mut rig = rig(registration, &[]);
            let (mut least, mut most) = (f64::MAX, f64::MIN);
            for key in (31..=91).step_by(3) {
                let mut read = |velocity: f32| {
                    rig.instrument.reset();
                    level(&rig.render(14_400, &[on(0, key, velocity)]))
                };
                let louder = read(0.9) - read(0.3);
                (least, most) = (least.min(louder), most.max(louder));
            }
            println!("{}: 0.3 to 0.9 is {least:.1} to {most:.1} dB", name);
            assert!(least > 3.0 && most < 10.5, "{least:.1} to {most:.1} dB");
        }
    }

    #[test]
    fn a_stiffer_quill_and_a_pluck_nearer_the_nut_are_brighter() {
        let bright = |key: &str, value: f32| {
            let audio = rig(2, &[(key, value)]).render(9_600, &[on(0, 60, 0.8)]);
            db(band(&audio, 60, 2_500.0, 9_000.0) / band(&audio, 60, 200.0, 1_500.0))
        };
        assert!(bright("quill", 1.0) > bright("quill", 0.0) + 6.0);
        assert!(bright("position", 0.05) > bright("position", 0.3) + 3.0);
    }

    #[test]
    fn every_key_speaks_about_as_loud_as_the_next() {
        for (registration, name) in NAMES.iter().enumerate() {
            let levels: Vec<f64> = (29..=89)
                .map(|pitch| {
                    let audio = rig(registration, &[]).render(12_000, &[on(0, pitch, 0.8)]);
                    level(&audio[480..])
                })
                .collect();
            for (index, near) in levels.windows(5).enumerate() {
                let mean = near.iter().sum::<f64>() / 5.0;
                let apart = near[2] - mean;
                assert!(
                    apart.abs() < 3.0,
                    "{} {}: {apart:.1} dB from its neighbours",
                    name,
                    31 + index
                );
            }
            let loudest = levels.iter().copied().fold(f64::MIN, f64::max);
            let quietest = levels.iter().copied().fold(f64::MAX, f64::min);
            assert!(
                loudest - quietest < 9.0,
                "{}: {quietest} to {loudest}",
                name
            );
        }
    }

    #[test]
    fn no_partial_is_ever_above_the_band() {
        for rate in [8_000.0_f32, 44_100.0, 48_000.0, 192_000.0] {
            let limit = f64::from((rate * 0.42).min(18_000.0));
            let highest = |engine: &Harpsichord| {
                let voice = &engine.voices[0];
                assert!(voice.modes.len() <= ROTORS);
                (0..voice.modes.len())
                    .map(|index| {
                        let (cosine, sine) = voice.rotors.pole(index);
                        let turn = f64::from(sine).atan2(f64::from(cosine));
                        turn.abs() / std::f64::consts::TAU * f64::from(rate)
                    })
                    .fold(0.0, f64::max)
            };
            let mut engine = engine(rate);
            for registration in 0..4 {
                for pitch in 0..=127_u8 {
                    for bent in [-24.0, 0.0, 24.0] {
                        wheel(&mut engine, bent);
                        pluck(&mut engine, registration, note(f32::from(pitch), 1.0, 3));
                        let started = highest(&engine);
                        // And however far the wheel is pushed under a note already sounding.
                        wheel(&mut engine, 24.0);
                        let pushed = highest(&engine);
                        assert!(
                            started.max(pushed) <= limit * 1.000_1,
                            "{pitch} at {rate} from {bent}: {started} Hz, then {pushed} Hz"
                        );
                    }
                }
            }
        }
    }

    #[test]
    fn a_high_full_registration_folds_nothing_back() {
        for (pitch, bent) in [(89_u8, 0.0_f32), (96, 0.0), (101, 0.0), (84, 24.0)] {
            let audio = rig(1, &[]).render(24_000, &[bend(0, bent), on(0, pitch, 1.0)]);
            // Past the snap, which is noise and covers everything while it lasts, and through a
            // window, or the note's own partials leak over what is looked for.
            let part = &audio[4_800..14_400];
            let turn = std::f32::consts::TAU / part.len() as f32;
            let ringing: Vec<f32> = part
                .iter()
                .enumerate()
                .map(|(n, sample)| sample * (1.0 - (n as f32 * turn).cos()))
                .collect();
            let sounding = hz(pitch) * f64::from(bent / 12.0).exp2();
            let own = goertzel(&ringing, RATE, sounding);
            let first = (RATE * 0.5 / sounding).ceil() as u32;
            for n in first..first + 4 {
                let folded = goertzel(&ringing, RATE, RATE - sounding * f64::from(n));
                let below = db(folded / own);
                assert!(
                    below < -70.0,
                    "{pitch} bent {bent}: harmonic {n} folds at {below:.1} dB"
                );
            }
        }
    }

    #[test]
    fn a_falling_jack_ticks_quietly_and_only_when_the_key_comes_up() {
        for (registration, name) in NAMES.iter().enumerate() {
            let take = |noise: f32| {
                rig(registration, &[("jack_noise", noise)])
                    .render(48_000, &[on(0, 60, 0.8), off(24_000, 60)])
            };
            let (silent, usual, most) = (take(0.0), take(0.25), take(1.0));
            assert!(
                silent[..24_000] == most[..24_000],
                "heard before the key came up"
            );
            let added = |audio: &[f32]| -> Vec<f32> {
                audio.iter().zip(&silent).map(|(a, b)| a - b).collect()
            };
            let (usual, most) = (added(&usual), added(&most));
            let under = db(f64::from(peak(&usual) / peak(&silent)));
            println!("{}: the jack is {under:.1} dB under the note", name);
            assert!((-40.0..-18.0).contains(&under), "{under:.1} dB");
            assert!(peak(&most) > peak(&usual) * 3.0);
            // It rises over many samples and is gone in a tenth of a second or so.
            assert!(max_step(&most) < peak(&most) * 0.6, "{}", name);
            assert!(peak(&most[36_000..]) < peak(&most) * 0.02);
        }
    }

    #[test]
    fn the_damper_stops_a_note_in_the_time_it_is_given() {
        for (registration, name) in NAMES.iter().enumerate() {
            let fell = |release: f32| {
                let audio = rig(
                    registration,
                    &[("release", release), ("body", 0.0), ("jack_noise", 0.0)],
                )
                .render(24_000, &[on(0, 60, 0.8), off(9_600, 60)]);
                level(&audio[8_640..9_600]) - level(&audio[14_000..14_960])
            };
            let (quick, slow) = (fell(0.09), fell(1.2));
            assert!(quick > 50.0, "{}: fell {quick:.1} dB", name);
            assert!(slow < 25.0, "{}: fell {slow:.1} dB", name);
        }
    }

    #[test]
    fn a_string_plucked_again_neither_piles_up_nor_clicks() {
        for (registration, name) in NAMES.iter().enumerate() {
            let quiet = [("jack_noise", 0.0), ("body", 0.0)];
            let repeats = 12_u32;
            let gap = 4_800_u32;
            let events: Vec<_> = (0..repeats).map(|n| on(n * gap, 60, 0.7)).collect();
            let mut repeated = rig(registration, &quiet);
            let audio = repeated.render((repeats * gap) as usize, &events);
            let part = |n: u32| level(&audio[(n * gap) as usize + 480..((n + 1) * gap) as usize]);
            assert!(
                (part(11) - part(1)).abs() < 3.0,
                "{} then {}",
                part(1),
                part(11)
            );
            assert!(repeated.instrument.active_voices() <= 3);
            // The old string's motion carries on under the quill: the sample it is touched on
            // steps no further than the wave was stepping.
            for n in 1..repeats {
                let at = (n * gap) as usize;
                let before = max_step(&audio[at - 1_000..at]);
                let across = max_step(&audio[at - 2..at + 4]);
                assert!(
                    across <= before * 1.3 + 1.0e-4,
                    "{}: {before} then {across}",
                    name
                );
            }
        }
    }

    #[test]
    fn each_registration_is_the_same_at_every_block_size_and_allocates_nothing() {
        let events = [
            on(37, 60, 0.9),
            on(1_300, 60, 0.3),
            on(1_301, 67, 0.5),
            bend(1_340, 1.5),
            off(9_001, 60),
            off(9_111, 67),
        ];
        for (registration, name) in NAMES.iter().enumerate() {
            let take = |block: usize| {
                Rig::new(Box::new(drawn(registration, &[])), RATE, block, 2)
                    .render_stereo(12_000, &events)
            };
            let whole = take(1_000);
            for block in [1, 64, 333] {
                assert!(take(block) == whole, "{} by {block}", name);
            }
        }
        let mut instrument = drawn(0, &[("quality", 2.0)]);
        instrument.prepare(&PrepareContext::new(RATE, 256, 2));
        instrument.motion_monitor().unwrap().watch(true);
        let mut buffer = AudioBuffer::stereo(256, RATE);
        let ctx = ProcessContext::realtime(RATE, 256, 0, 120.0, true);
        let allocations = count_allocations(|| {
            for key in 0..=127_u8 {
                instrument.set_param(ParamId(0), f32::from(key % 4));
                let id = ParamId(1 + u32::from(key % 8));
                instrument.set_param(id, instrument.param(id) * 1.01);
                instrument.process(
                    &[
                        on(3, key, 0.9),
                        bend(90, f32::from(key % 5) - 2.0),
                        off(200, key.saturating_sub(3)),
                    ],
                    &mut buffer,
                    &ctx,
                );
            }
        });
        assert_eq!(allocations, 0);
    }

    #[test]
    fn nothing_a_host_can_send_breaks_it() {
        for rate in [8_000.0, 44_100.0, 192_000.0, f64::MAX] {
            for (registration, name) in NAMES.iter().enumerate() {
                for extreme in [None, Some(false), Some(true)] {
                    let mut instrument = drawn(registration, &[]);
                    let ends: Vec<_> = instrument
                        .parameters()
                        .iter()
                        .filter(|p| p.key != "registration" && p.key != "level")
                        .map(|p| (p.id, p.min, p.max))
                        .collect();
                    for (id, min, max) in ends {
                        instrument.set_param(id, f32::NAN);
                        instrument.set_param(id, f32::INFINITY);
                        if let Some(top) = extreme {
                            instrument.set_param(id, if top { max } else { min });
                        }
                    }
                    instrument.prepare(&PrepareContext::new(rate, 256, 2));
                    let mut buffer = AudioBuffer::stereo(256, rate);
                    let ctx = ProcessContext::realtime(rate, 256, 0, 120.0, true);
                    let mut loudest = 0.0_f32;
                    for key in 0..=127_u8 {
                        let strange = [f32::NAN, 1.0e9, -1.0e9][usize::from(key % 3)];
                        let events = [
                            on(0, key, if key % 2 == 0 { 0.01 } else { 1.0 }),
                            NoteEvent::NoteOn {
                                frame: 3,
                                key,
                                pitch: strange,
                                velocity: 1.0,
                            },
                            bend(100, [24.0, -24.0, f32::NAN, 0.0][usize::from(key % 4)]),
                            off(200, key),
                        ];
                        instrument.process(&events, &mut buffer, &ctx);
                        for channel in 0..2 {
                            let heard = buffer.channel(channel);
                            assert!(heard.iter().all(|s| s.is_finite()), "{rate}, key {key}");
                            loudest = loudest.max(peak(heard));
                        }
                    }
                    assert!(loudest < 12.0, "{} at {rate}: {loudest}", name);
                }
            }
        }
    }

    #[test]
    fn the_picture_shows_every_quill_and_the_board() {
        let mut full = rig(1, &[]);
        let monitor = full.instrument.motion_monitor().unwrap();
        monitor.watch(true);
        full.render(9_600, &[on(0, 60, 0.4)]);
        let frame = monitor.read().unwrap();
        let voice = &frame.voices[0];
        // Three quills, each let go before the next has bent all the way.
        let drops = voice
            .scope
            .windows(2)
            .filter(|pair| pair[1] < pair[0] * 0.5)
            .count();
        assert_eq!(drops, 3, "{:?}", voice.scope);
        assert!(voice.partials.iter().all(|size| *size > 0.0));
        assert!(frame.body.iter().any(|mode| mode.abs() > 0.0));
        assert!((voice.contact - 0.10).abs() < 0.001);
    }
}
