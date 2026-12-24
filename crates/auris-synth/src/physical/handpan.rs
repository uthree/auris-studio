//! Tuned shells and glass: a handpan, a steel tongue drum and a set of wine glasses.
//!
//! A handpan is a steel dome with ovals hammered into it, and its maker's whole craft is
//! bringing three modes of each oval into line: the oval moving as one, the oval split across
//! its length, an octave up, and split across its width, a twelfth up. Nothing above those
//! three is tuned. The steel is thin, so a hard blow bends the shell far enough for its modes
//! to stop being independent: the lowest hands some of its energy up to the octave and the
//! twelfth, which swell a moment after the blow, and the note starts a hair flat, as a curved
//! shell softens when it is pushed. The other ovals tuned to an octave or a fifth of the note
//! are on the same dome and are set going through it, slowly, because the steel between them
//! passes little; and under it all the air in the vessel breathes through the hole in the
//! bottom, the *gu*, once per blow.
//!
//! A tongue drum is the same vessel with tongues cut out of it. A tongue is a cantilever with
//! weight at its tip, held only at its root, so it loses less, rings longer and has fewer
//! overtones to give. A wine glass is a shell clamped at its stem and free at its rim, whose
//! modes go round it in two, three, four and five waves. The water that tunes it slops to and
//! fro and loads one side of the rim and then the other, so the pitch is never quite still.
//!
//! Each mode is two, of the same shape turned through half a wave and tuned a little apart by
//! whatever is not perfectly round. A strike shares itself between the two by where it lands.
//! A wet finger drawn round the rim does the same, but goes on doing it, and moves: it grips
//! the glass and lets go, feeding whatever motion is already there until the rim is going as
//! fast as the finger can follow.

use std::borrow::Cow;
use std::f32::consts::{PI, TAU};

use auris_core::motion::MotionVoice;
use auris_core::{ParamDescriptor, ParamUnit, ParamValueCurve};

use super::bars::Impact;
use super::body::seeded;
use super::rotors::{LANES, Rotor, Rotors, decay_rate, pole};
use super::{
    BLOW_WINDOW, Declick, Engine, Mute, Note, Performance, Quality, TICK, hertz, nearest_key,
};
use crate::ParamBank;

const P_INSTRUMENT: u32 = 0;
const P_HARDNESS: u32 = 1;
const P_POSITION: u32 = 2;
const P_DECAY: u32 = 3;
const P_DAMPING: u32 = 4;
const P_SYMPATHY: u32 = 5;
const P_WARBLE: u32 = 6;
const P_RELEASE: u32 = 7;
const P_TECHNIQUE: u32 = 8;

const INSTRUMENTS: &[Cow<'static, str>] = &[
    Cow::Borrowed("Handpan"),
    Cow::Borrowed("Tongue Drum"),
    Cow::Borrowed("Glass Harp"),
];
const TECHNIQUES: &[Cow<'static, str>] = &[Cow::Borrowed("Struck"), Cow::Borrowed("Rubbed")];

/// Most modes of one note; each is a pair.
const MODES: usize = 6;
/// Modes a finger drawn round the rim keeps going.
const RUBBED: usize = 3;
/// Motions that swell after the blow; each is two phasors.
const SWELLS: usize = LANES / 2;
const FLOOR: f32 = 1.0e-6;
const DISPLAY: f32 = 0.05;
const REFERENCE_HZ: f32 = 261.63;
/// The highest a mode is ever turned at, over the sample rate. What sways a mode moves it by
/// far less than what is left under 0.44.
const BAND: f32 = 0.436;
/// How quickly a mode bent past the top of the band is put out, in seconds.
const OUT_OF_BAND: f32 = 0.004;
/// How far to either side the two halves of a pair are heard, at unit width.
const SPREAD: f32 = 0.24;
/// How far to one side a neighbouring note is heard, at unit width.
const NEIGHBOUR: f32 = 0.3;
/// Radians per radian in a cent.
const CENT: f32 = std::f32::consts::LN_2 / 1200.0;
/// How fast a finger feeds a motion far below the speed it can follow, in nepers a second.
const GRIP: f32 = 130.0;
/// How fast it puts out whatever is not lined up with it, in nepers a second.
const HOLD: f32 = 500.0;
/// How rough the finger's grip is. It is also what sets going a rim that has stopped.
const GRAIN: f32 = 0.006;
/// Where a rubbed rim starts, over where the finger takes it.
const FIRST_TOUCH: f32 = 0.06;

/// One mode: its frequency over the note's, how strongly a blow rouses it, how long it rings
/// relative to the note's decay time, and how many waves it has around the rim.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct Mode {
    ratio: f32,
    strength: f32,
    ring: f32,
    lobes: u8,
}

const fn mode(ratio: f32, strength: f32, ring: f32, lobes: u8) -> Mode {
    Mode {
        ratio,
        strength,
        ring,
        lobes,
    }
}

/// The three a maker tunes, then the shell's own.
const HANDPAN: [Mode; 6] = [
    mode(1.0, 1.0, 1.0, 1),
    mode(2.0, 0.72, 0.72, 2),
    mode(2.985, 0.9, 0.62, 2),
    mode(4.02, 0.24, 0.3, 3),
    mode(5.38, 0.17, 0.2, 3),
    mode(6.85, 0.12, 0.12, 4),
];
/// A weighted cantilever's, held at its root.
const TONGUE: [Mode; 5] = [
    mode(1.0, 1.0, 1.5, 1),
    mode(2.004, 0.34, 1.05, 1),
    mode(3.01, 0.12, 0.5, 2),
    mode(4.72, 0.045, 0.2, 2),
    mode(6.35, 0.022, 0.1, 3),
];
/// Two, three, four and five waves round the rim.
const GLASS: [Mode; 4] = [
    mode(1.0, 1.0, 1.0, 2),
    mode(2.32, 0.46, 0.6, 3),
    mode(3.88, 0.24, 0.34, 4),
    mode(5.66, 0.13, 0.2, 5),
];

/// What is played.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum Shell {
    /// A dome of nitrided steel with tuned ovals and a hole in the bottom.
    #[default]
    Handpan,
    /// A closed steel tank with tongues cut in its top.
    Tongue,
    /// Wine glasses, tuned with water.
    Glass,
}

impl Shell {
    fn from_value(value: f32) -> Self {
        match value.round() as i32 {
            i32::MIN..=0 => Self::Handpan,
            1 => Self::Tongue,
            _ => Self::Glass,
        }
    }

    fn modes(self) -> &'static [Mode] {
        match self {
            Self::Handpan => &HANDPAN,
            Self::Tongue => &TONGUE,
            Self::Glass => &GLASS,
        }
    }

    /// How much of mode `number` a blow at `position` rouses, from the middle of the oval, the
    /// tip of the tongue or the lip of the glass (0) out to the shoulder, the root or the bowl.
    fn shape(self, number: usize, position: f32) -> f32 {
        let at = position.clamp(0.0, 1.0);
        match (self, number) {
            (Self::Handpan, 0) => 1.0 - 0.45 * at * at,
            // Split across the middle, so the middle barely moves.
            (Self::Handpan, 1) => 0.35 + 0.75 * (PI * at).sin(),
            (Self::Handpan, 2) => 0.3 + 0.8 * (PI * at.powf(1.2)).sin(),
            (Self::Handpan, _) => 0.35 + 0.9 * at,
            (Self::Tongue, 0) => 1.0 - 0.6 * at * at,
            (Self::Tongue, _) => 0.4 + 0.6 * (PI * number as f32 * at).cos().abs(),
            (Self::Glass, 0) => 1.0 - 0.2 * at,
            (Self::Glass, _) => 0.75 + 0.5 * at,
        }
    }

    /// How far apart the two halves of each pair are tuned, as a fraction of their frequency,
    /// with the warble control at one.
    fn split(self) -> f32 {
        match self {
            Self::Handpan => 3.0e-3,
            Self::Tongue => 1.4e-3,
            Self::Glass => 2.0e-3,
        }
    }

    /// Length of the finger's contact at middle C and medium hardness, in seconds.
    fn contact(self) -> f32 {
        match self {
            Self::Handpan => 0.001_5,
            Self::Tongue => 0.001_9,
            Self::Glass => 0.000_7,
        }
    }

    /// The air inside: where it resonates, how long it rings and how strongly a blow moves it
    /// against the note. Lower notes are on bigger vessels.
    fn cavity(self, pitch: f32) -> (f32, f32, f32) {
        let up = ((pitch - 45.0) / 36.0).clamp(0.0, 1.0);
        match self {
            Self::Handpan => (82.0 + 14.0 * up, 0.38, 0.5),
            Self::Tongue => (140.0 + 80.0 * up, 0.2, 0.42),
            // What is left of the bowl above the water.
            Self::Glass => (420.0 + 260.0 * up, 0.07, 0.08),
        }
    }

    /// How strongly the notes an octave and a fifth away answer, with the control at one.
    fn neighbours(self) -> [f32; 2] {
        match self {
            Self::Handpan => [0.42, 0.26],
            Self::Tongue => [0.26, 0.15],
            Self::Glass => [0.12, 0.07],
        }
    }

    /// How much of the lowest mode's motion a full blow hands to the second and third.
    fn coupling(self) -> [f32; 2] {
        match self {
            Self::Handpan => [0.4, 0.4],
            Self::Tongue => [0.05, 0.02],
            Self::Glass => [0.0, 0.0],
        }
    }

    /// Cents flat a full blow starts, as the shell softens under it.
    fn softening(self) -> f32 {
        match self {
            Self::Handpan => 5.0,
            Self::Tongue => 1.2,
            Self::Glass => 0.0,
        }
    }

    /// What a finger drawn round it does to each mode it feeds, against the lowest, and how
    /// many times a second it goes round.
    fn rub(self) -> ([f32; RUBBED], f32) {
        match self {
            Self::Handpan => ([1.0, 0.3, 0.16], 0.8),
            Self::Tongue => ([1.0, 0.16, 0.05], 0.8),
            Self::Glass => ([1.0, 0.13, 0.04], 1.1),
        }
    }

    /// Levels that put every instrument and both techniques at the reference loudness on the
    /// standard phrase: struck, then rubbed.
    fn levels(self) -> (f32, f32) {
        match self {
            Self::Handpan => (0.407, 0.257),
            Self::Tongue => (0.529, 0.267),
            Self::Glass => (0.4445, 0.272),
        }
    }
}

pub(super) fn descriptors() -> Vec<ParamDescriptor> {
    vec![
        ParamDescriptor::new(P_INSTRUMENT, "instrument", "Instrument", 0.0, 2.0, 0.0)
            .with_choices(INSTRUMENTS),
        ParamDescriptor::percent(P_HARDNESS, "hardness", "Finger Hardness", 0.45),
        ParamDescriptor::percent(P_POSITION, "position", "Strike Position", 0.35),
        ParamDescriptor::new(P_DECAY, "decay", "Decay", 0.5, 18.0, 6.5)
            .with_unit(ParamUnit::Seconds)
            .with_curve(ParamValueCurve::Logarithmic),
        ParamDescriptor::percent(P_DAMPING, "damping", "Damping", 0.22),
        ParamDescriptor::percent(P_SYMPATHY, "sympathy", "Sympathetic Bloom", 0.4),
        ParamDescriptor::percent(P_WARBLE, "warble", "Shell Warble", 0.35),
        ParamDescriptor::new(P_RELEASE, "release", "Release", 0.04, 3.0, 0.45)
            .with_unit(ParamUnit::Seconds)
            .with_curve(ParamValueCurve::Logarithmic),
        ParamDescriptor::new(P_TECHNIQUE, "technique", "Technique", 0.0, 1.0, 0.0)
            .with_choices(TECHNIQUES),
    ]
}

/// How much of a mode at `hz` a fingertip's push lasting `seconds` leaves in it: the spectrum
/// of a raised-cosine pulse of unit area, which is what flesh gives — it meets the steel and
/// leaves it without a corner.
fn push_spectrum(hz: f32, seconds: f32) -> f32 {
    let x = hz * seconds;
    if x < 1.0e-3 {
        return 1.0;
    }
    let rest = 1.0 - x * x;
    if rest.abs() < 1.0e-3 {
        return 0.5;
    }
    ((PI * x).sin() / (PI * x * rest)).abs()
}

/// Cents of sway the water gives a glass with the warble control at `warble`: a tuned glass is
/// never still by less than one and a half, unless it is asked to be.
fn slosh_depth(warble: f32) -> f32 {
    (1.5 + 3.0 * warble) * (warble * 10.0).min(1.0)
}

/// A pole and how far it turns a sample, so that it can be turned a little further without
/// working it out again.
#[derive(Clone, Copy, Debug, Default)]
struct Turn {
    cosine: f32,
    sine: f32,
    radians: f32,
}

impl Turn {
    /// The pole of a mode at `hz` losing `nepers` a second, held under the top of the band.
    fn new(hz: f32, nepers: f32, rate: f32) -> Self {
        let top = rate * BAND;
        let (hz, nepers) = if hz < top {
            (hz, nepers)
        } else {
            (top, nepers + decay_rate(OUT_OF_BAND))
        };
        let (cosine, sine) = pole(hz, nepers, rate);
        Self {
            cosine,
            sine,
            radians: TAU * hz / rate,
        }
    }

    /// The pole `cents` further round. The angle is a few thousandths of a radian at most, so
    /// two terms of its cosine leave the radius where it was to within single precision.
    fn sway(self, cents: f32) -> (f32, f32) {
        let angle = self.radians * cents * CENT;
        let along = 1.0 - 0.5 * angle * angle;
        (
            self.cosine * along - self.sine * angle,
            self.sine * along + self.cosine * angle,
        )
    }
}

#[derive(Clone, Copy, Debug, Default)]
struct Settings {
    shell: Shell,
    hardness: f32,
    position: f32,
    decay: f32,
    damping: f32,
    sympathy: f32,
    warble: f32,
    release: f32,
    rubbed: bool,
}

/// A finger being drawn round the rim.
#[derive(Clone, Copy, Debug, Default)]
struct Finger {
    /// Where it is round the rim, and how far it goes in a sample.
    angle: f32,
    step: f32,
    /// How firmly it is on the rim, from nothing to all the way.
    pressure: f32,
    /// How fast it takes each mode it feeds.
    speeds: [f32; RUBBED],
    /// State of the roughness of its grip.
    grain: u32,
}

impl Finger {
    /// The cosine and sine of `lobes` times where it is, from those of where it is.
    fn around(turn: (f32, f32), lobes: u8) -> (f32, f32) {
        let mut at = turn;
        for _ in 1..lobes {
            at = (at.0 * turn.0 - at.1 * turn.1, at.0 * turn.1 + at.1 * turn.0);
        }
        at
    }

    fn roughness(&mut self) -> f32 {
        self.grain = self
            .grain
            .wrapping_mul(1_664_525)
            .wrapping_add(1_013_904_223);
        (self.grain >> 8) as f32 / (1 << 23) as f32 - 1.0
    }
}

#[derive(Clone, Debug, Default)]
struct Voice {
    shell: Shell,
    /// The two halves of every pair, each heard on its own side. The phasor after the last
    /// mode is the air in the vessel, half of it in each.
    halves: [Rotors; 2],
    turns: [[Turn; LANES]; 2],
    hz: [[f32; LANES]; 2],
    nepers: [f32; LANES],
    partials: usize,
    /// What swells after the blow: the octave and fifth neighbours, and the octave and twelfth
    /// of the oval itself. Something driven at its own frequency by something that is dying
    /// away is the difference of two decays, so each is a slow phasor less a quick one.
    swell: Rotors,
    swell_hz: [f32; SWELLS],
    swell_turns: [Turn; LANES],
    /// How much quicker the quick one of each is, in nepers a second.
    swell_rise: [f32; SWELLS],
    pitch: f32,
    position: f32,
    sounding: bool,
    held: bool,
    /// How much of a hand is on the shell, from none (0) to all of it (1).
    damped: f32,
    /// Nepers a second lost to fingers that have since struck the same note.
    absorbed: f32,
    /// Samples into the finger's push, and how many it lasts.
    pushed: usize,
    push: usize,
    /// How long the finger stayed, in seconds, and how hard it came down.
    blow: (f32, f32),
    /// Cents flat the shell still is from the blow.
    softened: f32,
    /// Where the water is in its swing, how far that goes in a tick, and how much it swings.
    slosh: f32,
    slosh_step: f32,
    slosh_size: f32,
    /// Whether the poles are anywhere but where the note is tuned.
    swaying: bool,
    rubbed: bool,
    finger: Finger,
    impact: Impact,
    pan: f32,
    width: f32,
    neighbour: f32,
    declick: Declick,
    mute: Mute,
    last: f32,
    moving: f32,
    loudest: f32,
}

impl Voice {
    fn modes(&self) -> &'static [Mode] {
        &self.shell.modes()[..self.partials]
    }

    fn is_pushed(&self) -> bool {
        self.pushed < self.push
    }

    fn is_rubbing(&self) -> bool {
        self.rubbed && (self.held || self.finger.pressure > 1.0e-4)
    }

    /// The note's decay time: a bigger oval, tongue or glass rings longer.
    fn seconds(&self, settings: &Settings) -> f32 {
        (settings.decay * (REFERENCE_HZ / hertz(self.pitch)).sqrt()).clamp(0.03, 60.0)
    }

    /// Works out how fast everything is dying away.
    fn reckon(&mut self, settings: &Settings) {
        let seconds = self.seconds(settings);
        let extra = self.damped * decay_rate(settings.release) + self.absorbed;
        let modes = self.modes();
        let highest = self.shell.modes().last().map_or(1.0, |mode| mode.ratio);
        for (slot, mode) in self.nepers.iter_mut().zip(modes) {
            *slot = decay_rate(seconds * mode.ring)
                * (1.0 + settings.damping * (0.5 + 5.0 * mode.ratio / highest))
                + extra;
        }
        self.nepers[self.partials] = decay_rate(self.shell.cavity(self.pitch).1) + extra;
    }

    /// How fast swell `number` dies away once it has risen, in nepers a second.
    fn swell_loss(&self, number: usize, settings: &Settings) -> f32 {
        if number < 2 {
            // A neighbour is a note of its own.
            decay_rate(self.seconds(settings) * 0.8) * (1.0 + settings.damping)
                + self.damped * decay_rate(settings.release)
                + self.absorbed
        } else {
            // The oval's own modes only borrow it, and hand it on.
            let source = (number - 1).min(self.partials.saturating_sub(1));
            2.0 + 2.0 * self.nepers[source]
        }
    }

    /// Puts every pole where the losses and a bend of `cents` say.
    fn retune(&mut self, cents: f32, settings: &Settings, rate: f32) {
        let bend = (cents / 1200.0).exp2();
        for half in 0..2 {
            for index in 0..=self.partials {
                // The air does not bend with the note.
                let factor = if index < self.partials { bend } else { 1.0 };
                self.turns[half][index] =
                    Turn::new(self.hz[half][index] * factor, self.nepers[index], rate);
            }
        }
        for number in 0..SWELLS {
            let loss = self.swell_loss(number, settings);
            let hz = self.swell_hz[number] * bend;
            self.swell_turns[2 * number] = Turn::new(hz, loss, rate);
            self.swell_turns[2 * number + 1] = Turn::new(hz, loss + self.swell_rise[number], rate);
        }
        self.sway(settings);
    }

    /// Turns the poles by what the blow and the water are doing to the tuning just now.
    fn sway(&mut self, settings: &Settings) {
        // The water leans on one side of the rim as it leaves the other, and mostly on the
        // widest waves.
        let depth = self.slosh_size * slosh_depth(settings.warble);
        let (sine, cosine) = self.slosh.sin_cos();
        let water = [depth * sine, depth * (0.6 * sine + 0.4 * cosine)];
        for (half, (rotors, turns)) in self.halves.iter_mut().zip(&self.turns).enumerate() {
            for (index, turn) in turns.iter().enumerate().take(self.partials) {
                let cents = water[half] / (1.0 + 0.25 * index as f32) - self.softened;
                let (cosine, sine) = turn.sway(cents);
                rotors.turn(index, cosine, sine);
            }
            let air = turns[self.partials];
            rotors.turn(self.partials, air.cosine, air.sine);
        }
        for (index, turn) in self.swell_turns.iter().enumerate() {
            let (cosine, sine) = turn.sway(-self.softened);
            self.swell.turn(index, cosine, sine);
        }
    }

    /// Rings a struck note, under the finger for as long as it is there.
    fn ring(&mut self, near: &mut [f32], far: &mut [f32]) {
        let [first, second] = &mut self.halves;
        if self.pushed < self.push {
            let mut force = [0.0_f32; TICK];
            let force = &mut force[..near.len()];
            let turn = PI / self.push as f32;
            for value in force.iter_mut() {
                if self.pushed >= self.push {
                    break;
                }
                let sine = (turn * self.pushed as f32).sin();
                // The squares of a half turn's sines add up to half as many as there are.
                *value = 2.0 / self.push as f32 * sine * sine;
                self.pushed += 1;
            }
            first.ring_driven(force, near);
            second.ring_driven(force, far);
        } else {
            first.ring(near);
            second.ring(far);
        }
    }

    /// Draws the finger round the rim. Each mode is fed at the finger by a grip that helps
    /// whatever is slower than the finger can follow and holds back whatever is faster. The pad
    /// of the finger also keeps the waves lined up with itself, so as it moves on they turn
    /// after it, handed from one half of each pair to the other, and what the rim sends out
    /// goes round with them instead of coming and going.
    fn rub(&mut self, near: &mut [f32], far: &mut [f32], ease: (f32, f32), rate: f32) {
        let modes = self.modes();
        let target = if self.held { 1.0 } else { 0.0 };
        let step = if self.held { ease.0 } else { ease.1 };
        for (near, far) in near.iter_mut().zip(far) {
            let finger = &mut self.finger;
            finger.pressure += (target - finger.pressure) * step;
            finger.angle = (finger.angle + finger.step * finger.pressure) % TAU;
            let rough = finger.roughness();
            let (sine, cosine) = finger.angle.sin_cos();
            let mut places = [(0.0_f32, 0.0_f32); RUBBED];
            for (place, mode) in places.iter_mut().zip(modes) {
                *place = Finger::around((cosine, sine), mode.lobes);
            }
            let places = &places[..modes.len().min(RUBBED)];
            let [first, second] = &mut self.halves;
            if finger.pressure > 1.0e-5 {
                for (number, (cosine, sine)) in places.iter().enumerate() {
                    let speed = finger.speeds[number];
                    let (re0, im0) = first.at(number);
                    let (re1, im1) = second.at(number);
                    let slip = (re0 * cosine + re1 * sine) / speed;
                    let astray = re1 * cosine - re0 * sine;
                    // A player leans on a dull glass until it speaks.
                    let grip = (GRIP + 2.0 * self.nepers[number]) / rate * finger.pressure;
                    let force =
                        grip * speed * ((1.0 - slip * slip).max(-3.0) * slip + GRAIN * rough);
                    let hold = HOLD / rate * finger.pressure * astray;
                    first.place(number, re0 + force * cosine + hold * sine, im0);
                    second.place(number, re1 + force * sine - hold * cosine, im1);
                }
            }
            first.ring(&mut [0.0]);
            second.ring(&mut [0.0]);
            for (number, (cosine, sine)) in places.iter().enumerate() {
                *near += first.at(number).1 * cosine;
                *far += second.at(number).1 * sine;
            }
        }
    }
}

/// The shells and glasses.
pub(super) struct Shells {
    rate: f32,
    settings: Settings,
    performance: Performance,
    voices: Vec<Voice>,
    /// How far the width goes toward where it is set in a sample.
    width_step: f32,
    /// How far a finger comes down on the rim, and leaves it, in a sample.
    finger_ease: (f32, f32),
    /// What is left of a blow's softening after a tick; of the water's swing; and how far the
    /// water goes toward its full swing under a finger.
    recovery: f32,
    calming: f32,
    stirring: f32,
}

impl Shells {
    pub(super) fn new() -> Self {
        Self {
            rate: 48_000.0,
            settings: Settings::default(),
            performance: Performance::default(),
            voices: Vec::new(),
            width_step: 1.0,
            finger_ease: (1.0, 1.0),
            recovery: 0.0,
            calming: 0.0,
            stirring: 1.0,
        }
    }

    fn cents(&self) -> f32 {
        self.performance.bend * 100.0
    }

    /// Lays a hand on a released note, or lifts it, as the pedal now stands.
    fn settle_damper(&mut self, index: usize) {
        let (cents, rate, settings) = (self.cents(), self.rate, self.settings);
        let damping = self.performance.damping();
        let Some(voice) = self.voices.get_mut(index) else {
            return;
        };
        let target = if voice.held { 0.0 } else { damping };
        if (target - voice.damped).abs() > 1.0e-6 {
            voice.damped = target;
            voice.reckon(&settings);
            voice.retune(cents, &settings, rate);
        }
    }

    /// Everything that moves on the control clock: how the blow and the water bend the note,
    /// and which notes are over.
    fn tick(&mut self) {
        let settings = self.settings;
        for voice in self.voices.iter_mut().filter(|voice| voice.sounding) {
            voice.softened *= self.recovery;
            if voice.softened < 1.0e-3 {
                voice.softened = 0.0;
            }
            if voice.shell == Shell::Glass {
                voice.slosh = (voice.slosh + voice.slosh_step) % TAU;
                if voice.rubbed && voice.held {
                    voice.slosh_size += (1.0 - voice.slosh_size) * self.stirring;
                } else {
                    voice.slosh_size *= self.calming;
                }
                if voice.slosh_size < 1.0e-3 && !voice.is_rubbing() {
                    voice.slosh_size = 0.0;
                }
            }
            let swaying = voice.softened > 0.0 || voice.slosh_size > 0.0;
            if swaying || voice.swaying {
                voice.sway(&settings);
            }
            voice.swaying = swaying;

            let rubbing = voice.is_rubbing();
            let floor = if rubbing { 1.0e-15 } else { FLOOR };
            voice.moving = voice.halves[0].settle(floor)
                + voice.halves[1].settle(floor)
                + voice.swell.settle(floor);
            voice.loudest = voice.loudest.max(voice.moving);
            let busy = rubbing || voice.is_pushed() || voice.impact.is_active();
            if (!busy && voice.moving == 0.0) || voice.mute.is_closed() {
                voice.sounding = false;
                voice.held = false;
                for bank in voice.halves.iter_mut().chain([&mut voice.swell]) {
                    bank.rest();
                }
                voice.impact.reset();
            }
        }
    }
}

impl Engine for Shells {
    fn prepare(&mut self, rate: f32, voices: usize) {
        self.rate = rate;
        self.voices = (0..voices)
            .map(|_| {
                let mut voice = Voice::default();
                for bank in voice.halves.iter_mut().chain([&mut voice.swell]) {
                    bank.prepare(LANES);
                }
                voice
            })
            .collect();
        let toward = |seconds: f32| 1.0 - (-1.0 / (seconds * rate)).exp();
        let left = |seconds: f32| (-(TICK as f32) / (seconds * rate)).exp();
        self.width_step = toward(0.010);
        self.finger_ease = (toward(0.018), toward(0.045));
        self.recovery = left(0.12);
        self.calming = left(2.5);
        self.stirring = 1.0 - left(0.25);
        self.reset();
    }

    fn reset(&mut self) {
        for voice in &mut self.voices {
            for bank in voice.halves.iter_mut().chain([&mut voice.swell]) {
                bank.clear();
            }
            voice.sounding = false;
            voice.held = false;
            voice.rubbed = false;
            voice.declick = Declick::default();
            voice.mute.open();
            voice.impact.reset();
            voice.last = 0.0;
        }
    }

    fn configure(&mut self, params: &ParamBank) {
        self.settings = Settings {
            shell: Shell::from_value(params.at(P_INSTRUMENT)),
            hardness: params.at(P_HARDNESS),
            position: params.at(P_POSITION),
            decay: params.at(P_DECAY),
            damping: params.at(P_DAMPING),
            sympathy: params.at(P_SYMPATHY),
            warble: params.at(P_WARBLE),
            release: params.at(P_RELEASE),
            rubbed: params.at(P_TECHNIQUE) >= 0.5,
        };
        let (cents, rate, settings) = (self.cents(), self.rate, self.settings);
        for voice in self.voices.iter_mut().filter(|voice| voice.sounding) {
            voice.reckon(&settings);
            voice.retune(cents, &settings, rate);
        }
    }

    fn start(&mut self, index: usize, note: &Note, quality: Quality) {
        let (cents, rate, settings) = (self.cents(), self.rate, self.settings);
        let (shell, velocity, pitch) = (settings.shell, note.velocity, note.pitch);
        // The finger that strikes a ringing note again takes some of what was there with it:
        // the old motion dies away faster from here, and is not cut off.
        let absorbed = decay_rate(0.5) * (0.4 + 0.6 * velocity);
        for (other, voice) in self.voices.iter_mut().enumerate() {
            if other != index
                && voice.sounding
                && !(voice.rubbed && voice.held)
                && (voice.pitch - pitch).abs() < 0.5
            {
                voice.absorbed += absorbed;
                voice.reckon(&settings);
                voice.retune(cents, &settings, rate);
            }
        }

        let strike = hertz(pitch);
        let position = note.touch.unwrap_or(settings.position).clamp(0.0, 1.0);
        let hardness = self.performance.hardness(settings.hardness);
        // A harder fingertip and a harder blow both leave sooner, and small notes are stiff. A
        // finger never stays long enough to stop the note it is making.
        let seconds = (shell.contact()
            * 5.0_f32.powf(0.5 - hardness)
            * velocity.max(0.05).powf(-0.2)
            * (REFERENCE_HZ / strike).clamp(0.05, 8.0).powf(0.55))
        .min(0.9 / strike);
        let (struck_level, rubbed_level) = shell.levels();
        let amplitude = struck_level * velocity;
        let width = self.performance.width;
        let Some(voice) = self.voices.get_mut(index) else {
            return;
        };

        voice.declick = if note.stolen {
            Declick::from(voice.last, rate)
        } else {
            Declick::default()
        };
        for bank in voice.halves.iter_mut().chain([&mut voice.swell]) {
            bank.clear();
        }
        voice.impact.reset();
        voice.mute.open();
        voice.shell = shell;
        voice.pitch = pitch;
        voice.position = position;
        voice.pan = note.pan;
        voice.width = width;
        voice.sounding = true;
        voice.held = true;
        voice.damped = 0.0;
        voice.absorbed = 0.0;
        voice.rubbed = settings.rubbed;
        voice.pushed = 0;
        voice.push = if settings.rubbed {
            0
        } else {
            ((seconds * rate).round() as usize).max(2)
        };
        voice.blow = (seconds, if settings.rubbed { 0.0 } else { 0.6 * velocity });
        voice.softened = if settings.rubbed {
            0.0
        } else {
            shell.softening() * velocity * velocity
        };
        voice.slosh = 0.0;
        // A small glass slops quicker.
        voice.slosh_step =
            TAU * (1.1 + 1.3 * ((pitch - 48.0) / 48.0).clamp(0.0, 1.0)) / rate * TICK as f32;
        voice.slosh_size = if shell == Shell::Glass && !settings.rubbed {
            1.0
        } else {
            0.0
        };
        voice.swaying = true;

        let key = u32::from(nearest_key(pitch));
        voice.neighbour = if seeded(0x5EE1, key) < 0.5 {
            -NEIGHBOUR
        } else {
            NEIGHBOUR
        };

        // The modes, as far up as the band goes with the bend as it is now.
        let budget = if quality == Quality::Draft { 3 } else { MODES };
        let bend = (cents / 1200.0).exp2().max(1.0);
        let table = shell.modes();
        voice.partials = table
            .iter()
            .take(budget)
            .take_while(|mode| strike * mode.ratio * bend * 1.01 < rate * BAND)
            .count();
        let split = shell.split() * settings.warble;
        let (rub_shares, orbit) = shell.rub();
        voice.finger = Finger {
            angle: TAU * position,
            step: TAU * orbit * (strike / REFERENCE_HZ).clamp(0.3, 4.0).powf(0.25) / rate,
            pressure: 0.0,
            speeds: [1.0e-6; RUBBED],
            grain: note.seed | 1,
        };
        let finger = {
            let (sine, cosine) = voice.finger.angle.sin_cos();
            (cosine, sine)
        };
        for (number, mode) in table.iter().enumerate().take(voice.partials) {
            let centre = strike * mode.ratio;
            // A constant share of the frequency would leave the high modes fluttering.
            let apart = split
                * (0.7 + 0.6 * seeded(0x4A4D ^ key, number as u32))
                * (900.0 / centre).min(1.0);
            voice.hz[0][number] = centre * (1.0 - 0.5 * apart);
            voice.hz[1][number] = centre * (1.0 + 0.5 * apart);
            let around = Finger::around(finger, mode.lobes);
            if settings.rubbed {
                let speed = &mut voice.finger.speeds[number.min(RUBBED - 1)];
                if number < RUBBED {
                    let colour = if number == 0 {
                        1.0
                    } else {
                        (0.4 + 1.33 * hardness) * (0.6 + settings.sympathy)
                    };
                    *speed = (rubbed_level * velocity * rub_shares[number] * colour).max(1.0e-6);
                    let first = FIRST_TOUCH * *speed;
                    voice.halves[0].place(number, first * around.0, 0.0);
                    voice.halves[1].place(number, first * around.1, 0.0);
                }
                continue;
            }
            let (one, other) = if shell == Shell::Glass {
                // Where round the rim the tap lands is how the two share it.
                around
            } else {
                // An oval's or a tongue's axis is where its maker put it: a finger lands near
                // the middle of one half and catches a little of the other.
                let lean = 0.46 + 0.2 * around.1;
                let (sine, cosine) = lean.sin_cos();
                if seeded(0xA715 ^ key, number as u32) < 0.5 {
                    (cosine, sine)
                } else {
                    (sine, cosine)
                }
            };
            let struck = amplitude * mode.strength * shell.shape(number, position);
            for (half, share) in voice.halves.iter_mut().zip([one, other]) {
                half.set(
                    number,
                    Rotor {
                        drive: struck * share,
                        listen_im: share,
                        ..Rotor::default()
                    },
                );
            }
        }

        // The air in the vessel, half of it on each side of the middle.
        let (cavity, _, breath) = shell.cavity(pitch);
        let air = voice.partials;
        for (half, rotors) in voice.halves.iter_mut().enumerate() {
            voice.hz[half][air] = cavity;
            let drive = if settings.rubbed {
                0.0
            } else {
                0.5 * amplitude * breath * (0.25 + settings.sympathy)
            };
            rotors.set(
                air,
                Rotor {
                    drive,
                    listen_im: 1.0,
                    ..Rotor::default()
                },
            );
            rotors.set_len(air + 1);
        }
        voice.reckon(&settings);

        // What swells after the blow, from what the blow left in the lowest mode.
        voice.swell_hz = [
            strike * 2.0018,
            strike * 1.498,
            strike * table[1].ratio,
            strike * table[2].ratio,
        ];
        voice.swell_rise = [90.0, 55.0, 120.0, 140.0];
        let received = if settings.rubbed || voice.partials == 0 {
            0.0
        } else {
            amplitude * shell.shape(0, position) * push_spectrum(strike, seconds)
        };
        let ([octave, fifth], [second, third]) = (shell.neighbours(), shell.coupling());
        let sizes = [
            octave * settings.sympathy,
            fifth * settings.sympathy,
            second * velocity,
            third * velocity * velocity,
        ];
        for (number, size) in sizes.into_iter().enumerate() {
            let audible = voice.swell_hz[number] * bend * 1.01 < rate * BAND;
            let loss = voice.swell_loss(number, &settings);
            let rise = voice.swell_rise[number];
            // The most the difference of the two decays comes to, which `size` is of.
            let peak = (loss / (loss + rise)).powf(loss / rise) * rise / (loss + rise);
            // What the blow did, it did as of its middle, and the swell keeps time with it.
            let (start, middle) = if audible {
                (
                    received * size / peak,
                    PI * voice.swell_hz[number] * voice.push as f32 / rate,
                )
            } else {
                (0.0, 0.0)
            };
            let (sine, cosine) = middle.sin_cos();
            for (phasor, sign) in [(2 * number, 1.0), (2 * number + 1, -1.0)] {
                voice.swell.set(
                    phasor,
                    Rotor {
                        listen_im: 1.0,
                        ..Rotor::default()
                    },
                );
                voice
                    .swell
                    .place(phasor, sign * start * cosine, -sign * start * sine);
            }
        }
        voice.swell.set_len(LANES);
        voice.retune(cents, &settings, rate);

        if !settings.rubbed {
            // The pad of the finger itself: skin on steel, rubber on steel, a nail on glass.
            let (level, low, high, seconds) = match shell {
                Shell::Handpan => (0.10, 250.0, 1_800.0, 0.009),
                Shell::Tongue => (0.05, 200.0, 1_200.0, 0.008),
                Shell::Glass => (0.05, 1_500.0, 6_000.0, 0.004),
            };
            voice.impact.trigger(
                note.seed,
                amplitude * level * (0.4 + 1.2 * hardness),
                low,
                high * (0.6 + 0.9 * hardness),
                seconds,
                rate,
            );
        }
        voice.moving = 0.0;
        voice.loudest = (if settings.rubbed { 1.0e-4 } else { received }).max(1.0e-6);
    }

    fn stop(&mut self, index: usize) {
        let Some(voice) = self.voices.get_mut(index) else {
            return;
        };
        if voice.held {
            voice.held = false;
            self.settle_damper(index);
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
        let bent = performance.bend != self.performance.bend;
        let pedalled = performance.lift() != self.performance.lift();
        self.performance = *performance;
        if pedalled {
            for index in 0..self.voices.len() {
                if self.voices[index].sounding && !self.voices[index].held {
                    self.settle_damper(index);
                }
            }
        }
        if bent {
            let (cents, rate, settings) = (self.cents(), self.rate, self.settings);
            for voice in self.voices.iter_mut().filter(|voice| voice.sounding) {
                voice.retune(cents, &settings, rate);
            }
        }
    }

    fn render(&mut self, mid: &mut [f32], side: &mut [f32], tick: bool) {
        let frames = mid.len().min(side.len()).min(TICK);
        if tick {
            self.tick();
        }
        let (width, width_step) = (self.performance.width, self.width_step);
        for voice in self.voices.iter_mut().filter(|voice| voice.sounding) {
            let mut buffers = [[0.0_f32; TICK]; 3];
            let [near, far, swell] = &mut buffers;
            let (near, far, swell) = (
                &mut near[..frames],
                &mut far[..frames],
                &mut swell[..frames],
            );
            if voice.rubbed {
                voice.rub(near, far, self.finger_ease, self.rate);
            } else {
                voice.ring(near, far);
                voice.swell.ring(swell);
            }
            for frame in 0..frames {
                let gate = voice.mute.next();
                let (near, far, swell) = (near[frame], far[frame], swell[frame]);
                let heard =
                    (near + far + swell + voice.impact.next()) * gate + voice.declick.next();
                voice.width += (width - voice.width) * width_step;
                voice.last = heard;
                mid[frame] += heard;
                let around = (far - near) * SPREAD + swell * voice.neighbour;
                side[frame] += (heard * voice.pan + around * gate) * voice.width;
            }
        }
    }

    fn level(&self, index: usize) -> f32 {
        self.voices
            .get(index)
            .filter(|voice| voice.sounding)
            .map_or(0.0, |voice| {
                if voice.is_pushed() || (voice.rubbed && voice.held) {
                    // Only just begun, or as loud as the finger will make it.
                    1.0
                } else {
                    (voice.moving / voice.loudest).clamp(1.0e-6, 1.0)
                }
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
        if voice.rubbed {
            picture.contact = voice.finger.angle / TAU;
            picture.excitation = voice.finger.pressure;
        } else {
            picture.contact = voice.position;
            picture.excitation = if voice.is_pushed() { 1.0 } else { 0.0 };
        }
        let modes = voice.modes();
        // The rim, seen from above.
        let count = picture.points.len() as f32;
        for (at, point) in picture.points.iter_mut().enumerate() {
            let around = TAU * at as f32 / count;
            *point = modes
                .iter()
                .enumerate()
                .map(|(number, mode)| {
                    let (sine, cosine) = (f32::from(mode.lobes) * around).sin_cos();
                    (voice.halves[0].at(number).1 * cosine + voice.halves[1].at(number).1 * sine)
                        / mode.ratio.sqrt()
                })
                .sum::<f32>()
                * DISPLAY;
        }
        for (number, value) in picture.partials.iter_mut().enumerate() {
            *value = if number < voice.partials {
                let (re, im) = voice.halves[0].at(number);
                let (other_re, other_im) = voice.halves[1].at(number);
                (re.hypot(im) + other_re.hypot(other_im)) * DISPLAY
            } else {
                0.0
            };
        }
        let shown = picture.modes.len();
        picture.modes.copy_from_slice(&picture.partials[..shown]);
        let (seconds, strength) = voice.blow;
        let points = picture.scope.len() as f32;
        for (at, sample) in picture.scope.iter_mut().enumerate() {
            let at = (at as f32 + 0.5) / points * BLOW_WINDOW;
            *sample = if at < seconds {
                strength * (PI * at / seconds).sin().powi(2)
            } else {
                0.0
            };
        }
    }
}

#[cfg(test)]
mod tests {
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
    const ALL: [Shell; 3] = [Shell::Handpan, Shell::Tongue, Shell::Glass];
    /// Every instrument, struck and rubbed.
    const WAYS: [(Shell, bool); 6] = [
        (Shell::Handpan, false),
        (Shell::Tongue, false),
        (Shell::Glass, false),
        (Shell::Handpan, true),
        (Shell::Tongue, true),
        (Shell::Glass, true),
    ];

    fn built((shell, rubbed): (Shell, bool)) -> Physical {
        let mut instrument = Physical::new(Model::Handpan);
        assert!(instrument.set_param_by_key("instrument", shell as u8 as f32));
        assert!(instrument.set_param_by_key("technique", if rubbed { 1.0 } else { 0.0 }));
        instrument
    }

    fn rig(way: (Shell, bool)) -> Rig {
        Rig::new(Box::new(built(way)), RATE, 256, 2)
    }

    fn with(way: (Shell, bool), controls: &[(&str, f32)]) -> Rig {
        let mut rig = rig(way);
        for (key, value) in controls {
            rig.set_param(key, *value);
        }
        rig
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

    fn bend(frame: u32, semitones: f32) -> NoteEvent {
        NoteEvent::PitchBend { frame, semitones }
    }

    fn hz(pitch: u8) -> f64 {
        f64::from(pitch_to_hz(f32::from(pitch)))
    }

    fn level_db(samples: &[f32]) -> f32 {
        20.0 * rms(samples).max(1.0e-9).log10()
    }

    /// Size of what is at `hz`, through a Hann window so that nothing else leaks into it.
    fn at(audio: &[f32], hz: f64) -> f64 {
        let last = (audio.len() - 1) as f64;
        let shaped: Vec<f32> = audio
            .iter()
            .enumerate()
            .map(|(n, x)| x * (1.0 - (std::f64::consts::TAU * n as f64 / last).cos()) as f32)
            .collect();
        goertzel(&shaped, RATE, hz)
    }

    /// Cents from `hz` at which `audio` is strongest, to a tenth.
    fn cents_off(audio: &[f32], hz: f64, reach: i32) -> f64 {
        (-reach * 10..=reach * 10)
            .map(|tenths| f64::from(tenths) * 0.1)
            .max_by(|a, b| {
                let size = |cents: f64| goertzel(audio, RATE, hz * (cents / 1200.0).exp2());
                size(*a).total_cmp(&size(*b))
            })
            .unwrap()
    }

    #[test]
    fn the_controls_are_the_ones_a_project_stores() {
        let instrument = Physical::new(Model::Handpan);
        let keys: Vec<&str> = instrument
            .parameters()
            .iter()
            .map(|p| p.key.as_ref())
            .collect();
        assert_eq!(
            keys,
            [
                "instrument",
                "hardness",
                "position",
                "decay",
                "damping",
                "sympathy",
                "warble",
                "release",
                "technique",
                "level",
                "width",
                "quality"
            ]
        );
        let selector = Model::Handpan.instrument_selector().unwrap();
        assert_eq!(selector.key, "instrument");
        assert_eq!(selector.choices.len(), 3);
        assert!(Model::Handpan.has_dampers() && !Model::Handpan.is_sustained());
        assert_eq!(Model::Handpan.voices(), 24);
    }

    #[test]
    fn every_shell_fits_its_voice_and_lists_its_modes_low_to_high() {
        for shell in ALL {
            let modes = shell.modes();
            // One phasor of each half is the air's.
            assert!(modes.len() <= MODES && modes.len() < LANES);
            assert!(modes.windows(2).all(|pair| pair[0].ratio < pair[1].ratio));
            assert!(modes.iter().all(|m| m.lobes > 0 && m.ring > 0.0));
        }
        let ratios = |shell: Shell| shell.modes().iter().map(|m| m.ratio).collect::<Vec<_>>();
        assert_eq!(ratios(Shell::Handpan)[..3], [1.0, 2.0, 2.985]);
        assert_eq!(ratios(Shell::Glass), [1.0, 2.32, 3.88, 5.66]);
    }

    #[test]
    fn every_way_of_playing_is_at_the_reference_level() {
        let mut failures = Vec::new();
        for way in WAYS {
            let mut instrument = built(way);
            let out = render(&mut instrument, &phrase(Model::Handpan.id()));
            let lufs = integrated_lufs(&out).unwrap();
            let peak = peak_db(out.channel(0)).max(peak_db(out.channel(1)));
            println!("{way:?}: {lufs:.2} LUFS, peak {peak:.2} dBFS");
            if (lufs - REFERENCE_LUFS).abs() > 0.35 || peak > -1.5 {
                failures.push(format!("{way:?}: {lufs:.2} LUFS, peak {peak:.2} dBFS"));
            }
        }
        assert!(failures.is_empty(), "{failures:#?}");
    }

    #[test]
    fn a_handpan_rings_at_its_note_its_octave_and_its_twelfth() {
        let audio = rig((Shell::Handpan, false)).render(48_000, &[on(0, 57, 0.8)]);
        let ringing = &audio[2_400..26_400];
        let note = at(ringing, hz(57));
        for ratio in [2.0, 2.985] {
            let size = at(ringing, hz(57) * ratio) / note;
            assert!((0.1..1.2).contains(&size), "{ratio}: {size}");
            // And not between them.
            let beside = at(ringing, hz(57) * (ratio + 0.22)) / note;
            assert!(size > 20.0 * beside, "{ratio}: {size} beside {beside}");
        }
    }

    #[test]
    fn the_three_are_three_instruments() {
        // How long each sings and how much is over its note.
        let measured = ALL.map(|shell| {
            let audio = rig((shell, false)).render(96_000, &[on(0, 60, 0.7)]);
            let note = at(&audio[1_200..13_200], hz(60));
            let over: f64 = shell.modes()[1..]
                .iter()
                .map(|m| at(&audio[1_200..13_200], hz(60) * f64::from(m.ratio)))
                .sum();
            let fall = level_db(&audio[9_600..19_200]) - level_db(&audio[81_600..91_200]);
            (over / note, fall)
        });
        let [pan, tongue, glass] = measured;
        assert!(tongue.0 < pan.0 * 0.5 && tongue.0 < glass.0, "{measured:?}");
        assert!(tongue.1 < pan.1 && tongue.1 < glass.1, "{measured:?}");
        // The glass's first overtone is nobody else's.
        let glassy = |shell: Shell| {
            let audio = rig((shell, false)).render(14_400, &[on(0, 60, 0.7)]);
            at(&audio[1_200..], hz(60) * 2.32) / at(&audio[1_200..], hz(60))
        };
        let own = glassy(Shell::Glass);
        assert!(own > 5.0 * glassy(Shell::Handpan), "{own}");
        assert!(own > 5.0 * glassy(Shell::Tongue), "{own}");
    }

    #[test]
    fn every_way_of_playing_is_in_tune_across_the_keyboard() {
        for way in WAYS {
            for pitch in [45_u8, 57, 69, 81] {
                let audio = rig(way).render(96_000, &[on(0, pitch, 0.6)]);
                let cents = cents_off(&audio[14_400..86_400], hz(pitch), 15);
                assert!(cents.abs() < 4.0, "{way:?} {pitch}: {cents} cents");
            }
        }
    }

    #[test]
    fn a_hard_strike_hands_more_to_the_octave_and_twelfth_than_a_soft_one() {
        // Read after the blow's own spectrum is over, with the finger the same length of time
        // on the steel, so what is left is what the shell passed up.
        let share = |velocity: f32| {
            let audio = with((Shell::Handpan, false), &[("sympathy", 0.0)])
                .render(24_000, &[on(0, 57, velocity)]);
            let early = &audio[1_200..10_800];
            let note = at(early, hz(57));
            (
                at(early, hz(57) * 2.0) / note,
                at(early, hz(57) * 2.985) / note,
            )
        };
        let (soft, hard) = (share(0.2), share(1.0));
        assert!(hard.0 > soft.0 * 1.15, "octave {soft:?} to {hard:?}");
        assert!(hard.1 > soft.1 * 1.15, "twelfth {soft:?} to {hard:?}");
    }

    #[test]
    fn a_hard_strike_starts_a_little_flat_and_comes_up_to_the_note() {
        let start = |velocity: f32| {
            let audio = with(
                (Shell::Handpan, false),
                &[("sympathy", 0.0), ("warble", 0.0)],
            )
            .render(96_000, &[on(0, 69, velocity)]);
            (
                cents_off(&audio[480..5_280], hz(69), 15),
                cents_off(&audio[48_000..90_000], hz(69), 15),
            )
        };
        let (soft, hard) = (start(0.2), start(1.0));
        assert!((-6.0..-1.5).contains(&hard.0), "hard {hard:?}");
        assert!(soft.0.abs() < 0.8, "soft {soft:?}");
        assert!(
            hard.1.abs() < 0.3 && soft.1.abs() < 0.3,
            "{soft:?} {hard:?}"
        );
    }

    #[test]
    fn the_vessels_breathe_where_they_should() {
        // The air's resonance is the loudest thing below the note, and in the vessel's band.
        for (shell, band) in [(Shell::Handpan, 82..=96), (Shell::Tongue, 140..=220)] {
            let audio =
                with((shell, false), &[("sympathy", 1.0)]).render(24_000, &[on(0, 72, 0.9)]);
            let strongest = (40..=300)
                .max_by(|a, b| {
                    at(&audio[..19_200], f64::from(*a))
                        .total_cmp(&at(&audio[..19_200], f64::from(*b)))
                })
                .unwrap();
            assert!(
                band.contains(&strongest),
                "{shell:?} breathes at {strongest}"
            );
            for pitch in 0..=127_u8 {
                let air = shell.cavity(f32::from(pitch)).0;
                assert!((*band.start() as f32..=*band.end() as f32).contains(&air));
            }
        }
    }

    #[test]
    fn neighbouring_notes_bloom_after_the_strike_as_far_as_they_are_asked_to() {
        for shell in ALL {
            // The fifth is no mode of any of them: all that is there is the neighbour's.
            let fifth = |sympathy: f32, from: usize| {
                let audio = with(
                    (shell, false),
                    &[("sympathy", sympathy), ("damping", 0.0), ("decay", 12.0)],
                )
                .render(28_800, &[on(0, 69, 0.8)]);
                at(&audio[from..from + 2_400], hz(69) * 1.498)
            };
            let (none, half, full) = (fifth(0.0, 4_800), fifth(0.5, 4_800), fifth(1.0, 4_800));
            assert!(half > none * 4.0, "{shell:?}: {none} {half}");
            assert!((full / half - 2.0).abs() < 0.35, "{shell:?}: {half} {full}");
        }
        // And it takes its time: the swell alone, read off a voice.
        let mut shells = Shells::new();
        shells.prepare(48_000.0, 1);
        shells.settings = Settings {
            sympathy: 1.0,
            decay: 6.5,
            release: 0.45,
            hardness: 0.45,
            position: 0.35,
            ..Settings::default()
        };
        let note = Note {
            key: 60,
            pitch: 60.0,
            velocity: 0.8,
            pan: 0.0,
            touch: None,
            stolen: false,
            seed: 1,
        };
        shells.start(0, &note, Quality::Standard);
        for number in 0..2 {
            let mut swell = shells.voices[0].swell.clone();
            let mut loudest = (0, 0.0_f32);
            for millisecond in 0..400 {
                let (a, b) = (swell.at(2 * number), swell.at(2 * number + 1));
                let size = (a.0 + b.0).hypot(a.1 + b.1);
                if size > loudest.1 {
                    loudest = (millisecond, size);
                }
                swell.ring(&mut [0.0; 48]);
            }
            assert!(
                (30..=90).contains(&loudest.0),
                "{number} peaks at {loudest:?}"
            );
        }
    }

    #[test]
    fn the_warble_control_is_how_far_the_note_breathes() {
        // How far the level strays from a straight decay, in decibels.
        let stray = |warble: f32| {
            let audio = with(
                (Shell::Handpan, false),
                &[
                    ("warble", warble),
                    ("sympathy", 0.0),
                    ("damping", 0.0),
                    ("decay", 18.0),
                ],
            )
            .render(240_000, &[on(0, 72, 0.7)]);
            let levels: Vec<f32> = audio[24_000..]
                .as_chunks::<4_800>()
                .0
                .iter()
                .map(|chunk| level_db(chunk))
                .collect();
            let last = levels.len() - 1;
            levels
                .iter()
                .enumerate()
                .map(|(n, level)| {
                    let straight = levels[0] + (levels[last] - levels[0]) * n as f32 / last as f32;
                    (level - straight).abs()
                })
                .fold(0.0, f32::max)
        };
        let (still, moving) = (stray(0.0), stray(1.0));
        assert!(still < 1.5, "{still} dB with none");
        assert!(moving > still + 1.5, "{still} then {moving} dB");
    }

    #[test]
    fn water_sways_a_glass_by_a_few_cents_and_never_when_told_to_be_still() {
        assert_eq!(slosh_depth(0.0), 0.0);
        assert!((1.5..=4.5).contains(&slosh_depth(0.1)));
        assert!((1.5..=4.5).contains(&slosh_depth(0.35)));
        assert_eq!(slosh_depth(1.0), 4.5);
        // The pitch, a tenth of a second at a time, off the phase of the note itself.
        let sway = |shell: Shell, warble: f32| {
            let audio =
                with((shell, true), &[("warble", warble)]).render(192_000, &[on(0, 81, 0.7)]);
            let tones: Vec<f64> = audio[96_000..]
                .as_chunks::<4_800>()
                .0
                .iter()
                .map(|chunk| {
                    let turn = |samples: &[f32], from: usize| {
                        let step = std::f64::consts::TAU * hz(81) / RATE;
                        let (mut re, mut im) = (0.0_f64, 0.0_f64);
                        for (n, x) in samples.iter().enumerate() {
                            let window = (std::f64::consts::PI * n as f64 / samples.len() as f64)
                                .sin()
                                .powi(2);
                            let angle = step * (from + n) as f64;
                            re += f64::from(*x) * window * angle.cos();
                            im -= f64::from(*x) * window * angle.sin();
                        }
                        im.atan2(re)
                    };
                    let mut apart = turn(&chunk[2_400..], 2_400) - turn(&chunk[..2_400], 0);
                    apart -= std::f64::consts::TAU * (apart / std::f64::consts::TAU).round();
                    let heard = apart * RATE / (std::f64::consts::TAU * 2_400.0);
                    1200.0 * (1.0 + heard / hz(81)).log2()
                })
                .collect();
            tones.iter().fold(f64::MIN, |a, b| a.max(*b))
                - tones.iter().fold(f64::MAX, |a, b| a.min(*b))
        };
        let (still, wet, steel) = (
            sway(Shell::Glass, 0.0),
            sway(Shell::Glass, 1.0),
            sway(Shell::Handpan, 0.0),
        );
        assert!(still < 1.2 && steel < 1.2, "still {still}, steel {steel}");
        assert!((3.0..12.0).contains(&wet), "swings {wet} cents in all");
    }

    #[test]
    fn a_rubbed_rim_speaks_at_once_and_holds_until_it_is_let_go() {
        for shell in ALL {
            for pitch in [48_u8, 60, 72, 84] {
                let mut rig = rig((shell, true));
                let audio = rig.render(240_000, &[on(0, pitch, 0.8), off(192_000, pitch)]);
                let steady = rms(&audio[48_000..96_000]);
                // By a hundred and twenty milliseconds it is there.
                let spoke = rms(&audio[5_280..6_240]);
                assert!(
                    spoke > steady * 0.8,
                    "{shell:?} {pitch}: {spoke} of {steady}"
                );
                let late = rms(&audio[144_000..190_000]);
                assert!(
                    (late / steady - 1.0).abs() < 0.1,
                    "{shell:?} {pitch}: {late}"
                );
                // It does not come and go as the finger goes round.
                for chunk in audio[48_000..190_000].as_chunks::<2_400>().0 {
                    let now = rms(chunk);
                    assert!((now / steady - 1.0).abs() < 0.3, "{shell:?} {pitch}: {now}");
                }
                // It starts from nothing, not with a click, and a hand ends it.
                assert!(
                    peak(&audio[..48]) < steady * 0.3,
                    "{shell:?} {pitch} clicked"
                );
                let left = level_db(&audio[230_400..]);
                assert!(left < level_db(&audio[144_000..190_000]) - 45.0, "{left}");
                // Through a window: the ends of a stretch that is not whole cycles look like DC.
                let held = &audio[48_000..190_000];
                let centre = held
                    .iter()
                    .enumerate()
                    .map(|(n, x)| {
                        let turn = std::f64::consts::TAU * n as f64 / held.len() as f64;
                        f64::from(*x) * (1.0 - turn.cos())
                    })
                    .sum::<f64>()
                    / held.len() as f64;
                assert!(
                    centre.abs() < f64::from(steady) * 1.0e-4,
                    "{shell:?} {pitch}: DC {centre}"
                );
            }
        }
    }

    #[test]
    fn a_finger_keeps_even_the_dullest_and_least_even_rim_going() {
        for shell in ALL {
            for controls in [
                &[("decay", 0.5), ("damping", 1.0), ("hardness", 0.0)][..],
                &[("warble", 1.0), ("decay", 18.0), ("damping", 0.0)][..],
                &[("sympathy", 1.0), ("hardness", 1.0), ("warble", 1.0)][..],
            ] {
                for pitch in [40_u8, 64, 88] {
                    let audio = with((shell, true), controls).render(144_000, &[on(0, pitch, 0.8)]);
                    let steady = rms(&audio[24_000..]);
                    assert!(steady > 0.02, "{shell:?} {pitch} {controls:?}: {steady}");
                    for chunk in audio[24_000..].as_chunks::<4_800>().0 {
                        let now = rms(chunk);
                        assert!(
                            (now / steady - 1.0).abs() < 0.3,
                            "{shell:?} {pitch} {controls:?}: {now} of {steady}"
                        );
                    }
                }
            }
        }
    }

    #[test]
    fn a_struck_note_dies_away_with_its_key_down() {
        for shell in ALL {
            let mut rig = with((shell, false), &[("decay", 0.8)]);
            let audio = rig.render(144_000, &[on(0, 69, 0.8)]);
            assert!(level_db(&audio[2_400..12_000]) > level_db(&audio[72_000..81_600]) + 30.0);
            rig.render(480_000, &[]);
            assert_eq!(rig.instrument.active_voices(), 0, "{shell:?} never ended");
        }
    }

    #[test]
    fn the_pedal_holds_a_note_and_a_hand_ends_it() {
        for way in WAYS {
            let after = |pedal: f32| {
                let audio = rig(way).render(
                    72_000,
                    &[controller(0, 64, pedal), on(0, 64, 0.8), off(24_000, 64)],
                );
                level_db(&audio[43_200..52_800])
            };
            let (up, half, down) = (after(0.0), after(0.5), after(1.0));
            assert!(
                up + 8.0 < half && half + 4.0 < down,
                "{way:?}: {up} {half} {down}"
            );
        }
    }

    #[test]
    fn striking_a_ringing_note_again_neither_piles_up_nor_clicks() {
        for shell in ALL {
            let mut rig = with((shell, false), &[("warble", 0.0)]);
            let mut events = vec![controller(0, 64, 1.0)];
            for strike in 0..12_u32 {
                events.extend([on(strike * 6_000, 62, 0.7), off(strike * 6_000 + 3_000, 62)]);
            }
            let audio = rig.render(72_000, &events);
            let first = level_db(&audio[1_200..6_000]);
            let last = level_db(&audio[67_200..]);
            assert!(last < first + 5.0, "{shell:?}: {first} dB grew to {last}");
            // The old note goes on through the blow at the level it had, only dying quicker.
            let before = max_step(&audio[5_000..6_000]);
            let across = max_step(&audio[5_998..6_003]);
            assert!(across < before * 1.3, "{shell:?}: {before} then {across}");
        }
        // Left to itself the struck-over voice is softened, not stopped.
        let mut shells = Shells::new();
        shells.prepare(48_000.0, 2);
        shells.settings = Settings {
            decay: 6.5,
            release: 0.45,
            ..Settings::default()
        };
        let note = Note {
            key: 60,
            pitch: 60.0,
            velocity: 0.8,
            pan: 0.0,
            touch: None,
            stolen: false,
            seed: 1,
        };
        let play = |shells: &mut Shells, ticks: usize| {
            for _ in 0..ticks {
                shells.render(&mut [0.0; TICK], &mut [0.0; TICK], true);
            }
            let voice = &shells.voices[0];
            let (re, im) = voice.halves[0].at(0);
            re.hypot(im)
        };
        shells.start(0, &note, Quality::Standard);
        let before = play(&mut shells, 300);
        shells.start(1, &note, Quality::Standard);
        let soon = play(&mut shells, 15);
        let later = play(&mut shells, 750);
        assert!(soon > before * 0.8, "{before} fell at once to {soon}");
        assert!(later < before * 0.05, "{before} was still {later}");
    }

    #[test]
    fn a_harder_finger_and_the_shoulder_are_both_brighter() {
        for shell in ALL {
            let bright = |controls: &[(&str, f32)]| {
                let audio = with((shell, false), controls).render(9_600, &[on(0, 60, 0.7)]);
                let size = |mode: &Mode| at(&audio, hz(60) * f64::from(mode.ratio));
                let modes = shell.modes();
                modes[1..].iter().map(size).sum::<f64>() / size(&modes[0])
            };
            let (soft, hard) = (bright(&[("hardness", 0.0)]), bright(&[("hardness", 1.0)]));
            assert!(hard > soft * 1.2, "{shell:?}: {soft} to {hard}");
        }
        let octave = |position: f32| {
            let audio = with(
                (Shell::Handpan, false),
                &[("position", position), ("sympathy", 0.0)],
            )
            .render(14_400, &[on(0, 60, 0.6)]);
            at(&audio[1_200..], hz(60) * 2.0) / at(&audio[1_200..], hz(60))
        };
        let (dimple, shoulder) = (octave(0.0), octave(0.5));
        assert!(shoulder > dimple * 1.8, "{dimple} to {shoulder}");
    }

    #[test]
    fn no_mode_is_ever_turned_past_the_top_of_the_band() {
        for way in WAYS {
            for rate in [8_000.0_f32, 44_100.0, 48_000.0, 192_000.0] {
                let mut shells = Shells::new();
                shells.prepare(rate, 1);
                shells.settings = Settings {
                    shell: way.0,
                    rubbed: way.1,
                    warble: 1.0,
                    sympathy: 1.0,
                    decay: 6.5,
                    release: 0.45,
                    ..Settings::default()
                };
                for pitch in (0..=127_u8).step_by(5).chain([127]) {
                    for semitones in [-24.0, 0.0, 24.0] {
                        shells.perform(&Performance::default());
                        let note = Note {
                            key: pitch,
                            pitch: f32::from(pitch),
                            velocity: 1.0,
                            pan: 0.0,
                            touch: None,
                            stolen: false,
                            seed: 1,
                        };
                        shells.start(0, &note, Quality::High);
                        shells.perform(&Performance {
                            bend: semitones,
                            ..Performance::default()
                        });
                        for _ in 0..8 {
                            shells.render(&mut [0.0; TICK], &mut [0.0; TICK], true);
                            let voice = &shells.voices[0];
                            for bank in voice.halves.iter().chain([&voice.swell]) {
                                for index in 0..LANES {
                                    let (cosine, sine) = bank.pole(index);
                                    let turns = sine.atan2(cosine) / TAU;
                                    assert!((0.0..0.44).contains(&turns), "{way:?} {pitch}");
                                    assert!(cosine.hypot(sine) <= 1.0, "{way:?} {pitch}");
                                }
                            }
                        }
                    }
                }
            }
        }
    }

    #[test]
    fn nothing_folds_back_under_a_note_bent_up_two_octaves() {
        for way in WAYS {
            let audio = rig(way).render(28_800, &[on(0, 100, 0.9), bend(4_800, 24.0)]);
            let ringing = &audio[9_600..];
            let own = at(ringing, hz(124));
            assert!(own > 1.0e-4, "{way:?} lost its note");
            for mode in &way.0.modes()[1..] {
                let past = hz(124) * f64::from(mode.ratio);
                let folded = (past - RATE * (past / RATE).round()).abs();
                let below = 20.0 * (at(ringing, folded) / own).log10();
                assert!(below < -60.0, "{way:?}: {} folds at {below}", mode.ratio);
            }
        }
    }

    #[test]
    fn a_bend_moves_the_pitch_without_a_step() {
        for way in WAYS {
            let wheel = rig(way).render(28_800, &[on(0, 60, 0.7), bend(9_600, 2.0)]);
            let cents = cents_off(&wheel[12_000..], hz(62), 15);
            assert!(cents.abs() < 5.0, "{way:?} bent to {cents} cents off");
            let before = max_step(&wheel[8_600..9_600]);
            let across = max_step(&wheel[9_598..9_604]);
            assert!(across < before * 1.3, "{way:?}: {before} then {across}");
        }
    }

    #[test]
    fn a_rubbed_note_bent_out_of_the_band_and_back_speaks_again() {
        let mut rig = Rig::new(Box::new(built((Shell::Glass, true))), 16_000.0, 256, 2);
        let steady = rms(&rig.render(16_000, &[on(0, 96, 0.8)])[8_000..]);
        let away = rms(&rig.render(16_000, &[bend(0, 24.0)])[8_000..]);
        let back = rms(&rig.render(16_000, &[bend(0, 0.0)])[8_000..]);
        assert!(away < steady * 0.1, "{away} of {steady}");
        assert!((back / steady - 1.0).abs() < 0.2, "{back} of {steady}");
    }

    #[test]
    fn a_softer_blow_stays_longer_and_leaves_less_of_a_high_mode() {
        assert_eq!(push_spectrum(0.0, 0.001), 1.0);
        assert!((push_spectrum(1_000.0, 0.001) - 0.5).abs() < 1.0e-3);
        // The closed form is what the finger's push does to a mode, sample by sample.
        let (seconds, rate) = (0.002_f32, 48_000.0_f32);
        let count = (seconds * rate) as usize;
        for hz in [120.0_f32, 300.0, 750.0, 1_250.0] {
            let (mut re, mut im) = (0.0_f32, 0.0_f32);
            for n in 0..count {
                let push = 2.0 / count as f32 * (PI * n as f32 / count as f32).sin().powi(2);
                let (sine, cosine) = (TAU * hz * n as f32 / rate).sin_cos();
                re += push * cosine;
                im += push * sine;
            }
            let error = re.hypot(im) - push_spectrum(hz, seconds);
            assert!(error.abs() < 2.0e-3, "{hz}: {error}");
        }
    }

    /// Everything a player does to it, with more notes than it has voices.
    fn workout() -> Vec<NoteEvent> {
        let mut events = vec![on(5, 48, 0.9), on(300, 60, 0.4), controller(700, 64, 1.0)];
        for note in 0..40_u8 {
            let at = 1_000 + u32::from(note) * 97;
            events.push(on(at, 36 + note % 12 * 4, 0.3 + f32::from(note % 7) * 0.1));
            events.push(off(at + 90, 36 + note % 12 * 4));
        }
        events.extend([
            bend(5_001, -1.5),
            controller(5_500, 11, 0.6),
            controller(6_013, 64, 0.5),
            controller(7_201, 64, 0.0),
        ]);
        events.sort_by_key(NoteEvent::frame);
        events
    }

    #[test]
    fn nothing_depends_on_the_block_size() {
        for way in WAYS {
            let renders = [1_usize, 17, 64, 333, 1_024].map(|block| {
                let mut rig = Rig::new(Box::new(built(way)), RATE, block, 2);
                rig.render_stereo(12_000, &workout())
            });
            assert!(peak(&renders[0].0) > 0.01);
            for other in &renders[1..] {
                assert!(*other == renders[0], "{way:?} heard the block size");
            }
        }
    }

    #[test]
    fn playing_watching_and_turning_the_controls_allocate_nothing() {
        for way in WAYS {
            let mut instrument = built(way);
            instrument.prepare(&PrepareContext::new(RATE, 256, 2));
            instrument.motion_monitor().unwrap().watch(true);
            let ctx = ProcessContext::realtime(RATE, 256, 0, 120.0, true);
            let mut buffer = AudioBuffer::stereo(256, RATE);
            let count = instrument.parameters().len() as u32;
            let allocations = count_allocations(|| {
                for step in 0..120_u32 {
                    let key = 30 + (step % 50) as u8;
                    let id = ParamId(step % count);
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
            assert_eq!(allocations, 0, "{way:?}");
        }
    }

    #[test]
    fn nothing_a_host_can_send_breaks_it() {
        for way in WAYS {
            for rate in [8.0, 8_000.0, 22_050.0, 44_100.0, 192_000.0, f64::MAX] {
                for extreme in [None, Some(false), Some(true)] {
                    let mut instrument = built(way);
                    let ids: Vec<_> = instrument
                        .parameters()
                        .iter()
                        .filter(|p| !matches!(p.key.as_ref(), "instrument" | "technique" | "level"))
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
                        let events = [
                            on(0, key, if key % 5 == 0 { f32::NAN } else { 1.0 }),
                            NoteEvent::NoteOn {
                                frame: 3,
                                key,
                                pitch: [f32::NAN, 1.0e9, -1.0e9][usize::from(key % 3)],
                                velocity: 1.0,
                            },
                            bend(
                                100,
                                [24.0, -24.0, f32::NAN, f32::INFINITY][usize::from(key % 4)],
                            ),
                            controller(150, 74, f32::NAN),
                            off(200, key),
                        ];
                        instrument.process(&events, &mut buffer, &ctx);
                        for channel in 0..2 {
                            assert!(
                                buffer.channel(channel).iter().all(|s| s.is_finite()),
                                "{way:?} at {rate}, key {key}"
                            );
                            loudest = loudest.max(peak(buffer.channel(channel)));
                        }
                    }
                    assert!(loudest < 8.0, "{way:?} at {rate}: {loudest}");
                }
            }
        }
    }
}
