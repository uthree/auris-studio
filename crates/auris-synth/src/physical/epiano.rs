//! Electric pianos: a tine piano, a reed piano and a clavinet.
//!
//! All three are a keyboard that sets a small piece of steel going and a pickup that hears it,
//! and in all three the pickup is half the instrument. Steel moves nearly linearly; what a
//! pickup makes of the motion does not, and the harder a key is struck the further into that
//! the steel swings. That is the growl a player leans into, and why none of it is there when
//! the same key is touched softly.
//!
//! *The tine piano* is an asymmetric tuning fork: a stiff steel tine, clamped at one end, under
//! a heavy tonebar tuned to the same note. A neoprene tip throws the tine; the tonebar takes
//! energy from it and gives it back, which is why the note sings for so long. The tine's own
//! overtones are a cantilever's, more than six and seventeen times up: the bell in the attack,
//! gone within a second. Its tip swings past a magnet's pole, a little to one side of the
//! middle. The flux through the coil is a hump over the pole, and the voltage is how quickly
//! that flux changes: on the flank of the hump, where a soft note stays, it follows the tine,
//! and a hard one carries over the top and out along the skirt, which bends the wave.
//!
//! *The reed piano* clamps a flat steel reed, loaded with solder at the tip to tune it, in a slot
//! of a charged plate. Reed and plate are a capacitor, and a capacitor's charge goes as one over
//! the gap: swinging in counts for more than swinging out, the more so the nearer it gets. The
//! small capacitor against its amplifier passes the top of the sound more readily than the
//! bottom, so what that asymmetry adds is heard clearly.
//!
//! *The clavinet* has strings. A rubber-tipped tangent drives the string down onto an anvil and
//! holds it there, so the point that strikes the note is also its end: every partial is woken,
//! as by a pluck at the very end of a string. Two magnetic pickups lie under it, and where each
//! lies decides which partials it hears. Let the key go and the string comes off its anvil onto
//! yarn, which stops it at once.
//!
//! The blows are solved sample by sample against what they strike, displacements being measured
//! in widths of the pickup's field. How a voice is built — its instrument, hammer and pickup —
//! is settled when its note starts; decay, damping, release and tremolo are followed as they
//! move.

use std::borrow::Cow;
use std::f32::consts::{PI, TAU};

use auris_core::motion::{MOTION_SCOPE, MotionGeometry, MotionVoice};
use auris_core::{ParamDescriptor, ParamUnit};

use super::bars::{Impact, mode_shape};
use super::rotors::{Rotor, Rotors, decay_rate, pole};
use super::{
    BLOW_WINDOW, Declick, Engine, Mute, Note, Performance, Quality, TICK, hertz, touch_position,
};
use crate::ParamBank;

const P_INSTRUMENT: u32 = 0;
const P_HARDNESS: u32 = 1;
const P_BARK: u32 = 2;
const P_BELL: u32 = 3;
const P_DECAY: u32 = 4;
const P_DAMPING: u32 = 5;
const P_POSITION: u32 = 6;
const P_TREMOLO: u32 = 7;
const P_TREMOLO_RATE: u32 = 8;
const P_RELEASE: u32 = 9;
const P_KEY_NOISE: u32 = 10;

/// Most phasors a voice has: a clavinet bass string's partials at the finest quality.
const PARTIALS: usize = 64;
/// Phasors of a tine or a reed: the fundamental, the tonebar's, and three overtones.
const TINE_MODES: usize = 5;
/// Middle C, where the decay control is the fundamental's decay time.
const REFERENCE_HZ: f32 = 261.63;
/// Motion, in pickup widths, below which a note is over.
const FLOOR: f32 = 3.0e-6;
const DISPLAY: f32 = 0.035;
/// The damping the decay control's time is quoted at.
const DAMPING: f32 = 0.25;
/// Where a flux hump of unit width is steepest and straightest, from its middle.
const FLANK: f32 = 0.577_35;
/// How near the reed may come to the plate, as a share of the gap.
const NEAREST: f32 = 0.68;

/// Which electric piano a voice is.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum Piano {
    /// A tine under a tonebar, in front of a magnetic pickup.
    #[default]
    Tine,
    /// A solder-weighted reed in the slot of an electrostatic pickup.
    Reed,
    /// A string pinned against an anvil over two magnetic pickups.
    Clavinet,
}

const PIANOS: &[Cow<'static, str>] = &[
    Cow::Borrowed("Tine"),
    Cow::Borrowed("Reed"),
    Cow::Borrowed("Clavinet"),
];

impl Piano {
    fn from_value(value: f32) -> Self {
        match value.round() as i32 {
            i32::MIN..=0 => Self::Tine,
            1 => Self::Reed,
            _ => Self::Clavinet,
        }
    }

    /// Brings each instrument's default patch to the crate's loudness reference. Measured.
    const fn gain(self) -> f32 {
        match self {
            Self::Tine => 1.0,
            Self::Reed => 0.970,
            Self::Clavinet => 1.014,
        }
    }

    /// The fundamental's decay time at middle C over the decay control.
    const fn sustain(self) -> f32 {
        match self {
            Self::Tine => 1.0,
            Self::Reed => 0.55,
            Self::Clavinet => 0.7,
        }
    }

    /// How far the steel swings at middle C under the hardest blow, in pickup widths.
    const fn swing(self) -> f32 {
        match self {
            Self::Tine => 0.95,
            Self::Reed => 0.8,
            Self::Clavinet => 0.5,
        }
    }

    /// The hammer's speed at the hardest blow over the peak speed of the swing it is to cause:
    /// what the blow loses to the hammer's rebound and to where on the steel it lands.
    const fn throw(self) -> f32 {
        match self {
            Self::Tine => 5.0,
            Self::Reed => 5.0,
            Self::Clavinet => 1.0,
        }
    }

    /// Frequency of phasor `index` over the fundamental's, for a note at `pitch`; for the tine
    /// and the reed, phasor one is the tonebar and is not an overtone.
    fn ratio(self, index: usize, pitch: f32, fundamental: f32) -> f32 {
        // How far up the keyboard, from its bottom E to its top.
        let up = ((pitch - 28.0) / 72.0).clamp(0.0, 1.0);
        match (self, index) {
            (Self::Clavinet, _) => {
                let n = (index + 1) as f32;
                // A string's stiffness, tuned so that the note itself is on its key.
                let stiffness = (1.1e-4 * fundamental / REFERENCE_HZ).clamp(2.0e-5, 2.0e-3);
                n * ((1.0 + stiffness * n * n) / (1.0 + stiffness)).sqrt()
            }
            (_, 0) => 1.0,
            // A third of a beat a second, and never far enough to be heard as mistuning.
            (_, 1) => 1.0 - (0.33 / fundamental).min(0.001_2),
            // The tuning spring wound on a long tine weighs its tip, which spreads the
            // overtones; the short ones are nearly a bare cantilever.
            (Self::Tine, 2) => 7.1 - 0.9 * up,
            (Self::Tine, 3) => 20.0 - 2.5 * up,
            (Self::Tine, _) => 39.0 - 4.6 * up,
            // A clamped beam with half its own weight at the tip in the bass, a fifth in the
            // treble.
            (Self::Reed, 2) => 8.38 - 1.41 * up,
            (Self::Reed, 3) => 25.6 - 5.1 * up,
            (Self::Reed, _) => 52.0 - 11.0 * up,
        }
    }
}

pub(super) fn descriptors() -> Vec<ParamDescriptor> {
    vec![
        ParamDescriptor::new(P_INSTRUMENT, "instrument", "Instrument", 0.0, 2.0, 0.0)
            .with_choices(PIANOS),
        ParamDescriptor::percent(P_HARDNESS, "hardness", "Hammer Hardness", 0.38),
        ParamDescriptor::percent(P_BARK, "bark", "Pickup Bark", 0.45),
        ParamDescriptor::percent(P_BELL, "bell", "Tine Bell", 0.45),
        ParamDescriptor::new(P_DECAY, "decay", "Decay", 0.3, 18.0, 6.5)
            .with_unit(ParamUnit::Seconds),
        ParamDescriptor::percent(P_DAMPING, "damping", "Damping", DAMPING),
        ParamDescriptor::percent(P_POSITION, "position", "Pickup Position", 0.28),
        ParamDescriptor::percent(P_TREMOLO, "tremolo", "Tremolo", 0.0),
        ParamDescriptor::new(
            P_TREMOLO_RATE,
            "tremolo_rate",
            "Tremolo Rate",
            0.5,
            12.0,
            4.5,
        )
        .with_unit(ParamUnit::Hertz),
        ParamDescriptor::new(P_RELEASE, "release", "Release", 0.02, 1.5, 0.1)
            .with_unit(ParamUnit::Seconds),
        ParamDescriptor::percent(P_KEY_NOISE, "key_noise", "Damper Noise", 0.2),
    ]
}

#[derive(Clone, Copy, Debug, Default)]
struct Settings {
    piano: Piano,
    hardness: f32,
    bark: f32,
    bell: f32,
    decay: f32,
    damping: f32,
    position: f32,
    tremolo: f32,
    tremolo_rate: f32,
    release: f32,
    key_noise: f32,
}

/// What is pushing the steel.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum Blow {
    /// Nothing: the note is ringing by itself.
    #[default]
    Over,
    /// A sprung tip thrown at the tine or the reed, and thrown back by it.
    Thrown,
    /// A tangent bringing the string onto its anvil, where it stays.
    Pinned,
}

/// A key's hammer, solved against what it strikes one sample at a time.
#[derive(Clone, Copy, Debug)]
struct Hammer {
    blow: Blow,
    /// Where the tip is and how fast it is going, in pickup widths and seconds.
    at: f32,
    speed: f32,
    mass: f32,
    stiffness: f32,
    exponent: f32,
    /// How much more the tip pushes going in than coming out, over the speed it came in at.
    loss: f32,
    /// Seconds since the blow began, and the longest it may take.
    age: f32,
    limit: f32,
    /// The force over the blow, for the picture.
    trace: [f32; MOTION_SCOPE],
    hardest: f32,
    velocity: f32,
}

impl Default for Hammer {
    fn default() -> Self {
        Self {
            blow: Blow::Over,
            at: 0.0,
            speed: 0.0,
            mass: 1.0,
            stiffness: 0.0,
            exponent: 1.0,
            loss: 0.0,
            age: 0.0,
            limit: 0.0,
            trace: [0.0; MOTION_SCOPE],
            hardest: 0.0,
            velocity: 0.0,
        }
    }
}

impl Hammer {
    /// A tip of `mass` thrown at `velocity` of `fastest`. The tip's stiffness is what keeps it
    /// against a rigid wall for `seconds` at its fastest; thrown slower it sinks in less, meets
    /// a softer spring, and stays longer.
    fn throw(velocity: f32, fastest: f32, mass: f32, seconds: f32, exponent: f32) -> Self {
        // A Hertzian contact lasts about 2.8 times as long as the tip would take to cross its
        // greatest compression.
        let deepest = fastest * seconds / 2.8;
        // Hands put more of a key's travel into a loud note than in proportion.
        let speed = fastest * velocity.powf(1.2);
        let slower = (speed / fastest).powf((1.0 - exponent) / (1.0 + exponent));
        Self {
            blow: Blow::Thrown,
            speed,
            mass,
            stiffness: (exponent + 1.0) * mass * fastest * fastest
                / (2.0 * deepest.powf(exponent + 1.0)),
            exponent,
            loss: 0.45 / speed.max(1.0e-6),
            limit: 2.5 * seconds * slower,
            velocity,
            ..Self::default()
        }
    }

    /// A tangent that takes `seconds` to bring the string down.
    fn pin(velocity: f32, seconds: f32) -> Self {
        Self {
            blow: Blow::Pinned,
            speed: 1.0 / seconds,
            limit: seconds,
            velocity,
            ..Self::default()
        }
    }

    fn is_striking(&self) -> bool {
        self.blow != Blow::Over
    }

    /// The force on the steel this sample, with the struck place standing at `steel` and moving
    /// at `rate_of` widths a second.
    fn step(&mut self, steel: f32, moving: f32, dt: f32) -> f32 {
        let force = match self.blow {
            Blow::Over => return 0.0,
            Blow::Thrown => {
                let pressed = self.at - steel;
                let force = if pressed > 0.0 {
                    let closing = self.loss * (self.speed - moving);
                    let force =
                        self.stiffness * pressed.powf(self.exponent) * (1.0 + closing).max(0.0);
                    // No sample may do more than turn the hammer round.
                    let most = 2.0 * self.mass * self.speed.abs().max(moving.abs()) / dt;
                    if force.is_finite() {
                        force.min(most)
                    } else {
                        0.0
                    }
                } else {
                    0.0
                };
                self.speed -= force / self.mass * dt;
                self.at += self.speed * dt;
                if pressed <= 0.0 && self.speed <= 0.0 {
                    self.blow = Blow::Over;
                }
                force
            }
            // Half a turn of a sine, of unit area.
            Blow::Pinned => 0.5 * PI * self.speed * (PI * (self.age + 0.5 * dt) * self.speed).sin(),
        };
        let bin = (self.age / BLOW_WINDOW * MOTION_SCOPE as f32) as usize;
        if let Some(slot) = self.trace.get_mut(bin) {
            *slot = slot.max(force);
        }
        self.hardest = self.hardest.max(force);
        self.age += dt;
        if self.age >= self.limit {
            self.blow = Blow::Over;
        }
        force.max(0.0)
    }
}

/// What a pickup makes of the steel's motion.
#[derive(Clone, Copy, Debug, Default)]
struct Pickup {
    magnetic: bool,
    /// How far into the field's curvature a unit of motion reaches.
    reach: f32,
    /// Where the steel rests, from the middle of the pole.
    offset: f32,
    gain: f32,
    /// The gain with the player's bend taken out of it.
    level: f32,
    /// The flux, or the reed's charge, a sample ago.
    before: f32,
    /// What the reed's small capacitor keeps from sample to sample against its amplifier.
    keep: f32,
    charge: f32,
    /// The coil and cable's corner, and the output it holds.
    ease: f32,
    heard: f32,
}

/// The flux through a coil from steel standing `at` widths from the middle of its pole.
fn flux(at: f32) -> f32 {
    1.0 / (1.0 + at * at)
}

impl Pickup {
    /// A coil on a magnet. `bark` brings the pole nearer, and the steel's rest nearer its middle.
    fn magnetic(fundamental: f32, bark: f32, nearness: f32, corner: f32, rate: f32) -> Self {
        let offset = FLANK - 0.36 * bark * nearness;
        let reach = (0.45 + 1.1 * bark) * nearness;
        let slope = 2.0 * offset / (1.0 + offset * offset).powi(2);
        Self {
            magnetic: true,
            reach,
            offset,
            // A small motion at the note's own pitch comes out at its own size.
            gain: rate / (TAU * fundamental * reach * slope),
            before: flux(offset),
            ease: 1.0 - (-TAU * corner.min(rate * 0.45) / rate).exp(),
            ..Self::default()
        }
    }

    /// A reed in the slot of a charged plate.
    fn electrostatic(fundamental: f32, bark: f32, corner: f32, rate: f32) -> Self {
        const CIRCUIT_HZ: f32 = 520.0;
        let keep = (-TAU * CIRCUIT_HZ / rate).exp();
        let over = CIRCUIT_HZ / fundamental;
        Self {
            magnetic: false,
            reach: 0.5 + 1.3 * bark,
            // What the circuit takes from the note's own pitch the amplifier gives back, short
            // of the deep bass, where it would be all hum.
            gain: (1.0 + over * over).sqrt().min(6.0),
            keep,
            ease: 1.0 - (-TAU * corner.min(rate * 0.45) / rate).exp(),
            ..Self::default()
        }
    }

    /// The note now sounds at `factor` times the pitch the pickup was set up for. A coil answers
    /// how fast the steel goes, so without this a bend would be heard as a swell.
    fn bend(&mut self, factor: f32) {
        self.level = if self.magnetic {
            self.gain / factor
        } else {
            self.gain
        };
    }

    #[inline]
    fn hear(&mut self, motion: f32) -> f32 {
        let voltage = if self.magnetic {
            let now = flux(motion * self.reach - self.offset);
            let change = now - self.before;
            self.before = now;
            change * self.level
        } else {
            // One over the gap that is left. The approach to the plate is eased rather than
            // cut off, so the curve has no corner to put harmonics above the band.
            let near = NEAREST * (motion * self.reach / NEAREST).tanh();
            let now = motion / (1.0 - near);
            self.charge = self.keep * (self.charge + now - self.before);
            self.before = now;
            self.charge * self.level
        };
        self.heard += (voltage - self.heard) * self.ease;
        self.heard
    }
}

#[derive(Clone, Debug)]
struct Voice {
    rotors: Rotors,
    piano: Piano,
    hz: [f32; PARTIALS],
    nepers: [f32; PARTIALS],
    /// Each phasor's shape where the hammer lands; unused by the pinned string.
    struck: [f32; TINE_MODES],
    modes: usize,
    pitch: f32,
    fundamental: f32,
    hammer: Hammer,
    pickup: Pickup,
    /// Brings the voice to its instrument's and its register's level.
    gain: f32,
    /// Where along the steel it is struck, for the picture.
    contact: f32,
    seed: u32,
    /// What later blows on the same key have taken from this one's motion, in nepers a second.
    absorbed: f32,
    sounding: bool,
    held: bool,
    /// Released, but kept from its damper by the pedal.
    deferred: bool,
    /// How much of the damper is on the steel, from none (0) to all of it (1).
    damped: f32,
    /// The key's thump or the tangent's click, and the damper landing.
    knock: Impact,
    landing: Impact,
    pan: f32,
    pan_now: f32,
    declick: Declick,
    mute: Mute,
    last: f32,
    moving: f32,
}

impl Default for Voice {
    fn default() -> Self {
        Self {
            rotors: Rotors::default(),
            piano: Piano::default(),
            hz: [0.0; PARTIALS],
            nepers: [0.0; PARTIALS],
            struck: [0.0; TINE_MODES],
            modes: 0,
            pitch: 0.0,
            fundamental: REFERENCE_HZ,
            hammer: Hammer::default(),
            pickup: Pickup::default(),
            gain: 0.0,
            contact: 0.0,
            seed: 0,
            absorbed: 0.0,
            sounding: false,
            held: false,
            deferred: false,
            damped: 0.0,
            knock: Impact::default(),
            landing: Impact::default(),
            pan: 0.0,
            pan_now: 0.0,
            declick: Declick::default(),
            mute: Mute::default(),
            last: 0.0,
            moving: 0.0,
        }
    }
}

impl Voice {
    /// Silences the voice at once.
    fn rest(&mut self) {
        self.rotors.rest();
        self.hammer.blow = Blow::Over;
        self.knock.reset();
        self.landing.reset();
        self.sounding = false;
        self.held = false;
        self.deferred = false;
        self.moving = 0.0;
    }

    /// Sets every phasor's pole from its frequency, bent by `cents`, and its decay.
    fn retune(&mut self, cents: f32, rate: f32) {
        let factor = (cents / 1200.0).exp2();
        for index in 0..self.modes {
            let hz = self.hz[index] * factor;
            let (cosine, sine) = if hz < rate * 0.49 {
                pole(hz, self.nepers[index], rate)
            } else {
                (0.0, 0.0)
            };
            self.rotors.turn(index, cosine, sine);
        }
        self.pickup.bend(factor);
    }

    /// Reads how quickly each phasor now dies from the controls and from where the damper is.
    fn set_rates(&mut self, settings: &Settings) {
        let register = self.fundamental / REFERENCE_HZ;
        let felt = 8.0_f32.powf(settings.damping - DAMPING);
        let base = decay_rate(settings.decay * self.piano.sustain()) * felt;
        let grip = self.damped
            * decay_rate(match self.piano {
                // Yarn round a slack string stops it sooner than felt stops a steel bar.
                Piano::Clavinet => settings.release * 0.45,
                _ => settings.release,
            });
        for index in 0..self.modes {
            let ratio = self.hz[index] / self.fundamental;
            let own = match (self.piano, index) {
                (Piano::Clavinet, _) => {
                    register.powf(0.45) * (0.75 + 0.25 * ratio * (0.6 + 0.4 * felt))
                }
                (_, 0) => register.powf(0.5),
                // The tonebar is heavy and loses little to the air.
                (_, 1) => 0.6 * register.powf(0.5),
                (Piano::Tine, _) => register.powf(0.35) * ratio.powf(1.05) * felt.sqrt(),
                _ => register.powf(0.35) * ratio.powf(0.95) * felt.sqrt(),
            };
            self.nepers[index] = base * own + grip + self.absorbed;
        }
    }

    /// Advances the steel through `out.len()` samples, and with it the hammer while it is there,
    /// leaving where the pickup hears the steel to be.
    fn swing(&mut self, out: &mut [f32], rate: f32) {
        let dt = 1.0 / rate;
        let mut done = 0;
        while done < out.len() && self.hammer.is_striking() {
            let (mut steel, mut moving) = (0.0, 0.0);
            if self.hammer.blow == Blow::Thrown {
                for index in 0..self.modes.min(TINE_MODES) {
                    let (re, im) = self.rotors.at(index);
                    steel += self.struck[index] * im;
                    moving += self.struck[index] * re * TAU * self.hz[index];
                }
            }
            let force = self.hammer.step(steel, moving, dt);
            self.rotors.ring_driven(&[force], &mut out[done..done + 1]);
            done += 1;
        }
        self.rotors.ring(&mut out[done..]);
    }
}

/// The electric pianos.
pub(super) struct ElectricPianos {
    rate: f32,
    settings: Settings,
    performance: Performance,
    voices: Vec<Voice>,
    pan_step: f32,
    /// Where the tremolo is in its turn.
    sway: f32,
}

impl ElectricPianos {
    pub(super) fn new() -> Self {
        Self {
            rate: 48_000.0,
            settings: Settings::default(),
            performance: Performance::default(),
            voices: Vec::new(),
            pan_step: 1.0,
            sway: 0.0,
        }
    }

    /// How far the panner swings: the Tremolo control, or the modulation wheel where that is
    /// further up.
    fn depth(&self) -> f32 {
        self.settings
            .tremolo
            .max(self.performance.modulation.clamp(0.0, 1.0))
    }

    fn refresh(&mut self, index: usize) {
        let (cents, rate) = (self.performance.bend * 100.0, self.rate);
        if let Some(voice) = self.voices.get_mut(index) {
            voice.set_rates(&self.settings);
            voice.retune(cents, rate);
        }
    }

    /// Lowers or lifts the damper of `index` to where its key and the pedal now put it.
    fn settle_damper(&mut self, index: usize) {
        let damping = self.performance.damping();
        let (key_noise, rate) = (self.settings.key_noise, self.rate);
        let Some(voice) = self.voices.get_mut(index) else {
            return;
        };
        let target = if voice.held { 0.0 } else { damping };
        voice.deferred = !voice.held && target < 0.5;
        if (target - voice.damped).abs() <= 1.0e-6 {
            return;
        }
        let landed = target - voice.damped;
        voice.damped = target;
        if landed > 0.0 {
            let seed = voice.seed ^ 0x3C6E_F372;
            let level = landed * key_noise * (0.35 + 0.65 * voice.hammer.velocity);
            let (level, low, high, seconds) = match voice.piano {
                Piano::Tine => (0.10 * level, 90.0, 520.0, 0.014),
                Piano::Reed => (0.09 * level, 130.0, 800.0, 0.011),
                Piano::Clavinet => (0.30 * level, 700.0, 3_000.0, 0.004),
            };
            voice.landing.trigger(seed, level, low, high, seconds, rate);
        }
        self.refresh(index);
    }
}

impl Engine for ElectricPianos {
    fn prepare(&mut self, rate: f32, voices: usize) {
        self.rate = rate;
        self.voices = (0..voices)
            .map(|_| {
                let mut voice = Voice::default();
                voice.rotors.prepare(PARTIALS);
                voice
            })
            .collect();
        self.pan_step = 1.0 - (-1.0 / (0.010 * rate)).exp();
        self.reset();
    }

    fn reset(&mut self) {
        for voice in &mut self.voices {
            voice.rest();
            voice.rotors.clear();
            voice.declick = Declick::default();
            voice.mute.open();
            voice.last = 0.0;
        }
        self.sway = 0.0;
    }

    fn configure(&mut self, params: &ParamBank) {
        self.settings = Settings {
            piano: Piano::from_value(params.at(P_INSTRUMENT)),
            hardness: params.at(P_HARDNESS),
            bark: params.at(P_BARK),
            bell: params.at(P_BELL),
            decay: params.at(P_DECAY),
            damping: params.at(P_DAMPING),
            position: params.at(P_POSITION),
            tremolo: params.at(P_TREMOLO),
            tremolo_rate: params.at(P_TREMOLO_RATE),
            release: params.at(P_RELEASE),
            key_noise: params.at(P_KEY_NOISE),
        };
        for index in 0..self.voices.len() {
            if self.voices[index].sounding {
                self.refresh(index);
            }
        }
    }

    fn start(&mut self, index: usize, note: &Note, quality: Quality) {
        let (rate, settings) = (self.rate, self.settings);
        let (piano, pitch) = (settings.piano, note.pitch);
        // A hammer meeting steel that is still swinging takes that swing over. The older voice
        // is what is left of it, so it is drained rather than cut: its poles draw in, and its
        // motion carries on from where it is.
        let absorbed = decay_rate(0.22) * (0.4 + 0.6 * note.velocity);
        let shrink = (-absorbed / rate).exp();
        for (other, voice) in self.voices.iter_mut().enumerate() {
            if other != index && voice.sounding && (voice.pitch - pitch).abs() < 0.5 {
                voice.absorbed += absorbed;
                for nepers in voice.nepers.iter_mut().take(voice.modes) {
                    *nepers += absorbed;
                }
                voice.rotors.shrink(shrink);
            }
        }
        let velocity = note.velocity;
        // A tuning may ask for anything; the steel that is cut for it has its limits.
        let fundamental = hertz(pitch).clamp(4.0, 1.0e5);
        let register = fundamental / REFERENCE_HZ;
        let hardness = self.performance.hardness(settings.hardness);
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
        voice.mute.open();
        voice.piano = piano;
        voice.pitch = pitch;
        voice.fundamental = fundamental;
        voice.seed = note.seed;
        voice.absorbed = 0.0;
        voice.damped = 0.0;
        voice.sounding = true;
        voice.held = true;
        voice.pan = note.pan;
        voice.pan_now = note.pan * width;
        // Long steel swings wide and short steel hardly at all, which is why the bottom of
        // these instruments growls and the top is clean.
        let swing = piano.swing() * register.powf(-0.28).clamp(0.3, 1.45);
        let budget = match (piano, quality) {
            (Piano::Clavinet, Quality::Draft) => 16,
            (Piano::Clavinet, Quality::Standard) => 40,
            (Piano::Clavinet, Quality::High) => PARTIALS,
            (_, Quality::Draft) => 3,
            _ => TINE_MODES,
        };
        voice.modes = 0;
        for mode in 0..budget {
            let hz = fundamental * piano.ratio(mode, pitch, fundamental);
            if hz >= rate * 0.44 {
                break;
            }
            voice.hz[mode] = hz;
            voice.modes = mode + 1;
        }
        let modes = voice.modes;
        let per_sample = |hz: f32| 1.0 / (rate * TAU * hz);
        if piano == Piano::Clavinet {
            voice.contact = note.touch.map_or(0.02, touch_position);
            // The tangent is quicker the harder the key is struck.
            let seconds = (0.001_3 * 0.22_f32.powf(hardness) * velocity.max(0.03).powf(-0.35)
                / register.powf(0.6))
            .clamp(4.0 / rate, 0.006);
            voice.hammer = Hammer::pin(velocity, seconds);
            // The two pickups' shares, from the one by the bridge to the one further in.
            let blend = settings.position;
            // The brilliance switches: how much of the top the coils are let to keep.
            let corner = 1_100.0 * 7.0_f32.powf(settings.bell);
            for mode in 0..modes {
                let (n, hz) = ((mode + 1) as f32, voice.hz[mode]);
                let under = |place: f32| (PI * n * place).sin();
                let heard = 1.35 * (1.0 - blend) * under(0.11) + 1.2 * blend * under(0.31);
                let over = hz / corner;
                voice.rotors.set(
                    mode,
                    Rotor {
                        // An end moved and held leaves partial `n` at one over `n`.
                        drive: swing * velocity / (n * rate),
                        listen_im: 2.0 * heard / (1.0 + over * over),
                        ..Rotor::default()
                    },
                );
            }
        } else {
            let contact = note.touch.unwrap_or(0.55).clamp(0.3, 1.0);
            voice.contact = contact;
            // Soft tips under the long tines and hard ones under the short.
            let slowest = if piano == Piano::Reed {
                0.001_6
            } else {
                0.001_2
            };
            let seconds = (slowest * 0.2_f32.powf(hardness) * register.powf(-0.6))
                .min(0.4 / fundamental)
                .max(5.0 / rate);
            let fastest = piano.throw() * swing * TAU * fundamental;
            let exponent = if piano == Piano::Reed { 2.2 } else { 2.0 };
            voice.hammer = Hammer::throw(velocity, fastest, 0.35, seconds, exponent);
            // The tip moves most, and the pickup hears a node of the bell a fifth of the way in.
            let heard_at = 1.0 - 0.3 * settings.position;
            let bell = (settings.bell / 0.45).powf(1.3);
            for mode in 0..modes {
                let order = mode.saturating_sub(1);
                let (at_hammer, at_pickup) = match mode {
                    // The tonebar is met through the tine's clamp, and heard through it.
                    1 => (0.3 * mode_shape(0, contact, true), 0.55),
                    _ => (
                        mode_shape(order, contact, true),
                        mode_shape(order, heard_at, true),
                    ),
                };
                let sign = mode_shape(order, 1.0, true).signum();
                let (at_hammer, at_pickup) = (at_hammer * sign, at_pickup * sign);
                voice.struck[mode] = at_hammer;
                let hz = voice.hz[mode];
                let heard = if mode >= 2 {
                    bell * at_pickup
                } else {
                    at_pickup
                };
                voice.rotors.set(
                    mode,
                    Rotor {
                        drive: at_hammer * per_sample(hz),
                        listen_im: heard,
                        ..Rotor::default()
                    },
                );
            }
        }
        voice.rotors.set_len(modes);
        voice.pickup = match piano {
            Piano::Tine => Pickup::magnetic(fundamental, settings.bark, 1.0, 5_200.0, rate),
            Piano::Reed => Pickup::electrostatic(fundamental, settings.bark, 4_600.0, rate),
            // The strings lie further from their pickups than a tine does.
            Piano::Clavinet => Pickup::magnetic(fundamental, settings.bark, 0.55, 6_500.0, rate),
        };
        voice.gain = piano.gain() * register.powf(0.25).clamp(0.5, 1.6);
        if modes == 0 {
            // Above the band there is nothing to strike.
            voice.hammer.blow = Blow::Over;
        }
        let noise = settings.key_noise;
        let (level, low, high, seconds) = match piano {
            Piano::Tine => (0.16 * noise, 80.0, 420.0 + 500.0 * hardness, 0.016),
            Piano::Reed => (0.14 * noise, 120.0, 700.0 + 700.0 * hardness, 0.012),
            // Rubber and string arriving at the anvil, the click the instrument is known by.
            Piano::Clavinet => (
                (0.05 + 0.35 * noise) * (0.6 + 0.8 * hardness),
                1_100.0,
                3_200.0 + 2_500.0 * hardness,
                0.003,
            ),
        };
        voice
            .knock
            .trigger(note.seed, level * velocity, low, high, seconds, rate);
        voice.moving = swing * velocity;
        self.refresh(index);
    }

    fn stop(&mut self, index: usize) {
        let Some(voice) = self.voices.get_mut(index) else {
            return;
        };
        if !voice.held {
            return;
        }
        voice.held = false;
        self.settle_damper(index);
    }

    fn silence(&mut self, index: usize) {
        let rate = self.rate;
        if let Some(voice) = self.voices.get_mut(index) {
            voice.held = false;
            voice.deferred = false;
            voice.mute.close(rate);
        }
    }

    fn perform(&mut self, performance: &Performance) {
        let bent = performance.bend != self.performance.bend;
        let pedalled = performance.lift() != self.performance.lift();
        self.performance = *performance;
        if bent {
            let (cents, rate) = (performance.bend * 100.0, self.rate);
            for voice in self.voices.iter_mut().filter(|voice| voice.sounding) {
                voice.retune(cents, rate);
            }
        }
        if pedalled {
            for index in 0..self.voices.len() {
                if self.voices[index].sounding && !self.voices[index].held {
                    self.settle_damper(index);
                }
            }
        }
    }

    fn render(&mut self, mid: &mut [f32], side: &mut [f32], tick: bool) {
        let frames = mid.len().min(side.len()).min(TICK);
        let (width, rate, depth) = (self.performance.width, self.rate, self.depth());
        if tick {
            self.sway = (self.sway + self.settings.tremolo_rate * TICK as f32 / rate).fract();
            for voice in self.voices.iter_mut().filter(|voice| voice.sounding) {
                if voice.hammer.is_striking() && !voice.mute.is_closed() {
                    continue;
                }
                voice.moving = voice.rotors.settle(FLOOR);
                let quiet =
                    voice.moving == 0.0 && !voice.knock.is_active() && !voice.landing.is_active();
                if quiet || voice.mute.is_closed() {
                    voice.rest();
                }
            }
        }
        // The panner moves only what is in the side signal, so a mono bus never hears it. It
        // lingers at each side as the suitcase amplifier's does.
        let sway = (1.5 * (TAU * self.sway).sin()).tanh() / 1.5_f32.tanh();
        let mut steel = [0.0_f32; TICK];
        for voice in self.voices.iter_mut().filter(|voice| voice.sounding) {
            let steel = &mut steel[..frames];
            steel.fill(0.0);
            voice.swing(steel, rate);
            let target = (voice.pan * (1.0 - 0.5 * depth) + 0.8 * depth * sway) * width;
            for ((sample, to_mid), to_side) in steel.iter().zip(mid.iter_mut()).zip(side.iter_mut())
            {
                let sounded =
                    voice.pickup.hear(*sample) + voice.knock.next() + voice.landing.next();
                let heard = sounded * voice.gain * voice.mute.next() + voice.declick.next();
                voice.pan_now += (target - voice.pan_now) * self.pan_step;
                voice.last = heard;
                *to_mid += heard;
                *to_side += heard * voice.pan_now;
            }
        }
    }

    fn level(&self, index: usize) -> f32 {
        self.voices
            .get(index)
            .filter(|voice| voice.sounding)
            .map_or(0.0, |voice| voice.moving.clamp(1.0e-6, 1.0))
    }

    fn is_held(&self, index: usize) -> bool {
        self.voices
            .get(index)
            .is_some_and(|voice| voice.held || voice.deferred)
    }

    fn observe(&self, index: usize, picture: &mut MotionVoice) {
        let Some(voice) = self.voices.get(index) else {
            return;
        };
        picture.level = self.level(index);
        picture.contact = voice.contact;
        picture.excitation = if voice.hammer.is_striking() { 1.0 } else { 0.0 };
        // A Clavinet's voice is a string between two bridges, and is drawn as one; a tine and
        // a reed are the clamped bars the model as a whole says it is.
        if voice.piano == Piano::Clavinet {
            picture.geometry = Some(MotionGeometry::String);
        }
        let shown = voice.modes.min(picture.partials.len());
        let last = (picture.points.len() - 1) as f32;
        for (at, point) in picture.points.iter_mut().enumerate() {
            let x = at as f32 / last;
            *point = (0..shown)
                .map(|mode| {
                    let shape = match voice.piano {
                        Piano::Clavinet => (PI * (mode + 1) as f32 * x).sin(),
                        _ => mode_shape(mode.saturating_sub(1), x, true),
                    };
                    voice.rotors.at(mode).1 * shape
                })
                .sum::<f32>()
                * DISPLAY;
        }
        for (mode, value) in picture.partials.iter_mut().enumerate() {
            let (re, im) = voice.rotors.at(mode);
            *value = if mode < shown {
                re.hypot(im) * DISPLAY
            } else {
                0.0
            };
        }
        let modes = picture.modes.len();
        picture.modes.copy_from_slice(&picture.partials[..modes]);
        let scale = voice.hammer.velocity / voice.hammer.hardest.max(1.0e-9);
        for (slot, force) in picture.scope.iter_mut().zip(&voice.hammer.trace) {
            *slot = force * scale;
        }
    }
}

#[cfg(test)]
mod tests {
    use auris_core::motion::MotionMonitor;
    use auris_core::plugin::pitch_to_hz;
    use auris_core::{
        AudioBuffer, Instrument, NoteEvent, ParamId, Parameterized, PrepareContext, ProcessContext,
    };
    use auris_dsp::loudness::integrated_lufs;

    use super::*;
    use crate::level_reference::{REFERENCE_LUFS, phrase, render};
    use crate::test_support::{Rig, count_allocations, goertzel, max_step, peak, peak_db, rms};
    use crate::{Model, Physical};

    const RATE: f64 = 48_000.0;
    const ALL: [Piano; 3] = [Piano::Tine, Piano::Reed, Piano::Clavinet];

    fn built(piano: Piano) -> Physical {
        let mut instrument = Physical::new(Model::ElectricPiano);
        assert!(instrument.set_param_by_key("instrument", piano as u8 as f32));
        instrument
    }

    fn rig(piano: Piano) -> Rig {
        Rig::new(Box::new(built(piano)), RATE, 256, 2)
    }

    fn on(frame: u32, pitch: u8, velocity: f32) -> NoteEvent {
        NoteEvent::note_on(frame, pitch, velocity)
    }

    fn off(frame: u32, key: u8) -> NoteEvent {
        NoteEvent::NoteOff { frame, key }
    }

    fn controller(frame: u32, number: u8, value: f32) -> NoteEvent {
        NoteEvent::Controller {
            frame,
            number,
            value,
        }
    }

    fn hz(pitch: u8) -> f64 {
        f64::from(pitch_to_hz(f32::from(pitch)))
    }

    /// Size of harmonic `n` of `pitch` over the first's.
    fn harmonic(audio: &[f32], pitch: u8, n: f64) -> f64 {
        goertzel(audio, RATE, hz(pitch) * n) / goertzel(audio, RATE, hz(pitch))
    }

    fn level_db(samples: &[f32]) -> f32 {
        20.0 * rms(samples).max(1.0e-9).log10()
    }

    #[test]
    fn a_hard_note_barks_and_a_soft_one_does_not() {
        for piano in [Piano::Tine, Piano::Reed] {
            for pitch in [40_u8, 52, 60, 67] {
                let bark = |velocity: f32| {
                    let audio = rig(piano).render(14_400, &[on(0, pitch, velocity)]);
                    let ringing = &audio[2_400..12_000];
                    harmonic(ringing, pitch, 2.0).hypot(harmonic(ringing, pitch, 3.0))
                };
                let (soft, hard) = (bark(0.2), bark(1.0));
                assert!(soft < 0.22, "{piano:?} {pitch}: {soft} played softly");
                assert!(hard > 0.35, "{piano:?} {pitch}: {hard} played hard");
                assert!(hard > soft * 3.5, "{piano:?} {pitch}: {soft} to {hard}");
            }
        }
    }

    #[test]
    fn the_bark_control_is_how_far_the_pickup_bends_the_wave() {
        for piano in [Piano::Tine, Piano::Reed] {
            let bark = |control: f32| {
                let mut rig = rig(piano);
                rig.set_param("bark", control);
                let audio = rig.render(14_400, &[on(0, 52, 0.8)]);
                harmonic(&audio[2_400..12_000], 52, 2.0)
            };
            let (clean, dirty) = (bark(0.0), bark(0.9));
            assert!(dirty > clean * 2.0, "{piano:?}: {clean} to {dirty}");
        }
    }

    #[test]
    fn a_small_motion_comes_out_of_every_pickup_at_its_own_size() {
        for fundamental in [131.0_f32, 262.0, 1_046.0] {
            for bark in [0.0, 0.45, 1.0] {
                for mut pickup in [
                    Pickup::magnetic(fundamental, bark, 1.0, 2.0e4, 48_000.0),
                    Pickup::electrostatic(fundamental, bark, 2.0e4, 48_000.0),
                ] {
                    pickup.bend(1.0);
                    let out: Vec<f32> = (0..48_000)
                        .map(|n| {
                            pickup.hear(1.0e-2 * (TAU * fundamental * n as f32 / 48_000.0).sin())
                        })
                        .collect();
                    let gain = goertzel(&out[24_000..], RATE, f64::from(fundamental)) / 1.0e-2;
                    assert!(
                        (gain - 1.0).abs() < 0.12,
                        "{fundamental} Hz, bark {bark}, magnetic {}: {gain}",
                        pickup.magnetic
                    );
                }
            }
        }
    }

    #[test]
    fn all_three_play_the_reference_phrase_at_the_reference_level() {
        for piano in ALL {
            let mut instrument = built(piano);
            let out = render(&mut instrument, &phrase(Model::ElectricPiano.id()));
            let lufs = integrated_lufs(&out).unwrap();
            let peak = peak_db(out.channel(0)).max(peak_db(out.channel(1)));
            println!("{piano:?}: {lufs:.2} LUFS, peak {peak:.2} dBFS");
            assert!(
                (lufs - REFERENCE_LUFS).abs() < 0.4,
                "{piano:?} plays at {lufs} LUFS"
            );
            assert!(peak < -1.5, "{piano:?} peaks at {peak} dBFS");
        }
    }

    #[test]
    fn the_three_are_three_instruments() {
        // What is in the note once it has settled, and how long it sings.
        let measured = ALL.map(|piano| {
            let audio = rig(piano).render(96_000, &[on(0, 60, 0.6)]);
            let ringing = &audio[2_400..12_000];
            let upper: f64 = (3..=8).map(|n| harmonic(ringing, 60, f64::from(n))).sum();
            let fall = level_db(&audio[9_600..14_400]) - level_db(&audio[57_600..62_400]);
            let bell = (600..=850)
                .step_by(2)
                .map(|step| goertzel(&audio[..4_800], RATE, hz(60) * f64::from(step) * 0.01))
                .fold(0.0, f64::max)
                / goertzel(&audio[..4_800], RATE, hz(60));
            (upper, fall, bell)
        });
        let [tine, reed, clavinet] = measured;
        // A string has a full series; a tine and a reed have what their pickups add.
        assert!(clavinet.0 > 3.0 * tine.0, "{measured:?}");
        assert!(clavinet.0 > 3.0 * reed.0, "{measured:?}");
        // The tonebar keeps a tine singing longest.
        assert!(tine.1 + 4.0 < reed.1, "{measured:?}");
        assert!((tine.1 - clavinet.1).abs() > 2.0, "{measured:?}");
        // The bell is the tine's.
        assert!(tine.2 > 2.0 * reed.2, "{measured:?}");
    }

    #[test]
    fn each_is_in_tune_across_the_keyboard() {
        for piano in ALL {
            for pitch in [36_u8, 48, 60, 72, 84] {
                let audio = rig(piano).render(48_000, &[on(0, pitch, 0.5)]);
                let cents = (-200..=200)
                    .map(|tenths| f64::from(tenths) * 0.1)
                    .max_by(|a, b| {
                        let at = |cents: f64| {
                            goertzel(
                                &audio[4_800..38_400],
                                RATE,
                                hz(pitch) * (cents / 1200.0).exp2(),
                            )
                        };
                        at(*a).total_cmp(&at(*b))
                    })
                    .unwrap();
                assert!(cents.abs() < 4.0, "{piano:?} {pitch}: {cents} cents");
            }
        }
    }

    #[test]
    fn no_overtone_folds_back_under_a_hard_high_note() {
        // Where the harmonics past the band edge would land, and none of the note's own do.
        for piano in ALL {
            for pitch in [89_u8, 96, 101] {
                let audio = rig(piano).render(14_400, &[on(0, pitch, 1.0)]);
                let ringing = &audio[2_400..12_000];
                let own = goertzel(ringing, RATE, hz(pitch));
                let first = (RATE * 0.5 / hz(pitch)).ceil() as u32;
                for n in first..first + 4 {
                    let folded = goertzel(ringing, RATE, RATE - hz(pitch) * f64::from(n));
                    let below = 20.0 * (folded / own).log10();
                    assert!(
                        below < -60.0,
                        "{piano:?} {pitch}: harmonic {n} folds at {below}"
                    );
                }
            }
        }
    }

    #[test]
    fn the_pedal_holds_a_note_and_the_damper_ends_it() {
        for piano in ALL {
            let free = rig(piano).render(48_000, &[on(0, 60, 0.8)]);
            let damped = rig(piano).render(48_000, &[on(0, 60, 0.8), off(9_600, 60)]);
            let held = rig(piano).render(
                48_000,
                &[controller(0, 64, 1.0), on(0, 60, 0.8), off(9_600, 60)],
            );
            assert_eq!(free, held, "{piano:?}: the pedal did not hold the note");
            let after = 9_600 + 7_200..9_600 + 9_600;
            let taken = level_db(&free[after.clone()]) - level_db(&damped[after]);
            assert!(taken > 45.0, "{piano:?}: the damper took {taken} dB");
            // Up comes the pedal, and the note it held goes the same way.
            let mut rig = rig(piano);
            rig.render(
                24_000,
                &[controller(0, 64, 1.0), on(0, 60, 0.8), off(9_600, 60)],
            );
            assert_eq!(rig.instrument.active_voices(), 1);
            let ending = rig.render(24_000, &[controller(0, 64, 0.0)]);
            let left = level_db(&ending[7_200..9_600]);
            assert!(left < level_db(&free[31_200..33_600]) - 45.0, "{left}");
            assert_eq!(rig.instrument.active_voices(), 0, "{piano:?} never ended");
        }
    }

    #[test]
    fn a_half_pedal_brushes_the_steel() {
        let ending = |pedal: f32| {
            let audio = rig(Piano::Tine).render(
                24_000,
                &[controller(0, 64, pedal), on(0, 60, 0.8), off(4_800, 60)],
            );
            level_db(&audio[9_600..12_000])
        };
        let (up, half, down) = (ending(0.0), ending(0.5), ending(1.0));
        assert!(up + 6.0 < half && half + 6.0 < down, "{up} {half} {down}");
    }

    #[test]
    fn striking_a_ringing_key_again_neither_piles_up_nor_clicks() {
        for piano in ALL {
            let mut comped = rig(piano);
            comped.set_param("key_noise", 0.0);
            let strikes = 12_u32;
            let mut events = vec![controller(0, 64, 1.0)];
            for strike in 0..strikes {
                let at = strike * 6_000;
                events.extend([on(at, 60, 0.7), off(at + 3_000, 60)]);
            }
            let audio = comped.render(strikes as usize * 6_000, &events);
            let first = level_db(&audio[1_200..6_000]);
            let last = level_db(&audio[11 * 6_000 + 1_200..]);
            assert!(last < first + 3.5, "{piano:?}: {first} dB grew to {last}");
            if piano == Piano::Clavinet {
                // Its tangent clicks on the anvil whatever the control says, as it should.
                continue;
            }
            // The poles draw in; the wave itself carries on through the blow.
            let blow = 6_000;
            let before = max_step(&audio[blow - 1_000..blow]);
            let across = max_step(&audio[blow - 2..blow + 4]);
            assert!(across < before * 1.3, "{piano:?}: {before} then {across}");
        }
    }

    #[test]
    fn the_tremolo_pans_the_sides_and_leaves_the_middle_alone() {
        for piano in ALL {
            let play = |tremolo: f32, wheel: f32| {
                let mut rig = rig(piano);
                rig.set_param("tremolo", tremolo);
                rig.render_stereo(
                    48_000,
                    &[controller(0, 1, wheel), on(0, 48, 0.8), on(0, 64, 0.8)],
                )
            };
            let middle = |(left, right): &(Vec<f32>, Vec<f32>)| -> Vec<f32> {
                left.iter().zip(right).map(|(l, r)| (l + r) * 0.5).collect()
            };
            let (still, swept, wheel) = (play(0.0, 0.0), play(1.0, 0.0), play(0.0, 1.0));
            assert_eq!(swept, wheel, "{piano:?}: the wheel is the same tremolo");
            let (a, b) = (middle(&still), middle(&swept));
            let error: Vec<f32> = a.iter().zip(&b).map(|(a, b)| a - b).collect();
            assert!(
                peak(&error) <= peak(&a) * 1.0e-4,
                "{piano:?}: {}",
                peak(&error)
            );
            // Where the sound is, a fiftieth of a second at a time.
            let balance = |(left, right): &(Vec<f32>, Vec<f32>)| {
                let sides: Vec<f32> = left
                    .chunks(960)
                    .zip(right.chunks(960))
                    .map(|(l, r)| level_db(r) - level_db(l))
                    .collect();
                sides.iter().fold(f32::MIN, |a, b| a.max(*b))
                    - sides.iter().fold(f32::MAX, |a, b| a.min(*b))
            };
            assert!(balance(&swept) > 20.0, "{piano:?}: {}", balance(&swept));
            assert!(balance(&still) < balance(&swept) * 0.4, "{piano:?}");
        }
    }

    #[test]
    fn a_bend_moves_the_pitch_and_not_the_level() {
        for piano in ALL {
            let play = |semitones: f32| {
                let bend = NoteEvent::PitchBend {
                    frame: 4_800,
                    semitones,
                };
                rig(piano).render(14_400, &[on(0, 60, 0.7), bend])
            };
            let (plain, bent) = (play(0.0), play(12.0));
            let rose = level_db(&bent[4_800..9_600]) - level_db(&plain[4_800..9_600]);
            // The coil's corner takes a little more from a higher note, and a reed's circuit
            // passes a little more of it.
            assert!(rose.abs() < 4.5, "{piano:?} rose {rose} dB with its pitch");
            let octave = goertzel(&bent[6_000..], RATE, hz(72));
            assert!(octave > goertzel(&bent[6_000..], RATE, hz(60)) * 10.0);
            // And it moves without a step in the wave.
            let wheel = play(2.0);
            let before = max_step(&wheel[3_800..4_800]);
            let across = max_step(&wheel[4_798..4_804]);
            assert!(across < before * 1.3, "{piano:?}: {before} then {across}");
        }
    }

    /// Everything a player does to it, with more notes than it has voices.
    fn workout() -> Vec<NoteEvent> {
        let mut events = vec![on(5, 48, 0.9), on(300, 60, 0.4), controller(700, 64, 1.0)];
        for note in 0..40_u8 {
            let at = 1_000 + u32::from(note) * 97;
            events.push(on(at, 36 + note % 30, 0.3 + f32::from(note % 7) * 0.1));
            events.push(off(at + 90, 36 + note % 30));
        }
        events.extend([
            NoteEvent::PitchBend {
                frame: 5_001,
                semitones: -1.5,
            },
            controller(5_500, 1, 0.8),
            controller(6_013, 64, 0.5),
            controller(7_201, 64, 0.0),
        ]);
        events
    }

    #[test]
    fn nothing_depends_on_the_block_size() {
        for piano in ALL {
            let renders = [1_usize, 64, 333, 1_024].map(|block| {
                let mut rig = Rig::new(Box::new(built(piano)), RATE, block, 2);
                rig.render_stereo(9_600, &workout())
            });
            assert!(peak(&renders[0].0) > 0.01);
            for other in &renders[1..] {
                assert!(*other == renders[0], "{piano:?} heard the block size");
            }
        }
    }

    #[test]
    fn playing_watching_and_turning_the_controls_allocate_nothing() {
        for piano in ALL {
            let mut instrument = built(piano);
            instrument.prepare(&PrepareContext::new(RATE, 256, 2));
            let monitor: std::sync::Arc<MotionMonitor> = instrument.motion_monitor().unwrap();
            monitor.watch(true);
            let ctx = ProcessContext::realtime(RATE, 256, 0, 120.0, true);
            let mut buffer = AudioBuffer::stereo(256, RATE);
            let count = instrument.parameters().len() as u32;
            let allocations = count_allocations(|| {
                for step in 0..120_u32 {
                    let key = 30 + (step % 50) as u8;
                    let id = ParamId(1 + step % (count - 1));
                    instrument.set_param(id, instrument.param(id) * 1.01);
                    let events = [
                        on(0, key, 0.8),
                        controller(30, 64, (step % 3) as f32 * 0.5),
                        off(200, key.saturating_sub(3)),
                    ];
                    instrument.process(&events, &mut buffer, &ctx);
                }
                instrument.process(&[NoteEvent::AllSoundOff { frame: 9 }], &mut buffer, &ctx);
                instrument.reset();
            });
            assert_eq!(allocations, 0, "{piano:?}");
        }
    }

    #[test]
    fn a_clavinet_is_shown_as_a_string_and_watching_changes_nothing_heard() {
        for piano in ALL {
            let events = [on(0, 48, 0.9), on(600, 60, 0.6), off(3_000, 48)];
            let mut plain = rig(piano);
            let mut watched = rig(piano);
            let monitor = watched.instrument.motion_monitor().unwrap();
            monitor.watch(true);
            let heard = watched.render_stereo(6_000, &events);
            assert!(peak(&heard.0) > 0.01, "{piano:?} is silent");
            assert!(heard == plain.render_stereo(6_000, &events), "{piano:?}");
            let frame = monitor.read().unwrap();
            // The model is a bar; only the instrument that is strung says otherwise.
            assert_eq!(frame.geometry, MotionGeometry::Bar);
            let expected = (piano == Piano::Clavinet).then_some(MotionGeometry::String);
            let sounding: Vec<_> = frame.voices.iter().filter(|v| v.level > 0.0).collect();
            assert_eq!(sounding.len(), 2, "{piano:?}");
            for voice in sounding {
                assert_eq!(voice.geometry, expected, "{piano:?}");
                assert!(voice.points.iter().any(|point| point.abs() > 1.0e-6));
                if piano == Piano::Clavinet {
                    // Still at both bridges, as a string is and the free end of a tine is not.
                    let tallest = voice.points.iter().fold(0.0_f32, |a, b| a.max(b.abs()));
                    assert!(voice.points[0].abs() < tallest * 0.01, "{:?}", voice.points);
                    assert!(
                        voice.points[63].abs() < tallest * 0.01,
                        "{:?}",
                        voice.points
                    );
                }
            }
        }
    }

    #[test]
    fn nothing_a_host_can_send_breaks_it() {
        for piano in ALL {
            for rate in [8_000.0, 22_050.0, 44_100.0, 192_000.0, f64::MAX] {
                for extreme in [None, Some(false), Some(true)] {
                    let mut instrument = built(piano);
                    let ids: Vec<_> = instrument
                        .parameters()
                        .iter()
                        .filter(|p| p.key != "instrument" && p.key != "level")
                        .map(|p| (p.id, p.min, p.max))
                        .collect();
                    for (id, min, max) in ids {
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
                        let bend = [24.0, -24.0, f32::NAN, f32::INFINITY][usize::from(key % 4)];
                        let events = [
                            on(0, key, if key % 5 == 0 { f32::NAN } else { 1.0 }),
                            NoteEvent::NoteOn {
                                frame: 3,
                                key,
                                pitch: [f32::NAN, 1.0e9, -1.0e9][usize::from(key % 3)],
                                velocity: 1.0,
                            },
                            NoteEvent::PitchBend {
                                frame: 100,
                                semitones: bend,
                            },
                            controller(150, 74, f32::NAN),
                            off(200, key),
                        ];
                        instrument.process(&events, &mut buffer, &ctx);
                        for channel in 0..2 {
                            assert!(
                                buffer.channel(channel).iter().all(|s| s.is_finite()),
                                "{piano:?} at {rate}, key {key}"
                            );
                            loudest = loudest.max(peak(buffer.channel(channel)));
                        }
                    }
                    assert!(loudest < 12.0, "{piano:?} at {rate}: {loudest}");
                }
            }
        }
    }

    #[test]
    fn a_soft_blow_stays_longer_than_a_hard_one() {
        let seconds = |velocity: f32| {
            let mut hammer = Hammer::throw(velocity, 8_000.0, 0.35, 0.001, 2.0);
            while hammer.is_striking() {
                hammer.step(0.0, 0.0, 1.0 / 192_000.0);
            }
            hammer.age
        };
        let (soft, hard) = (seconds(0.2), seconds(1.0));
        assert!((0.000_8..0.001_2).contains(&hard), "hard {hard}");
        assert!(soft > hard * 1.6, "{soft} against {hard}");
    }
}
