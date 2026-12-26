//! Tuned bars: marimba, vibraphone, xylophone, glockenspiel and a comb of tines.
//!
//! A bar is a beam that bends, and a beam's overtones are not harmonics: a plain one free at
//! both ends has them at 2.76, 5.40 and 8.93 times its fundamental. That is a glockenspiel. A
//! marimba or vibraphone maker carves an arch under the bar until the first overtone is two
//! octaves up and the second a major third over three; a xylophone's are brought to a twelfth
//! and beyond. A tine clamped at one end — a music box's comb, a kalimba's tongue — has its
//! first overtone more than six times up, which is why it sounds almost pure.
//!
//! Where the mallet lands decides which of those modes it wakes, exactly as a pluck does on a
//! string: each mode has a shape along the bar, and a blow at one of its nodes leaves it out.
//! How long the mallet stays decides how high the spectrum reaches. Yarn on rosewood is in
//! contact for milliseconds and hard rubber on steel for a fraction of one, and the harder the
//! blow the shorter the contact, so loud is also bright.
//!
//! Under each bar of the wooden and aluminium instruments hangs a tube tuned to its
//! fundamental. It makes the fundamental louder and, having handed its energy to the air,
//! shorter; on a vibraphone a disc turns in the mouth of each tube and opens and shuts it,
//! which is the tremolo.
//!
//! A vibraphone is a machine as well. Its damper bar, a felt-covered rail under the bars, comes
//! off them when the pedal goes down and back when it comes up, and the rod that carries it
//! knocks the frame; an electric motor turns the discs through a belt, and hums while it does.

use std::f32::consts::{PI, TAU};

use auris_core::motion::MotionVoice;
use auris_core::{ParamDescriptor, ParamUnit};

use super::keywork::{Keywork, Mechanism};
use super::rotors::{Rotor, Rotors, decay_rate, pole};
use super::{Declick, Engine, Mute, Note, Performance, Quality, TICK, blow_scope, hertz};
use crate::ParamBank;
use std::borrow::Cow;

const P_HARDNESS: u32 = 0;
const P_POSITION: u32 = 1;
const P_DECAY: u32 = 2;
const P_DAMPING: u32 = 3;
const P_BODY: u32 = 4;
const P_RELEASE: u32 = 5;
const P_BAR: u32 = 6;
const P_TREMOLO: u32 = 7;
const P_TREMOLO_RATE: u32 = 8;
const P_PEDAL_NOISE: u32 = 9;
const P_MOTOR_NOISE: u32 = 10;

/// The vibraphone's pedal: a rod and a felt rail meeting the frame, low and dull. Not
/// measured: the Iowa vibraphone's damped notes show nothing above the room when the damper
/// lands, so a knock is kept well under the note.
const PEDAL: Mechanism = Mechanism {
    hz: 140.0,
    ring: 0.04,
    tick: 0.35,
};
/// How hard the damper landing knocks at the Pedal Noise control's middle. It puts the
/// knock's peak about 35 dB under a mezzo-forte C4's; the pedal going down, which only lifts
/// the felt away, knocks at `LIFTING` of that.
const PEDAL_KNOCK: f32 = 0.02;
const LIFTING: f32 = 0.6;
/// How loud the motor hums at the Motor Noise control's middle — its peak about 52 dB under a
/// mezzo-forte C4's — and how many times the shaft turns for each turn of the discs. Neither
/// is measured.
const MOTOR_HUM: f32 = 0.001;
const SHAFT: f32 = 24.0;

/// Modes of one bar.
const MODES: usize = 8;
const FLOOR: f32 = 1.0e-6;
const DISPLAY: f32 = 0.04;
/// Middle C, where the decay control is the fundamental's decay time on a marimba.
const REFERENCE_HZ: f32 = 261.63;
/// How much of each tube is heard by default.
const TUBES: f32 = 0.7;

/// What the bars are made of and how they are tuned.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum Bar {
    /// Rosewood, arched until the overtones are two octaves and three octaves and a third up.
    #[default]
    Marimba,
    /// Aluminium on the same tuning, which rings many times longer.
    Vibraphone,
    /// Rosewood tuned to a twelfth: shorter and brighter.
    Xylophone,
    /// Plain steel bars with a beam's own overtones.
    Glockenspiel,
    /// A tongue of steel clamped at one end: a music box, a kalimba.
    Tine,
    /// A cantilevered cylindrical steel rod struck near its root inside a small cabinet: a toy piano.
    ToyPiano,
}

const BARS: &[Cow<'static, str>] = &[
    Cow::Borrowed("Marimba"),
    Cow::Borrowed("Vibraphone"),
    Cow::Borrowed("Xylophone"),
    Cow::Borrowed("Glockenspiel"),
    Cow::Borrowed("Tine"),
    Cow::Borrowed("Toy Piano"),
];

impl Bar {
    fn from_value(value: f32) -> Self {
        match value.round() as i32 {
            i32::MIN..=0 => Self::Marimba,
            1 => Self::Vibraphone,
            2 => Self::Xylophone,
            3 => Self::Glockenspiel,
            4 => Self::Tine,
            _ => Self::ToyPiano,
        }
    }

    /// Frequency of mode `index` (from zero) over the fundamental's.
    fn ratio(self, index: usize) -> f32 {
        let n = (index + 1) as f32;
        // Above the modes a maker tunes, a bar keeps a free beam's spacing: as the square of
        // odd numbers.
        let beam = |third: f32| third * ((n + 0.5) / 3.5).powi(2);
        match (self, index) {
            (_, 0) => 1.0,
            (Self::Marimba, 1) => 4.0,
            (Self::Marimba, 2) => 9.9,
            (Self::Marimba, _) => beam(9.9),
            (Self::Vibraphone, 1) => 4.0,
            (Self::Vibraphone, 2) => 10.0,
            (Self::Vibraphone, _) => beam(10.0),
            (Self::Xylophone, 1) => 3.0,
            (Self::Xylophone, 2) => 6.0,
            (Self::Xylophone, _) => beam(6.0),
            (Self::Glockenspiel, _) => ((n + 0.5) / 1.505_6).powi(2),
            (Self::Tine, 1) => 6.267,
            (Self::Tine, 2) => 17.55,
            (Self::Tine, _) => 17.55 * ((n - 0.5) / 2.5).powi(2),
            // A toy piano's thick cylindrical sound-rod mounted in an iron block has finite
            // root compliance, pulling its chime-like second and third bending modes slightly
            // below an ideal slender cantilever's 6.267 and 17.55.
            (Self::ToyPiano, 1) => 5.58,
            (Self::ToyPiano, 2) => 14.85,
            (Self::ToyPiano, _) => 14.85 * ((n - 0.5) / 2.5).powi(2),
        }
    }

    /// The fundamental's decay time at middle C over the decay control.
    fn sustain(self) -> f32 {
        match self {
            Self::Marimba => 1.0,
            Self::Vibraphone => 5.0,
            Self::Xylophone => 0.45,
            Self::Glockenspiel => 4.0,
            Self::Tine => 2.2,
            Self::ToyPiano => 1.65,
        }
    }

    /// Exponent by which shorter bars and higher modes die faster. Measured on a marimba at
    /// 0.6; metal loses less to itself, so a little less.
    fn loss_slope(self) -> f32 {
        match self {
            Self::Marimba | Self::Xylophone => 0.6,
            _ => 0.5,
        }
    }

    /// Whether a tube hangs under each bar.
    fn has_tubes(self) -> bool {
        matches!(self, Self::Marimba | Self::Vibraphone | Self::Xylophone)
    }

    /// Whether the bar is held at one end rather than hung at two points.
    fn is_clamped(self) -> bool {
        matches!(self, Self::Tine | Self::ToyPiano)
    }
}

/// The body control blends the bare comb into a boxed thumb piano.
fn box_share(body: f32) -> f32 {
    ((body - 0.25) / 0.35).clamp(0.0, 1.0)
}

/// Above the bare glockenspiel's default (`TUBES = 0.7`), the body control adds a celesta's
/// individual wooden box resonators under the steel bars: warmer fundamental bloom, slightly
/// faster energy transfer to the air, and gentler upperclang.
fn celesta_box(body: f32) -> f32 {
    ((body - 0.72) / 0.28).clamp(0.0, 1.0)
}

/// Register and touch at note-on. The curves approximate the relative peaks
/// of Iowa MIS single strikes and the FreePats boxed kalimba, not absolute SPL.
struct Strike {
    bar: Bar,
    fundamental: f32,
    velocity: f32,
    box_share: f32,
}

impl Strike {
    fn ratio(&self, mode: usize) -> f32 {
        let f = self.fundamental;
        match (self.bar, mode) {
            // Iowa plastic mallet: the prominent upper bend moves from
            // 7.2 times the note at C5 to 6.2 at C6.
            (Bar::Glockenspiel, 2) => 5.2 + (1046.5 / f).min(2.0),
            (Bar::Glockenspiel, 3) => 8.9 + 2.4 * ((800.0 - f) / 277.0).clamp(0.0, 1.0),
            (Bar::Xylophone, 2) => 6.0 + 0.4 * ((660.0 - f) / 140.0).clamp(0.0, 1.0),
            (Bar::Tine, 1) => 6.267 - 0.2 * self.box_share,
            (Bar::Tine, 2) => 11.0 + 5.45 * self.box_share,
            _ => self.bar.ratio(mode),
        }
    }

    fn radiate(&self, mode: usize, struck: f32) -> f32 {
        if mode == 0 {
            return struck;
        }
        let f = self.fundamental;
        let v = self.velocity;
        let rolloff = |corner: f32| 1.0 / (1.0 + (f / corner).powi(8));
        let bounded = |gain: f32| {
            let limit = 2.8 * v.max(0.001);
            limit * (struck * gain / limit).tanh()
        };
        match self.bar {
            Bar::Marimba => {
                // Yarn pp suppresses the upper bends even after level matching.
                let touch = v * (1.0 - 0.7 * (1.0 - v) * (f / REFERENCE_HZ).min(1.0));
                let low = rolloff(300.0);
                match mode {
                    1 => struck * (0.24 + 2.1 * low) * touch,
                    2 => {
                        let bass = (150.0 / f.max(150.0)).powi(3) * (f / 130.0).min(1.0).powi(2);
                        bounded(0.25 + 27.0 * bass * low) * touch
                    }
                    _ => struck * (0.3 + 0.7 * low) * touch,
                }
            }
            Bar::Vibraphone => {
                // On the long bars the third bend speaks first. Around C5
                // the second takes over before the short bars turn pure.
                match mode {
                    1 => {
                        struck
                            * (0.12
                                + 0.6 * (1.0 - rolloff(225.0)) * rolloff(380.0)
                                + 10.0 * (1.0 - rolloff(440.0)) * rolloff(625.0))
                    }
                    2 => bounded(0.2 + 50.0 * v * rolloff(310.0)),
                    3 => bounded(0.2 + 28.0 * v * rolloff(165.0)),
                    _ => struck * 0.4,
                }
            }
            Bar::Xylophone => {
                let low = rolloff(615.0);
                struck
                    * match mode {
                        1 => 0.06 + 1.35 * low,
                        2 => 0.15 + 10.0 * low * low,
                        _ => 0.1 + 0.4 * low,
                    }
            }
            Bar::Glockenspiel => {
                let damp_clang = 1.0 - 0.45 * self.box_share;
                // The recorded bars are struck over the middle, on the second bend's node. The
                // two above it carry the attack of the long bars, and are what the touch
                // changes: they gain 16 and 24 dB on the fundamental between pp and ff.
                struck
                    * damp_clang
                    * match mode {
                        1 => 0.06,
                        2 => (1.8 + 5.4 * rolloff(610.0)) * v,
                        3 => (1.0 + 6.0 * rolloff(800.0)) * v * v,
                        _ => 0.55 * v,
                    }
            }
            Bar::Tine => {
                struck
                    * match mode {
                        1 => 0.08 + 2.02 * self.box_share,
                        2 => 0.24 + 5.76 * self.box_share,
                        _ => 1.0,
                    }
            }
            Bar::ToyPiano => {
                let low = rolloff(1_050.0);
                struck
                    * match mode {
                        1 => 1.65 + 2.2 * low,
                        2 => 1.15 + 2.4 * low,
                        _ => 0.65,
                    }
            }
        }
    }
}

/// Shape of bending mode `index` of a beam at `x` along it, from zero to one, scaled to about
/// one at its largest. Free at both ends, or clamped at zero and free at one.
pub(super) fn mode_shape(index: usize, x: f32, clamped: bool) -> f32 {
    // Wavenumber times length, and the ratio of the two families of terms.
    let beta = match (clamped, index) {
        (false, 0) => 4.730_04,
        (false, 1) => 7.853_2,
        (false, 2) => 10.995_6,
        (false, _) => (index as f32 + 1.5) * PI,
        (true, 0) => 1.875_1,
        (true, 1) => 4.694_1,
        (true, 2) => 7.854_8,
        (true, _) => (index as f32 + 0.5) * PI,
    };
    let at = beta * x.clamp(0.0, 1.0);
    if index >= 3 {
        // Far from both ends a high mode is a plain sinusoid; near each end an evanescent
        // term bends it to meet that end's condition. Written this way because the exact
        // expression is the difference of two numbers near e^beta, which single precision
        // cannot hold.
        let near = (-at).exp();
        let far = (at - beta).exp() * if index.is_multiple_of(2) { 1.0 } else { -1.0 };
        let wave = if clamped {
            at.sin() - at.cos()
        } else {
            at.cos() - at.sin()
        };
        return 0.5 * (wave + near + far);
    }
    let (sinh, cosh) = (beta.sinh(), beta.cosh());
    let (sin, cos) = beta.sin_cos();
    if clamped {
        let sigma = (cosh + cos) / (sinh + sin);
        0.5 * (at.cosh() - at.cos() - sigma * (at.sinh() - at.sin()))
    } else {
        let sigma = (cosh - cos) / (sinh - sin);
        0.5 * (at.cosh() + at.cos() - sigma * (at.sinh() + at.sin()))
    }
}

/// How much of a mode at `hz` a contact lasting `seconds` leaves in it: the spectrum of a
/// half-sine pulse of unit area.
pub(super) fn contact_spectrum(hz: f32, seconds: f32) -> f32 {
    let turns = 2.0 * hz * seconds;
    let denominator = 1.0 - turns * turns;
    if denominator.abs() < 1.0e-3 {
        // The removable point at one cycle and a half per contact.
        return PI / 4.0;
    }
    ((PI * hz * seconds).cos() / denominator).abs()
}

/// A short, band-limited impact transient produced when a mallet, stick, clapper or hammer
/// meets a bar, head, bell or wire. Zero-allocation, sample-rate safe and block-size exact.
#[derive(Clone, Copy, Debug, Default)]
pub(super) struct Impact {
    noise: u32,
    hp_state: f32,
    hp_prev: f32,
    hp_pole: f32,
    lp_state: f32,
    lp_pole: f32,
    env: f32,
    peak: f32,
    rise: f32,
    decay: f32,
    active: bool,
}

impl Impact {
    /// Clears the transient back to silence.
    pub(super) fn reset(&mut self) {
        *self = Self::default();
    }

    /// Whether the transient still has energy to add.
    pub(super) fn is_active(&self) -> bool {
        self.active
    }

    /// Triggers a band-limited impact burst. Re-triggering while active adds smoothly on top
    /// of the existing envelope so rapid strokes (such as timpani rolls) never click.
    pub(super) fn trigger(
        &mut self,
        seed: u32,
        level: f32,
        low_hz: f32,
        high_hz: f32,
        decay_s: f32,
        rate: f32,
    ) {
        if level <= 1.0e-7 || rate <= 1.0 {
            return;
        }
        let nyquist_cap = (rate * 0.44).max(1.0);
        let low = low_hz.clamp(20.0_f32.min(nyquist_cap), nyquist_cap * 0.9);
        let high = high_hz.clamp(low, nyquist_cap);
        self.hp_pole = (-TAU * low / rate).exp();
        self.lp_pole = (-TAU * high / rate).exp();
        self.rise = 1.0 - (-1.0 / (0.000_25 * rate).max(1.0)).exp();
        self.decay = (-1.0 / (decay_s.max(0.000_5) * rate)).exp();
        if !self.active {
            self.noise = (seed ^ 0xA341_316C) | 1;
            self.hp_state = 0.0;
            self.hp_prev = 0.0;
            self.lp_state = 0.0;
            self.env = 0.0;
        } else {
            self.noise = (self.noise ^ seed.wrapping_mul(0x9E37_79B9)) | 1;
        }
        self.peak += level;
        self.active = true;
    }

    /// Advances the transient by one sample.
    #[inline]
    pub(super) fn next(&mut self) -> f32 {
        if !self.active {
            return 0.0;
        }
        self.peak *= self.decay;
        self.env += (self.peak - self.env) * self.rise;
        if self.peak < 1.0e-7 && self.env < 1.0e-7 {
            self.peak = 0.0;
            self.env = 0.0;
            self.active = false;
            return 0.0;
        }
        self.noise = self
            .noise
            .wrapping_mul(1_664_525)
            .wrapping_add(1_013_904_223);
        let white = (self.noise >> 8) as f32 / (1 << 23) as f32 - 1.0;
        let hp = self.hp_pole * (self.hp_state + white - self.hp_prev);
        self.hp_prev = white;
        self.hp_state = hp;
        self.lp_state += (1.0 - self.lp_pole) * (hp - self.lp_state);
        self.lp_state * self.env
    }
}

pub(super) fn descriptors() -> Vec<ParamDescriptor> {
    vec![
        ParamDescriptor::percent(P_HARDNESS, "hardness", "Contact Hardness", 0.35),
        ParamDescriptor::new(
            P_POSITION,
            "position",
            "Excitation Position",
            0.05,
            0.5,
            0.42,
        )
        .with_unit(ParamUnit::Percent),
        ParamDescriptor::new(P_DECAY, "decay", "Resonance Decay", 0.1, 12.0, 1.5)
            .with_unit(ParamUnit::Seconds),
        ParamDescriptor::percent(P_DAMPING, "damping", "Damping", 0.0),
        ParamDescriptor::percent(P_BODY, "body", "Resonator Tubes", TUBES),
        ParamDescriptor::new(P_RELEASE, "release", "Release", 0.01, 3.0, 0.35)
            .with_unit(ParamUnit::Seconds),
        ParamDescriptor::new(P_BAR, "bar", "Bar", 0.0, 5.0, 0.0).with_choices(BARS),
        ParamDescriptor::percent(P_TREMOLO, "tremolo", "Tremolo", 0.0),
        ParamDescriptor::new(
            P_TREMOLO_RATE,
            "tremolo_rate",
            "Tremolo Rate",
            1.0,
            12.0,
            5.0,
        )
        .with_unit(ParamUnit::Hertz),
        ParamDescriptor::percent(P_PEDAL_NOISE, "pedal_noise", "Pedal Noise", 0.5),
        ParamDescriptor::percent(P_MOTOR_NOISE, "motor_noise", "Motor Noise", 0.0),
    ]
}

/// A noise control read as a level: `full` at its middle and four times that at its top, as
/// the square of the control so that the bottom of its travel is fine.
fn noise_level(control: f32, full: f32) -> f32 {
    let control = 2.0 * control;
    full * control * control
}

#[derive(Clone, Copy, Debug, Default)]
struct Settings {
    hardness: f32,
    position: f32,
    decay: f32,
    damping: f32,
    tubes: f32,
    release: f32,
    bar: Bar,
    tremolo: f32,
    tremolo_rate: f32,
    /// The vibraphone's mechanical noises, as levels.
    pedal_knock: f32,
    motor_hum: f32,
}

/// The vibraphone's motor as it is heard: the shaft's hum, a little of the belt's rush, and a
/// bump once a turn of the discs.
#[derive(Clone, Copy, Debug, Default)]
struct Hum {
    phase: f32,
    level: f32,
    noise: u32,
    rush: f32,
}

#[derive(Clone, Debug, Default)]
struct Voice {
    rotors: Rotors,
    hz: [f32; MODES],
    nepers: [f32; MODES],
    /// How strongly each mode was struck, for the picture.
    struck: [f32; MODES],
    modes: usize,
    bar: Bar,
    pitch: f32,
    contact: f32,
    sounding: bool,
    held: bool,
    /// Released, but kept from the damper bar by the pedal.
    deferred: bool,
    /// How much of the damper bar is on this bar, from none (0) to all of it (1). A pedal half
    /// down lets the felt brush the bar, and a released note between the two.
    damped: f32,
    /// Frames the mallet is still on the bar, for the picture.
    touching: usize,
    /// How long the mallet stayed on the bar, in seconds, and how hard it came down.
    blow: (f32, f32),
    pan: f32,
    pan_now: f32,
    declick: Declick,
    mute: Mute,
    last: f32,
    moving: f32,
    loudest: f32,
    tuned: f32,
    /// Brief mallet-or-nail contact knock at the onset of the strike.
    impact: Impact,
    /// Fraction of steady-state air motion and its approach per sample.
    tube: f32,
    tube_step: f32,
    /// Soft wooden-box tap heard when a kalimba's tine is plucked over a resonant box.
    body_tap: Impact,
}

impl Voice {
    fn retune(&mut self, cents: f32, rate: f32) {
        let factor = (cents / 1200.0).exp2();
        for index in 0..self.modes {
            let hz = self.hz[index] * factor;
            if hz >= rate * 0.49 {
                self.rotors.turn(index, 0.0, 0.0);
                continue;
            }
            let (cosine, sine) = pole(hz, self.nepers[index], rate);
            self.rotors.turn(index, cosine, sine);
        }
        self.tuned = cents;
    }
}

/// The mallet instruments.
pub(super) struct Bars {
    rate: f32,
    settings: Settings,
    performance: Performance,
    voices: Vec<Voice>,
    pan_step: f32,
    /// Where the vibraphone's discs are in their turn.
    motor: f32,
    hum: Hum,
    /// The damper pedal's knocks, whether it is down, and how many times it has moved.
    pedal: Keywork,
    pedal_down: bool,
    pedal_moves: u32,
}

impl Bars {
    pub(super) fn new() -> Self {
        Self {
            rate: 48_000.0,
            settings: Settings::default(),
            performance: Performance::default(),
            voices: Vec::new(),
            pan_step: 1.0,
            motor: 0.0,
            hum: Hum::default(),
            pedal: Keywork::default(),
            pedal_down: false,
            pedal_moves: 0,
        }
    }

    /// Whether the damper pedal is down far enough to hold a released note.
    fn is_pedal_down(&self) -> bool {
        self.performance.damping() < 0.5
    }

    /// Additional gain from the tube, with the discs as they stand.
    fn tube_gain(&self) -> f32 {
        // A disc across the mouth shuts the tube off; turning, it opens and shuts.
        let open = 1.0 - self.motor_depth() * (0.5 - 0.5 * (TAU * self.motor).cos());
        2.5 * self.settings.tubes * open
    }

    fn set_rates(&mut self, index: usize) {
        let settings = self.settings;
        let Some(voice) = self.voices.get_mut(index) else {
            return;
        };
        let bar = voice.bar;
        let fundamental = hertz(voice.pitch);
        let slope = bar.loss_slope();
        let base = decay_rate(settings.decay * bar.sustain())
            * (fundamental / REFERENCE_HZ).max(0.01).powf(slope)
            * (1.0 + 6.0 * settings.damping);
        for mode in 0..voice.modes {
            let ratio = voice.hz[mode] / fundamental;
            let mut nepers = base * ratio.powf(slope);
            if mode == 0 && bar.has_tubes() {
                // What the tube radiates, the bar has lost. The decay control is the time
                // with the tubes as they are by default, which is how a marimba is measured.
                nepers *= (1.0 + 0.6 * settings.tubes) / (1.0 + 0.6 * TUBES);
            }
            // Fit the sustained note separately from its short-lived attack.
            nepers *= match (bar, mode) {
                (Bar::Marimba, 0) => 1.0 + 0.32 * (fundamental / 520.0 - 1.0).clamp(0.0, 1.0),
                (Bar::Marimba, 1) => 1.95,
                (Bar::Marimba, 2) => 2.6,
                (Bar::Vibraphone, 0) => (0.5 * (REFERENCE_HZ / fundamental).sqrt()).min(1.0),
                (Bar::Vibraphone, 1) => 2.5,
                (Bar::Vibraphone, _) => 3.0 + 3.0 * ((fundamental - 130.0) / 130.0).clamp(0.0, 1.0),
                (Bar::Xylophone, 0) => {
                    0.46 + 0.54 * ((520.0 - fundamental) / 260.0).clamp(0.0, 1.0)
                        + 0.27 * ((fundamental - 520.0) / 300.0).clamp(0.0, 1.0)
                }
                (Bar::Xylophone, _) => 1.4,
                (Bar::Glockenspiel, 0) => 0.38 * (1.0 + 0.45 * celesta_box(settings.tubes)),
                (Bar::Glockenspiel, _) => 3.0 * (1.0 + 0.25 * celesta_box(settings.tubes)),
                (Bar::Tine, 0) => 0.8 + 0.2 * box_share(settings.tubes),
                (Bar::Tine, _) => 2.5,
                (Bar::ToyPiano, 0) => 0.9 + 0.25 * settings.tubes,
                (Bar::ToyPiano, 1) => 1.55,
                (Bar::ToyPiano, _) => 2.35,
                _ => 1.0,
            };
            nepers += voice.damped * decay_rate(settings.release);
            voice.nepers[mode] = nepers;
        }
    }

    /// How far the motor's discs shut the tubes: the Tremolo control, or the modulation wheel
    /// where that is further up — the wheel is the motor, as it is a vibrato elsewhere.
    fn motor_depth(&self) -> f32 {
        self.settings
            .tremolo
            .max(self.performance.modulation.clamp(0.0, 1.0))
    }

    /// Adds what the vibraphone's mechanism is heard doing: the pedal's knocks, and the motor's
    /// hum while it turns. The hum comes up and goes down over a twentieth of a second, as a
    /// motor gathers speed and runs down.
    fn render_machine(&mut self, mid: &mut [f32], side: &mut [f32], width: f32) {
        if self.pedal.is_sounding() {
            self.pedal.render(mid, side, width);
        }
        let running = self.settings.bar == Bar::Vibraphone && self.motor_depth() > 0.0;
        let target = if running {
            self.settings.motor_hum
        } else {
            0.0
        };
        let hum = &mut self.hum;
        if target == 0.0 && hum.level == 0.0 {
            return;
        }
        let ease = 1.0 - (-1.0 / (0.05 * self.rate)).exp();
        let step = self.settings.tremolo_rate * SHAFT / self.rate;
        // The belt's joint passes the pulley once a turn of the discs.
        let bump = 1.0 + 0.3 * (TAU * self.motor).cos();
        let rush_keep = (-TAU * 800.0 / self.rate).exp();
        for sample in mid.iter_mut() {
            hum.level += (target - hum.level) * ease;
            if hum.level < 1.0e-9 && target == 0.0 {
                hum.level = 0.0;
                break;
            }
            hum.phase = (hum.phase + step).fract();
            hum.noise ^= hum.noise << 13;
            hum.noise ^= hum.noise >> 17;
            hum.noise ^= hum.noise << 5;
            let white = hum.noise as f32 / u32::MAX as f32 * 2.0 - 1.0;
            hum.rush = hum.rush * rush_keep + white * (1.0 - rush_keep);
            let tone = (TAU * hum.phase).sin() + 0.4 * (2.0 * TAU * hum.phase).sin();
            *sample += hum.level * bump * (tone + 2.0 * hum.rush);
        }
    }

    /// Lowers or lifts the damper bar on `index` to where its key and the pedal now put it.
    fn settle_damper(&mut self, index: usize) {
        let damping = self.performance.damping();
        let Some(voice) = self.voices.get_mut(index) else {
            return;
        };
        let target = if voice.held { 0.0 } else { damping };
        voice.deferred = !voice.held && target < 0.5;
        if (target - voice.damped).abs() > 1.0e-6 {
            voice.damped = target;
            self.set_rates(index);
            let rate = self.rate;
            let voice = &mut self.voices[index];
            let tuned = voice.tuned;
            voice.retune(tuned, rate);
        }
    }
}

impl Engine for Bars {
    fn prepare(&mut self, rate: f32, voices: usize) {
        self.rate = rate;
        self.voices = (0..voices)
            .map(|_| {
                let mut voice = Voice::default();
                voice.rotors.prepare(MODES);
                voice
            })
            .collect();
        self.pan_step = 1.0 - (-1.0 / (0.010 * rate)).exp();
        self.pedal.prepare(rate);
        self.reset();
    }

    fn reset(&mut self) {
        for voice in &mut self.voices {
            voice.rotors.clear();
            voice.sounding = false;
            voice.held = false;
            voice.deferred = false;
            voice.declick = Declick::default();
            voice.mute.open();
            voice.last = 0.0;
            voice.impact.reset();
            voice.body_tap.reset();
        }
        self.motor = 0.0;
        self.hum = Hum {
            noise: 0x2545_F491,
            ..Hum::default()
        };
        self.pedal.reset();
        self.pedal_down = self.is_pedal_down();
        self.pedal_moves = 0;
    }

    fn configure(&mut self, params: &ParamBank) {
        self.settings = Settings {
            hardness: params.at(P_HARDNESS),
            position: params.at(P_POSITION),
            decay: params.at(P_DECAY),
            damping: params.at(P_DAMPING),
            tubes: params.at(P_BODY),
            release: params.at(P_RELEASE),
            bar: Bar::from_value(params.at(P_BAR)),
            tremolo: params.at(P_TREMOLO),
            tremolo_rate: params.at(P_TREMOLO_RATE),
            pedal_knock: noise_level(params.at(P_PEDAL_NOISE), PEDAL_KNOCK),
            motor_hum: noise_level(params.at(P_MOTOR_NOISE), MOTOR_HUM),
        };
        let (cents, rate) = (self.performance.bend * 100.0, self.rate);
        for index in 0..self.voices.len() {
            if self.voices[index].sounding {
                self.set_rates(index);
                self.voices[index].retune(cents, rate);
            }
        }
    }

    fn start(&mut self, index: usize, note: &Note, quality: Quality) {
        let (rate, settings) = (self.rate, self.settings);
        let bar = settings.bar;
        let pitch = note.pitch;
        let contact_absorb = decay_rate(0.22) * (0.4 + 0.6 * note.velocity);
        let shrink = (-contact_absorb / rate).exp();
        for other in 0..self.voices.len() {
            if other != index
                && self.voices[other].sounding
                && (self.voices[other].pitch - pitch).abs() < 0.5
            {
                let v = &mut self.voices[other];
                for nepers in v.nepers.iter_mut().take(v.modes) {
                    *nepers += contact_absorb;
                }
                v.rotors.shrink(shrink);
            }
        }
        let fundamental = hertz(pitch);
        // A tine is plucked near its tip; a toy piano's plastic hammer strikes near the clamped
        // root; a hung bar is struck between its middle and an end.
        let contact = match (note.touch, bar) {
            (Some(at), Bar::Tine) => at.clamp(0.3, 1.0),
            (Some(at), Bar::ToyPiano) => at.clamp(0.12, 0.85),
            (Some(at), _) => at.clamp(0.02, 0.98),
            (None, Bar::Tine) => 0.5 + settings.position,
            (None, Bar::ToyPiano) => 0.16 + 0.42 * settings.position,
            (None, _) => settings.position,
        };
        // Hertz: a faster mallet is on the bar for less time, as the fifth root of its speed.
        // Softer mallets and longer bars keep it there longer.
        // A small bar throws the mallet back sooner, and no mallet a player would choose stays
        // on a bar for longer than it takes the bar to swing back.
        let hardness = self.performance.hardness(settings.hardness);
        let seconds = (0.002_5
            * 0.06_f32.powf(hardness)
            * note.velocity.max(0.05).powf(-0.2)
            * (REFERENCE_HZ / fundamental).clamp(0.1, 8.0).powf(0.6))
        .min(0.32 / fundamental);
        let amplitude = note.velocity;
        // At speed the winding compresses against the core. A shorter component
        // of the same impulse excites upper modes even at a null of the winding.
        let core = if bar.has_tubes() {
            1.6 * amplitude.powi(2) * hardness * (1.0 - hardness)
        } else {
            0.0
        };
        let limit = rate * 0.45;
        let budget = if quality == Quality::Draft { 4 } else { MODES };
        let pan_width = self.performance.width;
        let Some(voice) = self.voices.get_mut(index) else {
            return;
        };
        voice.declick = if note.stolen {
            Declick::from(voice.last, rate)
        } else {
            Declick::default()
        };
        voice.rotors.clear();
        voice.impact.reset();
        voice.body_tap.reset();
        let (impact_level, low_hz, high_hz, decay_s) = match bar {
            Bar::Marimba => (
                amplitude * (0.12 + 0.28 * hardness),
                550.0,
                2_200.0 + 3_000.0 * hardness,
                0.008 - 0.004 * hardness,
            ),
            Bar::Vibraphone => (
                amplitude * (0.09 + 0.22 * hardness),
                700.0,
                2_600.0 + 3_000.0 * hardness,
                0.008 - 0.003 * hardness,
            ),
            Bar::Xylophone => (
                amplitude * (0.20 + 0.38 * hardness),
                1_100.0,
                4_200.0 + 4_500.0 * hardness,
                0.004_5 - 0.002 * hardness,
            ),
            Bar::Glockenspiel => (
                amplitude * (0.16 + 0.32 * hardness),
                2_800.0,
                8_500.0 + 5_000.0 * hardness,
                0.003_5 - 0.001_5 * hardness,
            ),
            Bar::Tine => (
                amplitude * (0.14 + 0.26 * hardness),
                1_600.0,
                4_800.0 + 4_200.0 * hardness,
                0.003_5 - 0.001_5 * hardness,
            ),
            Bar::ToyPiano => (
                amplitude * (0.22 + 0.34 * hardness),
                1_800.0,
                5_800.0 + 4_600.0 * hardness,
                0.003_2 - 0.001_2 * hardness,
            ),
        };
        voice
            .impact
            .trigger(note.seed, impact_level, low_hz, high_hz, decay_s, rate);
        if bar == Bar::Tine {
            let tap = ((settings.tubes - 0.25) / 0.75).clamp(0.0, 1.0);
            if tap > 0.0 {
                voice.body_tap.trigger(
                    note.seed ^ 0x51A7_4B0C,
                    amplitude * 0.16 * tap,
                    220.0,
                    650.0,
                    0.012,
                    rate,
                );
            }
        } else if bar == Bar::ToyPiano {
            let cabinet = settings.tubes.clamp(0.0, 1.0);
            if cabinet > 0.0 {
                voice.body_tap.trigger(
                    note.seed ^ 0x7019_1A40,
                    amplitude * 0.20 * cabinet,
                    280.0,
                    920.0,
                    0.015,
                    rate,
                );
            }
        } else if bar == Bar::Glockenspiel {
            let boxed = celesta_box(settings.tubes);
            if boxed > 0.0 {
                voice.body_tap.trigger(
                    note.seed ^ 0xCE1E_57A0,
                    amplitude * 0.11 * boxed,
                    240.0,
                    780.0,
                    0.010,
                    rate,
                );
            }
        }
        voice.mute.open();
        voice.bar = bar;
        voice.pitch = pitch;
        voice.contact = contact;
        voice.pan = note.pan;
        voice.pan_now = note.pan * pan_width;
        voice.held = true;
        voice.deferred = false;
        voice.damped = 0.0;
        voice.sounding = true;
        voice.touching = (seconds * rate) as usize;
        voice.blow = (seconds, amplitude);
        // A slower build on rosewood leaves the initial knock exposed.
        let cycles = if bar == Bar::Marimba { 4.0 } else { 2.0 };
        voice.tube = 0.0;
        voice.tube_step = 1.0 - (-fundamental / (cycles * rate)).exp();
        let strike = Strike {
            bar,
            fundamental,
            velocity: amplitude,
            // A boxed thumb piano and a music box share the tine model; a celesta adds wooden
            // box resonators under steel glockenspiel bars when `body` sits above `TUBES`.
            box_share: if bar == Bar::Tine {
                box_share(settings.tubes)
            } else if bar == Bar::Glockenspiel {
                celesta_box(settings.tubes)
            } else {
                0.0
            },
        };
        voice.modes = 0;
        for mode in 0..budget {
            let hz = fundamental * strike.ratio(mode);
            if hz >= limit {
                break;
            }
            voice.hz[mode] = hz;
            voice.modes = mode + 1;
            let struck = amplitude
                * mode_shape(mode, contact, bar.is_clamped())
                * ((1.0 - core) * contact_spectrum(hz, seconds)
                    + core * contact_spectrum(hz, seconds * 0.36));
            let struck = strike.radiate(mode, struck);
            voice.struck[mode] = struck;
            // Struck into the velocity half and heard on the other, a mode starts from rest.
            voice.rotors.place(mode, struck, 0.0);
        }
        voice.rotors.set_len(voice.modes);
        self.set_rates(index);
        let cents = self.performance.bend * 100.0;

        let voice = &mut self.voices[index];
        voice.retune(cents, rate);
        for mode in 0..voice.modes {
            let (cosine, sine) = voice.rotors.pole(mode);
            voice.rotors.set(
                mode,
                Rotor {
                    cosine,
                    sine,
                    drive: 0.0,
                    listen_re: 0.0,
                    listen_im: 1.0,
                },
            );
        }
        voice.moving = voice.rotors.settle(0.0);
        voice.loudest = voice.moving.max(1.0e-9);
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
        if pedalled && self.settings.bar == Bar::Vibraphone {
            // The damper rail leaves the bars or lands on them, and the rod knocks the frame.
            let down = self.is_pedal_down();
            if down != self.pedal_down {
                self.pedal_down = down;
                self.pedal_moves = self.pedal_moves.wrapping_add(1);
                let level = self.settings.pedal_knock * if down { LIFTING } else { 1.0 };
                let seed = self.pedal_moves.wrapping_mul(0x9E37_79B9);
                self.pedal.strike(PEDAL, level, 0.0, seed, 0.0);
            }
        }
        if pedalled {
            // Like a piano's, the damper bar comes off a note already fading.
            for index in 0..self.voices.len() {
                if self.voices[index].sounding && !self.voices[index].held {
                    self.settle_damper(index);
                }
            }
        }
    }

    fn render(&mut self, mid: &mut [f32], side: &mut [f32], tick: bool) {
        let frames = mid.len().min(side.len()).min(TICK);
        let width = self.performance.width;
        if tick {
            self.motor =
                (self.motor + self.settings.tremolo_rate * TICK as f32 / self.rate).fract();

            for index in 0..self.voices.len() {
                if !self.voices[index].sounding {
                    continue;
                }

                let voice = &mut self.voices[index];
                voice.moving = voice.rotors.settle(FLOOR);
                if (voice.moving == 0.0 && !voice.impact.is_active() && !voice.body_tap.is_active())
                    || voice.mute.is_closed()
                {
                    voice.sounding = false;
                    voice.deferred = false;
                    voice.rotors.rest();
                    voice.impact.reset();
                    voice.body_tap.reset();
                    continue;
                }
            }
        }
        self.render_machine(&mut mid[..frames], &mut side[..frames], width);
        let mut bar = [0.0_f32; TICK];
        let tube_gain = self.tube_gain();
        let celesta_gain = 1.8 * celesta_box(self.settings.tubes);
        for voice in self.voices.iter_mut().filter(|voice| voice.sounding) {
            let bar = &mut bar[..frames];
            bar.fill(0.0);
            if voice.bar.has_tubes() {
                voice.rotors.ring_with(bar, |motion| {
                    voice.tube += voice.tube_step * (1.0 - voice.tube);
                    motion
                        .first()
                        .map_or(0.0, |m| m[0] * voice.tube * tube_gain)
                });
            } else if voice.bar == Bar::Glockenspiel && celesta_gain > 0.0 {
                voice.rotors.ring_with(bar, |motion| {
                    voice.tube += voice.tube_step * (1.0 - voice.tube);
                    motion
                        .first()
                        .map_or(0.0, |m| m[0] * voice.tube * celesta_gain)
                });
            } else if voice.bar == Bar::ToyPiano && self.settings.tubes > 0.0 {
                let cabinet_gain = 1.15 * self.settings.tubes;
                voice.rotors.ring_with(bar, |motion| {
                    voice.tube += voice.tube_step * (1.0 - voice.tube);
                    motion
                        .first()
                        .map_or(0.0, |m| m[0] * voice.tube * cabinet_gain)
                });
            } else {
                voice.rotors.ring(bar);
            }
            voice.touching = voice.touching.saturating_sub(frames);
            let target = voice.pan * width;
            for ((sample, to_mid), to_side) in bar.iter().zip(mid.iter_mut()).zip(side.iter_mut()) {
                let struck = *sample + voice.impact.next() + voice.body_tap.next();
                let heard = struck * voice.mute.next() + voice.declick.next();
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
            .map_or(0.0, |voice| {
                (voice.moving / voice.loudest).clamp(1.0e-6, 1.0)
            })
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
        picture.excitation = if voice.touching > 0 { 1.0 } else { 0.0 };
        let clamped = voice.bar.is_clamped();
        let last = (picture.points.len() - 1) as f32;
        for (at, point) in picture.points.iter_mut().enumerate() {
            let x = at as f32 / last;
            *point = (0..voice.modes)
                .map(|mode| {
                    // Displacement is the turning phasor's other half over its frequency.
                    voice.rotors.at(mode).1 / (voice.hz[mode] / voice.hz[0]).sqrt()
                        * mode_shape(mode, x, clamped)
                })
                .sum::<f32>()
                * DISPLAY;
        }
        for (mode, value) in picture.partials.iter_mut().enumerate() {
            let (re, im) = voice.rotors.at(mode);
            *value = if mode < voice.modes {
                re.hypot(im) * DISPLAY
            } else {
                0.0
            };
        }
        let shown = picture.modes.len();
        picture.modes.copy_from_slice(&picture.partials[..shown]);
        blow_scope(voice.blow.0, voice.blow.1, &mut picture.scope);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_free_bar_is_still_at_its_two_supports_and_a_tine_at_its_clamp() {
        // The first mode's nodes are where a bar is hung.
        assert!(mode_shape(0, 0.224, false).abs() < 0.01);
        assert!(mode_shape(0, 0.776, false).abs() < 0.01);
        assert!(mode_shape(0, 0.5, false).abs() > 0.5);
        // The second mode is antisymmetric: a blow in the middle leaves it out.
        assert!(mode_shape(1, 0.5, false).abs() < 1.0e-3);
        assert!(mode_shape(0, 0.0, true).abs() < 1.0e-6);
        assert!((mode_shape(0, 1.0, true).abs() - 1.0).abs() < 0.01);
        assert!((mode_shape(0, 1.0, false).abs() - 1.0).abs() < 0.02);
    }

    #[test]
    fn each_bar_has_the_overtones_its_maker_gives_it() {
        assert_eq!(Bar::Marimba.ratio(1), 4.0);
        assert_eq!(Bar::Xylophone.ratio(1), 3.0);
        assert!((Bar::Glockenspiel.ratio(0) - 1.0).abs() < 1.0e-3);
        assert!((Bar::Glockenspiel.ratio(1) - 2.756).abs() < 0.01);
        assert!((Bar::Glockenspiel.ratio(2) - 5.404).abs() < 0.01);
        assert!((Bar::Tine.ratio(3) - 34.39).abs() < 0.2);
        for bar in [
            Bar::Marimba,
            Bar::Vibraphone,
            Bar::Xylophone,
            Bar::Glockenspiel,
            Bar::Tine,
            Bar::ToyPiano,
        ] {
            let ratios: Vec<f32> = (0..MODES).map(|mode| bar.ratio(mode)).collect();
            assert!(
                ratios.windows(2).all(|pair| pair[0] < pair[1]),
                "{bar:?}: {ratios:?}"
            );
        }
    }

    #[test]
    fn a_longer_contact_leaves_out_the_high_modes() {
        assert!((contact_spectrum(10.0, 0.001) - 1.0).abs() < 1.0e-3);
        assert!(contact_spectrum(1_000.0, 0.000_3) > 0.8);
        assert!(contact_spectrum(4_000.0, 0.003) < 0.02);
        assert!(contact_spectrum(750.0, 0.001).is_finite());
    }

    #[test]
    fn a_toy_piano_strikes_with_chime_rod_overtones_distinct_from_a_music_box_tine() {
        use crate::test_support::band_amplitude;
        use crate::{Model, Physical};
        use auris_core::{
            AudioBuffer, Instrument, NoteEvent, Parameterized, PrepareContext, ProcessContext,
        };

        let render_bar = |bar_choice: f32| {
            let mut mallet = Physical::new(Model::Mallet);
            mallet.prepare(&PrepareContext::new(48_000.0, 256, 2));
            assert!(mallet.set_param_by_key("bar", bar_choice));
            assert!(mallet.set_param_by_key("hardness", 0.75));
            let mut out = AudioBuffer::stereo(16_384, 48_000.0);
            mallet.process(
                &[NoteEvent::note_on(0, 72, 0.85)],
                &mut out,
                &ProcessContext::realtime(48_000.0, 16_384, 0, 120.0, true),
            );
            out.channel(0).to_vec()
        };
        let tine = render_bar(4.0);
        let toy = render_bar(5.0);
        let f0 = f64::from(hertz(72.0));
        let toy_chime = band_amplitude(&toy[512..8_192], 48_000.0, f0 * 5.58)
            / band_amplitude(&toy[512..8_192], 48_000.0, f0).max(1.0e-9);
        let tine_at_toy = band_amplitude(&tine[512..8_192], 48_000.0, f0 * 5.58)
            / band_amplitude(&tine[512..8_192], 48_000.0, f0).max(1.0e-9);
        assert!(
            toy_chime > 0.08 && toy_chime > tine_at_toy * 2.5,
            "toy piano rod should ring prominently at 5.58 * f0: toy={toy_chime:.4}, tine={tine_at_toy:.4}"
        );
    }
}
