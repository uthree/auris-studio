//! Brass: a player's lips buzzing into a tube that flares into a bell.
//!
//! The lips are a valve, as a reed is, but one that opens the other way. The breath pushes
//! them apart, toward the mouthpiece; the pressure in the mouthpiece pushes them back. They
//! are a mass on a spring with a resonance of their own, which the player tightens or slackens
//! to choose a note, and they swing open and shut once a period, letting the air through in
//! puffs. How wide they stand is solved as that mass on that spring; how much air gets through
//! the gap they leave is solved each sample, exactly, against the wave coming back up the tube.
//!
//! The tube is what decides the note. A cylinder closed at the lips would sound only the odd
//! harmonics, as a clarinet does; the mouthpiece and the flare pull a brass instrument's
//! resonances onto a whole harmonic series instead, and that series is what the lips are
//! playing against. So the bore here is a loop one period long, which the flare closes the
//! right way up for the low part of the wave. What the flare does not send back it lets out:
//! the high part. That is why a bell sounds brighter than the air inside it, and why each
//! instrument's bell — small on a trumpet, wide on a tuba, half stopped by a hand on a horn —
//! sets the band where its sound is loudest.
//!
//! What makes brass *brass* happens on the way to the bell. Sound travels a little faster where
//! the air is compressed than where it is rarefied, so over a tube's length the crest of a loud
//! wave catches up with the trough ahead of it and the wave steepens toward a shock. A quiet
//! note arrives as it left the lips; a loud one arrives nearly as a sawtooth, with its upper
//! harmonics many decibels stronger. Each sample here is carried to the bell in a time that
//! depends on its own pressure, and where a crest would overtake what is ahead of it, the two
//! arrive together: the shock. The brightness of a fortissimo is that, and not a filter opened
//! by velocity.
//!
//! Lips pull a note toward their own resonance, and a player hears it and lips the note back
//! in. The model does the same: it times each period of the buzz and moves the tube by what it
//! hears, so the note sounds where it is written at every dynamic.
//!
//! A player has only so much air. With **Breathing** on, what goes through the lips — the same
//! flow that drives the tube — comes out of a chest; as it runs low the pressure can no longer be
//! kept up, and when it is gone the player breathes in and, if the key is still down, starts the
//! note again. A rest between notes is a chance to breathe in as much as there is time for.

use std::f32::consts::{PI, TAU};

use auris_core::motion::{MOTION_SCOPE, MotionVoice};
use auris_core::{ParamDescriptor, ParamUnit};
use auris_dsp::DcBlocker;

use super::calibration::dial;
use super::dials;
use super::keywork::{Fingers, VALVES};
use super::waveguide::{Decimator, Ear, Line, Noise, lowpass_pole};
use super::{Engine, Mute, Note, Performance, Quality, TICK, harmonics, hertz};
use crate::ParamBank;
use crate::lungs::{self, Lungs};

const P_INSTRUMENT: u32 = 0;
const P_PRESSURE: u32 = 1;
const P_BRASSINESS: u32 = 2;
const P_NOISE: u32 = 3;
const P_ATTACK: u32 = 4;
const P_RELEASE: u32 = 5;
const P_VIBRATO: u32 = 6;
const P_LEGATO: u32 = 7;
const P_TECHNIQUE: u32 = 8;
const P_BREATHING: u32 = 9;
const P_LUNGS: u32 = 10;
const P_KEY_NOISE: u32 = 11;
const P_MUTE: u32 = 12;

/// Bell mute options, ordered from open bell to stem-out Harmon mute.
const MUTES: &[std::borrow::Cow<'static, str>] = &[
    std::borrow::Cow::Borrowed("Open"),
    std::borrow::Cow::Borrowed("Straight"),
    std::borrow::Cow::Borrowed("Cup"),
    std::borrow::Cow::Borrowed("Harmon"),
];

/// The instruments, in parameter-value order.
const INSTRUMENTS: &[std::borrow::Cow<'static, str>] = &[
    std::borrow::Cow::Borrowed("Trumpet"),
    std::borrow::Cow::Borrowed("Horn"),
    std::borrow::Cow::Borrowed("Trombone"),
    std::borrow::Cow::Borrowed("Tuba"),
];

/// Lowest note any of them is asked to play.
const LOWEST_HZ: f32 = 20.0;
/// Scale of bore pressure in the picture a frontend draws.
const DISPLAY: f32 = 0.09;
/// Scale of what the instrument radiates.
const DRIVE: f32 = 1.0;
/// Pitch at which the radiated level is left as it is.
const REGISTER_HZ: f32 = 300.0;
/// How far a unit of pressure across the lips opens them: the unit the pressures are in.
const LIP_GIVE: f32 = 1.0;
/// Most the measured pull of the lips is allowed to move the tube, in cents.
const TRIM_LIMIT: f32 = 150.0;
/// How much of a period's measured error is taken out at once.
const TRIM_GAIN: f32 = 0.35;
/// How loud the tongue's puff rings the tube at the start of a note, against the breath.
const SEED: f32 = 0.5;
/// How much more than the note is held with a player blows to start it, and the seconds
/// that eases over.
const KICK: f32 = 1.0;
const KICK_SECONDS: f32 = 0.03;
/// How far over the pressure at which the buzz just keeps itself going the softest breath
/// stays. Any nearer and a note takes seconds to settle to its own level.
const SPEAKING_MARGIN: f32 = 1.12;
/// The breath below which the softest one is raised to what the note needs to keep going:
/// just under the *pianissimo* the instruments are fitted at, a velocity of 0.3.
const SOFT_BREATH: f32 = 0.4;
/// The most a sample's pressure can shorten its trip to the bell, in units of pressure: no
/// louder wave than this is told apart.
const STEEPEST: f32 = 1.5;
/// How many one-pole stages round off what the bell radiates. The carried wave reaches the
/// bell with fronts as sharp as a sample, whose harmonics fall by only six decibels an
/// octave; a real tube's walls and the air after it round those fronts, and the Iowa
/// recordings fall by twenty and more an octave over four kilohertz. With one stage the model
/// had ten to thirty decibels too much from four to sixteen kilohertz, and was heard as a
/// train of clicks.
const AIR_STAGES: usize = 3;
/// The room the trip to the bell is given, as a power of two (sized for 4x High oversampling).
const CARRY: usize = 4_096;

/// What makes one brass instrument sound unlike another.
///
/// Fitted, not chosen: each instrument's numbers are the ones that bring the first ten
/// harmonics of its notes, and its octave bands from 2 to 16 kHz, nearest those of the
/// University of Iowa recordings of it, at
/// *pianissimo*, *mezzo forte* and *fortissimo* — every note the fit was not shown included,
/// to within a few decibels a harmonic. The fit has to be shown the whole range: the bell's
/// corner only reaches into the loop below a third of it, so a horn fitted on C4–B4 alone
/// played its two lowest octaves as little more than their first two harmonics.
/// `docs/physical-instruments.md` has the account.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Bore {
    /// Where the bell stops sending the wave back and lets it out, and how sharply its
    /// radiation rises to that frequency: a bell reflects most just below it.
    bell_hz: f32,
    bell_q: f32,
    /// What is left of the highest harmonics as the sound leaves the bell and the room takes
    /// it; a horn's hand in its bell takes most.
    air_hz: f32,
    /// Seconds a unit of pressure shortens the trip to the bell by: how far down the tube
    /// a loud wave has to steepen.
    steepening: f32,
    /// How much of a round trip the walls take, at the bottom of the instrument's range.
    loss: f32,
    /// Mouth pressure at the softest breath and at the hardest, in units of what opens the
    /// lips by their own width.
    softest: f32,
    hardest: f32,
    /// The lips' own resonance as a share of the note — under it, as lips stand for every note
    /// a brass instrument is in tune on — how sharply they resonate, and how much air a unit
    /// of their opening lets through under a unit of pressure, against the tube.
    lip_tuning: f32,
    lip_q: f32,
    lip_area: f32,
    /// Gain that brings the instrument to the trumpet's loudness in its own register.
    level: f32,
    /// Litres a second that a unit of flow through the lips is. Set, not fitted, so that a
    /// *fortissimo* in the middle of the range takes what one does: between a third and a half
    /// of a litre a second on the small bores and nearly a whole one on a tuba.
    litres: f32,
}

impl Bore {
    fn of(instrument: usize) -> Self {
        match instrument {
            // A horn's bell is wide and its player's hand half fills it: its sound is low and
            // round, and brightens little. A trombone's long cylinder is where a wave steepens
            // most.
            1 => Self {
                bell_hz: 458.0,
                bell_q: 1.34,
                air_hz: 3_857.0,
                steepening: 2.2e-4,
                loss: 0.03,
                softest: 0.075,
                hardest: 1.58,
                lip_tuning: 0.669,
                lip_q: 4.26,
                lip_area: 0.669,
                level: 0.587,
                litres: 1.25,
            },
            2 => Self {
                bell_hz: 628.0,
                bell_q: 0.632,
                air_hz: 3_600.0,
                steepening: 4.6e-4,
                loss: 0.03,
                softest: 0.098,
                hardest: 1.32,
                lip_tuning: 0.665,
                lip_q: 7.69,
                lip_area: 0.668,
                level: 1.862,
                litres: 2.5,
            },
            3 => Self {
                bell_hz: 471.0,
                bell_q: 1.83,
                air_hz: 1_900.0,
                steepening: 3.3e-4,
                loss: 0.035,
                softest: 0.099,
                hardest: 0.998,
                lip_tuning: 0.66,
                lip_q: 6.04,
                lip_area: 1.01,
                level: 1.600,
                litres: 6.0,
            },
            _ => Self {
                bell_hz: 1_370.0,
                bell_q: 2.07,
                air_hz: 3_159.0,
                steepening: 3.2e-4,
                loss: 0.03,
                softest: 0.069,
                hardest: 1.44,
                lip_tuning: 0.667,
                lip_q: 5.4,
                lip_area: 0.738,
                level: 1.0,
                litres: 1.5,
            },
        }
    }
}

/// The breath noise control's default, against which a breath drawn in is heard.
const DEFAULT_NOISE: f32 = 0.1;
/// How loud a piston reaching its stop is at the Key Noise control's top, and the control's
/// default.
const KEY_LEVEL: f32 = 0.012;
const KEY_NOISE: f32 = 0.5;
/// How loud a breath drawn in is at the default breath noise.
const INHALE_LEVEL: f32 = 0.01;
/// The instrument whose notes are changed by a slide rather than valves.
const TROMBONE: usize = 2;

pub(super) fn descriptors() -> Vec<ParamDescriptor> {
    vec![
        ParamDescriptor::new(P_INSTRUMENT, "instrument", "Instrument", 0.0, 3.0, 0.0)
            .with_choices(INSTRUMENTS),
        ParamDescriptor::percent(P_PRESSURE, "pressure", "Breath Pressure", 0.5),
        ParamDescriptor::percent(P_BRASSINESS, "brassiness", "Brassiness", 0.5),
        ParamDescriptor::percent(P_NOISE, "breath_noise", "Breath Noise", DEFAULT_NOISE),
        ParamDescriptor::new(P_ATTACK, "attack", "Attack", 0.001, 0.3, 0.03)
            .with_unit(ParamUnit::Seconds),
        ParamDescriptor::new(P_RELEASE, "release", "Release", 0.01, 4.0, 0.15)
            .with_unit(ParamUnit::Seconds),
        ParamDescriptor::percent(P_VIBRATO, "vibrato", "Vibrato", 0.0),
        // A brass part is as often a section's chords as one line: off unless asked.
        ParamDescriptor::toggle(P_LEGATO, "legato", "Legato", false),
        ParamDescriptor::new(P_TECHNIQUE, "technique", "Technique", 0.0, 1.0, 0.0)
            .with_choices(super::TONGUINGS),
        lungs::breathing(P_BREATHING, false),
        lungs::capacity(P_LUNGS),
        ParamDescriptor::percent(P_KEY_NOISE, "key_noise", "Key Noise", KEY_NOISE),
        ParamDescriptor::new(P_MUTE, "mute", "Mute", 0.0, 3.0, 0.0).with_choices(MUTES),
    ]
}

#[derive(Clone, Copy, Debug, Default)]
struct Settings {
    instrument: usize,
    pressure: f32,
    brassiness: f32,
    noise: f32,
    attack: f32,
    release: f32,
    vibrato: f32,
    flutter: bool,
    /// Litres a chest holds that a player can use, when they have to breathe.
    lungs: Option<f32>,
    /// How loud the keys or valves are heard, from none to all a close microphone hears.
    key_noise: f32,
    mute: usize,
}

impl Settings {
    /// Effective radiation of the bell, fitted to the Iowa MIS steady tones.
    /// Only the outgoing wave sees these changes. The returning wave still
    /// sets the playing threshold and tuning using the physical bore.
    fn radiation(&self, pitch: f32, breath: f32) -> Radiation {
        // At the default pressure, pp, mf and ff give about 0.4, 0.7 and 1.0.
        let force = ((breath - 0.7) / 0.3).clamp(-1.0, 1.0);
        let mut rad = match self.instrument {
            1 => {
                // The hand in the horn bell darkens soft playing and opens up as fortissimo
                // blows past it; keep mezzo-forte (`force == 0`) anchored to the fitted tone.
                let low = ((60.0 - pitch) / 12.0).clamp(0.0, 1.0);
                Radiation {
                    corner: 0.08 + 0.24 * low,
                    resonance: 0.15,
                    air: -0.42 + 0.14 * force.min(0.0) + 0.42 * force.max(0.0) + 0.28 * low,
                    steepness: 0.62 + 0.14 * force.min(0.0) + 0.42 * force.max(0.0),
                    level: 1.0,
                }
            }
            TROMBONE => {
                // A narrow peak carries the middle partials at low pressure.
                // The spectrum broadens and steepens as the player blows through it.
                let register = ((pitch - 50.0) / 12.0).clamp(-1.0, 1.0);
                Radiation {
                    corner: 0.35 + 0.1 * register,
                    resonance: 0.85 - 0.48 * force,
                    air: 0.18 + 0.18 * force.min(0.0) + 0.36 * force.max(0.0) + 0.3 * register,
                    steepness: 1.0 + 0.20 * force.max(0.0),
                    level: 1.0 - 0.14 * force.max(0.0),
                }
            }
            3 => {
                let low = ((36.0 - pitch) / 12.0).clamp(0.0, 1.0);
                Radiation {
                    corner: -0.08 + 0.2 * low,
                    resonance: -0.35 + 0.25 * force,
                    air: 0.06 + 0.55 * force.max(0.0),
                    steepness: 1.0 + 0.25 * force.max(0.0),
                    level: 1.0,
                }
            }
            _ => {
                // The trumpet resonance stands out most in soft low notes, while fortissimo
                // opens the high partials rather than darkening past mezzo-forte.
                let register = ((pitch - 67.0) / 12.0).clamp(-1.0, 1.0);
                Radiation {
                    corner: 0.04,
                    resonance: 0.22 - 0.48 * force - 0.18 * register,
                    air: -0.09 - 0.09 * force.min(0.0) + 0.26 * force.max(0.0),
                    steepness: 1.0 + 0.18 * force.max(0.0),
                    level: 1.0 + 0.16 * force,
                }
            }
        };
        match self.mute {
            1 => {
                // Straight mute: narrows the bell exit, attenuating low harmonics while sharpening
                // the metallic 2-4 kHz formant.
                rad.corner += 0.85;
                rad.resonance += 0.70;
                rad.air += 0.35;
                rad.steepness *= 1.25;
                rad.level *= 1.32;
            }
            2 => {
                // Cup mute: absorbs direct high-frequency radiation above the mute's nasal band.
                rad.corner += 0.65;
                rad.resonance += 0.30;
                rad.air -= 0.85;
                rad.steepness *= 0.85;
                rad.level *= 1.42;
            }
            3 => {
                // Stem-out Harmon mute: cork-sealed bell radiating solely through the narrow
                // central aperture, carving out the fundamental and adding an intense upper buzz.
                rad.corner += 1.35;
                rad.resonance += 1.05;
                rad.air += 0.45;
                rad.steepness *= 1.45;
                rad.level *= 2.10;
            }
            _ => {}
        }
        rad
    }

    fn output_highpass(&self, rate: f32) -> DcBlocker {
        // The lowest tuba notes radiate little of the fundamental compared
        // to the rest of the wave; a corked Harmon mute likewise strips low fundamentals.
        let hz = if self.mute == 3 {
            420.0
        } else if self.mute > 0 {
            180.0
        } else if self.instrument == 3 {
            100.0
        } else {
            12.0
        };
        DcBlocker::new(hz, rate)
    }

    fn bore(&self) -> Bore {
        Bore::of(self.instrument)
    }
}

/// Offsets in octaves for bell frequency, Q and air cutoff, followed
/// by linear multipliers for wave steepening and output gain.
struct Radiation {
    corner: f32,
    resonance: f32,
    air: f32,
    steepness: f32,
    level: f32,
}

/// How deep a rolled tongue cuts the breath at each roll.
const FLUTTER: f32 = 0.85;

/// What a voice needs for one control tick.
#[derive(Clone, Copy, Debug, Default)]
struct Wind {
    /// Mouth pressure the player is heading for.
    mouth: f32,
    ramp: f32,
    /// How much of what the breath carries is turbulence, and its one-pole low-pass step.
    noise: f32,
    hiss_step: f32,
    /// Pole of the two-stage low-pass the bell sends back through, and of the slow high-pass
    /// that keeps the mouth's steady pressure out of the tube.
    pole: f32,
    blocking: f32,
    reflection: f32,
    /// The lips' resonance and damping, per internal sample, and how much air a unit of
    /// their opening lets through.
    lip_turn: f32,
    lip_damping: f32,
    area: f32,
    /// How quickly the steady pressure in the tube is followed.
    settle: f32,
    /// The high-pass the sound leaves the bell through: a bell radiates little below the
    /// frequency at which it stops reflecting, and most just above it.
    bell: Biquad,
    /// Change in travel time per unit pressure per internal sample.
    steepening_step: f32,
    /// Pole of each of the [`AIR_STAGES`] low-passes on what is radiated.
    air: f32,
    /// Output gain for this note's register.
    gain: f32,
}

/// Coefficients of a second-order section, normalised so its first feedback term is one.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct Biquad {
    b: [f32; 3],
    a: [f32; 2],
}

impl Biquad {
    /// A high-pass with its corner at `hz` and resonance `q`.
    fn highpass(hz: f32, q: f32, rate: f32) -> Self {
        let turn = TAU * hz.min(rate * 0.45) / rate;
        let (sine, cosine) = turn.sin_cos();
        let alpha = sine / (2.0 * q.max(0.1));
        let a0 = 1.0 + alpha;
        let pass = (1.0 + cosine) / 2.0 / a0;
        Self {
            b: [pass, -2.0 * pass, pass],
            a: [-2.0 * cosine / a0, (1.0 - alpha) / a0],
        }
    }

    /// One sample through the section, whose memory is `state`.
    #[inline]
    fn run(&self, state: &mut [f32; 2], input: f32) -> f32 {
        // Transposed direct form II.
        let output = self.b[0] * input + state[0];
        state[0] = self.b[1] * input - self.a[0] * output + state[1];
        state[1] = self.b[2] * input - self.a[1] * output;
        output
    }
}

/// A wave carried to the bell, each sample in a time of its own.
#[derive(Clone, Debug, Default)]
struct Carry {
    /// When each sample arrives and what it is, in order of arrival.
    arrival: Vec<f64>,
    value: Vec<f32>,
    head: usize,
    count: usize,
    /// The last arrival queued: none may come before it.
    last: f64,
    /// Samples since the note began.
    now: f64,
}

impl Carry {
    fn prepare(&mut self) {
        self.arrival = vec![0.0; CARRY];
        self.value = vec![0.0; CARRY];
        self.clear();
    }

    fn clear(&mut self) {
        self.head = 0;
        self.count = 0;
        self.last = f64::NEG_INFINITY;
        self.now = 0.0;
    }

    /// Sends `value` off now, to arrive `trip` samples later, and returns what reaches the
    /// bell this sample.
    fn step(&mut self, value: f32, trip: f32) -> f32 {
        let mask = CARRY - 1;
        // A crest that would overtake what is ahead of it arrives with it: the shock front.
        let arrival = (self.now + f64::from(trip)).max(self.last + 1.0e-3);
        if self.count == CARRY {
            // Never with the trips this is asked for; dropping the oldest keeps it bounded.
            self.head = (self.head + 1) & mask;
            self.count -= 1;
        }
        let at = (self.head + self.count) & mask;
        self.arrival[at] = arrival;
        self.value[at] = value;
        self.count += 1;
        self.last = arrival;
        let now = self.now;
        self.now += 1.0;
        while self.count >= 2 && self.arrival[(self.head + 1) & mask] <= now {
            self.head = (self.head + 1) & mask;
            self.count -= 1;
        }
        if self.count < 2 || self.arrival[self.head] > now {
            return 0.0;
        }
        let next = (self.head + 1) & mask;
        let (from, to) = (self.arrival[self.head], self.arrival[next]);
        let along = ((now - from) / (to - from).max(1.0e-9)) as f32;
        self.value[self.head] + (self.value[next] - self.value[self.head]) * along
    }
}

#[derive(Clone, Debug)]
struct Voice {
    /// The wave on its way down the tube and back.
    bore: Line,
    /// The same wave, steepening on its way to the bell.
    carry: Carry,
    /// How far apart the lips have stood, sample by sample, for the picture.
    trace: Line,
    /// Two stages of the bell's reflection, and the high-pass after them.
    low: [f32; 2],
    block: [f32; 2],
    /// The same two stages on the wave as it leaves the bell.
    out: [f32; 2],
    /// How far the lips stand apart, and how fast they are moving.
    lips: f32,
    lip_speed: f32,
    /// Pressure in the mouthpiece at the last sample.
    inside: f32,
    /// The steady part of the pressure leaving the mouthpiece.
    steady: f32,
    gain: f32,
    mouth: f32,
    air: [f32; AIR_STAGES],
    hiss: f32,
    delay: f32,
    delay_step: f32,
    steepening: f32,
    /// Cents the lips have been heard to pull the note sharp by, which the tube is moved by.
    trim: f32,
    ear: Ear,
    oversampling: usize,
    decimator: [Decimator; 2],
    blocker: DcBlocker,
    key: f32,
    slid: f32,
    pitch: f32,
    /// The frequency the note is meant to sound at, as last conducted.
    aim: f32,
    velocity: f32,
    sounding: bool,
    held: bool,
    slurred: bool,
    pan: f32,
    pan_now: f32,
    mute: Mute,
    wind: Wind,
    vibrato: f32,
    vibrato_rate: f32,
    drift: f32,
    noise: Noise,
    age: usize,
    /// Control ticks since the note was last started, by its key or after a breath.
    spoke: usize,
    /// Flow through the lips summed over the internal samples since the last control tick.
    blown: f32,
    /// The share of the pressure asked for that the player's chest keeps up.
    support: f32,
    agility: f32,
    level: f32,
}

impl Default for Voice {
    fn default() -> Self {
        Self {
            bore: Line::default(),
            carry: Carry::default(),
            trace: Line::default(),
            low: [0.0; 2],
            block: [0.0; 2],
            out: [0.0; 2],
            lips: 0.0,
            lip_speed: 0.0,
            inside: 0.0,
            steady: 0.0,
            gain: 0.0,
            mouth: 0.0,
            air: [0.0; AIR_STAGES],
            hiss: 0.0,
            delay: 0.0,
            delay_step: 0.0,
            steepening: 0.0,
            trim: 0.0,
            ear: Ear::default(),
            oversampling: 1,
            decimator: std::array::from_fn(|_| Decimator::default()),
            blocker: DcBlocker::default(),
            key: 60.0,
            slid: 60.0,
            pitch: 60.0,
            aim: 261.6,
            velocity: 0.0,
            sounding: false,
            held: false,
            slurred: false,
            pan: 0.0,
            pan_now: 0.0,
            mute: Mute::default(),
            wind: Wind::default(),
            vibrato: 0.0,
            vibrato_rate: 5.0,
            drift: 0.0,
            noise: Noise::default(),
            age: 0,
            spoke: 0,
            blown: 0.0,
            support: 1.0,
            agility: 0.0,
            level: 0.0,
        }
    }
}

/// The air through the lips, given how far apart they stand and what the pressure across them
/// would be with no air moving at all.
///
/// Air through a gap goes as the square root of the pressure across it, and the tube answers
/// air let in with pressure of its own: `flow = gap * sqrt(unloaded - flow)`. That is a
/// quadratic in the flow with one root of the right sign, taken here directly.
fn lip_flow(gap: f32, unloaded: f32) -> f32 {
    let squared = gap * gap;
    let flow = 0.5 * (-squared + (squared * squared + 4.0 * squared * unloaded.abs()).sqrt());
    flow.copysign(unloaded)
}

impl Voice {
    fn clear(&mut self) {
        self.bore.clear();
        self.carry.clear();
        self.trace.clear();
        self.low = [0.0; 2];
        self.block = [0.0; 2];
        self.out = [0.0; 2];
        self.lips = 0.0;
        self.lip_speed = 0.0;
        self.inside = 0.0;
        self.steady = 0.0;
        self.mouth = 0.0;
        self.air = [0.0; AIR_STAGES];
        self.hiss = 0.0;
        self.delay = 0.0;
        self.trim = 0.0;
        self.ear.clear();
        self.drift = 0.0;
    }

    /// Lets the breath at the lips all at once.
    ///
    /// The tube rings with that puff at its own note before the lips have learnt it: the buzz
    /// grows from that rather than from nothing, as a tongued note does.
    fn tongue(&mut self) {
        let seed = dial(dials::BRASS_SEED, SEED) * self.wind.mouth;
        let period = self.delay.max(4.0);
        let samples = (period.ceil() as usize + 4).min(self.bore.reach() as usize);
        for n in 0..samples {
            self.bore.write(seed * (TAU * n as f32 / period).sin());
        }
    }

    /// One internal sample. Returns what leaves the bell.
    #[inline]
    fn step(&mut self) -> f32 {
        let wind = self.wind;
        self.delay += self.delay_step;
        let back = self.bore.read(self.delay);
        let [first, second] = &mut self.low;
        *first += (1.0 - wind.pole) * (back - *first);
        *second += (1.0 - wind.pole) * (*first - *second);
        // The flare sends the low part of the wave back the right way up; the mouth's steady
        // pressure has nowhere to stand in a tube open at its far end.
        let [input, held] = &mut self.block;
        *held = 0.5 * (1.0 + wind.blocking) * (*second - *input) + wind.blocking * *held;
        *input = *second;
        let returning = wind.reflection * *held;
        self.mouth += (wind.mouth - self.mouth) * wind.ramp;
        self.hiss += wind.hiss_step * (self.noise.next() - self.hiss);
        let unloaded = self.mouth * (1.0 + wind.noise * self.hiss) - 2.0 * returning;
        let flow = lip_flow(wind.area * self.lips.max(0.0), unloaded);
        self.blown += flow;
        let across = unloaded - flow;
        // The lips: a mass on a spring, pushed apart by the pressure across them.
        let (turn, damping) = (wind.lip_turn, wind.lip_damping);
        self.lip_speed += turn * turn * (LIP_GIVE * across - self.lips) - damping * self.lip_speed;
        self.lips += self.lip_speed;
        self.trace.write(self.lips.max(0.0));
        let leaving = returning + flow;
        self.inside = leaving + returning;
        self.ear.hear(self.inside);
        self.bore.write(leaving);
        // Carried to the bell, crests ahead of troughs. What hastens a sample is how far it
        // stands above the tube's steady pressure, not the steady pressure itself.
        self.steady += wind.settle * (leaving - self.steady);
        let swing = (leaving - self.steady).clamp(-STEEPEST, STEEPEST);
        self.steepening += wind.steepening_step;
        let trip = 0.5 * self.delay + self.steepening * STEEPEST;
        let arriving = self.carry.step(leaving, trip - self.steepening * swing);
        // The bell lets out what it does not send back: little of the low part of the wave,
        // and less the lower it is, as a mouth smaller than the wavelength radiates.
        let mut radiated = wind.bell.run(&mut self.out, arriving);
        for stage in &mut self.air {
            *stage += (1.0 - wind.air) * (radiated - *stage);
            radiated = *stage;
        }
        radiated
    }
}

/// The brass instruments.
pub(super) struct Brass {
    rate: f32,
    settings: Settings,
    performance: Performance,
    voices: Vec<Voice>,
    pan_step: f32,
    expression: f32,
    /// What air the players have.
    lungs: Lungs,
    /// Their fingers on the keys, and their breaths.
    fingers: Fingers,
}

/// The share of a sinusoid turning `turn` radians a sample that the bell's two low-pass stages
/// and the blocking high-pass, together, let through.
fn loop_gain(pole: f32, blocking: f32, turn: f32) -> f32 {
    let cosine = turn.cos();
    let away = |pole: f32| 1.0 - 2.0 * pole * cosine + pole * pole;
    let low = (1.0 - pole).powi(2) / away(pole).max(1.0e-12);
    low * 0.5 * (1.0 + blocking) * (away(1.0) / away(blocking).max(1.0e-12)).sqrt()
}

/// The mouth pressure at which a buzz that the tube returns `gain` of neither grows nor dies.
///
/// With the lips standing steadily apart at the pressure `a` across them, a small swing of the
/// pressure reflects from them as `(1 - gK) / (1 + gK)`, where `g = area * sqrt(a)` is how
/// readily the air answers and `K` is one half, for the air's own law, and the lips' answer at
/// the note, which they are tuned a fixed share under. Lips pushed past their resonance give
/// `K` a negative real part, so they send back more than they get; the threshold is where that
/// makes up for `gain`, a quadratic in `g`. The phase is not part of it, because the tube's
/// length is moved until the note closes on itself.
///
/// Zero when no pressure would do: the instrument is then left as it is.
fn threshold(gain: f32, tuning: f32, q: f32, area: f32) -> f32 {
    let ratio = tuning.max(1.0e-3).recip();
    let (stiff, damped) = (1.0 - ratio * ratio, ratio / q.max(1.0e-3));
    let size = (stiff * stiff + damped * damped).max(1.0e-9);
    let (real, imaginary) = (0.5 + stiff / size, -damped / size);
    let square = real * real + imaginary * imaginary;
    let power = gain.clamp(1.0e-3, 0.999_9).powi(2);
    let half = -real * (1.0 + power) / (1.0 - power);
    let root = half * half - square;
    if half <= 0.0 || root < 0.0 {
        return 0.0;
    }
    // The smaller root, written so that it does not subtract two numbers nearly equal.
    let answer = 1.0 / (half + root.sqrt());
    (answer / area.max(1.0e-3)).powi(2) * (1.0 + answer)
}

/// Mouth pressure for a `breath` from nothing to one, and to a little over.
///
/// Breath is heard in decibels: each step of it is a like step of loudness. Under
/// [`SOFT_BREATH`] it heads for no less than `floor`, which the note needs to keep going.
fn mouth_pressure(softest: f32, hardest: f32, floor: f32, breath: f32) -> f32 {
    let voiced = |breath: f32| softest * (hardest / softest).powf(breath);
    let soft = voiced(SOFT_BREATH);
    if breath >= SOFT_BREATH || floor <= softest {
        // A note whose threshold is over the soft breath itself never gets less than it.
        return voiced(breath).max(floor);
    }
    floor * (soft.max(floor) / floor).powf(breath / SOFT_BREATH)
}

/// Samples by which the bell's two low-pass stages and the blocking high-pass, together,
/// delay a sinusoid turning `turn` radians a sample.
fn loop_delay(pole: f32, blocking: f32, turn: f32) -> f32 {
    let turn = turn.max(1.0e-4);
    let (sine, cosine) = turn.sin_cos();
    // Each low-pass stage lags by the angle of 1 - pole·e^{-iω}.
    let low = (pole * sine).atan2(1.0 - pole * cosine);
    // The high-pass (1 - e^{-iω}) / (1 - b·e^{-iω}) leads by a quarter turn less half the
    // step, less the lag of its pole.
    let lead = 0.5 * (PI - turn) - (blocking * sine).atan2(1.0 - blocking * cosine);
    (2.0 * low - lead) / turn
}

impl Brass {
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
        let litres = flow * settings.bore().litres * seconds;
        let asked = self.performance.speaking() > 0.0;
        let air = self
            .lungs
            .blow(index, litres, settings.lungs, asked, seconds);
        voice.support = air.support;
        air.again
    }

    /// The player's fingers set `note`. A trombone's slide makes no knock; the others' valves
    /// do.
    fn finger(&mut self, index: usize, note: &Note) {
        let valves = (self.settings.instrument != TROMBONE).then_some(VALVES);
        let level = KEY_LEVEL * self.settings.key_noise;
        let player = self.lungs.player(index);
        self.fingers
            .finger(player, note.pitch, valves, level, note.pan, note.seed);
    }

    fn oversampling(&self, quality: Quality) -> usize {
        if quality == Quality::Draft || self.rate >= 88_200.0 {
            1
        } else if quality == Quality::High {
            4
        } else {
            2
        }
    }

    fn conduct(&mut self, index: usize, start: bool) {
        let (settings, rate, performance) = (self.settings, self.rate, self.performance);
        let expression = self.expression;
        let bore = settings.bore();
        let Some(voice) = self.voices.get_mut(index) else {
            return;
        };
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
            let glide_tau = if performance.portamento { 0.02 } else { 0.003 };
            voice.pitch +=
                (target - voice.pitch) * (1.0 - (-1.0 / (glide_tau * ticks_per_second)).exp());
        }
        let seconds = voice.spoke as f32 / ticks_per_second;
        let settled = ((seconds - 0.3) / 0.4).clamp(0.0, 1.0);
        // Brass vibrato blends breath-pressure/timbre warmth with a controlled lip pitch sway.
        let pitch_depth = (settings.vibrato * 9.0 + performance.modulation * 18.0) * settled;
        let vib_amount = (settings.vibrato + performance.modulation * 1.4) * settled;
        voice.vibrato = (voice.vibrato + voice.vibrato_rate / ticks_per_second).fract();
        let vib_wave = (TAU * voice.vibrato).sin();
        voice.drift += (voice.noise.next() * 1.5 - voice.drift) * 0.02;
        let cents = voice.drift + pitch_depth * vib_wave;
        let fundamental = hertz(voice.pitch + cents / 100.0).clamp(LOWEST_HZ, internal * 0.1);
        // The lips pull the note; the player hears by how much and lips it back.
        if voice.level > 1.0e-4 {
            let gain = dial(dials::BRASS_TRIM_GAIN, TRIM_GAIN);
            voice
                .ear
                .correct(&mut voice.trim, voice.aim, gain, TRIM_LIMIT, internal);
        }
        voice.aim = fundamental;
        voice.ear.tune(fundamental, 0.5, internal);
        // The Breath Pressure control's middle plays a full velocity at the breath the
        // instrument is voiced for; its top blows past that.
        let breath_mod = 1.0 + (0.10 * vib_amount).min(0.22) * vib_wave;
        let breath = 2.0
            * settings.pressure
            * (0.15 + 0.85 * voice.velocity)
            * (0.62 + 0.38 * expression)
            * performance.breath.clamp(0.0, 1.0)
            * breath_mod;
        let brisk_attack = settings.attack * (1.0 - 0.42 * voice.agility);
        let (roll, attack) = if settings.flutter {
            let rolls = super::FLUTTER_HZ + 2.0 * (voice.vibrato_rate - 5.0);
            (
                super::flutter(seconds, rolls, FLUTTER),
                brisk_attack.min(super::FLUTTER_TURN),
            )
        } else {
            (1.0, brisk_attack)
        };
        let time = if voice.held && voice.support > 0.0 {
            attack
        } else {
            (settings.release * 0.3).max(0.004)
        };
        let bell_hz = dial(dials::BRASS_BELL_HZ, bore.bell_hz);
        let corner = bell_hz.max(3.0 * fundamental);
        let pole = lowpass_pole(corner, internal);
        let blocking = lowpass_pole((fundamental * 0.125).min(20.0), internal);
        // The walls take more of a long narrow tube's round trip than of a short wide one's.
        let reflection = 1.0 - bore.loss * (110.0 / fundamental).sqrt().clamp(0.5, 2.0);
        let tuning = dial(dials::BRASS_LIP_TUNING, bore.lip_tuning);
        let lip_q = dial(dials::BRASS_LIP_Q, bore.lip_q);
        let area = dial(dials::BRASS_LIP_AREA, bore.lip_area);
        let returned = reflection * loop_gain(pole, blocking, TAU * fundamental / internal);
        let (softest, hardest) = (
            dial(dials::BRASS_SOFTEST, bore.softest),
            dial(dials::BRASS_HARDEST, bore.hardest),
        );
        let floor = SPEAKING_MARGIN * threshold(returned, tuning, lip_q, area);
        let mouth = mouth_pressure(softest, hardest, floor, breath.clamp(0.0, 1.25));
        // A player starts a note with more breath than it is held with, and lets it settle:
        // lips barely over the pressure that sets them going take a long time to get there.
        let kick = 1.0
            + dial(dials::BRASS_KICK, KICK)
                * (-seconds / dial(dials::BRASS_KICK_SECONDS, KICK_SECONDS)).exp();
        let speaking = performance.speaking();
        // A player running out of air still keeps the note over what it needs to go on: what
        // gives way is how far over, and the buzz stops when there is no breath at all.
        let supported = if voice.support > 0.0 {
            let least = floor.min(mouth);
            least + (mouth - least) * voice.support
        } else {
            0.0
        };
        let sound = settings.radiation(voice.pitch, breath);
        // Moving the arrival time abruptly piles samples up into a false
        // wavefront. Glide to the new travel time over one control tick.
        let steepening = dial(dials::BRASS_STEEPENING, bore.steepening)
            * sound.steepness
            * settings.brassiness
            * 2.0
            * internal;
        if start || voice.delay == 0.0 {
            voice.steepening = steepening;
        }
        voice.wind = Wind {
            mouth: if voice.held {
                supported * kick * roll * speaking
            } else {
                0.0
            },
            ramp: 1.0 - (-1.0 / (time.max(0.001) * internal)).exp(),
            noise: settings.noise * 0.6,
            hiss_step: 1.0 - lowpass_pole(5_500.0, internal),
            pole,
            blocking,
            reflection,
            lip_turn: TAU * tuning * fundamental / internal,
            lip_damping: TAU * tuning * fundamental / internal / lip_q,
            area,
            settle: 1.0 - lowpass_pole(fundamental * 0.25, internal),
            bell: Biquad::highpass(
                bell_hz * sound.corner.exp2(),
                dial(dials::BRASS_BELL_Q, bore.bell_q) * sound.resonance.exp2(),
                internal,
            ),
            steepening_step: (steepening - voice.steepening) / (TICK * voice.oversampling) as f32,
            air: lowpass_pole(
                dial(dials::BRASS_AIR_HZ, bore.air_hz) * sound.air.exp2(),
                internal,
            ),
            gain: sound.level * bore.level * (REGISTER_HZ / fundamental).powf(0.3).clamp(0.4, 2.5),
        };
        // The loop is one period of the note, less what its filters take, moved by what the
        // lips were heard to pull.
        let played = fundamental * (-voice.trim / 1200.0).exp2();
        let wanted = (internal / played - loop_delay(pole, blocking, TAU * played / internal))
            .clamp(4.0, voice.bore.reach());
        if start || voice.delay == 0.0 {
            voice.delay = wanted;
            voice.delay_step = 0.0;
        } else {
            voice.delay_step = (wanted - voice.delay) / (TICK * voice.oversampling) as f32;
        }
    }
}

impl Engine for Brass {
    fn prepare(&mut self, rate: f32, voices: usize) {
        self.rate = rate;
        let internal = if rate >= 88_200.0 { rate } else { rate * 4.0 };
        let longest = (internal / LOWEST_HZ).ceil() as usize;
        self.voices = (0..voices)
            .map(|_| {
                let mut voice = Voice::default();
                voice.bore.prepare(longest);
                voice.trace.prepare(longest);
                voice.carry.prepare();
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
            voice.level = 0.0;
            voice.noise = Noise::default();
        }
        self.lungs.reset();
        self.fingers.reset();
        self.expression = self.performance.expression;
    }

    fn configure(&mut self, params: &ParamBank) {
        let previous = (self.settings.instrument, self.settings.mute);
        self.settings = Settings {
            instrument: params.at(P_INSTRUMENT).round().clamp(0.0, 3.0) as usize,
            pressure: params.at(P_PRESSURE),
            brassiness: params.at(P_BRASSINESS),
            noise: params.at(P_NOISE),
            attack: params.at(P_ATTACK),
            release: params.at(P_RELEASE),
            vibrato: params.at(P_VIBRATO),
            flutter: params.at(P_TECHNIQUE) >= 0.5,
            lungs: (params.at(P_BREATHING) >= 0.5).then(|| params.at(P_LUNGS)),
            key_noise: params.at(P_KEY_NOISE),
            mute: params.at(P_MUTE).round().clamp(0.0, 3.0) as usize,
        };
        if previous != (self.settings.instrument, self.settings.mute) {
            for voice in &mut self.voices {
                voice.blocker = self.settings.output_highpass(self.rate);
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
        if !note.stolen {
            voice.clear();
        }
        voice.slurred = note.stolen;
        voice.key = note.pitch;
        voice.velocity = note.velocity;
        voice.oversampling = oversampling;
        voice.sounding = true;
        voice.held = true;
        voice.pan = note.pan;
        voice.pan_now = note.pan * width;
        voice.mute.open();
        voice.age = 0;
        voice.spoke = 0;
        voice.blown = 0.0;
        voice.support = support;
        voice.agility = agility;
        voice.level = 1.0;
        for stage in &mut voice.decimator {
            stage.reset();
        }
        voice.blocker = self.settings.output_highpass(rate);
        voice.noise.seed(note.seed);
        voice.vibrato = 0.0;
        voice.vibrato_rate = 4.8 + 0.6 * voice.noise.next().abs();
        let stolen = note.stolen;
        self.conduct(index, true);
        if let Some(voice) = self.voices.get_mut(index).filter(|_| !stolen) {
            voice.gain = voice.wind.gain;
            voice.mouth = 0.30 * voice.agility * voice.wind.mouth;
            voice.tongue();
        }
    }

    fn glide(&mut self, index: usize, note: &Note) -> bool {
        let Some(voice) = self.voices.get_mut(index) else {
            return false;
        };
        if !voice.sounding {
            return false;
        }
        if (note.pitch - voice.key).abs() >= 0.5 {
            voice.ear.clear();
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
            let follow = 1.0 - (-1.0 / (0.02 * self.rate / TICK as f32)).exp();
            self.expression += (self.performance.expression - self.expression) * follow;
            let seconds = TICK as f32 / self.rate;
            self.lungs.tick();
            let breath = INHALE_LEVEL * self.settings.noise / DEFAULT_NOISE;
            let (lungs, capacity) = (&self.lungs, self.settings.lungs);
            self.fingers.tick(lungs, capacity, seconds, breath);
            for index in 0..self.voices.len() {
                if !self.voices[index].sounding {
                    continue;
                }
                let voice = &mut self.voices[index];
                voice.age += 1;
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
                    self.voices[index].tongue();
                }
            }
        }
        for voice in self.voices.iter_mut().filter(|voice| voice.sounding) {
            let target = voice.pan * width;
            for (to_mid, to_side) in mid.iter_mut().zip(side.iter_mut()).take(frames) {
                let heard = if voice.oversampling == 4 {
                    let (s0, s1) = (voice.step(), voice.step());
                    let first = voice.decimator[1].process(s0, s1);
                    let (s2, s3) = (voice.step(), voice.step());
                    let second = voice.decimator[1].process(s2, s3);
                    voice.decimator[0].process(first, second)
                } else if voice.oversampling == 2 {
                    let first = voice.step();
                    let second = voice.step();
                    voice.decimator[0].process(first, second)
                } else {
                    voice.step()
                };
                voice.gain += (voice.wind.gain - voice.gain) * self.pan_step;
                let heard = voice.blocker.next(heard) * voice.mute.next() * DRIVE * voice.gain;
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
        // How far apart the lips stand.
        picture.excitation = voice.lips.clamp(0.0, 2.0);
        // Pressure along the tube is the wave going down plus the wave coming back, which at
        // a place `x` of the way along left the mouthpiece `x` and `2 - x` half-trips ago.
        let delay = voice.delay.max(4.0);
        let count = picture.points.len();
        for (at, point) in picture.points.iter_mut().enumerate() {
            let x = at as f32 / (count - 1) as f32;
            let down = voice.bore.read(2.0 + x * delay * 0.5);
            let back = voice.bore.read(delay - x * delay * 0.5);
            *point = (down + back) * DISPLAY;
        }
        picture.modes = [0.0; auris_core::motion::MOTION_MODES];
        // The lips through one period: shut, pushed apart, swinging back to touch.
        let reach = voice.bore.reach() - 2.0;
        let period = delay.min(reach).max(4.0);
        let leaving = |back: f32| voice.bore.read(back.max(2.0));
        for (index, sample) in picture.scope.iter_mut().enumerate() {
            let back = period * (1.0 - index as f32 / MOTION_SCOPE as f32);
            *sample = voice.trace.read(back.max(2.0)).clamp(0.0, 4.0);
        }
        harmonics(
            |along| leaving(period * (1.0 - along)) * DISPLAY,
            &mut picture.partials,
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_air_through_the_lips_obeys_its_law_at_the_pressure_it_leaves() {
        for unloaded in [-0.8_f32, -0.05, 0.0, 0.02, 0.4, 1.3] {
            for gap in [0.0_f32, 0.2, 1.0, 3.0] {
                let flow = lip_flow(gap, unloaded);
                let across = unloaded - flow;
                let law = gap * across.abs().sqrt() * across.signum();
                assert!(
                    (flow - law).abs() < 1.0e-4,
                    "gap {gap} unloaded {unloaded}: {flow} against {law}"
                );
            }
        }
    }

    #[test]
    fn a_rising_wave_steepens_into_a_front_on_its_way_to_the_bell() {
        // A pressure rising over twenty samples, each carried faster the higher it stands:
        // the top catches up with the foot and they arrive nearly together.
        let rise = |steepening: f32| {
            let mut carry = Carry::default();
            carry.prepare();
            let heard: Vec<f32> = (0..200)
                .map(|n| {
                    let value = ((n as f32 - 50.0) / 20.0).clamp(0.0, 1.0);
                    carry.step(value, 40.0 - steepening * value)
                })
                .collect();
            let first = heard.iter().position(|v| *v > 0.1).unwrap();
            let last = heard.iter().position(|v| *v > 0.9).unwrap();
            last - first
        };
        assert!((15..=17).contains(&rise(0.0)), "{}", rise(0.0));
        assert!(rise(18.0) <= 3, "{}", rise(18.0));
        // A crest can catch what is ahead of it but never pass it: a wave that would have
        // folded over arrives as one jump.
        assert!(rise(30.0) <= 1, "{}", rise(30.0));
    }

    #[test]
    fn the_threshold_is_where_a_held_note_starts_to_keep_itself_going() {
        // Against the least steady breath each of these notes was found to live on, by
        // bisection: notes under, at and over a third of the bell's corner.
        for (instrument, pitch, found) in [
            (0, 60, 0.029),
            (0, 70, 0.119),
            (1, 45, 0.100),
            (1, 50, 0.203),
            (1, 55, 0.206),
            (1, 72, 0.161),
            (2, 60, 0.152),
            (3, 40, 0.032),
            (3, 55, 0.101),
        ] {
            let bore = Bore::of(instrument);
            let internal = 96_000.0;
            let hz = hertz(pitch as f32);
            let pole = lowpass_pole(bore.bell_hz.max(3.0 * hz), internal);
            let blocking = lowpass_pole((hz * 0.125).min(20.0), internal);
            let walls = 1.0 - bore.loss * (110.0 / hz).sqrt().clamp(0.5, 2.0);
            let gain = walls * loop_gain(pole, blocking, TAU * hz / internal);
            let told = threshold(gain, bore.lip_tuning, bore.lip_q, bore.lip_area);
            assert!(
                (0.85..1.05).contains(&(told / found)),
                "instrument {instrument} MIDI {pitch}: told {told}, found {found}"
            );
        }
    }

    #[test]
    fn the_floor_raises_only_the_breaths_under_the_softest_the_instruments_are_fitted_at() {
        let voiced = |breath: f32| 0.075 * (1.58_f32 / 0.075).powf(breath);
        for breath in [SOFT_BREATH, 0.405, 0.7, 1.0, 1.25] {
            assert_eq!(mouth_pressure(0.075, 1.58, 0.23, breath), voiced(breath));
        }
        // Under a floor it never needs, the softest breath is the instrument's own.
        assert_eq!(mouth_pressure(0.075, 1.58, 0.05, 0.0), 0.075);
        // A softer breath is still a softer one, and none is under the floor.
        let mut last = 0.0;
        for step in 0..=40 {
            let mouth = mouth_pressure(0.075, 1.58, 0.23, step as f32 * 0.02);
            assert!(mouth >= 0.23 * 0.999 && mouth > last, "{step}: {mouth}");
            last = mouth;
        }
        // A floor over the soft breath is kept to all the way.
        assert!(mouth_pressure(0.075, 1.58, 0.5, 0.41) >= 0.5);
    }

    #[test]
    fn the_loop_delay_of_its_filters_is_what_they_lag_by() {
        // Against the filters themselves, run on a sinusoid until it settles.
        let internal = 96_000.0_f32;
        for hz in [60.0_f32, 233.0, 700.0] {
            let pole = lowpass_pole(1_200.0_f32.max(3.0 * hz), internal);
            let blocking = lowpass_pole((hz * 0.125).min(20.0), internal);
            let turn = TAU * hz / internal;
            let (mut a, mut b, mut input, mut held) = (0.0_f32, 0.0_f32, 0.0_f32, 0.0_f32);
            let (mut re, mut im, mut in_re, mut in_im) = (0.0_f64, 0.0_f64, 0.0_f64, 0.0_f64);
            let total = (internal * 4.0) as usize;
            for n in 0..total {
                let x = (turn * n as f32).sin();
                a += (1.0 - pole) * (x - a);
                b += (1.0 - pole) * (a - b);
                held = 0.5 * (1.0 + blocking) * (b - input) + blocking * held;
                input = b;
                if n > total / 2 {
                    let phase = f64::from(turn) * n as f64;
                    re += f64::from(held) * phase.cos();
                    im += f64::from(held) * phase.sin();
                    in_re += f64::from(x) * phase.cos();
                    in_im += f64::from(x) * phase.sin();
                }
            }
            // A sinusoid lagging by `d` reads as an angle `d` greater against sines and cosines.
            let lag = (im.atan2(re) - in_im.atan2(in_re)).rem_euclid(std::f64::consts::TAU);
            let lag = if lag > std::f64::consts::PI {
                lag - std::f64::consts::TAU
            } else {
                lag
            };
            let measured = lag / f64::from(turn);
            let predicted = f64::from(loop_delay(pole, blocking, turn));
            assert!(
                (measured - predicted).abs() < 0.05,
                "{hz} Hz: measured {measured} predicted {predicted}"
            );
        }
    }
}
