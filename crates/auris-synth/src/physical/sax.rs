//! The saxophones: one cane reed on a wide mouthpiece, driving a wide cone of brass.
//!
//! A saxophone is a clarinet's exciter on an oboe's resonator, and is neither. The reed is a
//! single one, broad and soft, and it closes by rolling itself along the curve of the
//! mouthpiece's facing rather than by snapping flat: blown softly it never quite shuts and the
//! note is nearly round, and blown hard it slaps the rail once a period, which cuts the wave
//! off sharply and is where the horn's edge comes from. The body is a cone, so the note is the
//! one whose *half* wavelength fits and every harmonic is there, the even as strong as the odd.
//!
//! What makes it a cone at the reed is the apex that is missing. A maker replaces it with the
//! chamber of the mouthpiece, whose volume is the volume cut away; at the reed that is a short
//! second tube beside the long one. The reed drives both at once, the two trips together make
//! one period, and the pressure in the mouthpiece is Helmholtz's: high for the long trip, and
//! low — the reed against the rail — for the short one. How short, against the period, is what
//! sets the balance of the first five or six harmonics.
//!
//! A row of wide open holes and a flared bell let the sound out. They send back what is low and
//! radiate what is high, and the size of them against the wavelength gives each horn the broad
//! resonance it is known by: the alto's singing kilohertz, the tenor's chest under it.
//!
//! The reed is taken to follow the pressure at once, as the other reeds' is; the pitch is then
//! the bore's, and what the reed still pulls it by is heard by the player's ear and taken out.

use std::f32::consts::{PI, TAU};

use auris_core::motion::{MOTION_SCOPE, MotionVoice};
use auris_core::{ParamDescriptor, ParamUnit};
use auris_dsp::{Biquad, BiquadCoefficients, DcBlocker};

use super::keywork::{Fingers, PADS};
use super::reeds::admittance;
use super::waveguide::{Decimator, Ear, Line, Noise, lowpass_delay, lowpass_gain, lowpass_pole};
use super::{Declick, Engine, Mute, Note, Performance, Quality, TICK, harmonics, hertz};
use crate::ParamBank;
use crate::lungs::{self, Lungs};

const P_PRESSURE: u32 = 0;
const P_REED: u32 = 1;
const P_NOISE: u32 = 2;
const P_ATTACK: u32 = 3;
const P_RELEASE: u32 = 4;
const P_VIBRATO: u32 = 5;
const P_LEGATO: u32 = 6;
const P_TECHNIQUE: u32 = 7;
const P_INSTRUMENT: u32 = 8;
const P_BREATHING: u32 = 9;
const P_LUNGS: u32 = 10;
const P_KEY_NOISE: u32 = 11;

/// The instruments, in parameter-value order.
const INSTRUMENTS: &[std::borrow::Cow<'static, str>] = &[
    std::borrow::Cow::Borrowed("Alto"),
    std::borrow::Cow::Borrowed("Tenor"),
    std::borrow::Cow::Borrowed("Soprano"),
    std::borrow::Cow::Borrowed("Baritone"),
];

/// The ways of playing, in parameter-value order.
const TECHNIQUES: &[std::borrow::Cow<'static, str>] = &[
    std::borrow::Cow::Borrowed("Normal"),
    std::borrow::Cow::Borrowed("Growl"),
    std::borrow::Cow::Borrowed("Subtone"),
];

/// How the player's throat and lips are set.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum Technique {
    /// The lips firm and the throat open.
    #[default]
    Normal,
    /// The player hums into the horn while blowing it.
    Growl,
    /// The jaw dropped and the lip laid far along a reed that barely beats.
    Subtone,
}

/// A resonance of the body and its holes: where, how sharp, and its decibels at the softest
/// and the hardest breath.
#[derive(Clone, Copy, Debug)]
struct Formant {
    hz: f32,
    q: f32,
    soft: f32,
    loud: f32,
}

/// What sets one saxophone apart from another.
#[derive(Clone, Copy, Debug)]
struct Horn {
    /// The note at which the missing apex of the cone is a whole period long.
    tip_hz: f32,
    /// Where the open holes and the bell stop sending the sound back.
    lattice_hz: f32,
    /// How wide the reed's gap is at rest, against the bore's impedance, at the middle of the
    /// Reed Stiffness control.
    embouchure: f32,
    /// The broad resonance the horn sings with, and the one above that it cuts with.
    body: Formant,
    edge: Formant,
    /// What the air and the brass's walls leave of the top of what is radiated.
    air_hz: f32,
    /// The middle of the horn's written range, where its level is measured from.
    register_hz: f32,
    /// Gain that brings it to the loudness of the others in its own register.
    level: f32,
    /// Litres a second that a unit of flow through the reed is.
    litres: f32,
}

impl Horn {
    const fn of(instrument: usize) -> Self {
        match instrument {
            1 => Self {
                tip_hz: 1_150.0,
                lattice_hz: 1_650.0,
                embouchure: 0.56,
                body: Formant {
                    hz: 520.0,
                    q: 1.0,
                    soft: 0.0,
                    loud: 3.5,
                },
                edge: Formant {
                    hz: 1_800.0,
                    q: 1.15,
                    soft: -10.5,
                    loud: 6.8,
                },
                air_hz: 4_400.0,
                register_hz: 262.0,
                level: 1.005,
                litres: 3.0,
            },
            2 => Self {
                tip_hz: 2_300.0,
                lattice_hz: 2_950.0,
                embouchure: 0.56,
                body: Formant {
                    hz: 960.0,
                    q: 1.05,
                    soft: 0.0,
                    loud: 3.5,
                },
                edge: Formant {
                    hz: 2_850.0,
                    q: 1.2,
                    soft: -10.5,
                    loud: 6.8,
                },
                air_hz: 5_800.0,
                register_hz: 587.0,
                level: 0.924,
                litres: 3.0,
            },
            3 => Self {
                tip_hz: 760.0,
                lattice_hz: 1_100.0,
                embouchure: 0.56,
                body: Formant {
                    hz: 310.0,
                    q: 1.0,
                    soft: 0.0,
                    loud: 3.5,
                },
                edge: Formant {
                    hz: 1_250.0,
                    q: 1.1,
                    soft: -10.0,
                    loud: 6.8,
                },
                air_hz: 3_500.0,
                register_hz: 147.0,
                level: 1.036,
                litres: 3.0,
            },
            _ => Self {
                tip_hz: 1_600.0,
                lattice_hz: 2_350.0,
                embouchure: 0.56,
                body: Formant {
                    hz: 760.0,
                    q: 1.05,
                    soft: 0.0,
                    loud: 3.5,
                },
                edge: Formant {
                    hz: 2_300.0,
                    q: 1.15,
                    soft: -10.5,
                    loud: 6.8,
                },
                air_hz: 5_000.0,
                register_hz: 392.0,
                level: 1.0,
                litres: 3.0,
            },
        }
    }
}

impl Default for Horn {
    fn default() -> Self {
        Self::of(0)
    }
}

/// What the open end of the missing apex sends back of a trip along it.
const TIP_REFLECTION: f32 = 0.998;
/// The least and the most of a period the missing apex takes. The body is not a straight cone but
/// a parabolic one, narrower at the neck than its bell promises, so a long wave finds more of it
/// missing than a short one does; and the highest notes would otherwise give it all they have.
const TIP_LEAST: f32 = 0.15;
const TIP_SHARE: f32 = 0.3;
/// What a round trip of the bore keeps, before the holes take their share.
const WALL: f32 = 0.99;
/// How much of a period's measured error the player takes out at once, and the most they move
/// the note by, in cents.
const TRIM_GAIN: f32 = 0.35;
const TRIM_LIMIT: f32 = 150.0;
/// Where the breath's roughness begins, in multiples of the note. Air through a slit half a
/// millimetre high is rough at kilohertz, not at the pitch of the note: left whole, the part of
/// it around the note played the reed itself, and a soft high note, which has little of its own
/// to hold it steady, came and went by ten decibels.
pub(super) const STEADY: f32 = 3.0;
/// How wide the ear's resonator is, as a share of the note.
const EAR_WIDTH: f32 = 0.12;
/// How much of the settled wave the tongue's release rings the bore with, in how many of its
/// harmonics, and the attack at which it does: a note swelled into is hardly tongued at all.
const SEED: f32 = 0.6;
const SEED_HARMONICS: usize = 6;
const SEED_ATTACK: f32 = 0.035;
/// How much sooner than the breath reaches its height the reed is heard at its own.
const ONSET: f32 = 0.35;
/// Lowest note the bore is long enough for.
const LOWEST_HZ: f32 = 20.0;
/// Scale of bore pressure in the picture a frontend draws.
const DISPLAY: f32 = 0.03;
/// Scale of what the instrument radiates.
const DRIVE: f32 = 2.2;

/// How far the facing curves away under the reed at the softest breath and at the hardest: how
/// gradually the reed closes, in units of the pressure that would shut a flat one.
const LAY_SOFT: f32 = 1.05;
const LAY_HARD: f32 = 0.035;
/// How far over the pressure a note needs to sound a breath blows: at none, what a full one
/// adds, and the power of the breath it goes as.
const OVER_LEAST: f32 = 0.05;
const OVER: f32 = 0.10;
const OVER_LAW: f32 = 1.6;
/// How far open the lips leave the reed at the softest breath.
const PINCH: f32 = 0.10;
/// How much of the pressure a note first sounds at is already behind the tongue as it lets go.
const TONGUED: f32 = 0.93;
/// The least a player blows over the threshold as a note starts, and the seconds that eases
/// over.
const KICK: f32 = 0.10;
const KICK_SECONDS: f32 = 0.08;

/// Where the top of the sound begins to fall away at the softest breath and at the hardest,
/// against the horn's own: a reed that slaps the rail throws more of it out.
const AIR_SOFT: f32 = 0.4;
const AIR_HARD: f32 = 1.5;

/// Where the breath's roughness falls away, in hertz, and how rough it is with the Breath
/// Noise control all the way up.
const ROUGH_HZ: f32 = 2_200.0;
const ROUGH: f32 = 1.3;
/// The breath noise control's default, against which a breath drawn in is heard.
const DEFAULT_NOISE: f32 = 0.14;
/// How loud a breath drawn in is at the default breath noise.
const INHALE_LEVEL: f32 = 0.012;
/// How loud a pad landing on its hole is at the Key Noise control's top. A saxophone's pads are
/// a hand's breadth across at the bell, and are heard.
const KEY_LEVEL: f32 = 0.03;
const KEY_NOISE: f32 = 0.25;
/// How much of the air the hardest breath takes the softest does.
const EASIEST: f32 = 0.35;

/// Beats a second of a growling throat at the middle of the horn's range, and the power of the
/// note it follows: a hum is held low and only leans after the melody, which is why it never
/// falls into tune with it.
const GROWL_HZ: f32 = 72.0;
const GROWL_TRACK: f32 = 0.18;
/// How much of the loudness the vocal cords take at each beat. The pressure they take from under
/// the reed is all the breath has over what the note needs and [`GROWL_UNDER`] of that need: any
/// more, and the reed would stop at every beat and have to start again.
const GROWL_DEPTH: f32 = 0.45;
const GROWL_UNDER: f32 = 0.05;
/// How much louder than an open throat's the loudest of each beat is, and the seconds the hum
/// takes to come in.
const GROWL_LOUDER: f32 = 1.7;
const GROWL_SECONDS: f32 = 0.09;

pub(super) fn descriptors() -> Vec<ParamDescriptor> {
    vec![
        ParamDescriptor::percent(P_PRESSURE, "pressure", "Breath Pressure", 0.55),
        ParamDescriptor::percent(P_REED, "reed_stiffness", "Reed Stiffness", 0.48),
        ParamDescriptor::percent(P_NOISE, "breath_noise", "Breath Noise", DEFAULT_NOISE),
        ParamDescriptor::new(P_ATTACK, "attack", "Attack", 0.005, 0.4, 0.035)
            .with_unit(ParamUnit::Seconds),
        ParamDescriptor::new(P_RELEASE, "release", "Release", 0.01, 0.5, 0.07)
            .with_unit(ParamUnit::Seconds),
        ParamDescriptor::new(P_VIBRATO, "vibrato", "Vibrato", 0.0, 0.5, 0.10)
            .with_unit(ParamUnit::Semitones),
        ParamDescriptor::toggle(P_LEGATO, "legato", "Legato", false),
        ParamDescriptor::new(P_TECHNIQUE, "technique", "Technique", 0.0, 2.0, 0.0)
            .with_choices(TECHNIQUES),
        ParamDescriptor::new(P_INSTRUMENT, "instrument", "Instrument", 0.0, 3.0, 0.0)
            .with_choices(INSTRUMENTS),
        lungs::breathing(P_BREATHING, true),
        lungs::capacity(P_LUNGS),
        ParamDescriptor::percent(P_KEY_NOISE, "key_noise", "Key Noise", KEY_NOISE),
    ]
}

#[derive(Clone, Copy, Debug, Default)]
struct Settings {
    pressure: f32,
    reed: f32,
    noise: f32,
    attack: f32,
    release: f32,
    /// Semitones the note sways either way.
    vibrato: f32,
    technique: Technique,
    horn: Horn,
    /// Litres a chest holds that a player can use, when they have to breathe.
    lungs: Option<f32>,
    key_noise: f32,
}

/// What a voice needs for one control tick.
#[derive(Clone, Copy, Debug, Default)]
struct Wind {
    /// Mouth pressure the player is heading for, as a fraction of what shuts the reed.
    mouth: f32,
    ramp: f32,
    /// Half of how wide the reed's gap is at rest: the two tubes share what it lets in.
    embouchure: f32,
    /// How gradually the reed rolls shut along its facing.
    lay: f32,
    noise: f32,
    /// Pole of the low-pass the breath's roughness is drawn through, and of the one that takes
    /// its slow part back out.
    rough: f32,
    slow: f32,
    /// Pole of each of the two stages in which the holes stop sending the wave back.
    pole: f32,
    /// Pole of the low-pass on what is radiated.
    air: f32,
    /// Turns of the growling throat a sample, how far the hum has come in, and the most of the
    /// pressure it stops.
    growl_step: f32,
    growl: f32,
    growl_stop: f32,
    gain: f32,
    /// How fast, a host sample, the reed comes away from the tongue.
    onset: f32,
    /// The mouth pressure the note first sounds at.
    threshold: f32,
    /// How hard the player blows, against the hardest.
    effort: f32,
}

#[derive(Clone, Debug)]
struct Voice {
    /// The wave on its way down the horn and back.
    bore: Line,
    /// The wave on its way along the missing apex, which the mouthpiece stands in for.
    tip: Line,
    /// How far open the reed has been, for the picture.
    trace: Line,
    delay: f32,
    delay_step: f32,
    tip_delay: f32,
    tip_step: f32,
    /// The player's ear, and the cents they play under the note to stay on it.
    ear: Ear,
    trim: f32,
    aim: f32,
    /// Two stages of the holes' reflection, as the reed meets what they sent back.
    low: [f32; 2],
    /// The same two stages where the wave meets the holes, half a trip sooner.
    out: [f32; 2],
    /// Signed square root of the pressure across the reed at the last sample: where the next
    /// sample's solution is looked for.
    across: f32,
    mouth: f32,
    air: [f32; 2],
    hiss: f32,
    /// The slow part of it, which the player steadies.
    sway: f32,
    /// Where the growling throat is in its beat.
    throat: f32,
    oversampling: usize,
    decimators: [Decimator; 2],
    blocker: DcBlocker,
    radiation: [Biquad; 2],
    gain: f32,
    /// How far the reed has come away from the tongue.
    onset: f32,
    /// What was sounding here when the voice was taken for this note.
    declick: Declick,
    last: f32,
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
    /// Flow through the reed summed over the internal samples since the last control tick.
    blown: f32,
    /// The share of the breath asked for that the player's chest keeps up.
    support: f32,
    agility: f32,
    level: f32,
}

impl Default for Voice {
    fn default() -> Self {
        Self {
            bore: Line::default(),
            tip: Line::default(),
            trace: Line::default(),
            delay: 0.0,
            delay_step: 0.0,
            tip_delay: 0.0,
            tip_step: 0.0,
            ear: Ear::default(),
            trim: 0.0,
            aim: 261.6,
            low: [0.0; 2],
            out: [0.0; 2],
            across: 0.0,
            mouth: 0.0,
            air: [0.0; 2],
            hiss: 0.0,
            sway: 0.0,
            throat: 0.0,
            oversampling: 1,
            decimators: std::array::from_fn(|_| Decimator::default()),
            blocker: DcBlocker::default(),
            radiation: [Biquad::default(); 2],
            gain: 0.0,
            onset: 0.0,
            declick: Declick::default(),
            last: 0.0,
            key: 60.0,
            slid: 60.0,
            pitch: 60.0,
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

/// How far open the reed stands, of its gap at rest, with a pressure `across` it in units of
/// what would shut one lying on a flat facing; and how fast that changes with the pressure.
///
/// The facing curves away from the reed by `lay`, so the reed rolls down it: the last of the
/// gap takes more and more pressure to close, and a slit is always left at the corners.
pub(super) fn aperture(lay: f32, across: f32) -> (f32, f32) {
    let left = 1.0 - across;
    let bend = (left * left + lay * lay).sqrt().max(1.0e-6);
    (0.5 * (left + bend), -0.5 * (1.0 + left / bend))
}

/// The air through the reed into each of the two tubes it drives, `embouchure` being half how
/// wide its gap is at rest and `unloaded` the pressure across it if no air moved at all.
///
/// The air goes as the gap and as the root of the pressure across it, and the bore answers it
/// with pressure of its own, so `x + flow(x) = unloaded`. In `s = sqrt(x)` that is smooth and
/// has one root, which Newton's method reaches from the nearer of the last sample's root and
/// the one there would be with no air moving. Returns the flow and the new `s`.
pub(super) fn reed_flow(embouchure: f32, lay: f32, unloaded: f32, guess: f32) -> (f32, f32) {
    let miss = |s: f32| {
        let (open, closing) = aperture(lay, s * s.abs());
        let slope = 2.0 * s.abs() + embouchure * (open + closing * 2.0 * s * s.abs());
        (s * s.abs() + embouchure * open * s - unloaded, slope)
    };
    let still = unloaded.abs().sqrt().copysign(unloaded);
    let guess = guess.clamp(-4.0, 4.0);
    let mut s = if miss(guess).0.abs() < miss(still).0.abs() {
        guess
    } else {
        still
    };
    for _ in 0..8 {
        let (off, slope) = miss(s);
        if off.abs() < 1.0e-6 {
            break;
        }
        s = (s - off / slope.max(1.0e-2)).clamp(-4.0, 4.0);
    }
    (embouchure * aperture(lay, s * s.abs()).0 * s, s)
}

/// The mouth pressure at which the reed gives back `needed`, what the two tubes lose of the
/// note: where a breath rising from nothing first sounds.
///
/// The air a reed lets in falls as the pressure across it rises past a third of what shuts it,
/// and how steeply it falls is how much it gives back. That grows all the way to the rail on a
/// flat facing and nearly so on a curved one, so the place is found by halving.
pub(super) fn threshold(embouchure: f32, lay: f32, needed: f32) -> f32 {
    let given = |across: f32| {
        let (open, closing) = aperture(lay, across);
        let root = across.sqrt();
        -embouchure * (open / (2.0 * root) + closing * root)
    };
    let (mut low, mut high) = (0.30_f32, 0.90_f32);
    for _ in 0..12 {
        let middle = 0.5 * (low + high);
        if given(middle) < needed {
            low = middle;
        } else {
            high = middle;
        }
    }
    0.5 * (low + high)
}

impl Voice {
    fn clear(&mut self) {
        self.bore.clear();
        self.tip.clear();
        self.trace.clear();
        self.radiation = [Biquad::default(); 2];
        self.delay = 0.0;
        self.tip_delay = 0.0;
        self.ear.clear();
        self.trim = 0.0;
        self.low = [0.0; 2];
        self.out = [0.0; 2];
        self.across = 0.0;
        self.mouth = 0.0;
        self.air = [0.0; 2];
        self.hiss = 0.0;
        self.sway = 0.0;
        self.throat = 0.0;
        self.drift = 0.0;
        for stage in &mut self.decimators {
            stage.reset();
        }
    }

    /// Lets the breath at the reed go: the pressure `poised` behind the tongue, and the wave its
    /// release rings the bore with, `strength` of the one the note will settle to.
    ///
    /// A cone's low notes have their harmonics more strongly resonant than their fundamentals,
    /// and a reed left to find its own way squeals on one of them; a tongue starts it at the
    /// note fingered. Where the pressure at the reed is Helmholtz's, high for the long trip and
    /// low for the short, the wave in the bore is the ramp that makes it so: falling evenly
    /// through the period and jumping back once, as a bowed string's does. The first few of its
    /// harmonics are enough to start from.
    fn tongue(&mut self, poised: f32, strength: f32) {
        self.mouth = poised;
        self.onset = 0.0;
        let period = (self.delay + self.tip_delay).max(4.0);
        let share = (self.tip_delay / period).max(0.05);
        let height = strength * self.wind.mouth / (PI * share);
        let samples = (period.ceil() as usize + 4).min(self.bore.reach() as usize);
        let (turn_sine, turn_cosine) = (TAU / period).sin_cos();
        let (mut sine, mut cosine) = (0.0_f32, 1.0_f32);
        for _ in 0..samples {
            // The sines of the harmonics, each from the two below it.
            let (mut below, mut this, mut ramp) = (0.0_f32, sine, 0.0_f32);
            for n in 1..=SEED_HARMONICS {
                let taper = 1.0 - n as f32 / (SEED_HARMONICS + 1) as f32;
                ramp += taper * this / n as f32;
                (below, this) = (this, 2.0 * cosine * this - below);
            }
            self.bore.write(height * ramp);
            (sine, cosine) = (
                sine * turn_cosine + cosine * turn_sine,
                cosine * turn_cosine - sine * turn_sine,
            );
        }
    }

    /// One internal sample. Returns what leaves the horn.
    #[inline]
    fn step(&mut self) -> f32 {
        let wind = self.wind;
        self.delay += self.delay_step;
        self.tip_delay += self.tip_step;
        let back = self.bore.read(self.delay);
        // The same wave half a trip sooner, as it reaches the open holes.
        let arriving = self.bore.read(self.delay * 0.5);
        let [first, second] = &mut self.low;
        *first += (1.0 - wind.pole) * (back - *first);
        *second += (1.0 - wind.pole) * (*first - *second);
        // The holes send the low part of the wave back upside down.
        let returning = -WALL * *second;
        self.mouth += (wind.mouth - self.mouth) * wind.ramp;
        let (mut mouth, mut let_past) = (self.mouth, 1.0);
        if wind.growl > 0.0 {
            // The vocal cords let the breath past in pulses: open for most of the beat, and
            // shut quickly.
            self.throat += wind.growl_step;
            if self.throat >= 1.0 {
                self.throat -= 1.0;
            }
            let turn = TAU * self.throat;
            let shut = 0.5 - 0.5 * (turn + 0.5 * turn.sin()).cos();
            mouth -= wind.growl * wind.growl_stop * shut;
            let_past += wind.growl * (GROWL_LOUDER * (1.0 - GROWL_DEPTH * shut) - 1.0);
        }
        // Air through a narrow slit is turbulent: the breath in the tone.
        self.hiss += (1.0 - wind.rough) * (self.noise.next() - self.hiss);
        self.sway += (1.0 - wind.slow) * (self.hiss - self.sway);
        let gap = wind.embouchure * (1.0 + wind.noise * (self.hiss - self.sway)).max(0.0);
        // The horn and the missing apex meet at the reed, and the air it lets in divides between
        // them: the pressure there is what both send back and half the flow.
        let tip = -TIP_REFLECTION * self.tip.read(self.tip_delay);
        let unloaded = mouth - returning - tip;
        let (half, across) = reed_flow(gap, wind.lay, unloaded, self.across);
        self.across = across;
        self.blown += 2.0 * half;
        self.bore.write(tip + half);
        self.tip.write(returning + half);
        self.ear.hear(returning + tip + half);
        self.trace
            .write(aperture(wind.lay, across * across.abs()).0);
        // What the holes do not send back they let out.
        let [first, second] = &mut self.out;
        *first += (1.0 - wind.pole) * (arriving - *first);
        *second += (1.0 - wind.pole) * (*first - *second);
        let mut radiated = (arriving - *second) * let_past;
        for stage in &mut self.air {
            *stage += (1.0 - wind.air) * (radiated - *stage);
            radiated = *stage;
        }
        radiated
    }

    /// One host sample, from as many internal ones as the note was started with.
    #[inline]
    fn sample(&mut self) -> f32 {
        match self.oversampling {
            4 => {
                let pair = (self.step(), self.step());
                let first = self.decimators[1].process(pair.0, pair.1);
                let pair = (self.step(), self.step());
                let second = self.decimators[1].process(pair.0, pair.1);
                self.decimators[0].process(first, second)
            }
            2 => {
                let pair = (self.step(), self.step());
                self.decimators[0].process(pair.0, pair.1)
            }
            _ => self.step(),
        }
    }
}

/// The saxophones.
pub(super) struct Saxophones {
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

impl Saxophones {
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
        let litres = flow * voice.wind.effort * settings.horn.litres * seconds;
        let asked = self.performance.speaking() > 0.0;
        let air = self
            .lungs
            .blow(index, litres, settings.lungs, asked, seconds);
        voice.support = air.support;
        air.again
    }

    /// The player's fingers set `note`.
    fn finger(&mut self, index: usize, note: &Note) {
        let level = KEY_LEVEL * self.settings.key_noise;
        let player = self.lungs.player(index);
        self.fingers
            .finger(player, note.pitch, Some(PADS), level, note.pan, note.seed);
    }

    fn oversampling(&self, quality: Quality) -> usize {
        let fast = self.rate >= 88_200.0;
        match quality {
            Quality::Draft => 1,
            Quality::Standard => 2 - usize::from(fast),
            Quality::High => 4 / (1 + usize::from(fast)),
        }
    }

    fn conduct(&mut self, index: usize, start: bool) {
        let (settings, rate, performance) = (self.settings, self.rate, self.performance);
        let expression = self.expression;
        let Some(voice) = self.voices.get_mut(index) else {
            return;
        };
        let horn = settings.horn;
        let subtone = settings.technique == Technique::Subtone;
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
        // The vibrato blooms: a held note is let settle first, and then sways a little wider
        // over half a second. It is the breath's before it is the pitch's.
        let settled = ((seconds - 0.22) / 0.5).clamp(0.0, 1.0);
        let settled = settled * settled * (3.0 - 2.0 * settled);
        let sway = (settings.vibrato + 0.35 * performance.modulation) * settled;
        voice.vibrato = (voice.vibrato
            + voice.vibrato_rate * (0.92 + 0.08 * settled) / ticks_per_second)
            .fract();
        let wave = (TAU * voice.vibrato).sin();
        voice.drift += (voice.noise.next() * 2.0 - voice.drift) * 0.02;
        let cents = voice.drift + 100.0 * sway * wave;
        let fundamental = hertz(voice.pitch + cents / 100.0).clamp(LOWEST_HZ, internal * 0.1);
        let breath = (2.0
            * settings.pressure
            * (0.15 + 0.85 * voice.velocity)
            * (0.4 + 0.6 * expression)
            * performance.breath.clamp(0.0, 1.0)
            * (1.0 + (1.3 * sway).min(0.3) * wave))
            .clamp(0.0, 2.0);
        let force = breath.min(1.4);
        let hard = (breath / 1.2).min(1.0);
        // No lower than the note's third harmonic, or the top of the horn would not speak.
        let corner = horn.lattice_hz.max(2.5 * fundamental);
        let pole = lowpass_pole(corner, internal);
        let turn = TAU * fundamental / internal;

        // A stiff reed stands closer to the rail and lets less through; under a dropped jaw it
        // stands wide and never quite reaches it. The reed only slaps the rail near forte.
        let embouchure = 0.5 * horn.embouchure * (1.0 + 0.6 * (0.5 - settings.reed));
        let mut lay = LAY_SOFT + (LAY_HARD - LAY_SOFT) * hard.powf(1.65);
        if subtone {
            lay = 0.42 + 0.5 * lay;
        }
        let returned = WALL * lowpass_gain(pole, turn).powi(2);
        let period = internal / fundamental;
        let tip = (internal / horn.tip_hz).clamp(TIP_LEAST * period, TIP_SHARE * period);
        // What is left of the two tubes' admittances at the note, where their reactances cancel,
        // is what they lose.
        let angle = turn * tip;
        let (bore_re, _) = admittance((-returned * angle.cos(), -returned * angle.sin()));
        let (tip_re, _) = admittance((-TIP_REFLECTION * angle.cos(), TIP_REFLECTION * angle.sin()));
        let threshold = threshold(2.0 * embouchure, lay, bore_re + tip_re);

        let over = OVER_LEAST + OVER * force.powf(OVER_LAW);
        // A note is started with a little more breath than a soft one is held with, and never so
        // much more that it starts with an accent.
        let kick = KICK.min(2.0 * over + 0.02);
        let over = over + (kick - over).max(0.0) * (-seconds / KICK_SECONDS).exp();
        let brisk = settings.attack * (1.0 - 0.45 * voice.agility);
        let blowing = voice.held && voice.support > 0.0;
        let time = if blowing {
            brisk
        } else {
            (settings.release * 0.3).max(0.004)
        };
        let rough = lowpass_pole(ROUGH_HZ, internal);
        // Drawn through a low-pass, white noise keeps only the part of its power under the
        // corner; the gain gives that back, whatever the rate.
        let rough_kept = ((1.0 - rough) / (1.0 + rough)).sqrt();
        let airy = (1.4 - 0.4 * hard) * if subtone { 2.8 } else { 1.0 };
        // The hum comes in just after the tongue: a reed not yet beating would only choke on it.
        let growl = if settings.technique == Technique::Growl {
            (seconds / GROWL_SECONDS).min(1.0)
        } else {
            0.0
        };

        // The lips pinch the reed nearly shut to play softly, and everything in the bore is as
        // much less as the reed is open.
        let opening = PINCH + (1.0 - PINCH) * force.powf(1.25);
        let rates = f64::from(rate);
        let formant = |formant: Formant, dark: f32| {
            let db = formant.soft + (formant.loud - formant.soft) * hard - dark;
            BiquadCoefficients::peaking(rates, formant.hz.min(rate * 0.4), formant.q, db)
        };
        voice.radiation[0].set_coefficients(formant(horn.body, if subtone { 3.5 } else { 0.0 }));
        voice.radiation[1].set_coefficients(formant(horn.edge, if subtone { 11.0 } else { 0.0 }));
        let air_hz = horn.air_hz
            * (AIR_SOFT + (AIR_HARD - AIR_SOFT) * hard)
            * if subtone { 0.30 } else { 1.0 };

        voice.wind = Wind {
            mouth: if blowing {
                let least = threshold + 0.4 * OVER_LEAST;
                (least + (threshold + over - least).max(0.0) * voice.support)
                    * performance.speaking()
            } else {
                0.0
            },
            ramp: 1.0 - (-1.0 / (time.max(0.001) * internal)).exp(),
            embouchure,
            lay,
            noise: settings.noise * ROUGH * airy / rough_kept,
            rough,
            slow: lowpass_pole(STEADY * fundamental, internal),
            pole,
            air: lowpass_pole(air_hz.max(1.5 * fundamental), internal),
            growl_step: GROWL_HZ
                * (fundamental / horn.register_hz).powf(GROWL_TRACK)
                * (1.0 + 0.02 * voice.drift)
                / internal,
            growl,
            growl_stop: over + GROWL_UNDER * threshold,
            gain: horn.level
                * opening
                * (horn.register_hz / fundamental).powf(0.35).clamp(0.5, 1.6),
            onset: 1.0 - (-1.0 / ((ONSET * brisk).max(0.001) * rate)).exp(),
            threshold,
            effort: EASIEST + (1.0 - EASIEST) * hard,
        };
        // The reed pulls the note by more than a player would leave; they hear by how much.
        if voice.level > 1.0e-4 {
            voice
                .ear
                .correct(&mut voice.trim, voice.aim, TRIM_GAIN, TRIM_LIMIT, internal);
        }
        voice.aim = fundamental;
        voice.ear.tune(fundamental, EAR_WIDTH, internal);
        let played = fundamental * (-voice.trim / 1200.0).exp2();
        // The note is the one whose whole period is a trip down the horn and back and one along
        // the missing apex; the holes' two filter stages take a little of that themselves.
        let tip = tip * fundamental / played.max(1.0);
        let wanted = (internal / played - tip - 2.0 * lowpass_delay(pole, turn))
            .clamp(3.0, voice.bore.reach());
        let tip = tip.clamp(2.0, voice.tip.reach());
        if start || voice.delay == 0.0 {
            voice.delay = wanted;
            voice.delay_step = 0.0;
            voice.tip_delay = tip;
            voice.tip_step = 0.0;
        } else {
            let steps = (TICK * voice.oversampling) as f32;
            voice.delay_step = (wanted - voice.delay) / steps;
            voice.tip_step = (tip - voice.tip_delay) / steps;
        }
    }

    /// Tongues voice `index`: at a run of short notes with the air already poised.
    fn tongue(&mut self, index: usize) {
        if let Some(voice) = self.voices.get_mut(index) {
            let poised = (TONGUED + 0.07 * voice.agility) * voice.wind.threshold;
            let swelled = (SEED_ATTACK / self.settings.attack.max(0.001)).min(1.0);
            voice.tongue(poised.min(voice.wind.mouth), SEED * swelled);
        }
    }
}

impl Engine for Saxophones {
    fn prepare(&mut self, rate: f32, voices: usize) {
        self.rate = rate;
        let internal = rate * self.oversampling(Quality::High) as f32;
        let longest = (internal / LOWEST_HZ).ceil() as usize;
        self.voices = (0..voices)
            .map(|_| {
                let mut voice = Voice::default();
                voice.bore.prepare(longest);
                voice.trace.prepare(longest);
                voice
                    .tip
                    .prepare((internal / LOWEST_HZ * TIP_SHARE).ceil() as usize);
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
            voice.last = 0.0;
            voice.level = 0.0;
            voice.noise = Noise::default();
        }
        self.lungs.reset();
        self.fingers.reset();
        self.expression = self.performance.expression;
    }

    fn configure(&mut self, params: &ParamBank) {
        let instrument = params.at(P_INSTRUMENT).round().clamp(0.0, 3.0) as usize;
        self.settings = Settings {
            pressure: params.at(P_PRESSURE),
            reed: params.at(P_REED),
            noise: params.at(P_NOISE),
            attack: params.at(P_ATTACK),
            release: params.at(P_RELEASE),
            vibrato: params.at(P_VIBRATO),
            technique: match params.at(P_TECHNIQUE).round() as i32 {
                1 => Technique::Growl,
                2 => Technique::Subtone,
                _ => Technique::Normal,
            },
            horn: Horn::of(instrument),
            lungs: (params.at(P_BREATHING) >= 0.5).then(|| params.at(P_LUNGS)),
            key_noise: params.at(P_KEY_NOISE),
        };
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
        let left = if voice.sounding { voice.last } else { 0.0 };
        voice.clear();
        voice.declick = Declick::from(left, rate);
        voice.last = 0.0;
        voice.key = note.pitch;
        voice.velocity = note.velocity;
        voice.oversampling = oversampling;
        voice.sounding = true;
        voice.held = true;
        voice.pan = note.pan;
        voice.pan_now = note.pan * width;
        voice.mute.open();
        voice.spoke = 0;
        voice.blown = 0.0;
        voice.support = support;
        voice.agility = agility;
        voice.level = 1.0;
        voice.blocker = DcBlocker::new(12.0, rate);
        voice.noise.seed(note.seed);
        voice.vibrato = 0.0;
        voice.vibrato_rate = 4.9 + 0.5 * voice.noise.next().abs();
        self.conduct(index, true);
        self.tongue(index);
        if let Some(voice) = self.voices.get_mut(index) {
            voice.gain = voice.wind.gain;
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
                let [body, edge] = &mut voice.radiation;
                let heard = edge.process_sample(body.process_sample(heard));
                voice.gain += (voice.wind.gain - voice.gain) * self.pan_step;
                voice.onset += (1.0 - voice.onset) * voice.wind.onset;
                let heard = voice.blocker.next(heard)
                    * voice.mute.next()
                    * DRIVE
                    * voice.gain
                    * voice.onset
                    + voice.declick.next();
                voice.last = heard;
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
        // How far the reed is from shut.
        picture.excitation = voice.trace.tap(1).clamp(0.0, 2.0);
        // The wave going down plus the one coming back, turned upside down by the open end. In a
        // cone both thin out as they spread from the apex: a place `x` of the way along stands
        // that much further from it than the reed does.
        let delay = voice.delay.max(4.0);
        let apex = (voice.tip_delay / delay).max(0.02);
        let count = picture.points.len();
        for (at, point) in picture.points.iter_mut().enumerate() {
            let x = at as f32 / (count - 1) as f32;
            let down = voice.bore.read(2.0 + x * (delay * 0.5 - 2.0));
            let back = voice.bore.read(delay - x * delay * 0.5);
            *point = (down - back) * DISPLAY * (0.4 + 0.6 * apex / (apex + x));
        }
        picture.modes = [0.0; auris_core::motion::MOTION_MODES];
        // The reed through one period, as far open as it stood.
        let period = (delay + voice.tip_delay).max(4.0);
        for (index, sample) in picture.scope.iter_mut().enumerate() {
            let back = period * (1.0 - index as f32 / MOTION_SCOPE as f32);
            *sample = voice.trace.read(back.max(2.0)).clamp(0.0, 2.0);
        }
        harmonics(
            |along| voice.bore.read((period * (1.0 - along)).max(2.0)) * DISPLAY,
            &mut picture.partials,
        );
    }
}

#[cfg(test)]
mod tests;
