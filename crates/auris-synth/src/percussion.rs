//! Auxiliary, hand, Latin and orchestral percussion as one sample-free instrument.
//!
//! Every pad is built from the mechanics of the thing it names, and from three kinds of part:
//!
//! * **Modes** — a bank of decaying rotors, one per resonance of a skin, a panel, a bar, a bell
//!   or a jingle. A rotor is excited by adding to its state, so a blow, a bounce or a second
//!   strike all start from zero displacement and never click.
//! * **Collisions** — Cook's PhISEM: a shake gesture pumps the kinetic energy of the beans, the
//!   energy leaks away exponentially, and each sample a bean meets the shell with a fixed
//!   probability. A shaker's collisions are grains of noise through the shell's resonances; a
//!   tambourine's and a sleigh bell's are impulses into the rotors of its jingles.
//! * **Air** — a cavity resonance driven by the body that encloses it: a cajon's port, a conga's
//!   barrel, a claves' hollow.
//!
//! The random choices of a hit come from a generator seeded by the hit's number and key, and
//! every piece of state advances once per sample, so a groove renders the same samples at any
//! block size.

use std::f32::consts::{PI, TAU};

use auris_core::motion::{
    MOTION_MODES, MOTION_POINTS, MotionFrame, MotionGeometry, MotionVoice, TOUCH_CONTROLLER,
};
use auris_core::param::db_to_gain;
use auris_core::{
    AudioBuffer, Instrument, NoteEvent, ParamDescriptor, ParamId, ParamUnit, Parameterized,
    PluginCategory, PluginDescriptor, PrepareContext, ProcessContext,
};
use auris_dsp::adsr::SILENCE_LEVEL;
use auris_dsp::{Adsr, Biquad, BiquadCoefficients};

use crate::observe::{Observer, recent_voices};
use crate::params::{ParamBank, finite_or};
use crate::render::{SegmentRenderer, render_segments};
use crate::voice::VoiceAllocator;

const VOICE_COUNT: usize = 24;
/// Rotors one hit may ring on: twelve jingles or chime bars, each a beating pair.
const MODES: usize = 24;
/// Noise resonances one hit may drive: a shell's, a snare wire's or a pair of hands'.
const BANDS: usize = 3;
/// Palms in a clap.
const PULSES: usize = 4;
/// Frames mixed at a time before the room, on the stack.
const CHUNK: usize = 64;
const PAD_COUNT: usize = 19;

const P_HARDNESS: u32 = 0;
const P_SHAKER_DECAY: u32 = 1;
const P_JINGLE_TONE: u32 = 2;
const P_DRUM_TUNE: u32 = 3;
const P_DRUM_DECAY: u32 = 4;
const P_WOOD_TONE: u32 = 5;
const P_ROOM: u32 = 6;
const P_WIDTH: u32 = 7;
const P_LEVEL: u32 = 8;

/// The hardness the contact corners below are written for.
const HARDNESS_REFERENCE: f32 = 0.55;
/// Octaves the contact corner moves across the whole hardness range.
const HARDNESS_OCTAVES: f32 = 2.5;
/// How far velocity moves the effective hardness, around a velocity of 0.75.
const VELOCITY_HARDNESS: f32 = 0.5;
/// Ideal circular membrane modes (0,1), (1,1), (2,1), (0,2) and (3,1) against the first.
const MEMBRANE_RATIOS: [f32; 5] = [1.0, 1.59, 2.14, 2.30, 2.65];
/// Transverse modes of a free bar against the first.
const BAR_RATIOS: [f32; 3] = [1.0, 2.76, 5.40];
/// Modes of a welded trapezoidal steel bell against the first.
const BELL_RATIOS: [f32; 5] = [1.0, 1.48, 2.19, 2.87, 3.64];
/// Bending modes of a bent steel rod against its 2.9 kHz one; the bends split the in-plane and
/// the out-of-plane families apart, which is why they lie this close together.
const ROD_RATIOS: [f32; 10] = [1.0, 1.36, 1.71, 2.09, 2.42, 2.76, 3.18, 3.61, 4.07, 4.45];
/// How strongly a beater near the corner excites each rod mode.
const ROD_GAINS: [f32; 10] = [0.35, 0.5, 0.8, 1.0, 0.85, 0.9, 0.6, 0.5, 0.35, 0.25];
const TRIANGLE_HZ: f32 = 2_900.0;
/// A wire lying against the tapa does not rattle until the panel moves this far.
const WIRE_THRESHOLD: f32 = 0.03;

/// Per-sample amplitude factor of a fall of 30 dB in `seconds`.
fn t30_loss(seconds: f32, rate: f32) -> f32 {
    (-1.5 * std::f32::consts::LN_10 / (seconds.max(1e-4) * rate)).exp()
}

/// Per-sample factor of a fall to 1/e in `seconds`.
fn time_constant(seconds: f32, rate: f32) -> f32 {
    (-1.0 / (seconds.max(1e-5) * rate)).exp()
}

/// How much of a mode at `hz` a contact that lasts about `1 / corner` seconds excites.
fn contact(hz: f32, corner: f32) -> f32 {
    1.0 / (1.0 + (hz / corner.max(1.0)).powi(2))
}

/// A mode's ratio once the air the head has to move is added to its mass: the lowest modes
/// carry the most air and fall the furthest, so the upper ones stand wider above them.
fn air_loaded(ratio: f32, load: f32) -> f32 {
    ratio * ((1.0 + load) / (1.0 + load / ratio)).sqrt()
}

/// A point of the golden-ratio sequence in `0.0..1.0`: evenly scattered, never periodic.
fn golden(index: usize) -> f32 {
    (index as f32 * 0.618_034).fract()
}

/// The xorshift generator each hit carries.
#[derive(Clone, Copy, Debug)]
struct Rng(u32);

impl Rng {
    fn step(&mut self) -> u32 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 17;
        self.0 ^= self.0 << 5;
        self.0
    }

    /// Uniform in `0.0..1.0`.
    fn uniform(&mut self) -> f32 {
        (self.step() >> 8) as f32 / 16_777_216.0
    }

    /// Uniform in `-1.0..1.0`.
    fn bipolar(&mut self) -> f32 {
        (self.step() >> 8) as f32 / 8_388_608.0 - 1.0
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Pad {
    GranCassa,
    CajonBass,
    CajonSnare,
    SideClick,
    Clap,
    Drum,
    MuteConga,
    OpenConga,
    Shaker,
    Maracas,
    Cabasa,
    Tambourine,
    SleighBells,
    Claves,
    Woodblock,
    Bell,
    MuteTriangle,
    OpenTriangle,
    WindChimes,
}

impl Pad {
    /// The pad a key plays and the frequency it is tuned to. Every key plays something: General
    /// MIDI's percussion keys play what they name or the nearest thing this kit has, the keys
    /// below them are hand drums tuned upwards and the keys above them bells.
    fn at_key(key: u8) -> (Self, f32) {
        match key {
            0..=34 => (Self::Drum, 55.0 * (f32::from(key) / 17.5).exp2()),
            35 => (Self::GranCassa, 42.0),
            36 => (Self::CajonBass, 95.0),
            37 => (Self::SideClick, 1_750.0),
            38 => (Self::CajonSnare, 310.0),
            39 => (Self::Clap, 1_100.0),
            40 => (Self::CajonSnare, 366.0),
            41 => (Self::Drum, 110.0),
            42 => (Self::Shaker, 3_800.0),
            43 => (Self::Drum, 131.0),
            44 | 58 | 69 | 73 | 74 => (Self::Cabasa, 3_200.0),
            45 => (Self::Drum, 156.0),
            46 | 54 => (Self::Tambourine, 4_800.0),
            47 => (Self::Drum, 185.0),
            48 => (Self::Drum, 208.0),
            49 | 55 | 57 | 84 => (Self::WindChimes, 2_200.0),
            50 => (Self::Drum, 247.0),
            51 | 59 | 81 => (Self::OpenTriangle, TRIANGLE_HZ),
            52 | 83 => (Self::SleighBells, 4_800.0),
            53 => (Self::Bell, 1_250.0),
            56 => (Self::Bell, 545.0),
            60 => (Self::Drum, 466.0),
            61 => (Self::Drum, 330.0),
            62 => (Self::MuteConga, 262.0),
            63 => (Self::OpenConga, 262.0),
            64 => (Self::Drum, 185.0),
            65 => (Self::Drum, 370.0),
            66 => (Self::Drum, 277.0),
            67 => (Self::Bell, 935.0),
            68 => (Self::Bell, 700.0),
            70 => (Self::Maracas, 2_400.0),
            71 => (Self::Bell, 2_093.0),
            72 => (Self::Bell, 1_568.0),
            75 => (Self::Claves, 2_400.0),
            76 => (Self::Woodblock, 1_100.0),
            77 => (Self::Woodblock, 850.0),
            78 => (Self::Drum, 523.0),
            79 => (Self::Drum, 392.0),
            80 => (Self::MuteTriangle, TRIANGLE_HZ),
            82 => (Self::Shaker, 3_800.0),
            85 => (Self::Woodblock, 2_100.0),
            86 => (Self::Drum, 82.0),
            87 => (Self::Drum, 65.0),
            _ => (
                Self::Bell,
                660.0 * (f32::from(key.saturating_sub(88)) / 15.0).exp2(),
            ),
        }
    }

    fn geometry(self) -> MotionGeometry {
        match self {
            Self::GranCassa
            | Self::CajonBass
            | Self::CajonSnare
            | Self::Clap
            | Self::Drum
            | Self::MuteConga
            | Self::OpenConga => MotionGeometry::Membrane,
            Self::Tambourine
            | Self::SleighBells
            | Self::Bell
            | Self::MuteTriangle
            | Self::OpenTriangle => MotionGeometry::Plate,
            Self::SideClick
            | Self::Shaker
            | Self::Maracas
            | Self::Cabasa
            | Self::Claves
            | Self::Woodblock
            | Self::WindChimes => MotionGeometry::Bar,
        }
    }

    /// Where the pad stands in front of the listener, from -1 on the left to 1 on the right:
    /// the cajon under the player, the shakers in the right hand, the tambourine left of
    /// centre, the skins and the small metal spread to either side.
    fn pan(self, key: u8, tone: f32) -> f32 {
        match self {
            Self::GranCassa | Self::CajonBass | Self::CajonSnare => 0.0,
            Self::SideClick => 0.08,
            Self::Clap => -0.1,
            Self::Shaker => 0.45,
            Self::Maracas => 0.55,
            Self::Cabasa => 0.35,
            Self::Tambourine => -0.25,
            Self::SleighBells => -0.45,
            Self::MuteConga | Self::OpenConga => 0.2,
            Self::Claves => 0.6,
            Self::MuteTriangle | Self::OpenTriangle => -0.38,
            Self::WindChimes => 0.0,
            Self::Woodblock => {
                if tone > 1_000.0 {
                    -0.6
                } else {
                    -0.5
                }
            }
            Self::Drum => match key {
                60 => -0.35,
                61 => -0.2,
                64 => 0.4,
                65 => -0.5,
                66 => -0.42,
                _ => (0.3 * (tone / 150.0).log2()).clamp(-0.5, 0.5),
            },
            Self::Bell => match key {
                56 => 0.12,
                67 => -0.55,
                68 => -0.48,
                _ => (0.25 * (tone / 1_600.0).log2()).clamp(-0.5, 0.5),
            },
        }
    }

    /// The pad's level against the others at one velocity.
    fn trim(self) -> f32 {
        match self {
            Self::GranCassa => 0.45,
            Self::CajonBass => 0.60,
            Self::CajonSnare => 0.30,
            Self::SideClick => 0.55,
            Self::Clap => 0.60,
            Self::Drum => 0.40,
            Self::MuteConga => 0.38,
            Self::OpenConga => 0.40,
            Self::Shaker => 0.35,
            Self::Maracas => 0.28,
            Self::Cabasa => 0.32,
            Self::Tambourine => 0.36,
            Self::SleighBells => 0.36,
            Self::Claves => 0.45,
            Self::Woodblock => 0.50,
            Self::Bell => 0.11,
            Self::MuteTriangle => 0.09,
            Self::OpenTriangle => 0.075,
            Self::WindChimes => 0.055,
        }
    }

    /// Seconds in which what `ringing` still holds falls another 30 dB once this pad is struck
    /// at `velocity`, or `None` when the strike leaves it alone.
    ///
    /// A hand laid on the triangle or the conga head chokes the open tone, and a second blow on
    /// anything that is still moving takes part of that motion away before it adds its own.
    fn absorbs(self, key: u8, velocity: f32, ringing: &Strike) -> Option<f32> {
        match (self, ringing.pad) {
            (Self::MuteTriangle, Self::OpenTriangle) => Some(0.03),
            (Self::MuteConga, Self::OpenConga) => Some(0.06),
            _ if ringing.key != key => None,
            (Self::GranCassa, _) => Some(0.3),
            (Self::CajonBass | Self::CajonSnare | Self::Drum | Self::OpenConga, _) => Some(0.05),
            (Self::MuteConga, _) => Some(0.03),
            (
                Self::Bell
                | Self::OpenTriangle
                | Self::WindChimes
                | Self::Tambourine
                | Self::SleighBells,
                _,
            ) => Some(0.16 - 0.06 * velocity),
            _ => None,
        }
    }
}

/// What continues to excite a hit after its blow.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Exciter {
    /// Nothing: the blow was all of it.
    Blow,
    /// Beans against a shell, as grains of noise.
    Shake,
    /// Jingles against each other, as impulses into their rotors.
    Jingle,
    /// A hand drawn along a row of bars, and the bars against each other afterwards.
    Cascade,
    /// Several pairs of hands, a few milliseconds apart.
    Clap,
}

/// One strike as its builders see it: the gesture and the controls it was made under.
#[derive(Clone, Copy, Debug)]
struct Blow {
    rate: f32,
    velocity: f32,
    /// Hardness of what strikes, after velocity.
    hardness: f32,
    /// 1.0 on a pad's first, third, fifth hit and -1.0 between: the hand going out and back.
    hand: f32,
    /// Where on the head a frontend touched, from the centre out.
    touch: Option<f32>,
    shaker_decay: f32,
    jingle_tone: f32,
    /// Frequency ratio of the drum tuning.
    tune: f32,
    drum_decay: f32,
    wood_tone: f32,
}

impl Blow {
    /// The contact corner for a beater that reaches `hz` at the reference hardness.
    fn corner(&self, hz: f32) -> f32 {
        hz * ((self.hardness - HARDNESS_REFERENCE) * HARDNESS_OCTAVES).exp2()
    }

    /// White noise of a fixed variance spreads thinner per hertz at a higher rate.
    fn density(&self) -> f32 {
        (self.rate / 48_000.0).sqrt()
    }
}

/// Everything one hit is made of. Building one fills arrays and allocates nothing.
#[derive(Clone, Debug)]
struct Strike {
    pad: Pad,
    key: u8,
    geometry: MotionGeometry,
    /// Attack, choke and steal ramps only; the hit's own losses decide how long it rings.
    amplitude: Adsr,
    velocity: f32,
    /// Velocity times the pad's trim.
    level: f32,
    pan: f32,
    contact: f32,

    /// Rotors in use, and how many of them make one displayed mode.
    count: usize,
    group: usize,
    re: [f32; MODES],
    im: [f32; MODES],
    /// One sample's rotation with the mode's loss folded in.
    cos: [f32; MODES],
    sin: [f32; MODES],
    /// Extra radians a sample at full glide: the mode's own angle where tension bends it.
    bend: [f32; MODES],
    gain: [f32; MODES],
    /// How much of the mode is heard to the right rather than the left.
    lean: [f32; MODES],
    /// Weight of the fast first stage of the mode's decay; negative makes it bloom instead.
    prompt: [f32; MODES],
    bends: bool,
    glide: f32,
    glide_loss: f32,
    prompt_level: f32,
    prompt_loss: f32,

    /// The air the body encloses, driven by the body.
    cavity: Biquad,
    cavity_gain: f32,

    rng: Rng,
    bands: usize,
    filters: [Biquad; BANDS],
    band_gain: [f32; BANDS],
    band_lean: [f32; BANDS],
    band_out: [f32; BANDS],
    /// A high-pass ahead of the resonances, where the noise has no business below them.
    shaper: Biquad,
    shaped: bool,

    exciter: Exciter,
    /// Samples since the blow.
    clock: u32,
    /// Kinetic energy of whatever is loose, what a sample of gesture adds to it and how many
    /// samples the gesture lasts.
    energy: f32,
    energy_loss: f32,
    pump: f32,
    gesture: u32,
    /// Level of the noise the collisions make, and what one collision adds to it.
    grain: f32,
    grain_loss: f32,
    grain_gain: f32,
    /// Chance of a collision in one sample.
    collide: f32,
    /// What a collision gives a jingle or a bar; for a clap, the level its tail starts at.
    jingle: f32,
    /// The first rotor of the pairs collisions land on, and how many pairs there are.
    first: usize,
    pairs: usize,

    /// The stick, palm or beater itself: a windowed burst of noise.
    click: Biquad,
    click_gain: f32,
    click_width: u32,

    /// Snare wires: how far they have been thrown, how fast they settle, how loud they are.
    wire: f32,
    wire_loss: f32,
    buzz: f32,
    buzz_drive: f32,

    /// Bars still to be swept, the next one, which way, and when.
    sweep_left: u32,
    sweep_bar: i32,
    sweep_step: i32,
    sweep_next: u32,
    sweep_interval: f32,

    pulse_at: [u32; PULSES],
    pulse_gain: [f32; PULSES],

    /// Samples before the slowest loss starts to count, then that loss: once it is 80 dB down
    /// the hit is over.
    hold: u32,
    tail: f32,
    tail_loss: f32,
}

impl Strike {
    fn silent(rate: f32) -> Self {
        let mut amplitude = Adsr::new();
        amplitude.set_sample_rate(rate);
        amplitude.set_adsr(0.0005, 0.0, 1.0, 0.002);
        Self {
            pad: Pad::Drum,
            key: 0,
            geometry: MotionGeometry::Membrane,
            amplitude,
            velocity: 0.0,
            level: 0.0,
            pan: 0.0,
            contact: 0.4,
            count: 0,
            group: 1,
            re: [0.0; MODES],
            im: [0.0; MODES],
            cos: [0.0; MODES],
            sin: [0.0; MODES],
            bend: [0.0; MODES],
            gain: [0.0; MODES],
            lean: [0.0; MODES],
            prompt: [0.0; MODES],
            bends: false,
            glide: 0.0,
            glide_loss: 0.0,
            prompt_level: 0.0,
            prompt_loss: 0.0,
            cavity: Biquad::default(),
            cavity_gain: 0.0,
            rng: Rng(1),
            bands: 0,
            filters: [Biquad::default(); BANDS],
            band_gain: [0.0; BANDS],
            band_lean: [0.0; BANDS],
            band_out: [0.0; BANDS],
            shaper: Biquad::default(),
            shaped: false,
            exciter: Exciter::Blow,
            clock: 0,
            energy: 0.0,
            energy_loss: 0.0,
            pump: 0.0,
            gesture: 0,
            grain: 0.0,
            grain_loss: 0.0,
            grain_gain: 0.0,
            collide: 0.0,
            jingle: 0.0,
            first: 0,
            pairs: 0,
            click: Biquad::default(),
            click_gain: 0.0,
            click_width: 0,
            wire: 0.0,
            wire_loss: 0.0,
            buzz: 0.0,
            buzz_drive: 0.0,
            sweep_left: 0,
            sweep_bar: 0,
            sweep_step: 1,
            sweep_next: 0,
            sweep_interval: 0.0,
            pulse_at: [u32::MAX; PULSES],
            pulse_gain: [0.0; PULSES],
            hold: 0,
            tail: 1.0,
            tail_loss: 0.0,
        }
    }

    /// The hit `pad` makes when struck as `blow` describes.
    fn struck(pad: Pad, key: u8, tone: f32, blow: &Blow, seed: u32) -> Self {
        let mut hit = Self::silent(blow.rate);
        hit.pad = pad;
        hit.key = key;
        hit.geometry = pad.geometry();
        hit.rng = Rng(seed | 1);
        hit.velocity = blow.velocity;
        hit.level = blow.velocity * pad.trim();
        hit.pan = pad.pan(key, tone);
        match pad {
            Pad::GranCassa => hit.gran_cassa(blow),
            Pad::CajonBass => hit.cajon_bass(blow),
            Pad::CajonSnare => hit.cajon_snare(blow, key == 40),
            Pad::SideClick => hit.side_click(blow, tone),
            Pad::Clap => hit.clap(blow),
            Pad::Drum | Pad::OpenConga => hit.skin(blow, tone, false),
            Pad::MuteConga => hit.skin(blow, tone, true),
            Pad::Shaker | Pad::Maracas | Pad::Cabasa => hit.shaken(blow),
            Pad::Tambourine => hit.jingles(blow, false),
            Pad::SleighBells => hit.jingles(blow, true),
            Pad::Claves | Pad::Woodblock => hit.bar(blow, tone),
            Pad::Bell => hit.bell(blow, tone),
            Pad::MuteTriangle => hit.rod(blow, false),
            Pad::OpenTriangle => hit.rod(blow, true),
            Pad::WindChimes => hit.chimes(blow),
        }
        hit.amplitude.trigger();
        hit
    }

    /// Adds a rotor at `hz` that falls 30 dB in `t30` seconds, struck with `strike`, and returns
    /// its slot. A mode the sample rate cannot carry keeps its slot and stays silent, so the
    /// slots of a pair or a bar are the same at every rate.
    fn mode(&mut self, rate: f32, hz: f32, t30: f32, strike: f32) -> usize {
        let slot = self.count.min(MODES - 1);
        self.count = (self.count + 1).min(MODES);
        let audible = hz.is_finite() && hz > 0.0 && hz < rate * 0.45;
        if audible {
            let angle = TAU * hz / rate;
            let loss = t30_loss(t30, rate);
            self.cos[slot] = angle.cos() * loss;
            self.sin[slot] = angle.sin() * loss;
            self.re[slot] = strike;
            self.gain[slot] = 1.0;
        } else {
            self.cos[slot] = 0.0;
            self.sin[slot] = 0.0;
            self.re[slot] = 0.0;
            self.gain[slot] = 0.0;
        }
        self.im[slot] = 0.0;
        self.bend[slot] = 0.0;
        self.lean[slot] = 0.0;
        self.prompt[slot] = 0.0;
        slot
    }

    /// A mode whose pitch the tension of the blow raises: a skin or a flexing panel.
    fn tense_mode(&mut self, rate: f32, hz: f32, t30: f32, strike: f32) -> usize {
        let slot = self.mode(rate, hz, t30, strike);
        if self.gain[slot] > 0.0 {
            self.bend[slot] = TAU * hz / rate;
            self.bends = true;
        }
        slot
    }

    /// A beating pair either side of `hz`, `split` hertz apart, and the slot of its first half.
    /// `depth` is the second half against the first: how far the beat swings.
    fn pair(
        &mut self,
        rate: f32,
        (hz, split): (f32, f32),
        t30: f32,
        strike: f32,
        depth: f32,
    ) -> usize {
        let slot = self.mode(rate, hz - split * 0.5, t30, strike);
        self.mode(rate, hz + split * 0.5, t30 * 0.92, strike * depth);
        slot
    }

    /// Keeps the hit's noise above `hz`: a shell or a wire has no low end of its own, and a
    /// resonance alone lets too much of it through.
    fn thin_below(&mut self, blow: &Blow, hz: f32) {
        if hz > 0.0 && hz < blow.rate * 0.45 {
            self.shaper = Biquad::new(BiquadCoefficients::highpass(
                f64::from(blow.rate),
                hz,
                std::f32::consts::FRAC_1_SQRT_2,
            ));
            self.shaped = true;
        }
    }

    /// Starts the pitch `amount` above where it settles, falling back in about `seconds`.
    fn bend_from(&mut self, rate: f32, amount: f32, seconds: f32) {
        self.glide = amount;
        self.glide_loss = time_constant(seconds, rate);
    }

    /// Lets the first stage of the decay, or the bloom, pass in `t30` seconds.
    fn prompt_over(&mut self, rate: f32, t30: f32) {
        self.prompt_level = 1.0;
        self.prompt_loss = t30_loss(t30, rate);
    }

    fn air(&mut self, rate: f32, hz: f32, q: f32, gain: f32) {
        if hz > 0.0 && hz < rate * 0.45 {
            self.cavity = Biquad::new(BiquadCoefficients::bandpass(f64::from(rate), hz, q));
            self.cavity_gain = gain;
        }
    }

    /// Adds a resonance the hit's noise is heard through.
    fn band(&mut self, blow: &Blow, hz: f32, q: f32, gain: f32, lean: f32) {
        let Some(slot) = (self.bands < BANDS).then_some(self.bands) else {
            return;
        };
        self.bands += 1;
        if hz > 0.0 && hz < blow.rate * 0.45 {
            self.filters[slot] =
                Biquad::new(BiquadCoefficients::bandpass(f64::from(blow.rate), hz, q));
            self.band_gain[slot] = gain * blow.density();
            self.band_lean[slot] = lean;
        }
    }

    /// The beater's own noise: `seconds` of it around `hz`.
    fn beater(&mut self, blow: &Blow, hz: f32, q: f32, seconds: f32, gain: f32) {
        if hz > 0.0 && hz < blow.rate * 0.45 {
            self.click = Biquad::new(BiquadCoefficients::bandpass(f64::from(blow.rate), hz, q));
            self.click_gain = gain * blow.density();
            self.click_width = (seconds * blow.rate).max(1.0) as u32;
        }
    }

    /// The hit ends once a loss of 30 dB in `t30` seconds, counted from `hold` seconds in, has
    /// reached 80 dB.
    fn ring(&mut self, rate: f32, t30: f32, hold: f32) {
        self.tail = 1.0;
        self.tail_loss = t30_loss(t30, rate);
        self.hold = (hold.max(0.0) * rate) as u32;
    }

    /// A shake of `seconds` whose energy leaks away with a time constant of `system` seconds,
    /// and whose loose parts collide `per_second` times a second.
    fn shake(&mut self, rate: f32, seconds: f32, system: f32, per_second: f32) {
        let gesture = (seconds * rate).max(1.0);
        let leak = (system * rate).max(1.0);
        self.gesture = gesture as u32;
        self.energy_loss = time_constant(system, rate);
        // A raised cosine of this height pumps the energy to about one, whichever of the
        // gesture and the leak is the longer.
        self.pump = (gesture + 2.0 * leak) / (leak * gesture);
        self.collide = (per_second / rate).min(1.0);
    }

    /// A 36-inch concert bass drum under a soft felt mallet.
    fn gran_cassa(&mut self, blow: &Blow) {
        const HZ: [f32; 4] = [42.0, 67.0, 98.0, 134.0];
        const GAIN: [f32; 4] = [1.0, 0.62, 0.36, 0.2];
        const T30: [f32; 4] = [1.5, 1.15, 0.8, 0.55];
        // The air between the heads takes a tenth of a second or two to join in.
        const BLOOM: [f32; 4] = [-0.75, -0.4, -0.1, 0.0];
        const LEAN: [f32; 4] = [0.0, 0.08, -0.08, 0.05];
        let rate = blow.rate;
        let corner = blow.corner(150.0);
        for index in 0..HZ.len() {
            let hz = HZ[index] * blow.tune;
            let slot = self.tense_mode(
                rate,
                hz,
                T30[index] * blow.drum_decay,
                GAIN[index] * contact(hz, corner),
            );
            self.prompt[slot] = BLOOM[index];
            self.lean[slot] = LEAN[index];
        }
        self.bend_from(rate, 0.035 * blow.velocity * blow.velocity, 0.06);
        self.prompt_over(rate, 0.35);
        self.air(rate, 55.0 * blow.tune, 1.2, 0.3);
        self.beater(blow, 110.0, 0.7, 0.009, 0.2 * (0.5 + blow.hardness));
        self.contact = blow.touch.unwrap_or(0.3);
        self.ring(rate, 1.5 * blow.drum_decay, 0.0);
    }

    /// A palm on the middle of a birch tapa: the box's rear port and the panel's own modes.
    fn cajon_bass(&mut self, blow: &Blow) {
        const PANEL_HZ: [f32; 3] = [185.0, 310.0, 520.0];
        const PANEL_GAIN: [f32; 3] = [0.55, 0.30, 0.16];
        const PANEL_T30: [f32; 3] = [0.13, 0.085, 0.055];
        const PANEL_LEAN: [f32; 3] = [0.06, -0.06, 0.04];
        let rate = blow.rate;
        let corner = blow.corner(420.0);
        // Towards the edge the palm moves less air and bends the panel more.
        let place = blow.touch.unwrap_or(0.25);
        let port = 95.0 * blow.tune;
        // The air in the box has no tension to bend: only the panel starts sharp.
        let slot = self.mode(
            rate,
            port,
            0.2 * blow.drum_decay,
            contact(port, corner) * (1.125 - 0.5 * place),
        );
        self.prompt[slot] = -0.25;
        for index in 0..PANEL_HZ.len() {
            let hz = PANEL_HZ[index] * blow.tune;
            let slot = self.tense_mode(
                rate,
                hz,
                PANEL_T30[index] * blow.drum_decay,
                PANEL_GAIN[index] * contact(hz, corner) * (0.6 + 1.6 * place),
            );
            self.lean[slot] = PANEL_LEAN[index];
        }
        self.bend_from(rate, 0.1 * blow.velocity * blow.velocity, 0.025);
        self.prompt_over(rate, 0.03);
        self.air(rate, port, 2.5, 0.22);
        self.beater(blow, 700.0, 0.8, 0.005, 0.2 * (0.4 + 1.2 * blow.hardness));
        self.contact = place;
        self.ring(rate, 0.2 * blow.drum_decay, 0.0);
    }

    /// Fingers on the upper corner: the high panel modes, and the wires behind the tapa thrown
    /// off it and falling back.
    fn cajon_snare(&mut self, blow: &Blow, edge: bool) {
        const PANEL_HZ: [f32; 5] = [310.0, 520.0, 790.0, 1_150.0, 1_600.0];
        // Signed: at the corner, each mode moves the panel the other way from the one below it,
        // so the first instant of a slap is not all five of them stacked.
        const PANEL_GAIN: [f32; 5] = [0.8, -1.0, 0.7, -0.45, 0.3];
        const PANEL_T30: [f32; 5] = [0.075, 0.07, 0.055, 0.045, 0.035];
        const PANEL_LEAN: [f32; 5] = [0.05, -0.08, 0.1, -0.1, 0.08];
        let rate = blow.rate;
        // The very edge is stiffer, drier and further from the port.
        let (stiff, dry, wires) = if edge {
            (1.18, 0.8, 1.25)
        } else {
            (1.0, 1.0, 1.0)
        };
        let corner = blow.corner(2_400.0);
        for index in 0..PANEL_HZ.len() {
            let hz = PANEL_HZ[index] * stiff * blow.tune;
            let slot = self.tense_mode(
                rate,
                hz,
                PANEL_T30[index] * dry * blow.drum_decay,
                PANEL_GAIN[index] * contact(hz, corner),
            );
            self.lean[slot] = PANEL_LEAN[index];
        }
        let port = 95.0 * blow.tune;
        self.mode(
            rate,
            port,
            0.12 * blow.drum_decay,
            if edge { 0.08 } else { 0.22 },
        );
        self.bend_from(rate, 0.03 * blow.velocity * blow.velocity, 0.015);
        self.beater(
            blow,
            if edge { 4_200.0 } else { 3_200.0 },
            1.0,
            0.0015,
            0.8 * (0.4 + 1.2 * blow.hardness),
        );
        self.band(blow, 2_100.0, 1.1, 1.3 * wires, -0.2);
        self.band(blow, 4_600.0, 1.2, 2.0 * wires, 0.25);
        self.band(blow, 8_200.0, 1.4, 1.5 * wires, -0.15);
        self.thin_below(blow, 1_500.0);
        let settle = 0.14 * dry;
        self.wire_loss = t30_loss(settle, rate);
        self.buzz = 1.0;
        // The modes are computed at unit strength, so the blow's own strength is put back
        // here: a soft tap moves the panel too little to lift the wires off it.
        self.buzz_drive = 0.5 * blow.velocity;
        self.contact = blow.touch.unwrap_or(0.85);
        self.ring(rate, settle.max(0.12 * blow.drum_decay), 0.0);
    }

    /// A stick laid across the edge: the stick's own bar modes and the knock of what it lies on.
    fn side_click(&mut self, blow: &Blow, tone: f32) {
        let rate = blow.rate;
        let bright = blow.wood_tone - 0.5;
        let stick = tone * (0.2 * bright).exp2();
        let corner = blow.corner(5_000.0);
        self.mode(rate, stick, 0.028, contact(stick, corner));
        let upper = stick * BAR_RATIOS[1];
        self.mode(
            rate,
            upper,
            0.014,
            0.4 * BAR_RATIOS[1].powf(1.6 * bright) * contact(upper, corner),
        );
        self.mode(rate, 430.0, 0.04, 0.5);
        self.beater(blow, 4_000.0, 0.9, 0.0008, 0.4);
        self.contact = 0.9;
        self.ring(rate, 0.04, 0.0);
    }

    /// Four pairs of hands a few milliseconds apart, and the room they clap in.
    fn clap(&mut self, blow: &Blow) {
        const AT_MS: [f32; PULSES] = [0.0, 10.0, 21.0, 31.0];
        const SPREAD_MS: [f32; PULSES] = [0.0, 3.0, 4.0, 5.0];
        const GAIN: [f32; PULSES] = [0.75, 0.9, 0.85, 1.0];
        let rate = blow.rate;
        self.exciter = Exciter::Clap;
        // The cupped hands' own resonance, heard to either side of the group.
        self.band(blow, 1_000.0, 1.8, 2.6, -0.3);
        self.band(blow, 1_900.0, 1.6, 2.0, 0.3);
        self.band(blow, 3_100.0, 1.4, 0.7, -0.15);
        let mut last = 0;
        for index in 0..PULSES {
            let ms = AT_MS[index] + SPREAD_MS[index] * self.rng.uniform();
            self.pulse_at[index] = (ms * 0.001 * rate) as u32;
            self.pulse_gain[index] = GAIN[index] * (0.85 + 0.3 * self.rng.uniform());
            last = last.max(self.pulse_at[index]);
        }
        self.grain_loss = time_constant(0.003, rate);
        self.energy_loss = t30_loss(0.09, rate);
        self.jingle = 0.4;
        self.contact = 0.5;
        self.ring(rate, 0.09, last as f32 / rate);
    }

    /// A hand on a skin: bongos, congas and every tuned drum the other keys play.
    fn skin(&mut self, blow: &Blow, tone: f32, muted: bool) {
        const OPEN_GAIN: [f32; 5] = [1.0, 0.5, 0.3, 0.2, 0.14];
        const OPEN_DECAY: [f32; 5] = [1.0, 0.5, 0.38, 0.32, 0.26];
        // A hand left on the head stops the fundamental and leaves the slap partials.
        const MUTE_GAIN: [f32; 5] = [0.55, 1.0, 0.8, 0.4, 0.3];
        const MUTE_T30: [f32; 5] = [0.035, 0.075, 0.062, 0.045, 0.035];
        const LEAN: [f32; 5] = [0.0, 0.1, -0.1, 0.08, -0.08];
        // The barrel's air column loads the head; a bongo's shallow shell loads it less.
        const AIR_LOAD: f32 = 0.12;
        let rate = blow.rate;
        let tone = tone * blow.tune;
        // A larger, slacker head rings longer.
        let ring = (0.3 * (262.0 / tone).powf(0.6)).clamp(0.08, 0.9) * blow.drum_decay;
        let corner = blow.corner(tone * if muted { 6.0 } else { 3.2 });
        // From the centre out the fundamental weakens and the edge modes take over.
        let place = blow.touch.unwrap_or(0.4);
        let mut longest = 0.0_f32;
        for index in 0..MEMBRANE_RATIOS.len() {
            let hz = tone * air_loaded(MEMBRANE_RATIOS[index], AIR_LOAD);
            let (gain, t30) = if muted {
                (MUTE_GAIN[index], MUTE_T30[index] * blow.drum_decay)
            } else {
                (OPEN_GAIN[index], ring * OPEN_DECAY[index])
            };
            let placed = match index {
                0 => 1.3 - 0.75 * place,
                1 => 0.5 + 1.25 * place,
                _ => 0.4 + 1.5 * place,
            };
            let slot = self.tense_mode(rate, hz, t30, gain * placed * contact(hz, corner));
            self.lean[slot] = LEAN[index];
            longest = longest.max(t30);
        }
        let (glide, slap) = if muted { (0.03, 0.9) } else { (0.05, 0.3) };
        self.bend_from(rate, glide * blow.velocity * blow.velocity, 0.03);
        self.air(rate, tone * 0.8, 0.9, 0.18);
        self.beater(
            blow,
            (tone * 7.0).clamp(900.0, 3_200.0),
            1.2,
            0.0025,
            slap * (0.4 + 1.2 * blow.hardness),
        );
        self.contact = place;
        self.ring(rate, longest, 0.0);
    }

    /// Beans in a shell: a metal shaker, a pair of gourd maracas or a cabasa's bead chains.
    fn shaken(&mut self, blow: &Blow) {
        /// Shell resonances as hertz, sharpness and gain; the gesture, the leak and one
        /// grain's ring in seconds; collisions a second.
        struct Shell {
            bands: [(f32, f32, f32); BANDS],
            gesture: f32,
            system: f32,
            grain: f32,
            collisions: f32,
        }
        let shell = match self.pad {
            // Gourd: round, low and loose.
            Pad::Maracas => Shell {
                bands: [
                    (2_400.0, 2.5, 1.0),
                    (5_200.0, 2.2, 0.8),
                    (3_600.0, 1.2, 0.3),
                ],
                gesture: 0.062,
                system: 0.034,
                grain: 0.0018,
                collisions: 1_800.0,
            },
            // Steel beads dragged round a ridged cylinder: dense, raspy, and as long as the
            // hand keeps turning.
            Pad::Cabasa => Shell {
                bands: [
                    (3_200.0, 1.8, 1.0),
                    (7_000.0, 2.0, 0.9),
                    (10_500.0, 1.5, 0.3),
                ],
                gesture: match self.key {
                    44 | 73 => 0.07,
                    58 | 74 => 0.22,
                    _ => 0.13,
                },
                system: 0.014,
                grain: 0.0006,
                collisions: 6_000.0,
            },
            // A metal tube and a quick flick of the wrist.
            _ => Shell {
                bands: [
                    (3_800.0, 2.2, 1.0),
                    (8_500.0, 2.6, 0.9),
                    (5_900.0, 1.5, 0.3),
                ],
                gesture: if self.key == 42 { 0.024 } else { 0.038 },
                system: 0.022,
                grain: 0.0014,
                collisions: 3_600.0,
            },
        };
        let rate = blow.rate;
        self.exciter = Exciter::Shake;
        // A harder shake is a faster one, and the stroke away from the body is the quicker.
        let seconds = shell.gesture
            * (1.25 - 0.45 * blow.velocity)
            * (1.0 - 0.08 * blow.hand)
            * (0.75 + 0.25 * blow.shaker_decay);
        let system = shell.system * blow.shaker_decay;
        self.shake(rate, seconds, system, shell.collisions);
        self.grain_loss = time_constant(shell.grain, rate);
        self.grain_gain = 1.0 / (shell.collisions * shell.grain);
        self.thin_below(blow, shell.bands[0].0 * 0.55);
        for (index, (hz, q, gain)) in shell.bands.into_iter().enumerate() {
            // The outward stroke throws the beans at the far, brighter end of the shell.
            let stroke = if index == 1 {
                1.0 + 0.12 * blow.hand
            } else {
                1.0
            };
            let lean = [-0.12, 0.14, 0.0][index];
            self.band(blow, hz, q, gain * stroke, lean);
        }
        self.level *= 1.0 + 0.05 * blow.hand;
        self.contact = 0.5 + 0.3 * blow.hand;
        self.ring(rate, 3.45 * system + 0.01, seconds);
    }

    /// Pairs of metal discs in a frame, struck, or a strap of crotal bells, shaken.
    fn jingles(&mut self, blow: &Blow, sleigh: bool) {
        let rate = blow.rate;
        self.exciter = Exciter::Jingle;
        let tone = ((blow.jingle_tone - 0.55) * 0.9).exp2();
        let tilt = (blow.jingle_tone - 0.55) * 1.6;
        if !sleigh {
            // The hand on the frame.
            let corner = blow.corner(600.0);
            self.mode(rate, 190.0, 0.05, 0.55 * contact(190.0, corner));
            self.mode(rate, 410.0, 0.03, 0.28 * contact(410.0, corner));
            self.beater(blow, 900.0, 0.8, 0.002, 0.3 * (0.4 + 1.2 * blow.hardness));
        }
        self.group = 2;
        self.first = self.count;
        self.pairs = if sleigh { 12 } else { 10 };
        let ring = if sleigh { 0.3 } else { 0.11 };
        for pair in 0..self.pairs {
            let along = pair as f32 / (self.pairs - 1) as f32;
            // No two discs are stamped alike.
            let hz = 4_800.0
                * (12_500.0_f32 / 4_800.0).powf(along)
                * tone
                * (1.0 + 0.035 * (golden(pair + 3) - 0.5));
            // The two halves of a disc beat between 1.5 and 6 Hz.
            let split = 1.5 + 4.5 * golden(pair + 1);
            let t30 = ring * (1.0 - 0.45 * along) * (0.85 + 0.3 * golden(pair + 7));
            // A struck frame throws every pair at once; a shaken strap starts from rest.
            let strike = if sleigh {
                0.0
            } else {
                0.35 + 0.65 * self.rng.uniform()
            };
            let slot = self.pair(rate, (hz, split), t30, strike, 0.7);
            let pickup = (hz / 7_800.0).powf(tilt) / (self.pairs as f32).sqrt();
            let lean = if pair % 2 == 0 { 0.35 } else { -0.35 };
            for half in slot..(slot + 2).min(MODES) {
                if self.gain[half] > 0.0 {
                    self.gain[half] = pickup;
                }
                self.lean[half] = lean;
            }
        }
        let (seconds, system, collisions) = if sleigh {
            (0.055 * (1.25 - 0.45 * blow.velocity), 0.12, 300.0)
        } else {
            (0.012, 0.07, 420.0)
        };
        let system = system * blow.shaker_decay;
        self.shake(rate, seconds * (1.0 - 0.08 * blow.hand), system, collisions);
        self.jingle = 0.55;
        // The clatter of metal on metal, apart from what rings.
        self.band(blow, 9_000.0 * tone, 0.8, 0.5, 0.0);
        self.thin_below(blow, 5_000.0 * tone);
        self.grain_loss = time_constant(0.0004, rate);
        self.grain_gain = 0.6;
        self.contact = 0.8;
        self.ring(rate, 3.45 * system + ring, seconds);
    }

    /// A dense rosewood bar over the hollow that is cut to answer it.
    fn bar(&mut self, blow: &Blow, tone: f32) {
        const GAIN: [f32; 3] = [1.0, 0.38, 0.14];
        let rate = blow.rate;
        let claves = self.pad == Pad::Claves;
        let bright = blow.wood_tone - 0.5;
        // Denser, harder wood is higher, brighter and shorter; softer wood leaves the hollow.
        let hz = tone * (0.2 * bright).exp2();
        let (decay, sharpness, hollow, corner) = if claves {
            ([0.042, 0.020, 0.011], 14.0, 0.5, 6_500.0)
        } else {
            ([0.05, 0.022, 0.011], 9.0, 0.9, 3_500.0)
        };
        let corner = blow.corner(corner);
        for index in 0..BAR_RATIOS.len() {
            let ratio = BAR_RATIOS[index];
            let slot = self.mode(
                rate,
                hz * ratio,
                decay[index] * (1.0 - 0.5 * bright),
                GAIN[index] * ratio.powf(1.6 * bright) * contact(hz * ratio, corner),
            );
            self.lean[slot] = [0.0, 0.12, -0.12][index];
        }
        if claves {
            // The cupped hand under the resting rosewood cylinder forms a warm 1.2-1.4 kHz air
            // chamber, while the striker cylinder adds a crisp upper wood mode near 1.6x.
            let palm = self.mode(
                rate,
                hz * 0.53,
                0.024 * (1.0 - 0.4 * bright),
                0.42 * (1.0 - 0.45 * bright),
            );
            self.lean[palm] = -0.06;
            let striker = self.mode(
                rate,
                hz * 1.62,
                0.018 * (1.0 - 0.4 * bright),
                0.38 * (0.8 + 0.6 * bright) * contact(hz * 1.62, corner),
            );
            self.lean[striker] = 0.08;
        }
        // The slit cavity sits a little under the bar, as two coupled resonators settle.
        self.air(
            rate,
            hz * if claves { 0.985 } else { 0.97 },
            sharpness,
            hollow * (1.0 - 0.8 * bright),
        );
        self.beater(
            blow,
            if claves { 3_900.0 } else { 3_000.0 },
            0.8,
            if claves { 0.0011 } else { 0.0006 },
            (if claves { 0.48 } else { 0.25 }) * (0.4 + 1.2 * blow.hardness),
        );
        self.contact = 0.5;
        self.ring(rate, decay[0] * (1.0 - 0.5 * bright), 0.0);
    }

    /// Welded steel under a stick: a held cowbell, a pair of agogos or a bell tuned by key.
    fn bell(&mut self, blow: &Blow, tone: f32) {
        const GAIN: [f32; 5] = [0.6, 1.0, 0.7, 0.5, 0.35];
        const T30: [f32; 5] = [0.30, 0.34, 0.24, 0.17, 0.12];
        let rate = blow.rate;
        // A cowbell is held in the hand; the others hang free, and small ones die sooner.
        let ring = match self.key {
            56 => 1.0,
            67 | 68 => 2.0,
            _ => 1.6 * (700.0 / tone).powf(0.3),
        };
        let corner = blow.corner(4_000.0);
        self.group = 2;
        let mut longest = 0.0_f32;
        for index in 0..BELL_RATIOS.len() {
            let hz = tone * BELL_RATIOS[index];
            // The weld leaves the two faces a few parts in a thousand apart: a slow, shallow
            // beat under the ring.
            let split = hz * (0.0025 + 0.002 * golden(index + 1));
            let t30 = T30[index] * ring;
            let strike = GAIN[index] * contact(hz, corner);
            let slot = self.pair(rate, (hz, split), t30, strike, 0.3);
            for half in slot..(slot + 2).min(MODES) {
                // The clang of the first hundredths of a second, strongest in the upper modes.
                self.prompt[half] = 1.6 + 0.5 * index as f32;
                self.lean[half] = if half % 2 == 0 { 0.2 } else { -0.2 };
            }
            longest = longest.max(t30);
        }
        self.prompt_over(rate, 0.035);
        self.beater(
            blow,
            3_500.0,
            0.9,
            0.0007,
            0.6 * (0.4 + 1.2 * blow.hardness),
        );
        self.contact = 0.7;
        self.ring(rate, longest, 0.0);
    }

    /// A steel rod bent into a triangle, hanging free or held in the fingers.
    fn rod(&mut self, blow: &Blow, open: bool) {
        let rate = blow.rate;
        let corner = blow.corner(9_000.0);
        self.group = 2;
        let mut longest = 0.0_f32;
        for index in 0..ROD_RATIOS.len() {
            let ratio = ROD_RATIOS[index];
            let hz = TRIANGLE_HZ * ratio;
            // In and out of the triangle's plane: the shimmer.
            let split = 1.5 + 3.5 * golden(index + 2);
            let t30 = if open {
                2.2 * ratio.powf(-0.6)
            } else {
                0.075 * ratio.powf(-0.3)
            };
            let strike = ROD_GAINS[index] * contact(hz, corner);
            let slot = self.pair(rate, (hz, split), t30, strike, 0.7);
            for half in slot..(slot + 2).min(MODES) {
                self.prompt[half] = if open { 0.8 } else { 0.5 };
                self.lean[half] = if half % 2 == 0 { 0.25 } else { -0.25 };
            }
            longest = longest.max(t30);
        }
        self.prompt_over(rate, 0.05);
        self.beater(
            blow,
            6_000.0,
            0.8,
            0.0004,
            0.9 * (0.4 + 1.2 * blow.hardness),
        );
        self.contact = 0.85;
        self.ring(rate, longest, 0.0);
    }

    /// A mark tree: a finger drawn along twelve hanging aluminium bars, which go on knocking
    /// each other after it has passed.
    fn chimes(&mut self, blow: &Blow) {
        const BARS: usize = MODES / 2;
        let rate = blow.rate;
        self.exciter = Exciter::Cascade;
        self.group = 2;
        self.first = 0;
        self.pairs = BARS;
        for bar in 0..BARS {
            // Spread evenly in pitch and nudged by the golden ratio, so no two intervals match.
            // Squared, because neighbouring points of the sequence itself are only ever two
            // distances apart.
            let along = bar as f32 / (BARS - 1) as f32 + (golden(bar * bar + 1) - 0.5) * 0.03;
            let hz = 2_200.0 * (9_500.0_f32 / 2_200.0).powf(along);
            let split = 1.2 + 2.3 * golden(bar + 5);
            let slot = self.pair(rate, (hz, split), 2.4 * (2_200.0 / hz).sqrt(), 0.0, 1.0);
            for lean in self.lean.iter_mut().skip(slot).take(2) {
                // The tree hangs across the stage, long bars at one end.
                *lean = (along - 0.5) * 1.1;
            }
            if slot + 1 < MODES {
                self.gain[slot + 1] *= 0.55;
            }
        }
        // The hand comes back the other way on the next stroke, and a harder one is quicker.
        let sweep = 0.45 * (1.25 - 0.4 * blow.velocity);
        self.sweep_left = BARS as u32;
        (self.sweep_bar, self.sweep_step) = if blow.hand > 0.0 {
            (BARS as i32 - 1, -1)
        } else {
            (0, 1)
        };
        self.sweep_interval = sweep * rate / BARS as f32;
        self.energy = 1.0;
        self.energy_loss = time_constant(0.45, rate);
        self.collide = (22.0 / rate).min(1.0);
        self.jingle = 0.3;
        self.contact = 0.5;
        self.ring(rate, 2.4, sweep);
    }

    /// Takes away what the hit still holds: another 30 dB every `t30` seconds from here on.
    ///
    /// The loss is folded into each rotor's rotation, so the ring shrinks as an exponential and
    /// cannot click, and anything that was still feeding the hit stops.
    fn dampen(&mut self, t30: f32, rate: f32) {
        let factor = t30_loss(t30, rate);
        for slot in 0..self.count {
            self.cos[slot] *= factor;
            self.sin[slot] *= factor;
        }
        self.energy_loss *= factor;
        self.grain_loss *= factor;
        self.wire_loss *= factor;
        self.tail_loss *= factor;
        self.gesture = self.gesture.min(self.clock);
        self.sweep_left = 0;
        self.hold = 0;
    }

    /// One sample of what the gesture adds to the loose parts' energy and what leaks from it.
    fn pump_energy(&mut self) {
        if self.clock < self.gesture {
            let phase = (self.clock as f32 + 0.5) / self.gesture as f32;
            self.energy += self.pump * (0.5 - 0.5 * (TAU * phase).cos());
        }
        self.energy *= self.energy_loss;
    }

    /// Gives both halves of pair `pair` an impulse of `force`.
    fn knock(&mut self, pair: usize, force: f32) {
        let slot = self.first + 2 * pair;
        if slot + 1 < MODES {
            self.re[slot] += force;
            self.re[slot + 1] += force * 0.85;
        }
    }

    /// The next sample as what is heard from in front and what is heard more on the right.
    fn next(&mut self) -> (f32, f32) {
        if !self.amplitude.is_active() {
            return (0.0, 0.0);
        }
        let white = self.rng.bipolar();
        let mut drive = 0.0_f32;
        match self.exciter {
            Exciter::Blow => {}
            Exciter::Shake => {
                self.pump_energy();
                if self.rng.uniform() < self.collide {
                    self.grain += self.energy * self.grain_gain * (0.75 + 0.5 * self.rng.uniform());
                }
                self.grain *= self.grain_loss;
                drive = self.grain * white;
            }
            Exciter::Jingle => {
                self.pump_energy();
                if self.rng.uniform() < self.collide {
                    let force = self.energy * (0.4 + 0.6 * self.rng.uniform());
                    let pair = (self.rng.step() >> 8) as usize % self.pairs.max(1);
                    self.knock(pair, force * self.jingle);
                    self.grain += force * self.grain_gain;
                }
                self.grain *= self.grain_loss;
                drive = self.grain * white;
            }
            Exciter::Cascade => {
                if self.sweep_left > 0 && self.clock >= self.sweep_next {
                    let force = 0.55 + 0.45 * self.rng.uniform();
                    self.knock(self.sweep_bar.max(0) as usize, force);
                    self.sweep_bar += self.sweep_step;
                    self.sweep_left -= 1;
                    let wait = self.sweep_interval * (0.6 + 0.8 * self.rng.uniform());
                    self.sweep_next = self.clock.saturating_add(wait as u32);
                }
                self.energy *= self.energy_loss;
                if self.rng.uniform() < self.collide * self.energy {
                    // Only bars the hand has already set swinging can meet.
                    let swinging = self.pairs.saturating_sub(self.sweep_left as usize);
                    if swinging > 0 {
                        let among = (self.rng.step() >> 8) as usize % swinging;
                        let bar = if self.sweep_step < 0 {
                            self.pairs - 1 - among
                        } else {
                            among
                        };
                        let force = self.jingle * self.energy.sqrt() * self.rng.uniform();
                        self.knock(bar, force);
                    }
                }
            }
            Exciter::Clap => {
                for pulse in 0..PULSES {
                    if self.clock == self.pulse_at[pulse] {
                        self.grain += self.pulse_gain[pulse];
                        if pulse == PULSES - 1 {
                            self.energy = self.jingle;
                        }
                    }
                }
                self.grain *= self.grain_loss;
                self.energy *= self.energy_loss;
                drive = white * (self.grain + self.energy);
            }
        }

        let mut click = 0.0;
        if self.click_gain > 0.0 {
            let window = if self.clock < self.click_width {
                (PI * self.clock as f32 / self.click_width as f32)
                    .sin()
                    .powi(2)
            } else {
                0.0
            };
            // Kept running after the window so the filter rings down rather than stops.
            click = self.click.process_sample(white * self.click_gain * window);
        }

        self.prompt_level *= self.prompt_loss;
        let (mut body, mut side) = (0.0_f32, 0.0_f32);
        if self.bends {
            self.glide *= self.glide_loss;
            for slot in 0..self.count {
                // The extra turn is small enough for the first terms of its cosine and sine.
                let extra = self.bend[slot] * self.glide;
                let (turn, cross) = (1.0 - 0.5 * extra * extra, extra);
                let cos = self.cos[slot] * turn - self.sin[slot] * cross;
                let sin = self.sin[slot] * turn + self.cos[slot] * cross;
                let re = self.re[slot] * cos - self.im[slot] * sin;
                let im = self.re[slot] * sin + self.im[slot] * cos;
                self.re[slot] = re;
                self.im[slot] = im;
                let out = im * self.gain[slot] * (1.0 + self.prompt[slot] * self.prompt_level);
                body += out;
                side += out * self.lean[slot];
            }
        } else {
            for slot in 0..self.count {
                let re = self.re[slot] * self.cos[slot] - self.im[slot] * self.sin[slot];
                let im = self.re[slot] * self.sin[slot] + self.im[slot] * self.cos[slot];
                self.re[slot] = re;
                self.im[slot] = im;
                let out = im * self.gain[slot] * (1.0 + self.prompt[slot] * self.prompt_level);
                body += out;
                side += out * self.lean[slot];
            }
        }
        if self.clock & 255 == 255 {
            // A mode that died long before the hit must not idle among the denormals.
            for slot in 0..self.count {
                if self.re[slot].abs() + self.im[slot].abs() < 1e-18 {
                    self.re[slot] = 0.0;
                    self.im[slot] = 0.0;
                }
            }
        }

        let mut air = 0.0;
        if self.cavity_gain != 0.0 {
            air = self.cavity.process_sample(body) * self.cavity_gain;
        }
        if self.buzz > 0.0 {
            // The panel throws the wires off; they fall back on their own time.
            let thrown = body.abs() * self.buzz_drive;
            self.wire = if thrown > self.wire {
                thrown
            } else {
                self.wire * self.wire_loss
            };
            drive += white * (self.wire - WIRE_THRESHOLD).clamp(0.0, 1.0) * self.buzz;
        }
        if self.shaped {
            drive = self.shaper.process_sample(drive);
        }
        let mut field = 0.0;
        for band in 0..self.bands {
            let out = self.filters[band].process_sample(drive * self.band_gain[band]);
            self.band_out[band] = out;
            field += out;
            side += out * self.band_lean[band];
        }

        if self.hold > 0 {
            self.hold -= 1;
        } else {
            self.tail *= self.tail_loss;
            // Once: a ramp restarted every sample shrinks geometrically and never reaches zero.
            if self.tail < SILENCE_LEVEL && !self.amplitude.is_releasing() {
                self.amplitude.kill();
            }
        }
        self.clock = self.clock.saturating_add(1);
        let envelope = self.amplitude.process() * self.level;
        ((body + air + field + click) * envelope, side * envelope)
    }

    /// Writes the hit's live state into one voice of a motion frame.
    fn observe(&self, shapes: &[Shapes], voice: &mut MotionVoice) {
        let level = self.amplitude.level() * self.velocity;
        voice.geometry = Some(self.geometry);
        voice.pitch = f32::from(self.key);
        voice.level = level;
        voice.contact = self.contact;
        voice.excitation = (self.energy + self.grain + self.wire).min(4.0) * level;
        let index = match self.geometry {
            MotionGeometry::Membrane => 0,
            MotionGeometry::Plate => 1,
            _ => 2,
        };
        let Some(shape) = shapes.get(index) else {
            return;
        };
        let mut show = |mode: usize, swing: f32, magnitude: f32| {
            let Some(shape) = shape.get(mode) else {
                return;
            };
            for (point, weight) in voice.points.iter_mut().zip(shape) {
                *point += weight * swing;
            }
            voice.modes[mode] = voice.modes[mode].max(magnitude);
        };
        if self.count > 0 {
            for slot in 0..self.count {
                let gain = self.gain[slot] * level;
                show(
                    slot / self.group.max(1),
                    self.im[slot] * gain,
                    self.re[slot].hypot(self.im[slot]) * gain,
                );
            }
        } else {
            // A shell has no modes of its own to show: what moves is what the beans drive.
            for (band, out) in self.band_out.iter().enumerate().take(self.bands) {
                let swing = out * level;
                show(band, swing, swing.abs());
            }
        }
    }
}

/// The shapes of the first modes of one geometry, on the points a motion frame carries.
type Shapes = [[f32; MOTION_POINTS]; MOTION_MODES];

/// The Bessel function of the first kind, by its power series: enough for the first zeros.
fn bessel(order: u32, x: f64) -> f64 {
    let half = x * 0.5;
    let mut term = (1..=order).fold(1.0, |product, k| product * half / f64::from(k));
    let mut sum = term;
    for m in 1..40_u32 {
        term *= -half * half / (f64::from(m) * f64::from(m + order));
        sum += term;
    }
    sum
}

/// Mode shapes of a fixed-edge membrane, a free plate and a free bar, in that order.
fn mode_shapes() -> Vec<Shapes> {
    /// Nodal diameters and the zero of the Bessel function each membrane mode ends on.
    const MEMBRANE: [(u32, f64); MOTION_MODES] = [
        (0, 2.405),
        (1, 3.832),
        (2, 5.136),
        (0, 5.520),
        (3, 6.380),
        (1, 7.016),
        (4, 7.588),
        (2, 8.417),
    ];
    let mut shapes = vec![[[0.0_f32; MOTION_POINTS]; MOTION_MODES]; 3];
    for point in 0..MOTION_POINTS {
        let x = ((point % 8) as f64 + 0.5) / 4.0 - 1.0;
        let y = ((point / 8) as f64 + 0.5) / 4.0 - 1.0;
        let (radius, angle) = (x.hypot(y), y.atan2(x));
        let along = (point as f64 + 0.5) / MOTION_POINTS as f64;
        for mode in 0..MOTION_MODES {
            if radius <= 1.0 {
                let (order, zero) = MEMBRANE[mode];
                shapes[0][mode][point] =
                    (bessel(order, zero * radius) * (f64::from(order) * angle).cos()) as f32;
                // A free plate's modes: more nodal diameters, alternately with a nodal circle.
                let diameters = (mode / 2 + 2) as f64;
                let radial = if mode % 2 == 0 {
                    radius.powf(diameters)
                } else {
                    radius.powf(diameters - 2.0) * (1.0 - 1.6 * radius * radius)
                };
                shapes[1][mode][point] = (radial * (diameters * angle).cos()) as f32;
            }
            // A free bar swings at both ends, with one more node for each mode.
            let phase = (mode + 2) as f64 * std::f64::consts::PI * (along - 0.5);
            shapes[2][mode][point] = if mode % 2 == 0 {
                phase.cos()
            } else {
                phase.sin()
            } as f32;
        }
    }
    shapes
}

/// The first reflections: when each arrives in milliseconds, how strong it is, and how much
/// later it reaches the right ear than the left.
///
/// The two ears hear the same walls a fraction of a millisecond apart. That is a difference
/// only where a wavelength is short: a drum's fundamental comes back from the middle and stays
/// on its seat, and it is the wires, the beans and the metal that the room spreads.
const ROOM_TAPS: [(f32, f32, f32); 6] = [
    (7.1, 0.50, 0.31),
    (11.9, -0.42, -0.43),
    (17.3, 0.38, 0.37),
    (23.9, 0.30, -0.29),
    (31.7, -0.26, 0.41),
    (41.3, 0.18, -0.35),
];
const ROOM_SECONDS: f32 = 0.05;
/// Below this the room's two recursive states are flushed to zero.
const ROOM_FLOOR: f32 = 1e-20;

/// The first reflections of a small room: the kit as heard from in front, dulled by the walls,
/// smeared by one all-pass and returned to each ear at its own times.
#[derive(Clone, Debug, Default)]
struct Room {
    line: Vec<f32>,
    at: usize,
    left: [usize; ROOM_TAPS.len()],
    right: [usize; ROOM_TAPS.len()],
    diffuser: Vec<f32>,
    diffuser_at: usize,
    lowpass: f32,
    coefficient: f32,
    /// Samples of an all-sound-off still to pass: the room fades over the first half and is
    /// emptied at the end.
    mute: u32,
    mute_frames: u32,
}

impl Room {
    fn prepare(&mut self, rate: f32) {
        let length = (ROOM_SECONDS * rate) as usize + 2;
        let tap = |ms: f32| ((ms * 0.001 * rate) as usize).clamp(1, length - 1);
        self.line = vec![0.0; length];
        self.left = ROOM_TAPS.map(|(ms, _, skew)| tap(ms - skew * 0.5));
        self.right = ROOM_TAPS.map(|(ms, _, skew)| tap(ms + skew * 0.5));
        self.diffuser = vec![0.0; ((0.0031 * rate) as usize).max(1)];
        self.coefficient = 1.0 - (-TAU * 6_000.0 / rate).exp();
        self.mute_frames = (0.004 * rate).ceil() as u32;
        self.clear();
    }

    fn clear(&mut self) {
        self.line.fill(0.0);
        self.diffuser.fill(0.0);
        self.lowpass = 0.0;
        self.mute = 0;
    }

    /// Fades what the room still holds and empties it, for an all-sound-off.
    fn silence(&mut self) {
        self.mute = self.mute_frames;
    }

    /// Takes one sample of the kit and returns the reflections' middle and side.
    fn process(&mut self, input: f32) -> (f32, f32) {
        let length = self.line.len();
        if length == 0 || self.diffuser.is_empty() {
            return (0.0, 0.0);
        }
        let input = if self.mute > 0 || !input.is_finite() {
            0.0
        } else {
            input
        };
        self.lowpass += self.coefficient * (input - self.lowpass);
        if self.lowpass.abs() < ROOM_FLOOR {
            self.lowpass = 0.0;
        }
        let delayed = self.diffuser[self.diffuser_at];
        let fed = self.lowpass + 0.5 * delayed;
        self.diffuser[self.diffuser_at] = if fed.abs() < ROOM_FLOOR { 0.0 } else { fed };
        self.diffuser_at = (self.diffuser_at + 1) % self.diffuser.len();
        self.line[self.at] = delayed - 0.5 * fed;
        let (mut left, mut right) = (0.0_f32, 0.0_f32);
        for (index, (_, gain, _)) in ROOM_TAPS.into_iter().enumerate() {
            let read = |delay: usize| {
                let from = self.at + length - delay;
                self.line[if from >= length { from - length } else { from }]
            };
            left += read(self.left[index]) * gain;
            right += read(self.right[index]) * gain;
        }
        self.at = (self.at + 1) % length;
        let mut fade = 1.0;
        if self.mute > 0 {
            let half = (self.mute_frames / 2).max(1);
            fade = self.mute.saturating_sub(half) as f32 / half as f32;
            self.mute -= 1;
            if self.mute == 0 {
                self.clear();
            }
        }
        ((left + right) * 0.5 * fade, (right - left) * 0.5 * fade)
    }
}

#[derive(Clone, Debug)]
struct Voice {
    current: Strike,
    /// A stolen hit keeps its state through the envelope's de-click ramp.
    retiring: Strike,
}

/// A sample-free kit of auxiliary, hand, Latin and orchestral percussion.
///
/// General MIDI's percussion keys choose the pads: a cajon on the kick and snare keys, a concert
/// bass drum, bongos and congas, shaker, maracas and cabasa, tambourine and sleigh bells, claves
/// and woodblocks, cowbell and agogos, triangle and wind chimes. Every other key plays a tuned
/// drum or bell, so no key is silent. A muted triangle chokes an open one, a muted conga stops
/// an open one, and a second blow on anything still ringing takes part of that ring away.
///
/// Hits ring through note-off. Starting one fills a fixed set of arrays; processing, choking,
/// stealing and reset allocate nothing and take no locks.
#[derive(Clone, Debug)]
pub struct AuxPercussion {
    params: ParamBank,
    voices: Vec<Voice>,
    allocator: VoiceAllocator,
    room: Room,
    shapes: Vec<Shapes>,
    /// Hits since the last reset, which seeds each one's random choices.
    strike: u32,
    /// Hits on each pad since the last reset: the hand goes out on one and back on the next.
    hits: [u32; PAD_COUNT],
    gain: f32,
    rate: f32,
    observer: Observer,
    /// Where on the head a frontend touched, from the centre out, waiting for its strike.
    touch: Option<f32>,
}

impl Default for AuxPercussion {
    fn default() -> Self {
        Self::new()
    }
}

impl AuxPercussion {
    /// Stable plugin id stored in project files.
    pub const ID: &'static str = "auris.synth.percussion";

    /// A kit at its default balance, trimmed to the level reference.
    pub fn new() -> Self {
        let params = ParamBank::new(vec![
            ParamDescriptor::percent(P_HARDNESS, "hardness", "Hardness", 0.55),
            ParamDescriptor::new(
                P_SHAKER_DECAY,
                "shaker_decay",
                "Shaker Decay",
                0.25,
                2.0,
                1.0,
            )
            .with_unit(ParamUnit::Percent),
            ParamDescriptor::percent(P_JINGLE_TONE, "jingle_tone", "Jingle Tone", 0.55),
            ParamDescriptor::new(P_DRUM_TUNE, "drum_tune", "Drum Tune", -6.0, 6.0, 0.0)
                .with_unit(ParamUnit::Semitones),
            ParamDescriptor::new(P_DRUM_DECAY, "drum_decay", "Drum Decay", 0.25, 2.0, 1.0)
                .with_unit(ParamUnit::Percent),
            ParamDescriptor::percent(P_WOOD_TONE, "wood_tone", "Wood Tone", 0.5),
            ParamDescriptor::percent(P_ROOM, "room", "Room", 0.22),
            ParamDescriptor::percent(P_WIDTH, "width", "Stereo Width", 0.85),
            ParamDescriptor::decibels(P_LEVEL, "level", "Level", -60.0, 6.0, DEFAULT_LEVEL),
        ]);
        let gain = db_to_gain(params.at(P_LEVEL));
        Self {
            params,
            voices: Vec::new(),
            allocator: VoiceAllocator::new(),
            room: Room::default(),
            shapes: Vec::new(),
            strike: 0,
            hits: [0; PAD_COUNT],
            gain,
            rate: 48_000.0,
            observer: Observer::default(),
            touch: None,
        }
    }

    fn note_on(&mut self, key: u8, velocity: f32) {
        let velocity = finite_or(velocity, 0.0).clamp(0.0, 1.0);
        if velocity <= 0.0 || self.voices.is_empty() {
            return;
        }
        let (pad, tone) = Pad::at_key(key);
        for voice in &mut self.voices {
            let ringing = &mut voice.current;
            if !ringing.amplitude.is_active() {
                continue;
            }
            if let Some(t30) = pad.absorbs(key, velocity, ringing) {
                ringing.dampen(t30, self.rate);
            }
        }
        let touch = self
            .touch
            .take()
            .map(|at| finite_or(at, 0.5).clamp(0.0, 0.95));
        let Some(assignment) = self.allocator.note_on(key, velocity) else {
            return;
        };
        let Some(voice) = self.voices.get_mut(assignment.index) else {
            return;
        };
        self.strike = self.strike.wrapping_add(1);
        let seed = self.strike.wrapping_mul(0x9e37_79b9) ^ u32::from(key).wrapping_mul(0x85eb_ca6b);
        let count = &mut self.hits[pad as usize];
        *count = count.wrapping_add(1);
        let blow = Blow {
            rate: self.rate,
            velocity,
            // A harder blow flattens the felt, the palm or the stick tip for less time.
            hardness: (self.params.at(P_HARDNESS) + VELOCITY_HARDNESS * (velocity - 0.75))
                .clamp(0.0, 1.0),
            hand: if *count % 2 == 1 { 1.0 } else { -1.0 },
            touch,
            shaker_decay: self.params.at(P_SHAKER_DECAY),
            jingle_tone: self.params.at(P_JINGLE_TONE),
            tune: (self.params.at(P_DRUM_TUNE) / 12.0).exp2(),
            drum_decay: self.params.at(P_DRUM_DECAY),
            wood_tone: self.params.at(P_WOOD_TONE),
        };
        std::mem::swap(&mut voice.current, &mut voice.retiring);
        voice.retiring.amplitude.kill();
        voice.current = Strike::struck(pad, key, tone, &blow, seed);
    }

    fn publish_motion(&mut self) {
        let mut frame = MotionFrame {
            geometry: MotionGeometry::Membrane,
            expression: 1.0,
            ..Default::default()
        };
        let sounding = |index: usize| {
            self.voices
                .get(index)
                .is_some_and(|voice| voice.current.amplitude.is_active())
        };
        frame.active = (0..self.voices.len())
            .filter(|index| sounding(*index))
            .count();
        let selected = recent_voices(&self.allocator, sounding);
        for (observed, index) in frame.voices.iter_mut().zip(selected) {
            let Some(voice) = index.and_then(|index| self.voices.get(index)) else {
                break;
            };
            voice.current.observe(&self.shapes, observed);
        }
        self.observer.publish(&frame);
    }
}

/// The level at which the kit's reference beat reads the pack's reference loudness.
const DEFAULT_LEVEL: f32 = -5.2;

impl Parameterized for AuxPercussion {
    fn parameters(&self) -> &[ParamDescriptor] {
        self.params.descriptors()
    }

    fn param(&self, id: ParamId) -> f32 {
        self.params.get(id)
    }

    fn set_param(&mut self, id: ParamId, value: f32) {
        if self.params.set(id, value) {
            self.gain = db_to_gain(self.params.at(P_LEVEL));
        }
    }
}

impl SegmentRenderer for AuxPercussion {
    fn handle_event(&mut self, event: &NoteEvent) {
        match *event {
            NoteEvent::NoteOn { key, velocity, .. } => self.note_on(key, velocity),
            NoteEvent::NoteOff { key, .. } => {
                self.allocator.note_off(key);
            }
            NoteEvent::AllNotesOff { .. } => {
                self.allocator.release_all();
            }
            NoteEvent::AllSoundOff { .. } => {
                self.allocator.release_all();
                self.room.silence();
                for voice in &mut self.voices {
                    voice.current.amplitude.kill();
                    voice.retiring.amplitude.kill();
                }
            }
            NoteEvent::Controller {
                number: TOUCH_CONTROLLER,
                value,
                ..
            } => self.touch = Some(value),
            NoteEvent::PitchBend { .. } | NoteEvent::Controller { .. } => {}
        }
    }

    fn render_segment(&mut self, out: &mut AudioBuffer, start: usize, end: usize) {
        let channels = out.channel_count();
        if channels == 0 || end > out.frame_count() {
            return;
        }
        let room = self.params.at(P_ROOM);
        let width = self.params.at(P_WIDTH);
        let mut from = start;
        while from < end {
            let frames = (end - from).min(CHUNK);
            // The kit from in front, and what of it is heard more on the right: each hit's
            // seat and each mode's lean.
            let mut mid = [0.0_f32; CHUNK];
            let mut side = [0.0_f32; CHUNK];
            for (index, voice) in self.voices.iter_mut().enumerate() {
                if !voice.current.amplitude.is_active() && !voice.retiring.amplitude.is_active() {
                    continue;
                }
                for frame in 0..frames {
                    let (front, right) = voice.current.next();
                    let (old_front, old_right) = voice.retiring.next();
                    mid[frame] += front + old_front;
                    side[frame] += right
                        + front * voice.current.pan
                        + old_right
                        + old_front * voice.retiring.pan;
                }
                self.allocator.set_level(
                    index,
                    voice.current.amplitude.level() * voice.current.velocity,
                );
                if voice.current.amplitude.is_finished() && voice.retiring.amplitude.is_finished() {
                    self.allocator.retire(index);
                }
            }
            let out_channels = out.channels_mut();
            for frame in 0..frames {
                let (wet_mid, wet_side) = self.room.process(mid[frame]);
                // Width scales everything that differs between the ears, so none of it is left
                // at zero and the downmix is the same kit at any width.
                let front = (mid[frame] + room * wet_mid) * self.gain;
                let right = (side[frame] + room * wet_side) * width * self.gain;
                let at = from + frame;
                if channels == 1 {
                    out_channels[0][at] = front;
                } else {
                    out_channels[0][at] = front - right;
                    out_channels[1][at] = front + right;
                    for extra in &mut out_channels[2..] {
                        extra[at] = front;
                    }
                }
            }
            from += frames;
        }
    }
}

impl Instrument for AuxPercussion {
    fn descriptor(&self) -> PluginDescriptor {
        PluginDescriptor::instrument(
            Self::ID,
            "Physical Percussion",
            "Cajon, hand drums, shakers, jingles, wood, bells and triangle from their mechanics",
            PluginCategory::Drum,
        )
    }

    fn prepare(&mut self, ctx: &PrepareContext) {
        let rate = crate::sample_rate_f32(ctx.sample_rate).clamp(8_000.0, 192_000.0);
        self.rate = rate;
        self.voices = (0..VOICE_COUNT)
            .map(|_| Voice {
                current: Strike::silent(rate),
                retiring: Strike::silent(rate),
            })
            .collect();
        self.allocator.prepare(VOICE_COUNT);
        self.room.prepare(rate);
        self.shapes = mode_shapes();
        self.strike = 0;
        self.hits = [0; PAD_COUNT];
        self.touch = None;
        self.observer.reset(MotionGeometry::Membrane);
    }

    fn reset(&mut self) {
        for voice in &mut self.voices {
            voice.current.amplitude.silence();
            voice.retiring.amplitude.silence();
        }
        self.allocator.clear();
        self.room.clear();
        self.strike = 0;
        self.hits = [0; PAD_COUNT];
        self.touch = None;
        self.observer.reset(MotionGeometry::Membrane);
    }

    fn process(&mut self, events: &[NoteEvent], out: &mut AudioBuffer, ctx: &ProcessContext) {
        let frames = ctx.block_frames.min(out.frame_count());
        render_segments(self, events, out, frames);
        if self.observer.due(frames, self.rate) {
            self.publish_motion();
        }
    }

    fn active_voices(&self) -> usize {
        self.allocator.active_count()
    }

    fn motion_monitor(&self) -> Option<std::sync::Arc<auris_core::motion::MotionMonitor>> {
        Some(self.observer.monitor())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::{Rig, band_amplitude, max_step, peak, rms};

    const RATE: f64 = 48_000.0;
    /// The level the absolute amplitudes below were measured at, whatever the default becomes.
    const MEASURED_LEVEL: f32 = -6.0;
    /// Every key General MIDI's percussion map names.
    const GM_KEYS: std::ops::RangeInclusive<u8> = 35..=87;
    const CONTROLS: [&str; 9] = [
        "hardness",
        "shaker_decay",
        "jingle_tone",
        "drum_tune",
        "drum_decay",
        "wood_tone",
        "room",
        "width",
        "level",
    ];

    fn hit(frame: u32, key: u8) -> NoteEvent {
        NoteEvent::note_on(frame, key, 1.0)
    }

    fn rig(block: usize) -> Rig {
        let mut rig = Rig::new(Box::new(AuxPercussion::new()), RATE, block, 2);
        rig.set_param("level", MEASURED_LEVEL);
        rig
    }

    fn rig_with(pairs: &[(&str, f32)]) -> Rig {
        let mut rig = rig(256);
        for &(key, value) in pairs {
            rig.set_param(key, value);
        }
        rig
    }

    fn sound(key: u8) -> Vec<f32> {
        rig(512).render(48_000, &[hit(0, key)])
    }

    fn ms(milliseconds: f64) -> usize {
        (RATE * milliseconds / 1_000.0) as usize
    }

    fn band(audio: &[f32], hz: f64) -> f64 {
        band_amplitude(audio, RATE, hz)
    }

    /// The strongest whole hertz in `range`.
    fn strongest(audio: &[f32], range: std::ops::Range<u32>) -> u32 {
        range
            .max_by(|a, b| band(audio, f64::from(*a)).total_cmp(&band(audio, f64::from(*b))))
            .unwrap()
    }

    fn centroid(audio: &[f32]) -> f64 {
        use auris_dsp::drum_analysis::analyze_drum_audio;
        let audio = AudioBuffer::from_planar(vec![audio.to_vec()], RATE).unwrap();
        analyze_drum_audio(&audio).unwrap().spectrum.centroid_hz
    }

    /// Where a sound sits, from -1 hard left to 1 hard right: how much of its mid is in its side.
    fn placement(left: &[f32], right: &[f32]) -> f64 {
        let (mut along, mut power) = (0.0_f64, 0.0_f64);
        for (l, r) in left.iter().zip(right) {
            let (mid, side) = (f64::from(l + r), f64::from(r - l));
            along += mid * side;
            power += mid * mid;
        }
        along / power.max(1.0e-30)
    }

    fn blow(velocity: f32) -> Blow {
        Blow {
            rate: RATE as f32,
            velocity,
            hardness: HARDNESS_REFERENCE,
            hand: 1.0,
            touch: None,
            shaker_decay: 1.0,
            jingle_tone: 0.55,
            tune: 1.0,
            drum_decay: 1.0,
            wood_tone: 0.5,
        }
    }

    fn struck(key: u8) -> Strike {
        let (pad, tone) = Pad::at_key(key);
        Strike::struck(pad, key, tone, &blow(1.0), 0x1234_5678)
    }

    /// The frequency a rotor turns at.
    fn rotor_hz(strike: &Strike, slot: usize) -> f32 {
        strike.sin[slot].atan2(strike.cos[slot]) * RATE as f32 / TAU
    }

    #[test]
    fn the_kit_describes_itself_and_its_controls() {
        let kit = AuxPercussion::new();
        let descriptor = kit.descriptor();
        assert_eq!(descriptor.id, "auris.synth.percussion");
        assert_eq!(descriptor.name, "Physical Percussion");
        assert_eq!(descriptor.category, PluginCategory::Drum);
        let expected: [(&str, &str, f32, f32, f32); 9] = [
            ("hardness", "Hardness", 0.0, 1.0, 0.55),
            ("shaker_decay", "Shaker Decay", 0.25, 2.0, 1.0),
            ("jingle_tone", "Jingle Tone", 0.0, 1.0, 0.55),
            ("drum_tune", "Drum Tune", -6.0, 6.0, 0.0),
            ("drum_decay", "Drum Decay", 0.25, 2.0, 1.0),
            ("wood_tone", "Wood Tone", 0.0, 1.0, 0.5),
            ("room", "Room", 0.0, 1.0, 0.22),
            ("width", "Stereo Width", 0.0, 1.0, 0.85),
            ("level", "Level", -60.0, 6.0, DEFAULT_LEVEL),
        ];
        assert_eq!(kit.parameters().len(), expected.len());
        for (index, (descriptor, (key, name, min, max, default))) in
            kit.parameters().iter().zip(expected).enumerate()
        {
            assert_eq!(descriptor.id.index(), index, "id of `{key}`");
            assert_eq!(descriptor.key, key);
            assert_eq!(descriptor.name, name);
            assert_eq!((descriptor.min, descriptor.max), (min, max), "{key}");
            assert_eq!(descriptor.default, default, "{key}");
            assert_eq!(kit.param(descriptor.id), default, "{key}");
        }
        assert_eq!(CONTROLS.map(|key| key.to_string()).to_vec(), {
            let keys: Vec<String> = kit.parameters().iter().map(|p| p.key.to_string()).collect();
            keys
        });
    }

    #[test]
    fn the_authored_map_plays_an_unplugged_groove() {
        use auris_core::DrumRole;
        let map = crate::authored_drum_map(AuxPercussion::ID).unwrap();
        let pad = |role| Pad::at_key(map.voices[&role]).0;
        assert_eq!(pad(DrumRole::Kick), Pad::CajonBass);
        assert_eq!(pad(DrumRole::Snare), Pad::CajonSnare);
        assert_eq!(pad(DrumRole::ClosedHat), Pad::Shaker);
        assert_eq!(pad(DrumRole::OpenHat), Pad::Tambourine);
        assert_eq!(pad(DrumRole::Crash), Pad::OpenTriangle);
        assert_eq!(pad(DrumRole::Tom), Pad::OpenConga);
        assert!(crate::is_drum_kit(AuxPercussion::ID));
    }

    #[test]
    fn the_reference_beat_sits_at_the_reference_loudness() {
        use crate::level_reference::{REFERENCE_LUFS, phrase, render};
        use auris_dsp::loudness::integrated_lufs;
        let mut kit = AuxPercussion::new();
        let rendered = render(&mut kit, &phrase(AuxPercussion::ID));
        let lufs = integrated_lufs(&rendered).unwrap();
        let peak_db = 20.0
            * (0..2)
                .map(|channel| peak(rendered.channel(channel)))
                .fold(0.0_f32, f32::max)
                .log10();
        assert!(
            (lufs - REFERENCE_LUFS).abs() < 0.3,
            "{lufs} LUFS, peak {peak_db} dBFS"
        );
        assert!(peak_db < -1.5, "{lufs} LUFS, peak {peak_db} dBFS");
    }

    #[test]
    fn every_general_midi_pad_has_an_audible_attack_and_a_finite_one_shot_tail() {
        // The mark tree rings longest: its lowest bar takes 2.4 s to fall 30 dB, and the hit
        // ends when that is 80 dB down.
        let frames = 12 * 48_000;
        for key in GM_KEYS {
            let mut rig = rig(512);
            let audio = rig.render(frames, &[hit(0, key)]);
            let attack = peak(&audio[..ms(250.0)]);
            assert!(attack > 0.05, "key {key} is too quiet: {attack}");
            assert!(attack < 1.0, "key {key} is too loud: {attack}");
            assert!(audio.iter().all(|sample| sample.is_finite()), "key {key}");
            // A one-shot: louder in its first half second than in its last.
            assert!(
                rms(&audio[..24_000]) > rms(&audio[frames - 24_000..]) * 1_000.0,
                "key {key} does not decay"
            );
            assert!(
                peak(&audio[frames - 48_000..]) < 1e-7,
                "key {key} did not end"
            );
            assert_eq!(
                rig.instrument.active_voices(),
                0,
                "key {key} kept its voice"
            );
        }
    }

    #[test]
    fn no_key_is_silent_and_the_keys_outside_the_map_are_tuned() {
        for key in 0..=127_u8 {
            let mut rig = rig(512);
            let mut audio = rig.render(480, &[hit(0, key)]);
            assert_eq!(rig.instrument.active_voices(), 1, "key {key}");
            audio.extend(rig.render(9_120, &[]));
            assert!(peak(&audio) > 0.02, "key {key}: {}", peak(&audio));
        }
        // Zero velocity is a note-off in all but name.
        let mut rig = rig(512);
        let audio = rig.render(512, &[NoteEvent::note_on(0, 36, 0.0)]);
        assert_eq!(peak(&audio), 0.0);
        assert_eq!(rig.instrument.active_voices(), 0);
        // Hand drums climb from the bottom key, bells from the top of the map.
        let drum = |key| strongest(&sound(key)[ms(60.0)..ms(260.0)], 40..400);
        assert!(drum(0) < drum(17) && drum(17) < drum(34), "{}", drum(17));
        let bell = |key| Pad::at_key(key);
        assert_eq!(bell(88).0, Pad::Bell);
        assert!(bell(88).1 < bell(100).1 && bell(100).1 < bell(127).1);
        for key in 0..=127_u8 {
            let (_, tone) = Pad::at_key(key);
            assert!(tone.is_finite() && tone > 20.0, "key {key}: {tone}");
        }
    }

    #[test]
    fn a_muted_triangle_chokes_an_open_one_without_a_click() {
        let open = rig(512).render(48_000, &[hit(0, 81)]);
        let choked = rig(512).render(48_000, &[hit(0, 81), hit(9_600, 80)]);
        assert!(rms(&open[28_800..]) > 0.003, "{}", rms(&open[28_800..]));
        // By 0.4 s after the hand closes, the muted strike itself is over too.
        assert!(
            rms(&choked[28_800..]) < rms(&open[28_800..]) * 0.01,
            "open {} choked {}",
            rms(&open[28_800..]),
            rms(&choked[28_800..])
        );
        // Anything else that rings is left alone.
        let bell = rig(512).render(48_000, &[hit(0, 67)]);
        let bell_and_mute = rig(512).render(48_000, &[hit(0, 67), hit(9_600, 80)]);
        assert!(rms(&bell_and_mute[28_800..]) > rms(&bell[28_800..]) * 0.9);

        // The ring shrinks as an exponential: no sample steps further than the ring already did.
        let mut triangle = struck(81);
        let mut before = Vec::new();
        for _ in 0..4_800 {
            before.push(triangle.next().0);
        }
        triangle.dampen(0.03, RATE as f32);
        let mut after = vec![*before.last().unwrap()];
        for _ in 0..4_800 {
            after.push(triangle.next().0);
        }
        assert!(
            max_step(&after) <= max_step(&before[2_400..]) * 1.05,
            "{} then {}",
            max_step(&before[2_400..]),
            max_step(&after)
        );
        // 30 dB every 30 ms: 0.1 s on there is nothing left to hear.
        assert!(rms(&after[4_320..]) < rms(&before[4_320..]) * 1e-3);
    }

    #[test]
    fn a_second_blow_takes_part_of_the_ring_away() {
        let single = rig(256).render(96_000, &[hit(0, 81)]);
        let eight: Vec<NoteEvent> = (0..8).map(|index| hit(index * 6_000, 81)).collect();
        let repeated = rig(256).render(96_000, &eight);
        // Eight rings an eighth of a second apart would stand half again as high as one.
        let ratio = rms(&repeated[48_000..72_000]) / rms(&single[6_000..30_000]);
        assert!(ratio < 1.2, "the ring piled up: {ratio}");
        assert!(ratio > 0.6, "the last blow lost its own ring: {ratio}");
    }

    #[test]
    fn a_shaker_is_a_cloud_of_grains_and_claves_are_one_tonal_crack() {
        let shaker = sound(82);
        let claves = sound(75);
        // The beans take the length of the gesture to arrive; the bar is struck once.
        let level = |audio: &[f32], from: f64, to: f64| rms(&audio[ms(from)..ms(to)]);
        assert!(
            level(&shaker, 0.0, 2.0) < level(&shaker, 12.0, 30.0) * 0.3,
            "shaker {} then {}",
            level(&shaker, 0.0, 2.0),
            level(&shaker, 12.0, 30.0)
        );
        assert!(
            level(&claves, 0.0, 2.0) > level(&claves, 12.0, 30.0) * 1.5,
            "claves {} then {}",
            level(&claves, 0.0, 2.0),
            level(&claves, 12.0, 30.0)
        );
        // The claves ring on one frequency; the shell's two resonances are both noise.
        let tone = &claves[..ms(40.0)];
        assert!(strongest(tone, 1_000..6_000).abs_diff(2_400) < 60);
        assert!(band(tone, 2_400.0) > band(tone, 1_700.0) * 6.0);
        assert!(band(tone, 2_400.0) > band(tone, 3_400.0) * 6.0);
        let cloud = &shaker[..ms(80.0)];
        assert!(band(cloud, 3_800.0) > band(cloud, 1_000.0) * 8.0);
        assert!(band(cloud, 8_500.0) > band(cloud, 1_000.0) * 4.0);
        assert!(band(cloud, 3_800.0) < band(cloud, 5_000.0) * 6.0);
        // Still sounding after the claves have gone: energy that keeps arriving.
        assert!(level(&shaker, 20.0, 40.0) / peak(&shaker) > 0.1);

        // The grains themselves: dozens of separate collisions, each from the same energy that
        // the gesture raised and that leaks away afterwards.
        let mut beans = struck(82);
        let (mut collisions, mut previous, mut peak_at, mut most) = (0, 0.0, 0, 0.0);
        let mut energy = Vec::new();
        for sample in 0..ms(120.0) {
            beans.next();
            if beans.grain > previous {
                collisions += 1;
            }
            previous = beans.grain;
            if beans.energy > most {
                (most, peak_at) = (beans.energy, sample);
            }
            energy.push(beans.energy);
        }
        assert!(collisions > 40, "{collisions} collisions");
        assert!((0.5..1.6).contains(&most), "energy peaked at {most}");
        assert!(
            (ms(8.0)..ms(40.0)).contains(&peak_at),
            "energy peaked {peak_at} samples in"
        );
        // After the gesture, the energy falls by the same factor every sample.
        let (a, b, c) = (energy[ms(60.0)], energy[ms(80.0)], energy[ms(100.0)]);
        assert!(a > b && b > c && c > 0.0);
        assert!(((a / b) / (b / c) - 1.0).abs() < 1e-3, "{a} {b} {c}");
    }

    #[test]
    fn the_three_shakers_have_their_own_shells_and_gestures() {
        // Metal tube, gourd and bead cylinder, by the resonances each was given.
        // One burst of noise is too short to read a spectrum from: eight strokes, mean power.
        let peak_hz = |key: u8, range: std::ops::Range<u32>| {
            let strokes: Vec<NoteEvent> = (0..8).map(|stroke| hit(stroke * 14_400, key)).collect();
            let audio = rig(512).render(8 * 14_400, &strokes);
            let power = |hz: u32| -> f64 {
                audio
                    .chunks(14_400)
                    .map(|stroke| band(stroke, f64::from(hz)).powi(2))
                    .sum()
            };
            range
                .step_by(100)
                .max_by(|a, b| power(*a).total_cmp(&power(*b)))
                .unwrap()
        };
        assert!((3_500..4_100).contains(&peak_hz(82, 2_000..5_000)));
        assert!((2_100..2_700).contains(&peak_hz(70, 1_500..4_000)));
        assert!((2_800..3_600).contains(&peak_hz(69, 1_500..5_000)));
        assert!((7_800..9_200).contains(&peak_hz(82, 6_500..12_000)));
        assert!((6_400..7_600).contains(&peak_hz(69, 5_500..9_500)));
        // The flick is over first, the swing of the gourd next, the drag of the beads last.
        let centre = |key: u8| {
            let audio = sound(key);
            let (mut moment, mut power) = (0.0_f64, 0.0_f64);
            for (index, sample) in audio.iter().enumerate() {
                let square = f64::from(*sample).powi(2);
                moment += square * index as f64;
                power += square;
            }
            moment / power / RATE * 1_000.0
        };
        let (shaker, maracas, cabasa) = (centre(82), centre(70), centre(69));
        assert!(
            shaker < maracas && maracas < cabasa,
            "{shaker} {maracas} {cabasa} ms"
        );
    }

    #[test]
    fn the_hand_goes_out_and_back_and_a_harder_shake_is_a_faster_one() {
        let mut rig = rig(256);
        let out = rig.render(24_000, &[hit(0, 82)]);
        let back = rig.render(24_000, &[hit(0, 82)]);
        let again = rig.render(24_000, &[hit(0, 82)]);
        assert_ne!(out, back);
        // Two strokes of one hand: the same shaker at nearly the same level.
        let ratio = rms(&out) / rms(&back);
        assert!((0.75..1.4).contains(&ratio), "{ratio}");
        assert!((rms(&again) / rms(&out) - 1.0).abs() < 0.3);
        // The same strokes come back after a reset, sample for sample.
        rig.instrument.reset();
        assert_eq!(out, rig.render(24_000, &[hit(0, 82)]));
        assert_eq!(back, rig.render(24_000, &[hit(0, 82)]));

        let gesture = |velocity: f32| {
            let (pad, tone) = Pad::at_key(82);
            Strike::struck(pad, 82, tone, &blow(velocity), 7).gesture
        };
        assert!(gesture(1.0) < gesture(0.4), "a hard shake took longer");
        let (pad, tone) = Pad::at_key(82);
        let stroke = |hand: f32| {
            let blow = Blow { hand, ..blow(0.8) };
            Strike::struck(pad, 82, tone, &blow, 7).gesture
        };
        assert!(stroke(1.0) < stroke(-1.0));
    }

    #[test]
    fn jingles_chimes_and_the_triangle_ring_on_beating_pairs() {
        // Tambourine: two thump modes, then ten discs between 4.8 and 12.5 kHz.
        let tambourine = struck(54);
        assert_eq!((tambourine.first, tambourine.pairs), (2, 10));
        let sleigh = struck(83);
        assert_eq!((sleigh.first, sleigh.pairs), (0, 12));
        for hit in [&tambourine, &sleigh] {
            for pair in 0..hit.pairs {
                let slot = hit.first + 2 * pair;
                let (low, high) = (rotor_hz(hit, slot), rotor_hz(hit, slot + 1));
                let beat = high - low;
                assert!((1.3..6.2).contains(&beat), "pair {pair} beats at {beat} Hz");
                assert!(
                    (4_700.0..12_800.0).contains(&low),
                    "pair {pair} sits at {low} Hz"
                );
            }
        }
        // Mark tree: twelve bars from 2.2 to 9.5 kHz, no two intervals alike.
        let chimes = struck(84);
        assert_eq!(chimes.pairs, 12);
        let bars: Vec<f32> = (0..12).map(|bar| rotor_hz(&chimes, 2 * bar)).collect();
        assert!((2_150.0..2_260.0).contains(&bars[0]), "{}", bars[0]);
        assert!((9_300.0..9_700.0).contains(&bars[11]), "{}", bars[11]);
        let steps: Vec<f32> = bars.windows(2).map(|pair| pair[1] / pair[0]).collect();
        assert!(steps.iter().all(|step| *step > 1.05), "{steps:?}");
        for (index, step) in steps.iter().enumerate() {
            for other in &steps[index + 1..] {
                assert!((step / other - 1.0).abs() > 1e-4, "{steps:?}");
            }
        }
        // Triangle: ten bending modes from 2.9 to 13 kHz, each split by a few hertz.
        let triangle = struck(81);
        assert_eq!(triangle.count, 20);
        let lowest = rotor_hz(&triangle, 0);
        let highest = rotor_hz(&triangle, 19);
        assert!((2_890.0..2_910.0).contains(&lowest), "{lowest}");
        assert!((12_500.0..13_100.0).contains(&highest), "{highest}");
        for mode in 0..10 {
            let beat = rotor_hz(&triangle, 2 * mode + 1) - rotor_hz(&triangle, 2 * mode);
            assert!((1.3..5.2).contains(&beat), "mode {mode} beats at {beat} Hz");
        }

        // What reaches the ear is lines, not noise: over a quarter of a second, the strongest
        // 4 Hz bins between 5 and 9 kHz stand far above the median one. A shaker's do not.
        let standing = |key: u8| {
            let audio = sound(key);
            let tail: Vec<f32> = audio[ms(20.0)..ms(270.0)]
                .iter()
                .enumerate()
                .map(|(n, x)| x * (PI * n as f32 / 12_000.0).sin().powi(2))
                .collect();
            let mut power: Vec<f64> = (1_250..2_250)
                .map(|bin| crate::test_support::goertzel(&tail, RATE, f64::from(bin) * 4.0).powi(2))
                .collect();
            power.sort_by(f64::total_cmp);
            10.0 * (power[995] / power[500]).log10()
        };
        let (tambourine, sleigh, shaker) = (standing(54), standing(83), standing(82));
        assert!(tambourine > shaker + 6.0, "{tambourine} against {shaker}");
        assert!(sleigh > shaker + 6.0, "{sleigh} against {shaker}");
    }

    #[test]
    fn a_tambourine_is_a_thump_then_bouncing_jingles() {
        let tambourine = sound(54);
        // The hand on the frame is the low end of the first hundredths of a second.
        assert!(
            band(&tambourine[..ms(30.0)], 190.0)
                > band(&tambourine[ms(60.0)..ms(90.0)], 190.0) * 8.0
        );
        // The jingles are still being thrown about after the frame has stopped.
        let mut discs = struck(54);
        let (mut bounces, mut previous) = (0, 0.0);
        for _ in 0..ms(200.0) {
            discs.next();
            if discs.grain > previous {
                bounces += 1;
            }
            previous = discs.grain;
        }
        assert!(bounces > 10, "{bounces} bounces");
        let jingle = |from: f64, to: f64| band(&tambourine[ms(from)..ms(to)], 7_000.0);
        assert!(jingle(40.0, 90.0) > jingle(0.0, 30.0) * 0.1);
        // Sleigh bells are shaken, not struck: no thump, and a ring that outlasts the discs'.
        let sleigh = sound(83);
        assert!(band(&sleigh[..ms(30.0)], 190.0) < band(&tambourine[..ms(30.0)], 190.0) * 0.1);
        assert!(
            rms(&sleigh[ms(250.0)..ms(400.0)]) / rms(&sleigh[..ms(150.0)])
                > rms(&tambourine[ms(250.0)..ms(400.0)]) / rms(&tambourine[..ms(150.0)]) * 2.0
        );
    }

    #[test]
    fn the_cajon_bass_and_slap_are_told_apart_by_their_spectra() {
        let bass = sound(36);
        let slap = sound(38);
        let edge = sound(40);
        let (low, high) = (centroid(&bass), centroid(&slap));
        assert!(low < 300.0, "bass centroid {low}");
        assert!(high > 1_200.0, "slap centroid {high}");
        // The port is the bass and the wires are the slap.
        let head = |audio: &[f32], hz: f64| band(&audio[..ms(100.0)], hz);
        assert!(head(&bass, 95.0) > head(&bass, 4_600.0) * 50.0);
        assert!(head(&bass, 95.0) > head(&slap, 95.0) * 2.5);
        assert!(head(&slap, 4_600.0) > head(&bass, 4_600.0) * 10.0);
        assert!(head(&slap, 8_200.0) > head(&bass, 8_200.0) * 10.0);
        // The port settles at 95 Hz and the panel's modes stand where the box puts them.
        assert!((90..101).contains(&strongest(&bass[ms(30.0)..ms(230.0)], 60..140)));
        for hz in [185.0, 310.0] {
            let early = &bass[..ms(120.0)];
            assert!(
                band(early, hz * 1.03) > band(early, hz * 1.35) * 1.5,
                "no panel mode near {hz} Hz"
            );
        }
        // The edge is the drier and brighter of the two slaps.
        assert!(centroid(&edge) > high, "edge {}", centroid(&edge));
        assert!(head(&edge, 95.0) < head(&slap, 95.0) * 0.7);
    }

    #[test]
    fn snare_wires_rattle_only_while_the_tapa_throws_them() {
        let mut slap = struck(38);
        let (mut thrown, mut settled) = (0.0_f32, 0.0_f32);
        for sample in 0..ms(400.0) {
            slap.next();
            if sample < ms(20.0) {
                thrown = thrown.max(slap.wire);
            }
            if sample == ms(399.0) {
                settled = slap.wire;
            }
        }
        assert!(thrown > 0.5, "the wires never left the panel: {thrown}");
        assert!(
            settled < WIRE_THRESHOLD,
            "the wires never came back: {settled}"
        );
        // A soft tap moves the panel less than the wires need: the buzz is not just scaled.
        let buzz = |velocity: f32| {
            let audio = rig(256).render(9_600, &[NoteEvent::note_on(0, 38, velocity)]);
            band(&audio, 4_600.0) / band(&audio, 520.0)
        };
        assert!(buzz(1.0) > buzz(0.15) * 1.2, "{} {}", buzz(1.0), buzz(0.15));
    }

    #[test]
    fn the_gran_cassa_is_deep_long_and_blooms() {
        let drum = rig(512).render(96_000, &[hit(0, 35)]);
        assert!((40..45).contains(&strongest(&drum[ms(200.0)..ms(1_200.0)], 30..60)));
        for hz in [67.0, 98.0] {
            let window = &drum[..48_000];
            assert!(
                band(window, hz) > band(window, hz * 1.22) * 1.3,
                "no mode at {hz} Hz"
            );
        }
        // Still within 20 dB a second on, and deep: nothing of note above a kilohertz.
        let ring = rms(&drum[48_000..57_600]) / rms(&drum[4_800..14_400]);
        assert!((0.1..0.6).contains(&ring), "a second on, {ring}");
        assert!(band(&drum[..48_000], 42.0) > band(&drum[..48_000], 1_500.0) * 200.0);
        // The air between the heads joins in: the loudest moment is not the blow.
        let deep = |from: f64| band(&drum[ms(from)..ms(from + 96.0)], 42.0);
        assert!(
            deep(96.0) > deep(0.0) * 1.15,
            "no bloom: {} then {}",
            deep(0.0),
            deep(96.0)
        );
        // The cajon's port does not wait.
        let cajon = sound(36);
        assert!(rms(&cajon[..ms(48.0)]) > rms(&cajon[ms(96.0)..ms(144.0)]) * 1.5);
    }

    #[test]
    fn skins_ring_on_air_loaded_membrane_modes_and_settle_from_sharp() {
        // The loaded ratios stand wider than the ideal ones, and the fundamental is the tuning.
        for (index, ratio) in MEMBRANE_RATIOS.iter().enumerate().skip(1) {
            let loaded = air_loaded(*ratio, 0.12);
            assert!(loaded > *ratio && loaded < ratio * 1.05, "mode {index}");
        }
        assert_eq!(air_loaded(1.0, 0.12), 1.0);
        for (key, tone) in [(60, 466), (61, 330), (63, 262), (64, 185)] {
            let audio = sound(key);
            let settled = strongest(&audio[ms(60.0)..ms(260.0)], 120..600);
            assert!(
                settled.abs_diff(tone) * 50 < tone,
                "key {key} settled at {settled} Hz"
            );
        }
        let conga = sound(63);
        let second = 262.0 * f64::from(air_loaded(1.59, 0.12));
        let early = &conga[..ms(60.0)];
        assert!(band(early, second) > band(early, second * 0.84) * 1.5);
        assert!(band(early, second) > band(early, second * 1.16) * 1.5);
        // The blow stretches the skin: a strike starts sharp, and a harder one sharper.
        let mut head = struck(63);
        let started = rotor_hz(&head, 0);
        assert!((261.0..263.0).contains(&started), "{started}");
        assert!((0.04..0.06).contains(&head.glide), "{}", head.glide);
        for _ in 0..ms(250.0) {
            head.next();
        }
        assert!(head.glide < 1e-3, "the head never settled: {}", head.glide);
        let (pad, tone) = Pad::at_key(63);
        let soft = Strike::struck(pad, 63, tone, &blow(0.4), 1);
        assert!(soft.glide < head_glide_of(1.0) * 0.3);
        // A bongo's small head is done long before a conga's.
        let tail = |key: u8| {
            let audio = sound(key);
            rms(&audio[ms(200.0)..ms(400.0)]) / rms(&audio[..ms(100.0)])
        };
        assert!(tail(64) > tail(63) && tail(63) > tail(60) * 2.0);
    }

    fn head_glide_of(velocity: f32) -> f32 {
        let (pad, tone) = Pad::at_key(63);
        Strike::struck(pad, 63, tone, &blow(velocity), 1).glide
    }

    #[test]
    fn a_muted_conga_keeps_the_slap_and_stops_an_open_one() {
        let open = sound(63);
        let mute = sound(62);
        let fundamental = 262.0;
        let slap = 262.0 * f64::from(air_loaded(1.59, 0.12));
        // The hand on the head: the fundamental is gone in a few hundredths of a second, and
        // what is heard is the slap partials above it.
        let late = |audio: &[f32], hz: f64| band(&audio[ms(40.0)..ms(140.0)], hz);
        assert!(late(&mute, fundamental) < late(&open, fundamental) * 0.15);
        let share =
            |audio: &[f32]| band(&audio[..ms(60.0)], slap) / band(&audio[..ms(60.0)], fundamental);
        assert!(
            share(&mute) > share(&open) * 3.0,
            "mute {} open {}",
            share(&mute),
            share(&open)
        );
        assert!(centroid(&mute) > centroid(&open) * 1.3);
        // The same hand stops an open tone that is still ringing, and only gently.
        let stopped = rig(512).render(48_000, &[hit(0, 63), hit(4_800, 62)]);
        let ringing = |audio: &[f32]| band(&audio[ms(160.0)..ms(360.0)], fundamental);
        assert!(
            ringing(&stopped) < ringing(&open) * 0.25,
            "open {} stopped {}",
            ringing(&open),
            ringing(&stopped)
        );
        // The low conga beside it rings on.
        let low = rig(512).render(48_000, &[hit(0, 64)]);
        let low_and_mute = rig(512).render(48_000, &[hit(0, 64), hit(4_800, 62)]);
        let low_ring = |audio: &[f32]| band(&audio[ms(160.0)..ms(360.0)], 185.0);
        assert!(low_ring(&low_and_mute) > low_ring(&low) * 0.9);
    }

    #[test]
    fn wood_rings_on_bar_modes_over_a_tuned_hollow() {
        for (key, tone) in [(75_u8, 2_400.0_f64), (76, 1_100.0), (77, 850.0)] {
            let audio = sound(key);
            let attack = &audio[..ms(30.0)];
            let found = f64::from(strongest(attack, 500..4_000));
            assert!((found / tone - 1.0).abs() < 0.04, "key {key}: {found} Hz");
            // The second bar mode, 2.76 times up, in the crack of the strike.
            let crack = &audio[..ms(8.0)];
            assert!(
                band(crack, tone * 2.76) > band(crack, tone * 2.0) * 1.5,
                "key {key} has no second mode"
            );
            // Dry: 40 dB down within a tenth of a second or so.
            assert!(
                rms(&audio[ms(150.0)..ms(200.0)]) < rms(&audio[..ms(20.0)]) * 0.01,
                "key {key} rings on"
            );
        }
        // The hollow is its own resonator, a little under the bar.
        let claves = struck(75);
        assert!(claves.cavity_gain > 0.0);
        let hollow = claves
            .cavity
            .coefficients()
            .magnitude_db(2_400.0 * 0.985, RATE);
        assert!(hollow.abs() < 0.1, "{hollow} dB at the hollow");
        assert!(claves.cavity.coefficients().magnitude_db(1_200.0, RATE) < -20.0);
        let low = struck(77);
        assert!(
            low.cavity
                .coefficients()
                .magnitude_db(850.0 * 0.97, RATE)
                .abs()
                < 0.1
        );
    }

    #[test]
    fn steel_bells_clang_then_ring() {
        for (key, tone) in [(56_u8, 545.0_f64), (67, 935.0), (68, 700.0)] {
            let audio = rig(512).render(96_000, &[hit(0, key)]);
            let window = &audio[..ms(200.0)];
            // The second mode, 1.48 times up, is the strongest thing in a cowbell.
            for ratio in [1.0, 1.48, 2.19] {
                assert!(
                    band(window, tone * ratio) > band(window, tone * ratio * 1.17) * 1.5,
                    "key {key} has no mode at {ratio}"
                );
            }
            // Two stages: the clang falls faster in its first 40 ms than the ring does later.
            let level = |from: f64, length: f64| {
                20.0 * f64::from(rms(&audio[ms(from)..ms(from + length)])).log10()
            };
            let clang = (level(0.0, 20.0) - level(40.0, 20.0)) / 0.04;
            // Long windows, so the slow beat of the two faces averages out of the ring.
            let ring = (level(120.0, 200.0) - level(420.0, 200.0)) / 0.3;
            assert!(
                clang > ring * 1.5 && ring > 10.0,
                "key {key}: {clang:.0} dB/s then {ring:.0} dB/s"
            );
        }
        // The hand-held cowbell is the shortest of the three.
        let tail = |key: u8| {
            let audio = sound(key);
            rms(&audio[ms(400.0)..ms(600.0)]) / rms(&audio[..ms(100.0)])
        };
        assert!(tail(67) > tail(56) * 1.5 && tail(68) > tail(56) * 1.5);
    }

    #[test]
    fn a_triangle_shimmers_for_seconds_and_a_held_one_does_not() {
        let open = rig(512).render(144_000, &[hit(0, 81)]);
        let mute = rig(512).render(144_000, &[hit(0, 80)]);
        assert!(
            centroid(&open[..48_000]) > 4_000.0,
            "{}",
            centroid(&open[..48_000])
        );
        let ring = rms(&open[96_000..105_600]) / rms(&open[4_800..14_400]);
        assert!((0.01..0.5).contains(&ring), "two seconds on, {ring}");
        assert!(rms(&mute[ms(300.0)..ms(400.0)]) < rms(&mute[..ms(50.0)]) * 1e-3);
        // The two halves of each mode beat: the envelope of one mode rises and falls.
        let mode = f64::from(TRIANGLE_HZ) * 2.09;
        let levels: Vec<f64> = (2..40)
            .map(|step| {
                band(
                    &open[ms(step as f64 * 25.0)..ms(step as f64 * 25.0 + 25.0)],
                    mode,
                )
            })
            .collect();
        let rises = levels
            .windows(2)
            .filter(|pair| pair[1] > pair[0] * 1.02)
            .count();
        assert!(rises >= 2, "no shimmer: {levels:?}");
    }

    #[test]
    fn wind_chimes_are_swept_one_way_and_then_back() {
        let mut rig = rig(512);
        let down = rig.render(48_000, &[hit(0, 84)]);
        // Let the tree come to rest, then draw the hand back the other way.
        rig.render(12 * 48_000, &[]);
        assert_eq!(rig.instrument.active_voices(), 0);
        let up = rig.render(48_000, &[hit(0, 84)]);
        let (low, high) = (2_200.0, 9_500.0);
        let level = |audio: &[f32], from: f64, hz: f64| band(&audio[ms(from)..ms(from + 80.0)], hz);
        // The first stroke starts on the short bars and reaches the long ones last.
        assert!(level(&down, 0.0, high) > level(&down, 0.0, low) * 5.0);
        assert!(level(&down, 420.0, low) > level(&down, 0.0, low) * 5.0);
        assert!(level(&up, 0.0, low) > level(&up, 0.0, high) * 5.0);
        assert!(level(&up, 420.0, high) > level(&up, 0.0, high) * 5.0);
        // Twelve micro-strikes over some 0.4 s, at uneven intervals, then the bars knocking
        // each other for a while longer.
        let mut tree = struck(84);
        let swing = |tree: &Strike| -> f32 {
            let bars = tree.re.iter().zip(&tree.im);
            bars.map(|(re, im)| re.hypot(*im)).sum()
        };
        let mut strikes = Vec::new();
        let mut knocks = 0;
        let mut left = tree.sweep_left;
        let mut previous = 0.0_f32;
        for sample in 0..ms(1_500.0) {
            tree.next();
            let now = swing(&tree);
            if tree.sweep_left < left {
                strikes.push(sample);
                left = tree.sweep_left;
            } else if (now - previous).abs() > previous * 5e-4 {
                // A bar's own losses move the sum a few parts in a hundred thousand a sample;
                // anything more is another bar landing on it.
                knocks += 1;
            }
            previous = now;
        }
        assert_eq!(strikes.len(), 12);
        let span = *strikes.last().unwrap() as f64 / RATE;
        assert!((0.25..0.5).contains(&span), "swept in {span} s");
        let gaps: Vec<usize> = strikes.windows(2).map(|pair| pair[1] - pair[0]).collect();
        assert!(gaps.iter().max().unwrap() > &(gaps.iter().min().unwrap() * 5 / 4));
        assert!(knocks >= 3, "{knocks} knocks beside the sweep");
        // The tree as a whole rings for seconds.
        let long = sound_for(84, 3.0);
        assert!(rms(&long[ms(2_000.0)..ms(2_500.0)]) > rms(&long[..ms(500.0)]) * 0.02);
    }

    fn sound_for(key: u8, seconds: f64) -> Vec<f32> {
        rig(512).render((RATE * seconds) as usize, &[hit(0, key)])
    }

    #[test]
    fn a_clap_is_several_hands_and_a_side_click_is_one_stick() {
        let clap = sound(39);
        // Four palms within some 35 ms, then a short diffuse tail.
        let window = |from: f64| rms(&clap[ms(from)..ms(from + 4.0)]);
        assert!(window(0.0) > window(6.0) * 1.3, "no first palm");
        assert!(rms(&clap[ms(8.0)..ms(40.0)]) > rms(&clap[..ms(4.0)]) * 0.4);
        assert!(rms(&clap[ms(60.0)..ms(100.0)]) > rms(&clap[..ms(40.0)]) * 0.03);
        assert!(rms(&clap[ms(300.0)..ms(400.0)]) < rms(&clap[..ms(40.0)]) * 1e-3);
        assert!(
            (700.0..3_500.0).contains(&centroid(&clap)),
            "{}",
            centroid(&clap)
        );
        let click = sound(37);
        assert!(rms(&click[..ms(10.0)]) > rms(&click[ms(40.0)..ms(60.0)]) * 10.0);
        assert!(rms(&click[ms(150.0)..ms(200.0)]) < rms(&click[..ms(10.0)]) * 1e-3);
        assert!(band(&click[..ms(20.0)], 1_750.0) > band(&click[..ms(20.0)], 1_200.0) * 2.0);
    }

    #[test]
    fn timing_reset_and_block_sizes_do_not_change_a_groove() {
        let events = [
            hit(101, 36),
            hit(101, 82),
            hit(333, 54),
            hit(1_000, 84),
            hit(3_201, 38),
            hit(3_300, 70),
            hit(4_000, 81),
            hit(5_119, 82),
            hit(6_000, 80),
            hit(7_000, 63),
            hit(7_500, 62),
            hit(8_000, 39),
            hit(8_100, 83),
            hit(9_000, 69),
            hit(9_001, 56),
            hit(9_600, 75),
        ];
        let expected = rig(512).render_stereo(24_000, &events);
        assert_eq!(peak(&expected.0[..101]), 0.0);
        assert_eq!(peak(&expected.1[..101]), 0.0);
        assert!(peak(&expected.0[101..]) > 0.1);
        for block in [1, 64, 127] {
            let rendered = rig(block).render_stereo(24_000, &events);
            assert!(
                expected == rendered,
                "the groove changed at {block}-frame blocks"
            );
        }
        let mut again = rig(512);
        again.render(1_000, &[hit(0, 81), hit(10, 82), hit(20, 84)]);
        again.instrument.reset();
        assert!(expected == again.render_stereo(24_000, &events));
    }

    #[test]
    fn note_off_keeps_a_hit_but_all_sound_off_fades_it() {
        let expected = sound(81);
        let released = rig(512).render(
            48_000,
            &[
                hit(0, 81),
                NoteEvent::NoteOff {
                    frame: 100,
                    key: 81,
                },
                NoteEvent::AllNotesOff { frame: 200 },
            ],
        );
        assert_eq!(expected, released);
        let mut rig = rig(512);
        let stopped = rig.render(
            48_000,
            &[
                hit(0, 81),
                hit(0, 36),
                hit(0, 82),
                NoteEvent::AllSoundOff { frame: 4_800 },
            ],
        );
        assert!(peak(&stopped[..4_800]) > 0.1);
        // The voices take two milliseconds and the room four; nothing steps on the way.
        assert!(max_step(&stopped[4_700..5_100]) < 0.2);
        assert_eq!(peak(&stopped[4_800 + ms(4.5)..]), 0.0);
        assert_eq!(rig.instrument.active_voices(), 0);
        // And the kit plays on afterwards as if nothing had happened.
        rig.instrument.reset();
        assert_eq!(rig.render(48_000, &[hit(0, 81)]), expected);
    }

    #[test]
    fn dense_rolls_chokes_voice_steals_and_reset_allocate_nothing() {
        let mut kit = AuxPercussion::new();
        kit.prepare(&PrepareContext::new(48_000.0, 512, 2));
        kit.set_param_by_key("hardness", 0.9);
        kit.set_param_by_key("shaker_decay", 1.7);
        kit.set_param_by_key("jingle_tone", 0.2);
        kit.set_param_by_key("drum_tune", 4.0);
        kit.set_param_by_key("drum_decay", 1.8);
        kit.set_param_by_key("wood_tone", 0.8);
        kit.set_param_by_key("room", 0.9);
        kit.motion_monitor().unwrap().watch(true);
        let mut output = AudioBuffer::stereo(512, 48_000.0);
        let context = ProcessContext::realtime(48_000.0, 512, 0, 120.0, true);
        const KEYS: [u8; 16] = [
            36, 38, 82, 54, 81, 80, 63, 62, 84, 75, 56, 83, 70, 69, 39, 35,
        ];
        let events: [NoteEvent; 96] =
            std::array::from_fn(|index| hit(index as u32 * 5, KEYS[index % KEYS.len()]));
        let allocations = crate::test_support::count_allocations(|| {
            kit.process(&events, &mut output, &context);
            for _ in 0..8 {
                kit.process(&[], &mut output, &context);
            }
            kit.process(
                &[
                    NoteEvent::Controller {
                        frame: 0,
                        number: TOUCH_CONTROLLER,
                        value: 0.7,
                    },
                    hit(1, 63),
                    NoteEvent::AllSoundOff { frame: 300 },
                ],
                &mut output,
                &context,
            );
            kit.reset();
        });
        assert_eq!(allocations, 0);
        assert!(output.channel(0).iter().all(|sample| sample.is_finite()));
        assert_eq!(kit.active_voices(), 0);
    }

    #[test]
    fn more_hits_than_voices_steal_without_a_click_or_a_lost_note() {
        let mut rig = rig(256);
        // Forty open triangles in a tenth of a second: sixteen more than there are voices.
        let events: Vec<NoteEvent> = (0..40)
            .map(|index| NoteEvent::note_on(index * 120, [81, 67, 68, 56][index as usize % 4], 0.6))
            .collect();
        let mut audio = rig.render(4_800, &events);
        assert_eq!(rig.instrument.active_voices(), VOICE_COUNT);
        audio.extend(rig.render(19_200, &[]));
        // What the later blows absorbed has rung out; the last of each bell has not.
        assert_eq!(rig.instrument.active_voices(), 4);
        assert!(audio.iter().all(|sample| sample.is_finite()));
        assert!(peak(&audio) < 4.0, "{}", peak(&audio));
        assert!(rms(&audio[12_000..]) > 0.01);
    }

    #[test]
    fn extreme_controls_rates_and_repeated_preparation_remain_finite() {
        const KEYS: [u8; 20] = [
            0, 35, 36, 37, 38, 39, 40, 54, 56, 62, 63, 70, 69, 75, 76, 80, 81, 82, 83, 84,
        ];
        for rate in [8_000.0, 22_050.0, 44_100.0, 96_000.0, 192_000.0, f64::MAX] {
            let mut kit = AuxPercussion::new();
            kit.prepare(&PrepareContext::new(rate, 256, 2));
            let monitor = kit.motion_monitor().unwrap();
            monitor.watch(true);
            let mut out = AudioBuffer::stereo(256, 48_000.0);
            let context = ProcessContext::realtime(rate, 256, 0, 120.0, true);
            for value in [
                -10.0,
                0.0,
                1.0,
                12.0,
                f32::NAN,
                f32::INFINITY,
                -f32::INFINITY,
            ] {
                for key in CONTROLS {
                    kit.set_param_by_key(key, value);
                }
                for id in kit.parameters().iter().map(|p| p.id).collect::<Vec<_>>() {
                    assert!(kit.param(id).is_finite());
                }
                for key in KEYS {
                    let events = [
                        NoteEvent::Controller {
                            frame: 0,
                            number: TOUCH_CONTROLLER,
                            value,
                        },
                        NoteEvent::note_on(0, key, 1.0),
                        NoteEvent::note_on(7, key, f32::NAN),
                        NoteEvent::note_on(9, 127, 5.0),
                    ];
                    kit.process(&events, &mut out, &context);
                    for channel in 0..2 {
                        assert!(
                            out.channel(channel).iter().all(|value| value.is_finite()),
                            "{rate} Hz, controls at {value}, key {key}"
                        );
                    }
                }
                let frame = monitor.read().unwrap();
                assert!(frame.voices.iter().all(|voice| {
                    voice.points.iter().all(|value| value.is_finite())
                        && voice.modes.iter().all(|value| value.is_finite())
                        && voice.excitation.is_finite()
                }));
            }
            kit.prepare(&PrepareContext::new(rate, 256, 2));
            assert_eq!(monitor.read().unwrap().active, 0);
            assert_eq!(kit.active_voices(), 0);
        }
    }

    #[test]
    fn the_pads_sit_across_the_stage_and_zero_width_is_exactly_mono() {
        let seat = |key: u8| {
            let (left, right) = rig(256).render_stereo(24_000, &[hit(0, key)]);
            placement(&left, &right)
        };
        // Cajon dead centre, shaker in the right hand, tambourine left of centre.
        for key in [35, 36, 38] {
            assert!(seat(key).abs() < 0.05, "key {key} sits at {}", seat(key));
        }
        assert!((0.25..0.5).contains(&seat(82)), "shaker at {}", seat(82));
        assert!((0.3..0.6).contains(&seat(70)), "maracas at {}", seat(70));
        assert!(
            (-0.35..-0.1).contains(&seat(54)),
            "tambourine at {}",
            seat(54)
        );
        // Bongos to the left, congas to the right, the low one furthest.
        let seats = [60, 61, 63, 64, 75, 76, 81].map(seat);
        assert!(seats[0] < seats[1] && seats[1] < -0.1, "{seats:?}");
        assert!(seats[2] > 0.1 && seats[3] > seats[2], "{seats:?}");
        assert!(
            seats[4] > 0.4 && seats[5] < -0.4 && seats[6] < -0.2,
            "{seats:?}"
        );
        // The mark tree is as wide as the stage: its bars lean from one side to the other.
        let (left, right) = rig(256).render_stereo(48_000, &[hit(0, 84)]);
        let side: Vec<f32> = left.iter().zip(&right).map(|(l, r)| r - l).collect();
        let mid: Vec<f32> = left.iter().zip(&right).map(|(l, r)| r + l).collect();
        assert!(rms(&side) > rms(&mid) * 0.2);

        let groove = [
            hit(0, 36),
            hit(0, 82),
            hit(2_000, 54),
            hit(4_000, 38),
            hit(5_000, 84),
            hit(6_000, 63),
            hit(7_000, 81),
            hit(8_000, 75),
        ];
        let (left, right) = rig_with(&[("width", 0.0)]).render_stereo(24_000, &groove);
        assert!(left == right, "zero width is not mono");
        assert!(peak(&left) > 0.1);
        // The downmix is that same centred kit at any width, and so is a mono bus.
        for width in [0.5, 0.85, 1.0] {
            let (wide_left, wide_right) =
                rig_with(&[("width", width)]).render_stereo(24_000, &groove);
            assert!(wide_left != wide_right, "no stereo image at {width}");
            let error: Vec<f32> = wide_left
                .iter()
                .zip(&wide_right)
                .zip(&left)
                .map(|((l, r), centred)| (l + r) * 0.5 - centred)
                .collect();
            assert!(
                peak(&error) <= peak(&left) * 1.0e-5,
                "width {width} coloured the downmix by {}",
                peak(&error)
            );
        }
        let mut mono = Rig::new(Box::new(AuxPercussion::new()), RATE, 256, 1);
        mono.set_param("level", MEASURED_LEVEL);
        let mono = mono.render(24_000, &groove);
        let error: Vec<f32> = mono.iter().zip(&left).map(|(a, b)| a - b).collect();
        assert!(peak(&error) <= peak(&left) * 1.0e-5);
        // A surround bus carries the downmix past its first pair; the rig checks each channel.
        let mut surround = Rig::new(Box::new(AuxPercussion::new()), RATE, 256, 4);
        assert!(peak(&surround.render(4_096, &groove)) > 0.0);
        // Twice the width is twice the side, and nothing else.
        let side_share = |width: f32| {
            let (left, right) = rig_with(&[("width", width)]).render_stereo(24_000, &groove);
            let side: Vec<f32> = left.iter().zip(&right).map(|(l, r)| r - l).collect();
            rms(&side)
        };
        assert!((side_share(1.0) / side_share(0.5) - 2.0).abs() < 1e-3);
    }

    #[test]
    fn the_room_returns_early_reflections_and_nothing_later() {
        let dry = rig_with(&[("room", 0.0)]).render_stereo(24_000, &[hit(0, 75)]);
        let wet = rig_with(&[("room", 1.0)]).render_stereo(24_000, &[hit(0, 75)]);
        let difference = |side: (&[f32], &[f32])| -> Vec<f32> {
            side.0.iter().zip(side.1).map(|(a, b)| a - b).collect()
        };
        let left = difference((&wet.0, &dry.0));
        let right = difference((&wet.1, &dry.1));
        // Nothing before the first wall, which is seven milliseconds away.
        assert!(
            peak(&left[..ms(6.5)]) < 1e-6 && peak(&right[..ms(6.5)]) < 1e-6,
            "{} {}",
            peak(&left[..ms(6.5)]),
            peak(&right[..ms(6.5)])
        );
        assert!(rms(&left[ms(7.0)..ms(60.0)]) > rms(&dry.0[..ms(60.0)]) * 0.1);
        // The two ears hear the walls at different moments.
        assert!(left != right);
        // A room, not a hall: gone a quarter of a second after the claves are.
        assert!(
            peak(&left[ms(350.0)..]) < 1e-6,
            "{}",
            peak(&left[ms(350.0)..])
        );
        // The default is a little of it.
        let default = rig(256).render_stereo(24_000, &[hit(0, 75)]);
        let some = difference((&default.0, &dry.0));
        let ratio = rms(&some) / rms(&left);
        assert!((ratio - 0.22).abs() < 0.01, "{ratio}");
        // What the room adds is width where wavelengths are short and none where they are
        // long: a low drum's reflections come back from the middle, and its seat does not move.
        let spread = |key: u8| {
            let (left, right) =
                rig_with(&[("room", 1.0), ("width", 1.0)]).render_stereo(24_000, &[hit(0, key)]);
            let (dry_left, dry_right) =
                rig_with(&[("room", 0.0), ("width", 1.0)]).render_stereo(24_000, &[hit(0, key)]);
            let wet_side: Vec<f32> = (0..left.len())
                .map(|n| (right[n] - dry_right[n]) - (left[n] - dry_left[n]))
                .collect();
            let wet_mid: Vec<f32> = (0..left.len())
                .map(|n| (right[n] - dry_right[n]) + (left[n] - dry_left[n]))
                .collect();
            rms(&wet_side) / rms(&wet_mid)
        };
        let (bass, shaker) = (spread(36), spread(82));
        assert!(bass < 0.15, "the room spread the cajon's bass by {bass}");
        assert!(shaker > 0.5, "the room left the shaker narrow: {shaker}");
        let seat = |room: f32| {
            let (left, right) = rig_with(&[("room", room)]).render_stereo(24_000, &[hit(0, 64)]);
            placement(&left, &right)
        };
        assert!(
            (seat(1.0) - seat(0.0)).abs() < 0.08,
            "the room moved the low conga from {} to {}",
            seat(0.0),
            seat(1.0)
        );
    }

    #[test]
    fn controls_reach_the_pads_they_name_and_no_others() {
        let render =
            |key: u8, pairs: &[(&str, f32)]| rig_with(pairs).render(48_000, &[hit(0, key)]);
        let conga = render(63, &[]);
        let bass = render(36, &[]);
        let shaker = render(82, &[]);
        let tambourine = render(54, &[]);
        let claves = render(75, &[]);
        let cowbell = render(56, &[]);

        // Drum tune moves the skins and the box, and leaves wood and metal where they were.
        let tuned = render(63, &[("drum_tune", 5.0)]);
        let settled = |audio: &[f32]| strongest(&audio[ms(60.0)..ms(260.0)], 150..500);
        let ratio = f64::from(settled(&tuned)) / f64::from(settled(&conga));
        assert!((ratio - 2.0_f64.powf(5.0 / 12.0)).abs() < 0.03, "{ratio}");
        let low = render(36, &[("drum_tune", -6.0)]);
        assert!(strongest(&low[ms(30.0)..ms(230.0)], 40..120) < 72);
        assert_eq!(render(75, &[("drum_tune", 5.0)]), claves);
        assert_eq!(render(56, &[("drum_tune", 5.0)]), cowbell);
        assert_eq!(render(82, &[("drum_tune", 5.0)]), shaker);

        // Drum decay.
        let tail = |audio: &[f32]| rms(&audio[ms(200.0)..ms(500.0)]);
        assert!(tail(&render(63, &[("drum_decay", 2.0)])) > tail(&conga) * 2.0);
        assert!(tail(&render(63, &[("drum_decay", 0.4)])) < tail(&conga) * 0.3);
        assert_eq!(render(54, &[("drum_decay", 0.4)]), tambourine);
        assert_eq!(render(75, &[("drum_decay", 0.4)]), claves);

        // Shaker decay stretches how long the beans stay in the air.
        let late = |audio: &[f32]| rms(&audio[ms(60.0)..ms(200.0)]);
        assert!(late(&render(82, &[("shaker_decay", 2.0)])) > late(&shaker) * 2.0);
        assert!(late(&render(82, &[("shaker_decay", 0.3)])) < late(&shaker) * 0.5);
        assert_eq!(render(36, &[("shaker_decay", 2.0)]), bass);
        assert_eq!(render(56, &[("shaker_decay", 2.0)]), cowbell);

        // Jingle tone moves the discs up and down the spectrum.
        let bright = centroid(&render(54, &[("jingle_tone", 1.0)]));
        let dark = centroid(&render(54, &[("jingle_tone", 0.0)]));
        assert!(bright > dark * 1.25, "{dark} to {bright}");
        assert_eq!(render(82, &[("jingle_tone", 1.0)]), shaker);
        assert_eq!(render(63, &[("jingle_tone", 1.0)]), conga);

        // Wood tone: hard wood is higher and brighter, soft wood leaves the hollow.
        let hard = render(75, &[("wood_tone", 1.0)]);
        let soft = render(75, &[("wood_tone", 0.0)]);
        let pitch = |audio: &[f32]| strongest(&audio[..ms(30.0)], 1_500..3_500);
        assert!(pitch(&hard) > pitch(&claves) + 50 && pitch(&soft) + 50 < pitch(&claves));
        assert!(centroid(&hard) > centroid(&soft) * 1.15);
        assert_eq!(render(56, &[("wood_tone", 1.0)]), cowbell);
        assert_eq!(render(63, &[("wood_tone", 1.0)]), conga);

        // Hardness is the beater's: the same modes, more of the upper ones.
        for (key, low_hz, high_hz) in [
            (36_u8, 95.0, 520.0),
            (63, 262.0, 720.0),
            (56, 545.0, 1_984.0),
        ] {
            let share = |hardness: f32| {
                let audio = render(key, &[("hardness", hardness)]);
                band(&audio[..ms(80.0)], high_hz) / band(&audio[..ms(80.0)], low_hz)
            };
            assert!(
                share(0.95) > share(0.1) * 1.5,
                "key {key}: {} then {}",
                share(0.1),
                share(0.95)
            );
        }
        // So is velocity: a harder blow is brighter as well as louder.
        let touch = |velocity: f32| {
            let audio = rig(256).render(48_000, &[NoteEvent::note_on(0, 36, velocity)]);
            (
                rms(&audio[..ms(100.0)]),
                band(&audio[..ms(80.0)], 520.0) / band(&audio[..ms(80.0)], 95.0),
            )
        };
        let (soft, hard) = (touch(0.3), touch(1.0));
        assert!(hard.0 > soft.0 * 2.5 && hard.1 > soft.1 * 1.2);

        // Level is a plain gain.
        let quiet = render(36, &[("level", MEASURED_LEVEL - 6.0)]);
        assert!((rms(&quiet) / rms(&bass) - 0.501).abs() < 0.005);
    }

    #[test]
    fn a_touch_places_the_next_strike_and_only_that_one() {
        let touched = |at: f32| {
            rig(256).render(
                24_000,
                &[
                    NoteEvent::Controller {
                        frame: 0,
                        number: TOUCH_CONTROLLER,
                        value: at,
                    },
                    hit(0, 63),
                    hit(12_000, 63),
                ],
            )
        };
        let (centre, edge) = (touched(0.0), touched(0.9));
        let share = |audio: &[f32]| {
            band(
                &audio[..ms(60.0)],
                262.0 * f64::from(air_loaded(1.59, 0.12)),
            ) / band(&audio[..ms(60.0)], 262.0)
        };
        assert!(share(&edge) > share(&centre) * 2.0);
        // The second strike is back where the instrument puts it.
        let plain = rig(256).render(24_000, &[hit(0, 30), hit(12_000, 63)]);
        let second = |audio: &[f32]| share(&audio[12_000..]);
        assert!((second(&edge) / second(&plain) - 1.0).abs() < 0.2);
    }

    #[test]
    fn mechanical_observation_shows_each_body_and_never_changes_audio() {
        let mut watched = rig(256);
        let mut plain = rig(256);
        let monitor = watched.instrument.motion_monitor().unwrap();
        monitor.watch(true);
        let events = [hit(0, 36), hit(100, 54), hit(200, 75), hit(300, 82)];
        assert_eq!(watched.render(2_000, &events), plain.render(2_000, &events));
        let frame = monitor.read().unwrap();
        assert_eq!(frame.geometry, MotionGeometry::Membrane);
        assert_eq!(frame.active, 4);
        // Newest strike first: shaker, claves, tambourine, cajon.
        assert_eq!(
            frame.voices.map(|voice| voice.pitch),
            [82.0, 75.0, 54.0, 36.0]
        );
        assert_eq!(
            frame.voices.map(|voice| voice.geometry),
            [
                Some(MotionGeometry::Bar),
                Some(MotionGeometry::Bar),
                Some(MotionGeometry::Plate),
                Some(MotionGeometry::Membrane),
            ]
        );
        for voice in &frame.voices {
            assert!(voice.level > 0.0);
            assert!(
                voice.points.iter().any(|value| value.abs() > 1e-6),
                "key {} shows nothing",
                voice.pitch
            );
            assert!(voice.modes.iter().any(|value| *value > 1e-6));
            assert!(voice.points.iter().all(|value| value.is_finite()));
        }
        // Every pad says what kind of body it is.
        for key in GM_KEYS {
            let expected = match Pad::at_key(key).0 {
                Pad::Tambourine
                | Pad::SleighBells
                | Pad::Bell
                | Pad::MuteTriangle
                | Pad::OpenTriangle => MotionGeometry::Plate,
                Pad::Claves
                | Pad::Woodblock
                | Pad::SideClick
                | Pad::Shaker
                | Pad::Maracas
                | Pad::Cabasa
                | Pad::WindChimes => MotionGeometry::Bar,
                _ => MotionGeometry::Membrane,
            };
            assert_eq!(struck(key).geometry, expected, "key {key}");
        }
        monitor.watch(false);
        watched.render(2_000, &[]);
        assert_eq!(monitor.read(), Some(frame));
        watched.instrument.reset();
        let reset = monitor.read().unwrap();
        assert_eq!(reset.active, 0);
        assert_eq!(reset.geometry, MotionGeometry::Membrane);
        assert!(reset.voices.iter().all(|voice| voice.points == [0.0; 64]));
    }

    #[test]
    fn mode_shapes_are_the_bodies_they_claim_to_be() {
        // The zeros of the Bessel functions the membrane's modes end on.
        assert!(bessel(0, 2.405).abs() < 1e-3);
        assert!(bessel(1, 3.832).abs() < 1e-3);
        assert!(bessel(2, 5.136).abs() < 1e-3);
        assert!((bessel(0, 0.0) - 1.0).abs() < 1e-12);
        let shapes = mode_shapes();
        assert_eq!(shapes.len(), 3);
        assert!(
            shapes
                .iter()
                .flatten()
                .flatten()
                .all(|value| value.is_finite())
        );
        // A fixed-edge head's first mode moves most in the middle and one way only.
        let first = &shapes[0][0];
        assert!(first.iter().all(|value| *value >= 0.0));
        assert!(first[27] > first[9] && first[9] > first[0]);
        // A free bar swings at both ends, and its second mode in opposite directions there.
        let bar = &shapes[2];
        assert!(bar[0][0] * bar[0][63] > 0.5);
        assert!(bar[1][0] * bar[1][63] < -0.5);
        // A free plate's edge moves and its middle does not.
        assert!(shapes[1][0][27].abs() < shapes[1][0][24].abs());
    }
}
