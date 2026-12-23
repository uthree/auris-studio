//! Sample-free organs and free reeds behind one sixteen-note stereo instrument.
//!
//! Eight instruments share the shell, chosen by the `instrument` parameter:
//!
//! * **Tonewheel** — an electromagnetic tonewheel organ. Nine drawbar wheels per key run at the
//!   frequencies the generator's gear train gives them (`wheel_hz`), so a fifth above the key is
//!   the equal-tempered wheel a fifth up and not a pure `3:2`, and the top of the keyboard folds
//!   back onto the highest wheels there are. The wheels never stop turning: a key picks up each
//!   wheel wherever it happens to be, which is what makes every key click a little different.
//!   The nine contacts under a key close one after another, harmonic percussion sounds on the
//!   first key of a phrase, neighbouring wheels leak faintly, and the sum goes through a preamp
//!   and a scanner chorus.
//! * **Pipe** — a flue organ: Bourdon, Principal, Gedackt, Octave, Quint and Superoctave ranks,
//!   each pipe a little out with the others, speaking with a chiff and standing on the C or the
//!   C♯ side of a windchest whose pressure sags when a chord arrives all at once.
//! * **Accordion** — free reeds as a band-limited closed-form harmonic series whose brightness
//!   follows the bellows, three middle reeds tuned apart for the musette beat, with a low and a
//!   high reed beside them.
//! * **Harmonica** — one reed (and an octave reed under it) played into cupped hands, with a
//!   scooped, breathy onset and a vibrato that blooms once the note is settled.
//! * **Melodica** — breath-shared free reeds morphing continuously between a corrugated table hose
//!   and a direct short mouthpiece.
//! * **Cathedral** — a grand Plein Jeu and lingual reed organ: Montre, Bourdon, Prestant and
//!   octave-breaking Fourniture/Cymbale mixtures sounded alongside brass Bombarde 16', Trompette
//!   8' and Clairon 4' reed ranks in a wide divided case.
//! * **Combo** — a 1960s divide-down transistor combo organ: top-octave equal-tempered pulse-saw
//!   staircase tabs (16', 8', 4' and IV Mixture), parallel Flute and nasal RC Reed filter
//!   voicing, diode key-gate click and fast electronic vibrato.
//! * **House** — a 1990s club chord-and-bass organ: phase-locked mono sub-octave, hollow twelfth
//!   and fifth harmonic stack, stereo ensemble detuning and polyphonic per-note woody percussion.
//!
//! Everything a voice plays is either a bank of sine partials read from one shared table or a
//! reed's closed-form series, both band-limited against the sample rate, so no waveform is
//! stored and nothing aliases. The instrument is built as a mid and a side signal: the left
//! channel is `mid - side` and the right `mid + side`, so the mono downmix is the mid signal
//! whatever the width, and a width of zero is two identical channels. All storage is prepared
//! off the audio thread, and identical input gives identical output at any block size.

use std::borrow::Cow;

use auris_core::motion::{MOTION_MODES, MOTION_POINTS, MotionFrame, MotionGeometry};
use auris_core::param::db_to_gain;
use auris_core::plugin::pitch_to_hz;
use auris_core::{
    AudioBuffer, CC_EXPRESSION, CC_MODULATION, Instrument, NoteEvent, ParamDescriptor, ParamId,
    ParamUnit, ParamValueCurve, Parameterized, PluginCategory, PluginDescriptor, PrepareContext,
    ProcessContext,
};
use auris_dsp::{Adsr, Biquad, BiquadCoefficients};

use crate::observe::{Observer, recent_voices};
use crate::params::{ParamBank, finite_or};
use crate::render::{SegmentRenderer, downmix_to_extra_channels, render_segments};
use crate::voice::{VoiceAllocator, VoiceState};

#[cfg(test)]
mod tests;

const VOICE_COUNT: usize = 16;
/// Drawbars, and so the contacts under one key.
const WHEELS: usize = 9;
/// Sine partials one voice may hold: the pipe organ's six ranks need twenty-five.
const MAX_PARTIALS: usize = 26;
/// Reeds one voice may hold: the accordion's three middle reeds, its low and its high one.
const MAX_REEDS: usize = 5;

const P_INSTRUMENT: u32 = 0;
const P_SUB: u32 = 1;
const P_FOUNDATION: u32 = 2;
const P_UPPER: u32 = 3;
const P_MIXTURE: u32 = 4;
const P_PERCUSSION: u32 = 5;
const P_CLICK: u32 = 6;
const P_DRIVE: u32 = 7;
const P_CHORUS: u32 = 8;
const P_VIBRATO: u32 = 9;
const P_WIDTH: u32 = 10;
const P_ATTACK: u32 = 11;
const P_RELEASE: u32 = 12;
const P_LEVEL: u32 = 13;

const INSTRUMENTS: &[Cow<'static, str>] = &[
    Cow::Borrowed("Tonewheel"),
    Cow::Borrowed("Pipe"),
    Cow::Borrowed("Accordion"),
    Cow::Borrowed("Harmonica"),
    Cow::Borrowed("Melodica"),
    Cow::Borrowed("Cathedral"),
    Cow::Borrowed("Combo"),
    Cow::Borrowed("House"),
];

const PERCUSSIONS: &[Cow<'static, str>] = &[
    Cow::Borrowed("Off"),
    Cow::Borrowed("2nd Harmonic"),
    Cow::Borrowed("3rd Harmonic"),
];

/// Which of the eight instruments is playing.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Kind {
    Tonewheel,
    Pipe,
    Accordion,
    Harmonica,
    Melodica,
    Cathedral,
    Combo,
    House,
}

impl Kind {
    fn from_value(value: f32) -> Self {
        match value.round() as i32 {
            1 => Self::Pipe,
            2 => Self::Accordion,
            3 => Self::Harmonica,
            4 => Self::Melodica,
            5 => Self::Cathedral,
            6 => Self::Combo,
            7 => Self::House,
            _ => Self::Tonewheel,
        }
    }

    /// Brings the instrument's default patch to the level reference at the default `level`.
    fn normalize(self) -> f32 {
        match self {
            Self::Tonewheel => 0.7008,
            Self::Pipe => 0.1512,
            Self::Accordion => 0.1444,
            Self::Harmonica => 0.8518,
            Self::Melodica => 0.5851,
            Self::Cathedral => 0.1422,
            Self::Combo => 0.8673,
            Self::House => 0.7055,
        }
    }

    /// Hertz of the vibrato: the scanner's rotation, a tremulant, a bellows shake, a throat,
    /// breath modulation into a melodica tube, or a transistor top-octave LFO.
    fn vibrato_hz(self) -> f32 {
        match self {
            Self::Tonewheel => 6.9,
            Self::Pipe => 5.3,
            Self::Accordion => 5.6,
            Self::Harmonica => 5.2,
            Self::Melodica => 5.4,
            Self::Cathedral => 4.9,
            Self::Combo => 6.4,
            Self::House => 5.8,
        }
    }

    /// Semitones of vibrato a fully raised modulation wheel adds.
    fn modulation(self) -> f32 {
        match self {
            Self::Harmonica => 0.6,
            Self::Melodica | Self::Combo => 0.35,
            Self::Cathedral => 0.22,
            Self::House => 0.25,
            _ => 0.3,
        }
    }

    /// Amplitude swing per semitone of vibrato: a scanner bends pitch alone, a tremulant and a
    /// shaken bellows move the wind.
    fn tremolo(self) -> f32 {
        match self {
            Self::Tonewheel | Self::House => 0.0,
            Self::Pipe => 0.8,
            Self::Cathedral => 0.65,
            Self::Combo => 0.35,
            Self::Accordion => 1.2,
            Self::Harmonica => 0.6,
            Self::Melodica => 0.95,
        }
    }
}

/// The groups a partial or a reed may belong to: the four drawbar groups, one for what the
/// instrument adds of its own (leakage, the musette reeds), and the percussion.
const GROUPS: usize = 6;
const G_SUB: u8 = 0;
const G_FOUNDATION: u8 = 1;
const G_UPPER: u8 = 2;
const G_MIXTURE: u8 = 3;
const G_AUX: u8 = 4;
const G_PERCUSSION: u8 = 5;

/// One drawbar: the wheel it reaches, in semitones from the key, the harmonic it stands for,
/// its share of its group and the group.
struct Drawbar {
    semitones: i32,
    harmonic: f32,
    weight: f32,
    group: u8,
}

/// 16', 5 1/3', 8', 4', 2 2/3', 2', 1 3/5', 1 1/3' and 1'.
const DRAWBARS: [Drawbar; WHEELS] = [
    Drawbar {
        semitones: -12,
        harmonic: 0.5,
        weight: 1.0,
        group: G_SUB,
    },
    Drawbar {
        semitones: 7,
        harmonic: 1.5,
        weight: 0.7,
        group: G_SUB,
    },
    Drawbar {
        semitones: 0,
        harmonic: 1.0,
        weight: 1.0,
        group: G_FOUNDATION,
    },
    Drawbar {
        semitones: 12,
        harmonic: 2.0,
        weight: 0.75,
        group: G_FOUNDATION,
    },
    Drawbar {
        semitones: 19,
        harmonic: 3.0,
        weight: 1.0,
        group: G_UPPER,
    },
    Drawbar {
        semitones: 24,
        harmonic: 4.0,
        weight: 0.8,
        group: G_UPPER,
    },
    Drawbar {
        semitones: 28,
        harmonic: 5.0,
        weight: 0.8,
        group: G_MIXTURE,
    },
    Drawbar {
        semitones: 31,
        harmonic: 6.0,
        weight: 0.7,
        group: G_MIXTURE,
    },
    Drawbar {
        semitones: 36,
        harmonic: 8.0,
        weight: 1.0,
        group: G_MIXTURE,
    },
];

/// Driving and driven teeth of the twelve gear pairs, C to B.
const GEARS: [(f32, f32); 12] = [
    (85.0, 104.0),
    (71.0, 82.0),
    (67.0, 73.0),
    (105.0, 108.0),
    (103.0, 100.0),
    (84.0, 77.0),
    (74.0, 64.0),
    (98.0, 80.0),
    (96.0, 74.0),
    (88.0, 64.0),
    (67.0, 46.0),
    (108.0, 70.0),
];
/// Tonewheels in the generator; the first is the C at MIDI 24.
const WHEEL_COUNT: i32 = 91;
/// The MIDI note one below the first wheel's.
const WHEEL_BASE: i32 = 23;
/// Revolutions a second of the generator's main shaft.
const SHAFT_HZ: f32 = 20.0;
/// No wheel may sound above this share of the sample rate when its key goes down.
const FOLD_LIMIT: f32 = 0.42;
/// Room left under the fold limit for vibrato to swing in.
const FOLD_MARGIN: f32 = 1.03;
/// A partial that a bend carries past the fold limit fades out between it and this share.
const GUARD_TOP: f32 = 0.45;

/// Hertz of tonewheel `wheel`, counted from one.
///
/// Seven octaves of wheels have 2 to 128 teeth and turn at their note's gear ratio; the top
/// seven have 192 teeth and borrow the gears of the notes a fourth below, which is why the
/// highest wheels are a little further from equal temperament than the rest.
fn wheel_hz(wheel: i32) -> f32 {
    let index = (wheel.clamp(1, WHEEL_COUNT) - 1) as usize;
    let (class, octave) = (index % 12, index / 12);
    if octave < 7 {
        let (driving, driven) = GEARS[class];
        SHAFT_HZ * driving / driven * (2_u32 << octave) as f32
    } else {
        let (driving, driven) = GEARS[(class + 5).min(11)];
        SHAFT_HZ * driving / driven * 192.0
    }
}

/// The wheel a key really gets when it asks for `wheel`: octaves down from past the top of the
/// generator, octaves up from under it, and further down while the wheel, `scale` times its own
/// frequency, would sound above `limit` hertz.
fn fold(mut wheel: i32, limit: f32, scale: f32) -> i32 {
    while wheel < 1 {
        wheel += 12;
    }
    while wheel > WHEEL_COUNT {
        wheel -= 12;
    }
    while wheel > 12 && wheel_hz(wheel) * scale > limit {
        wheel -= 12;
    }
    wheel
}

/// The generator's output filters: the highest wheels come out a little quieter.
fn taper(hertz: f32) -> f32 {
    1.0 / (1.0 + (hertz / 5_200.0).powi(2)).sqrt()
}

/// Level of the percussion against a fully drawn drawbar.
const PERCUSSION_LEVEL: f32 = 1.1;
/// Time constant of the percussion's fall: twenty decibels in about 180 ms.
const PERCUSSION_SECONDS: f32 = 0.078;
/// Leaked neighbours against a fully drawn drawbar: the wheel sharing the key wheel's bin,
/// four octaves away, and the wheels either side of it.
const LEAKAGE: [f32; 3] = [0.007, 0.004, 0.004];
/// Seconds over which a key's nine contacts close: the hardest touch, and what the softest adds.
const CONTACT_SECONDS: (f32, f32) = (0.0015, 0.003);
/// Seconds over which they open again.
const RELEASE_CONTACT_SECONDS: f32 = 0.0018;
/// A contact bounces twice after it first touches: when, in seconds, and how hard.
const BOUNCES: [(f32, f32); 2] = [(0.000_27, -0.5), (0.000_61, 0.22)];
/// Level of an opening contact against a closing one.
const RELEASE_CLICK: f32 = 0.45;
/// Level of a contact's click against the wheel it switches.
const CLICK_LEVEL: f32 = 6.0;
/// The voices' sum into the preamp.
const PREAMP: f32 = 0.35;
/// What the preamp's valve sits at with no signal, which is what makes its warmth uneven.
const BIAS: f32 = 0.08;
/// Seconds the scanner's taps sweep either side of their middle at full chorus.
const SCANNER_SECONDS: f32 = 0.000_45;

/// One rank of pipes: its drawbar group, its level, how far it is tuned from the Principal in
/// cents at full chorus, how far out on the chest it stands, and its harmonics as
/// `(multiple of the key's frequency, level)`.
///
/// The two eight-foot ranks are tuned as one: two pipes on one note a cent apart would take
/// seconds to swell and fade, a dozen decibels deep, and pipes that close pull each other
/// into step anyway.
struct Rank {
    group: u8,
    level: f32,
    cents: f32,
    spread: f32,
    harmonics: &'static [(f32, f32)],
}

/// Bourdon 16', Principal 8', Gedackt 8', Octave 4', Quint 2 2/3' and Superoctave 2'. A stopped
/// pipe has odd harmonics only.
const RANKS: [Rank; 6] = [
    Rank {
        group: G_SUB,
        level: 0.55,
        cents: -2.3,
        spread: 1.15,
        harmonics: &[(0.5, 1.0), (1.5, 0.13), (2.5, 0.03)],
    },
    Rank {
        group: G_FOUNDATION,
        level: 1.0,
        cents: 0.0,
        spread: 1.0,
        harmonics: &[
            (1.0, 1.0),
            (2.0, 0.55),
            (3.0, 0.38),
            (4.0, 0.22),
            (5.0, 0.15),
            (6.0, 0.09),
            (7.0, 0.06),
            (8.0, 0.04),
        ],
    },
    Rank {
        group: G_FOUNDATION,
        level: 0.6,
        cents: 0.0,
        spread: 0.85,
        harmonics: &[(1.0, 1.0), (3.0, 0.17), (5.0, 0.04)],
    },
    Rank {
        group: G_UPPER,
        level: 0.7,
        cents: 4.8,
        spread: 0.9,
        harmonics: &[
            (2.0, 1.0),
            (4.0, 0.5),
            (6.0, 0.3),
            (8.0, 0.16),
            (10.0, 0.08),
        ],
    },
    Rank {
        group: G_MIXTURE,
        level: 0.6,
        cents: -3.7,
        spread: 0.7,
        harmonics: &[(3.0, 1.0), (6.0, 0.4), (9.0, 0.18)],
    },
    Rank {
        group: G_MIXTURE,
        level: 0.7,
        cents: 6.7,
        spread: 0.6,
        harmonics: &[(4.0, 1.0), (8.0, 0.4), (12.0, 0.15)],
    },
];

/// Grand cathedral flue foundation: Sub-Bourdon/Contrebasse 16', Montre 8', and Prestant 4'.
/// The high Fourniture/Cymbale Plein Jeu mixture breaks back by octaves in the treble.
const CATHEDRAL_FLUES: [Rank; 3] = [
    Rank {
        group: G_SUB,
        level: 0.72,
        cents: -2.8,
        spread: 1.2,
        harmonics: &[(0.5, 1.0), (1.0, 0.28), (1.5, 0.22), (2.5, 0.07)],
    },
    Rank {
        group: G_FOUNDATION,
        level: 1.0,
        cents: 0.0,
        spread: 1.0,
        harmonics: &[
            (1.0, 1.0),
            (2.0, 0.62),
            (3.0, 0.44),
            (4.0, 0.28),
            (5.0, 0.17),
            (6.0, 0.11),
            (8.0, 0.06),
        ],
    },
    Rank {
        group: G_UPPER,
        level: 0.78,
        cents: 4.4,
        spread: 0.92,
        harmonics: &[
            (2.0, 1.0),
            (4.0, 0.58),
            (6.0, 0.34),
            (8.0, 0.18),
            (10.0, 0.09),
        ],
    },
];

const CATHEDRAL_MIXTURE_LOW: &[(f32, f32)] = &[
    (3.0, 0.72),
    (4.0, 0.85),
    (6.0, 0.65),
    (8.0, 0.52),
    (12.0, 0.32),
];
const CATHEDRAL_MIXTURE_MID: &[(f32, f32)] = &[
    (2.0, 0.65),
    (3.0, 0.78),
    (4.0, 0.68),
    (6.0, 0.48),
    (8.0, 0.28),
];
const CATHEDRAL_MIXTURE_HIGH: &[(f32, f32)] = &[
    (1.5, 0.55),
    (2.0, 0.72),
    (3.0, 0.58),
    (4.0, 0.42),
    (6.0, 0.22),
];

/// Level of the air noise at a pipe's mouth as it starts to speak.
const CHIFF: f32 = 9.0;
/// How far a pipe's upper harmonics overshoot while it finds its note, at full Key Click.
const PING: f32 = 1.6;
/// Wind lost for good per pipe's worth of demand, and what a pipe's worth arriving at once
/// takes before the regulator answers.
const SAG: (f32, f32) = (0.004, 0.009);
/// How far a pipe goes flat for the wind it has lost.
const SAG_PITCH: f32 = 0.035;

/// How bright a reed can get: the ratio of one harmonic to the one below it.
const MAX_REED_RATIO: f32 = 0.965;
/// The sine and the cosine of the angle every harmonic of a reed is turned by, which leans
/// its sawtooth-like series towards a pulse: a tongue lets air through for less than half of
/// its swing, and not the same way going as coming. Thirty degrees keeps the lean without the
/// needle of a peak a full pulse train has.
const REED_SKEW: (f32, f32) = (0.5, 0.866_025_4);
/// Samples between one look at a reed's brightness and the next.
const REED_TICK: u32 = 32;
/// Cents between the accordion's middle reeds at full chorus, at middle C.
const MUSETTE_CENTS: f32 = 36.0;
/// Level of the puff of air that starts a reed.
const CHUFF: f32 = 4.0;
/// Level of the breath around a harmonica's reed, and how much of it stays while the note
/// sounds.
const BREATH: (f32, f32) = (2.2, 0.1);
/// The reed into the harmonica's microphone.
const MICROPHONE: f32 = 0.3;
/// How much of what opening the hands adds is heard to one side.
const HAND_SPREAD: f32 = 0.3;
/// Hertz of the hands' flutter.
const HAND_HZ: f32 = 4.6;

/// `ln(2) / 12`: a semitone as a share of a frequency, for deviations small enough to add.
const SEMITONE: f32 = 0.057_762_265;

const SINE_SIZE: usize = 4_096;
/// A quarter turn of a 32-bit phase.
const QUARTER: u32 = 1 << 30;
/// Phase units in one turn.
const TURN: f32 = 4_294_967_296.0;

/// One cycle of a sine, read by a 32-bit phase with linear interpolation.
struct SineTable(Box<[f32; SINE_SIZE + 1]>);

impl SineTable {
    fn new() -> Self {
        let mut table = Box::new([0.0_f32; SINE_SIZE + 1]);
        for (index, value) in table.iter_mut().enumerate().take(SINE_SIZE) {
            *value = (std::f64::consts::TAU * index as f64 / SINE_SIZE as f64).sin() as f32;
        }
        Self(table)
    }

    #[inline]
    fn sin(&self, phase: u32) -> f32 {
        let index = (phase >> 20) as usize & (SINE_SIZE - 1);
        let fraction = (phase & 0x000f_ffff) as f32 * (1.0 / 1_048_576.0);
        let (here, next) = (self.0[index], self.0[index + 1]);
        here + (next - here) * fraction
    }

    #[inline]
    fn cos(&self, phase: u32) -> f32 {
        self.sin(phase.wrapping_add(QUARTER))
    }
}

/// Per-sample share of the way to a target that gets there in about `seconds`.
fn easing(sample_rate: f32, seconds: f32) -> f32 {
    1.0 - fall(sample_rate, seconds)
}

/// Per-sample factor of a fall with time constant `seconds`.
fn fall(sample_rate: f32, seconds: f32) -> f32 {
    (-1.0 / (sample_rate * seconds).max(1.0e-6)).exp()
}

/// Moves `now` towards `target`, and lands on it.
#[inline]
fn approach(now: &mut f32, target: f32, rate: f32) {
    let gap = target - *now;
    if gap.abs() < 1.0e-6 {
        *now = target;
    } else {
        *now += gap * rate;
    }
}

/// Zero for what has fallen too far to hear, so a decay ends instead of going denormal.
#[inline]
fn settle(value: f32) -> f32 {
    if value.abs() < 1.0e-9 { 0.0 } else { value }
}

/// Mixes every bit of `state` into every other.
fn scramble(mut state: u32) -> u32 {
    state ^= state >> 16;
    state = state.wrapping_mul(0x85eb_ca6b);
    state ^= state >> 13;
    state = state.wrapping_mul(0xc2b2_ae35);
    state ^ (state >> 16)
}

/// A note's own random numbers: the same key at the same moment always draws the same ones.
fn seed(pitch: f32, clock: u64) -> u32 {
    scramble(
        pitch.to_bits()
            ^ (clock as u32).wrapping_mul(0x9e37_79b9)
            ^ ((clock >> 32) as u32).wrapping_mul(0x7f4a_7c15)
            ^ 0x85eb_ca6b,
    ) | 1
}

fn shuffle(state: &mut u32) -> u32 {
    *state ^= *state << 13;
    *state ^= *state >> 17;
    *state ^= *state << 5;
    *state
}

/// The next draw in `0.0..1.0`.
fn unit(state: &mut u32) -> f32 {
    (shuffle(state) >> 8) as f32 / 16_777_216.0
}

/// One sine partial of a voice.
#[derive(Clone, Copy, Default)]
struct Partial {
    phase: u32,
    /// Frequency as a multiple of the voice's.
    ratio: f32,
    weight: f32,
    group: u8,
    /// How far out the partial stands, as a share of the voice's own spread.
    spread: f32,
    /// How early the partial speaks and how much pressure brightens it, zero to one.
    speech: f32,
    /// The harmonic of the key the partial stands for, for the display; zero hides it.
    shown: f32,
}

/// One free reed's series and where it is in it.
#[derive(Clone, Copy, Default)]
struct Reed {
    phase: u32,
    /// Frequency as a multiple of the voice's.
    ratio: f32,
    weight: f32,
    group: u8,
    pan: f32,
    /// The harmonic of the key this reed's fundamental is, for the display.
    shown: f32,
    /// Ratio of each harmonic to the one below, and that ratio to the power of `count`.
    tilt: f32,
    power: f32,
    /// Level of the harmonic after the last whole one, fading in as the band has room for it.
    top: f32,
    /// Whole harmonics under the band limit.
    count: u32,
    norm: f32,
}

/// What one voice adds to one sample.
#[derive(Clone, Copy, Default)]
struct Sounding {
    mid: f32,
    side: f32,
    /// Contact clicks, which reach the output through the instrument's own filter.
    click: f32,
    /// Wind the voice is taking.
    demand: f32,
}

struct Voice {
    envelope: Adsr,
    pitch: f32,
    hertz: f32,
    velocity: f32,
    gain: f32,
    /// How far the partials' own places are spread, and where the whole note sits.
    pan: f32,
    seat: f32,
    flow: f32,
    age: u32,

    count: usize,
    partials: [Partial; MAX_PARTIALS],

    reeds: usize,
    reed: [Reed; MAX_REEDS],

    /// The slow and the fast part of the note's speech, and the overshoot of the fast one.
    slow: f32,
    slow_rate: f32,
    fast: f32,
    ping: f32,
    ping_fall: f32,
    percussion: f32,
    percussion_fall: f32,
    /// Vibrato arriving once the note is settled.
    bloom: f32,
    bloom_wait: u32,
    bloom_step: f32,
    /// Pitch the note starts under and how far it stays under, as shares of its frequency.
    scoop: f32,
    scoop_fall: f32,
    droop: f32,

    /// Samples after the key moves at which each contact follows it.
    contact: [u32; WHEELS],
    click_age: u32,
    click_left: u32,
    click_scale: f32,

    noise: u32,
    burst: f32,
    burst_fall: f32,
    breath: f32,
    noise_gain: f32,
    noise_spread: f32,
    filter: Biquad,
}

impl Voice {
    fn new(sample_rate: f32) -> Self {
        let mut envelope = Adsr::new();
        envelope.set_sample_rate(sample_rate);
        Self {
            envelope,
            pitch: 69.0,
            hertz: 440.0,
            velocity: 0.0,
            gain: 0.0,
            pan: 0.0,
            seat: 0.0,
            flow: 0.0,
            age: 0,
            count: 0,
            partials: [Partial::default(); MAX_PARTIALS],
            reeds: 0,
            reed: [Reed::default(); MAX_REEDS],
            slow: 1.0,
            slow_rate: 1.0,
            fast: 1.0,
            ping: 0.0,
            ping_fall: 0.0,
            percussion: 0.0,
            percussion_fall: 0.0,
            bloom: 1.0,
            bloom_wait: 0,
            bloom_step: 0.0,
            scoop: 0.0,
            scoop_fall: 0.0,
            droop: 0.0,
            contact: [0; WHEELS],
            click_age: 0,
            click_left: 0,
            click_scale: 0.0,
            noise: 1,
            burst: 0.0,
            burst_fall: 0.0,
            breath: 0.0,
            noise_gain: 0.0,
            noise_spread: 0.0,
            filter: Biquad::default(),
        }
    }

    /// Adds a sine partial, if there is room for it. Without a `phase` it goes on from where
    /// the partial that had its place was.
    fn partial(&mut self, partial: Partial, phase: Option<u32>) {
        let Some(place) = self.partials.get_mut(self.count) else {
            return;
        };
        let phase = phase.unwrap_or(place.phase);
        *place = Partial { phase, ..partial };
        self.count += 1;
    }

    /// Adds a reed, if there is room for it, with the same rule for its `phase`.
    fn free_reed(&mut self, reed: Reed, phase: Option<u32>) {
        let Some(place) = self.reed.get_mut(self.reeds) else {
            return;
        };
        let phase = phase.unwrap_or(place.phase);
        *place = Reed { phase, ..reed };
        self.reeds += 1;
    }

    /// Sets the nine contacts moving, to close or to open over `seconds`.
    fn move_contacts(&mut self, random: &mut u32, seconds: f32, scale: f32, control: &Control) {
        let span = seconds * control.sample_rate;
        for contact in &mut self.contact {
            *contact = (unit(random) * span) as u32;
        }
        self.click_age = 0;
        self.click_left = (span as u32)
            .saturating_add(control.bounce[1])
            .saturating_add(2);
        self.click_scale = scale;
    }

    /// One sample of this voice.
    fn next(&mut self, control: &Control, sine: &SineTable) -> Sounding {
        if !self.envelope.is_active() {
            return Sounding::default();
        }
        let envelope = self.envelope.process();
        if self.bloom_wait > 0 {
            self.bloom_wait -= 1;
        } else if self.bloom < 1.0 {
            self.bloom = (self.bloom + self.bloom_step).min(1.0);
        }
        let bloom = self.bloom * self.bloom * (3.0 - 2.0 * self.bloom);
        let hertz =
            self.hertz * control.pitch * (1.0 + bloom * control.vibrato + self.scoop + self.droop);
        self.scoop = settle(self.scoop * self.scoop_fall);
        let base = hertz * control.step;
        self.slow += (1.0 - self.slow) * self.slow_rate;
        let amplitude = envelope * self.gain * (1.0 + bloom * control.tremolo);

        let (mut mid, mut side, mut click) = (0.0_f32, 0.0_f32, 0.0_f32);
        if self.count > 0 {
            let mut gains = control.dials.gains;
            gains[usize::from(G_PERCUSSION)] = self.percussion;
            self.percussion = settle(self.percussion * self.percussion_fall);
            self.fast += (1.0 - self.fast) * control.fast_rate;
            let fast = self.fast * (1.0 + self.ping);
            self.ping = settle(self.ping * self.ping_fall);
            let clicking = self.click_left > 0;
            let count = self.count.min(MAX_PARTIALS);
            for (index, partial) in self.partials[..count].iter_mut().enumerate() {
                let guard = ((control.guard_top - partial.ratio * hertz) * control.guard_scale)
                    .clamp(0.0, 1.0);
                partial.phase = partial.phase.wrapping_add((partial.ratio * base) as u32);
                let wave = sine.sin(partial.phase);
                let level = partial.weight
                    * gains[usize::from(partial.group) % GROUPS]
                    * (1.0 + control.dials.bright * partial.speech)
                    * guard;
                let value = wave * level * (self.slow + (fast - self.slow) * partial.speech);
                mid += value;
                side += value * partial.spread;
                if clicking && index < WHEELS {
                    let since = self.click_age.wrapping_sub(self.contact[index]);
                    let hit = if since == 0 {
                        1.0
                    } else if since == control.bounce[0] {
                        BOUNCES[0].1
                    } else if since == control.bounce[1] {
                        BOUNCES[1].1
                    } else {
                        0.0
                    };
                    // A contact switches its wheel on wherever the wheel is in its turn.
                    click += hit * level * (0.35 + 0.65 * wave.abs()).copysign(wave);
                }
            }
            if clicking {
                self.click_left -= 1;
                self.click_age = self.click_age.saturating_add(1);
            }
        }
        if self.reeds > 0 {
            if self.age.is_multiple_of(REED_TICK) {
                self.tune(control, hertz);
            }
            let (mut reed_mid, mut reed_side) = (0.0_f32, 0.0_f32);
            let reed_mix = control.dials.reed_mix;
            for reed in &mut self.reed[..self.reeds.min(MAX_REEDS)] {
                reed.phase = reed.phase.wrapping_add((reed.ratio * base) as u32);
                let (sin, cos) = (sine.sin(reed.phase), sine.cos(reed.phase));
                let last = reed.phase.wrapping_mul(reed.count);
                let (last_sin, last_cos) = (sine.sin(last), sine.cos(last));
                // The sum of `tilt^k e^(ik phase)` over the whole harmonics, in closed form:
                // `z (1 - z^n) / (1 - z)` with `z = tilt e^(i phase)`.
                let (real, imaginary) = (reed.tilt * cos, reed.tilt * sin);
                let (open_real, open_imaginary) =
                    (1.0 - reed.power * last_cos, -reed.power * last_sin);
                let over_real = real * open_real - imaginary * open_imaginary;
                let over_imaginary = real * open_imaginary + imaginary * open_real;
                let (under_real, under_imaginary) = (1.0 - real, -imaginary);
                let scale = 1.0 / (under_real * under_real + under_imaginary * under_imaginary);
                let series_real =
                    (over_real * under_real + over_imaginary * under_imaginary) * scale;
                let series_imaginary =
                    (over_imaginary * under_real - over_real * under_imaginary) * scale;
                // The next harmonic up, as much of it as the band has room for.
                let top_real = reed.top * (last_cos * cos - last_sin * sin);
                let top_imaginary = reed.top * (last_sin * cos + last_cos * sin);
                let group_gain = if reed.group == G_AUX {
                    control.dials.gains[usize::from(G_AUX)]
                } else {
                    control.dials.gains[usize::from(reed.group) % GROUPS] * reed_mix
                };
                let value = (REED_SKEW.0 * (series_real + top_real)
                    + REED_SKEW.1 * (series_imaginary + top_imaginary))
                    * reed.norm
                    * reed.weight
                    * group_gain;
                reed_mid += value;
                reed_side += value * reed.pan;
            }
            mid += reed_mid * self.slow;
            side += reed_side * self.slow;
        }

        if self.burst > 0.0 || self.breath > 0.0 {
            let white = shuffle(&mut self.noise) as i32 as f32 / 2_147_483_648.0;
            let level = (self.burst + self.breath) * self.noise_gain * control.click;
            let hiss = self.filter.process_sample(white) * level;
            self.burst = settle(self.burst * self.burst_fall);
            mid += hiss;
            side += hiss * self.noise_spread;
        }

        self.age = self.age.wrapping_add(1);
        Sounding {
            mid: mid * amplitude,
            side: (side * self.pan + mid * self.seat) * amplitude,
            click: click * self.gain * self.click_scale * control.click * CLICK_LEVEL,
            demand: envelope * self.flow,
        }
    }

    /// Sets each reed's series for the pitch and the pressure it is under now.
    fn tune(&mut self, control: &Control, hertz: f32) {
        let pressure = (self.velocity * control.pressure).clamp(0.0, 1.0);
        let roll = (control.dials.roll * (0.55 + 0.75 * pressure)).max(1.0);
        for reed in &mut self.reed[..self.reeds.min(MAX_REEDS)] {
            let frequency = (reed.ratio * hertz).max(1.0e-3);
            let tilt = (-frequency / roll).exp().clamp(0.02, MAX_REED_RATIO);
            let harmonics = (control.limit / frequency).clamp(0.0, 4_000.0);
            let whole = harmonics.floor();
            let guard = ((control.guard_top - frequency) * control.guard_scale).clamp(0.0, 1.0);
            reed.count = whole as u32;
            reed.tilt = tilt;
            reed.power = settle(tilt.powf(whole));
            reed.top = settle(reed.power * tilt * (harmonics - whole));
            reed.norm = (1.0 - tilt * tilt).sqrt() / tilt * guard;
        }
    }
}

/// What the smoothed controls are, or are heading for.
#[derive(Clone, Copy)]
struct Dials {
    gains: [f32; GROUPS],
    drive: f32,
    chorus: f32,
    /// How much the wind brightens a pipe's upper harmonics.
    bright: f32,
    /// Balance of lingual reeds or divide-down staircase tabs against flue/flute partials.
    reed_mix: f32,
    /// Hertz over which a reed's harmonics fall by a factor of `e`, under full pressure.
    roll: f32,
    /// How far the hands around the harmonica are open (or mouthpiece / reed-filter blend).
    cup: f32,
    width: f32,
    /// Semitones of vibrato.
    vibrato: f32,
}

impl Dials {
    const REST: Self = Self {
        gains: [0.0; GROUPS],
        drive: 0.0,
        chorus: 0.0,
        bright: 0.0,
        reed_mix: 1.0,
        roll: 1_000.0,
        cup: 0.0,
        width: 0.0,
        vibrato: 0.0,
    };
}

/// What every voice reads each sample.
struct Control {
    kind: Kind,
    sample_rate: f32,
    /// Phase units per hertz.
    step: f32,
    /// Hertz no partial is started above, and where one bent past it has faded to nothing.
    limit: f32,
    guard_top: f32,
    guard_scale: f32,
    smoothing: f32,
    fast_rate: f32,
    percussion_fall: f32,
    scoop_fall: f32,
    /// Samples after a contact touches at which it bounces.
    bounce: [u32; 2],
    dials: Dials,
    /// Factor on every voice's frequency: the bend, and a sagging wind.
    pitch: f32,
    /// This sample's vibrato, as a share of frequency, and of amplitude.
    vibrato: f32,
    tremolo: f32,
    /// Bellows pressure: the expression pedal, smoothed.
    pressure: f32,
    click: f32,
}

/// The preamp's curve at one setting of Drive.
#[derive(Clone, Copy)]
struct Shaper {
    drive: f32,
    gain: f32,
    makeup: f32,
}

impl Shaper {
    fn new(drive: f32) -> Self {
        // All but straight with the control down, and well into the curve with it up.
        let drive = drive.clamp(0.0, 1.0);
        let gain = 0.1 + 1.6 * drive + 1.3 * drive * drive;
        Self {
            drive,
            gain,
            makeup: gain.powf(-0.75),
        }
    }
}

/// A polyphonic, stereo tonewheel organ, pipe organ, accordion and harmonica.
pub struct Organ {
    params: ParamBank,
    voices: Vec<Voice>,
    allocator: VoiceAllocator,
    sine: SineTable,
    kind: Kind,
    control: Control,
    target: Dials,
    bend: f32,
    bend_now: f32,
    bend_rate: f32,
    modulation: f32,
    channel_volume: f32,
    expression: f32,
    output_gain: f32,
    target_gain: f32,
    /// Samples rendered since the last reset: the angle every tonewheel has turned through.
    clock: u64,
    lfo: u32,
    lfo_step: u32,
    tremolo: f32,
    hand: u32,
    hand_step: u32,

    click_filter: Biquad,
    shaper: Shaper,
    bias: f32,
    dc_in: f32,
    dc_out: f32,
    dc_keep: f32,
    scanner: Vec<f32>,
    scanner_at: usize,
    scanner_span: f32,

    wind: f32,
    wind_rate: f32,
    demand: f32,
    demand_slow: f32,
    demand_rate: f32,

    /// The accordion's reed-block resonances, for the mid and the side signal.
    formants: [[Biquad; 3]; 2],
    /// The harmonica's hands, closed and open.
    cup: [[Biquad; 3]; 2],
    /// The melodica's flexible table hose and direct short mouthpiece resonances.
    melodica: [[Biquad; 3]; 2],
    /// Conical brass shallot flare and stone-vault warmth for the cathedral organ.
    cathedral: [[Biquad; 3]; 2],
    /// Parallel warm Flute and nasal RC Reed/Booster filters for the 60s combo organ.
    combo_flute: [[Biquad; 3]; 2],
    combo_reed: [[Biquad; 3]; 2],
    /// Club sub-weight and low-mid clarity shaping for the 90s house organ.
    house: [[Biquad; 3]; 2],
    observer: Observer,
}

impl Default for Organ {
    fn default() -> Self {
        Self::new()
    }
}

fn chain(filters: &mut [Biquad; 3], input: f32) -> f32 {
    filters
        .iter_mut()
        .fold(input, |sample, filter| filter.process_sample(sample))
}

impl Organ {
    /// Stable plugin ID stored in project files.
    pub const ID: &'static str = "auris.physical.organ";

    /// Creates a tonewheel organ with second-harmonic percussion and sixteen-note polyphony.
    pub fn new() -> Self {
        let mut organ = Self {
            params: ParamBank::new(descriptors()),
            voices: Vec::new(),
            allocator: VoiceAllocator::new(),
            sine: SineTable::new(),
            kind: Kind::Tonewheel,
            control: Control {
                kind: Kind::Tonewheel,
                sample_rate: 48_000.0,
                step: TURN / 48_000.0,
                limit: FOLD_LIMIT * 48_000.0,
                guard_top: GUARD_TOP * 48_000.0,
                guard_scale: 1.0 / ((GUARD_TOP - FOLD_LIMIT) * 48_000.0),
                smoothing: 1.0,
                fast_rate: 1.0,
                percussion_fall: 0.0,
                scoop_fall: 0.0,
                bounce: [1, 2],
                dials: Dials::REST,
                pitch: 1.0,
                vibrato: 0.0,
                tremolo: 0.0,
                pressure: 1.0,
                click: 0.0,
            },
            target: Dials::REST,
            bend: 0.0,
            bend_now: 0.0,
            bend_rate: 1.0,
            modulation: 0.0,
            channel_volume: 1.0,
            expression: 1.0,
            output_gain: 1.0,
            target_gain: 1.0,
            clock: 0,
            lfo: 0,
            lfo_step: 0,
            tremolo: 0.0,
            hand: 0,
            hand_step: 0,
            click_filter: Biquad::default(),
            shaper: Shaper::new(0.0),
            bias: BIAS.tanh(),
            dc_in: 0.0,
            dc_out: 0.0,
            dc_keep: 0.0,
            scanner: Vec::new(),
            scanner_at: 0,
            scanner_span: 0.0,
            wind: 1.0,
            wind_rate: 1.0,
            demand: 0.0,
            demand_slow: 0.0,
            demand_rate: 1.0,
            formants: [[Biquad::default(); 3]; 2],
            cup: [[Biquad::default(); 3]; 2],
            melodica: [[Biquad::default(); 3]; 2],
            cathedral: [[Biquad::default(); 3]; 2],
            combo_flute: [[Biquad::default(); 3]; 2],
            combo_reed: [[Biquad::default(); 3]; 2],
            house: [[Biquad::default(); 3]; 2],
            observer: Observer::default(),
        };
        organ.set_rate(48_000.0);
        organ.refresh();
        organ.settle_controls();
        organ
    }

    /// Everything that follows from the sample rate and nothing else.
    fn set_rate(&mut self, sample_rate: f32) {
        let control = &mut self.control;
        control.sample_rate = sample_rate;
        control.step = TURN / sample_rate;
        control.limit = FOLD_LIMIT * sample_rate;
        control.guard_top = GUARD_TOP * sample_rate;
        control.guard_scale = 1.0 / ((GUARD_TOP - FOLD_LIMIT) * sample_rate);
        control.smoothing = easing(sample_rate, 0.008);
        control.fast_rate = easing(sample_rate, 0.004);
        control.percussion_fall = fall(sample_rate, PERCUSSION_SECONDS);
        control.scoop_fall = fall(sample_rate, 0.04);
        control.bounce = [
            ((BOUNCES[0].0 * sample_rate) as u32).max(1),
            ((BOUNCES[1].0 * sample_rate) as u32).max(2),
        ];
        self.bend_rate = easing(sample_rate, 0.002);
        self.wind_rate = easing(sample_rate, 0.03);
        self.demand_rate = easing(sample_rate, 0.15);
        self.dc_keep = (-std::f32::consts::TAU * 20.0 / sample_rate).exp();
        self.scanner_span = SCANNER_SECONDS * sample_rate;
        self.hand_step = (HAND_HZ * control.step) as u32;

        let rate = f64::from(sample_rate);
        self.click_filter = Biquad::new(BiquadCoefficients::bandpass(rate, 2_800.0, 0.8));
        let reed_block = [
            BiquadCoefficients::peaking(rate, 900.0, 1.3, 5.0),
            BiquadCoefficients::peaking(rate, 2_400.0, 1.6, 6.0),
            BiquadCoefficients::lowpass(rate, 6_500.0, 0.7),
        ];
        self.formants = [reed_block.map(Biquad::new), reed_block.map(Biquad::new)];
        self.cup = [
            [
                BiquadCoefficients::peaking(rate, 650.0, 2.0, 9.0),
                BiquadCoefficients::peaking(rate, 1_600.0, 2.4, 8.0),
                BiquadCoefficients::lowpass(rate, 3_000.0, 0.8),
            ]
            .map(Biquad::new),
            [
                BiquadCoefficients::peaking(rate, 850.0, 1.5, 5.0),
                BiquadCoefficients::peaking(rate, 2_200.0, 2.0, 7.0),
                BiquadCoefficients::lowpass(rate, 6_000.0, 0.7),
            ]
            .map(Biquad::new),
        ];
        self.melodica = [
            // Flexible corrugated table tube: warm hollow nasal resonances and rolled-off top.
            [
                BiquadCoefficients::peaking(rate, 760.0, 1.7, 5.5),
                BiquadCoefficients::peaking(rate, 1_820.0, 2.1, 6.5),
                BiquadCoefficients::lowpass(rate, 4_600.0, 0.75),
            ]
            .map(Biquad::new),
            // Short direct mouthpiece and shallow ABS plastic chamber: crisp, intimate presence.
            [
                BiquadCoefficients::peaking(rate, 1_180.0, 1.4, 4.5),
                BiquadCoefficients::peaking(rate, 2_850.0, 1.8, 6.0),
                BiquadCoefficients::lowpass(rate, 8_400.0, 0.72),
            ]
            .map(Biquad::new),
        ];
        let cathedral_voicing = [
            BiquadCoefficients::peaking(rate, 145.0, 0.85, 2.4),
            BiquadCoefficients::peaking(rate, 1_280.0, 1.25, 3.6),
            BiquadCoefficients::lowpass(rate, 9_200.0, 0.72),
        ];
        self.cathedral = [
            cathedral_voicing.map(Biquad::new),
            cathedral_voicing.map(Biquad::new),
        ];
        let combo_flute_voicing = [
            BiquadCoefficients::peaking(rate, 420.0, 1.0, 2.5),
            BiquadCoefficients::lowpass(rate, 1_850.0, 0.78),
            BiquadCoefficients::lowpass(rate, 4_200.0, 0.70),
        ];
        self.combo_flute = [
            combo_flute_voicing.map(Biquad::new),
            combo_flute_voicing.map(Biquad::new),
        ];
        let combo_reed_voicing = [
            BiquadCoefficients::highpass(rate, 240.0, 0.75),
            BiquadCoefficients::peaking(rate, 1_360.0, 1.7, 6.0),
            BiquadCoefficients::peaking(rate, 2_950.0, 1.9, 5.2),
        ];
        self.combo_reed = [
            combo_reed_voicing.map(Biquad::new),
            combo_reed_voicing.map(Biquad::new),
        ];
        let house_voicing = [
            BiquadCoefficients::peaking(rate, 92.0, 0.85, 2.2),
            BiquadCoefficients::peaking(rate, 360.0, 1.15, -2.4),
            BiquadCoefficients::lowpass(rate, 10_500.0, 0.72),
        ];
        self.house = [
            house_voicing.map(Biquad::new),
            house_voicing.map(Biquad::new),
        ];
    }

    /// Reads the parameters and the controllers into where the controls are heading.
    fn refresh(&mut self) {
        let kind = Kind::from_value(self.params.at(P_INSTRUMENT));
        if kind != self.kind {
            // Another instrument is another set of voices: none of the old ones can go on.
            self.kind = kind;
            self.control.kind = kind;
            self.hush();
        }
        // A drawbar's nine positions are about three decibels apart.
        let law = |value: f32| value * value.sqrt();
        let (sub, foundation, upper, mixture) = (
            self.params.at(P_SUB),
            self.params.at(P_FOUNDATION),
            self.params.at(P_UPPER),
            self.params.at(P_MIXTURE),
        );
        let (drive, chorus) = (self.params.at(P_DRIVE), self.params.at(P_CHORUS));
        let mut target = Dials {
            gains: [
                law(sub),
                law(foundation),
                law(upper),
                law(mixture),
                0.0,
                0.0,
            ],
            drive,
            chorus,
            width: self.params.at(P_WIDTH),
            vibrato: self.params.at(P_VIBRATO) + self.modulation * kind.modulation(),
            ..Dials::REST
        };
        match kind {
            Kind::Tonewheel => target.gains[usize::from(G_AUX)] = 1.0,
            // The default Drive is the wind the pipes were voiced on.
            Kind::Pipe => target.bright = (drive - 0.2) * 1.5,
            Kind::Accordion => {
                target.gains[usize::from(G_SUB)] *= 0.8;
                target.gains[usize::from(G_UPPER)] *= 0.7;
                // The outer middle reeds come in with the first quarter of the chorus.
                target.gains[usize::from(G_AUX)] = law(foundation) * (chorus * 4.0).min(1.0) * 0.8;
                target.roll = 700.0 + 1_300.0 * mixture + 1_100.0 * drive;
            }
            Kind::Harmonica => {
                target.gains[usize::from(G_SUB)] = 0.35 * sub * sub;
                target.roll = 600.0 + 1_400.0 * mixture + 500.0 * drive;
                target.cup = 0.85 * upper;
            }
            Kind::Melodica => {
                target.gains[usize::from(G_SUB)] = 0.22 * sub * sub;
                target.gains[usize::from(G_AUX)] = law(foundation) * (chorus * 2.5).min(1.0) * 0.32;
                target.roll = 900.0 + 1_700.0 * mixture + 900.0 * drive;
                target.cup = upper;
            }
            Kind::Cathedral => {
                // Drive brings the brass Bombarde, Trompette and Clairon lingual reeds forward
                // from a pure Plein Jeu flue registration into a blazing Grand Choeur tutti.
                target.bright = (drive - 0.15) * 1.1;
                target.reed_mix = 0.22 + 1.05 * drive;
                target.roll = 1_150.0 + 2_300.0 * drive + 1_350.0 * mixture;
            }
            Kind::Combo => {
                // Drive sweeps from the warm Vox Flute voice to the nasal RC Reed / Farfisa
                // Multi-Tone Booster tabs; Chorus layers dual-generator ensemble drift.
                target.bright = 0.35 * drive;
                target.reed_mix = 0.38 + 0.78 * drive;
                target.gains[usize::from(G_AUX)] =
                    (0.65 * law(foundation) + 0.45 * law(upper)) * (chorus * 2.2).min(1.0) * 0.34;
                target.roll = 1_350.0 + 2_400.0 * mixture + 1_850.0 * drive;
                target.cup = (0.28 + 0.72 * drive).clamp(0.0, 1.0);
            }
            Kind::House => {
                // Stereo 90s ensemble chorus widens the chord harmonics while leaving the 16'
                // sub-bass dead-centre mono.
                target.bright = 0.4 * drive;
                target.gains[usize::from(G_AUX)] =
                    (0.55 * law(foundation) + 0.55 * law(upper)) * chorus * 0.42;
            }
        }
        self.target = target;
        self.tremolo = kind.tremolo();
        self.lfo_step = (kind.vibrato_hz() * self.control.step) as u32;
        self.control.click = self.params.at(P_CLICK);
        self.target_gain = db_to_gain(self.params.at(P_LEVEL))
            * self.expression
            * self.channel_volume
            * kind.normalize();
        let (attack, release) = (self.params.at(P_ATTACK), self.params.at(P_RELEASE));
        for voice in &mut self.voices {
            voice.envelope.set_adsr(attack, 0.0, 1.0, release);
        }
    }

    /// Puts every smoothed control where it is heading.
    fn settle_controls(&mut self) {
        self.control.dials = self.target;
        self.control.pressure = self.expression;
        self.bend_now = self.bend;
        self.output_gain = self.target_gain;
    }

    /// Stops every voice and empties everything that rings.
    fn hush(&mut self) {
        for voice in &mut self.voices {
            voice.envelope.silence();
        }
        self.allocator.clear();
        self.scanner.fill(0.0);
        self.scanner_at = 0;
        self.click_filter.reset();
        for filter in self
            .formants
            .iter_mut()
            .chain(&mut self.cup)
            .chain(&mut self.melodica)
            .chain(&mut self.cathedral)
            .chain(&mut self.combo_flute)
            .chain(&mut self.combo_reed)
            .chain(&mut self.house)
            .flatten()
        {
            filter.reset();
        }
        (self.dc_in, self.dc_out) = (0.0, 0.0);
        (self.wind, self.demand, self.demand_slow) = (1.0, 0.0, 0.0);
    }

    fn note_on(&mut self, key: u8, pitch: f32, velocity: f32) {
        let velocity = finite_or(velocity, 1.0).clamp(0.0, 1.0);
        let pitch = crate::params::sounding_pitch(key, pitch).clamp(-12.0, 140.0);
        // Percussion sounds on the first key of a phrase: it waits for every key to be let go.
        let armed = !self
            .allocator
            .slots()
            .iter()
            .any(|slot| slot.state == VoiceState::Held);
        let Some(assignment) = self.allocator.note_on(key, velocity) else {
            return;
        };
        self.strike(assignment.index, pitch, velocity, assignment.stolen, armed);
    }

    /// Sets voice `index` up for a note. A stolen voice keeps where its partials are in their
    /// cycles, so that what it was sounding turns into the new note without a step.
    fn strike(&mut self, index: usize, pitch: f32, velocity: f32, stolen: bool, armed: bool) {
        let (control, clock, bend) = (&self.control, self.clock, self.bend);
        let sample_rate = control.sample_rate;
        let percussion = self.params.at(P_PERCUSSION).round() as i32;
        let (chorus, drive, click) = (
            self.params.at(P_CHORUS),
            self.params.at(P_DRIVE),
            self.params.at(P_CLICK),
        );
        let Some(voice) = self.voices.get_mut(index) else {
            return;
        };
        let mut random = seed(pitch, clock);
        let hertz = pitch_to_hz(pitch);
        let key = pitch.round() as i32;
        let low = ((72.0 - pitch) / 48.0).clamp(0.0, 1.0);
        voice.pitch = pitch;
        voice.hertz = hertz;
        voice.velocity = velocity;
        voice.age = 0;
        voice.count = 0;
        voice.reeds = 0;
        voice.pan = 0.0;
        voice.seat = 0.0;
        voice.flow = 0.0;
        (voice.slow, voice.slow_rate, voice.fast) = (1.0, 1.0, 1.0);
        (voice.ping, voice.percussion) = (0.0, 0.0);
        voice.percussion_fall = control.percussion_fall;
        (voice.bloom, voice.bloom_wait) = (1.0, 0);
        (voice.scoop, voice.droop) = (0.0, 0.0);
        voice.scoop_fall = control.scoop_fall;
        (voice.click_left, voice.click_scale) = (0, 0.0);
        (voice.burst, voice.breath, voice.noise_spread) = (0.0, 0.0, 0.0);
        voice.noise = shuffle(&mut random) | 1;
        if !stolen {
            voice.filter.reset();
        }
        let rate = f64::from(sample_rate);
        // A fresh voice starts each partial where `fresh` says; a stolen one goes on from
        // where it is.
        let fresh = |phase: u32| (!stolen).then_some(phase);

        match control.kind {
            Kind::Tonewheel => {
                // A key between two semitones plays its nearest wheels, retuned.
                let detune = ((pitch - key as f32) / 12.0).exp2();
                let scale = detune * (bend / 12.0).exp2() * FOLD_MARGIN;
                let turned = |wheel: i32| {
                    let turns = f64::from(wheel_hz(wheel)) * clock as f64 / rate;
                    (turns.fract() * f64::from(TURN)) as u32
                };
                let own = key - WHEEL_BASE;
                for drawbar in &DRAWBARS {
                    let wheel = fold(own + drawbar.semitones, control.limit, scale);
                    let wheel_hertz = wheel_hz(wheel) * detune;
                    voice.partial(
                        Partial {
                            ratio: wheel_hertz / hertz,
                            weight: drawbar.weight * taper(wheel_hertz),
                            group: drawbar.group,
                            shown: drawbar.harmonic,
                            ..Partial::default()
                        },
                        fresh(turned(wheel)),
                    );
                }
                let (semitones, harmonic) = if percussion == 2 {
                    (19, 3.0)
                } else {
                    (12, 2.0)
                };
                let wheel = fold(own + semitones, control.limit, scale);
                let wheel_hertz = wheel_hz(wheel) * detune;
                voice.partial(
                    Partial {
                        ratio: wheel_hertz / hertz,
                        weight: PERCUSSION_LEVEL * taper(wheel_hertz),
                        group: G_PERCUSSION,
                        shown: harmonic,
                        ..Partial::default()
                    },
                    fresh(turned(wheel)),
                );
                if armed && percussion != 0 {
                    voice.percussion = 0.45 + 0.55 * velocity;
                }
                let own = fold(own, control.limit, scale);
                let shared = if own + 48 <= WHEEL_COUNT {
                    own + 48
                } else {
                    own - 48
                };
                for (wheel, level) in [shared, own + 1, own - 1].into_iter().zip(LEAKAGE) {
                    let wheel = fold(wheel, control.limit, scale);
                    voice.partial(
                        Partial {
                            ratio: wheel_hz(wheel) * detune / hertz,
                            weight: level,
                            group: G_AUX,
                            ..Partial::default()
                        },
                        fresh(turned(wheel)),
                    );
                }
                let seconds = CONTACT_SECONDS.0 + CONTACT_SECONDS.1 * (1.0 - velocity);
                voice.move_contacts(&mut random, seconds, 1.0, control);
                // An organ key is a switch; a little of the touch is kept for the player.
                voice.gain = velocity.powf(0.35);
                voice.seat = ((pitch - 66.0) / 30.0).clamp(-1.0, 1.0) * 0.15;
            }
            Kind::Pipe => {
                // No rank is tuned quite to the next, and no note's pipes quite like another's.
                let mut stray = [0.0_f32; GROUPS];
                for cents in &mut stray {
                    *cents = (unit(&mut random) - 0.5) * 1.2 * chorus;
                }
                // Pipes that sound the same harmonic start it together, so a note is as loud
                // each time it is played; what their tuning does to it comes after.
                let together = shuffle(&mut random);
                for rank in &RANKS {
                    let cents = rank.cents * chorus + stray[usize::from(rank.group) % GROUPS];
                    let tuning = (cents / 1_200.0).exp2();
                    for &(harmonic, level) in rank.harmonics {
                        let speech = ((2.0 * harmonic).log2() / 4.0).clamp(0.0, 1.0);
                        voice.partial(
                            Partial {
                                phase: 0,
                                ratio: harmonic * tuning,
                                weight: rank.level * level,
                                group: rank.group,
                                spread: rank.spread,
                                speech,
                                shown: harmonic,
                            },
                            fresh(scramble(together ^ (2.0 * harmonic) as u32)),
                        );
                    }
                }
                // The chest is split: C, D, E... stand to the left and C♯, D♯, F... to the
                // right, with the largest pipes outermost.
                let chest = if key.rem_euclid(2) == 0 { -1.0 } else { 1.0 };
                let outward = ((84.0 - pitch) / 60.0).clamp(0.0, 1.0);
                voice.pan = chest * (0.22 + 0.5 * outward);
                voice.flow = 0.4 + 1.2 * low;
                (voice.slow, voice.fast) = (0.0, 0.0);
                voice.slow_rate = easing(sample_rate, 0.012 + 0.035 * low);
                voice.ping = PING * click * (0.6 + 0.8 * drive);
                voice.ping_fall = fall(sample_rate, 0.012 + 0.02 * low);
                voice.burst = 1.0;
                voice.burst_fall = fall(sample_rate, 0.014 + 0.03 * low);
                voice.noise_gain = CHIFF * (0.6 + 0.8 * drive);
                voice.noise_spread = 1.0;
                let mouth = (2.6 * hertz).clamp(250.0, 0.3 * sample_rate);
                voice
                    .filter
                    .set_coefficients(BiquadCoefficients::bandpass(rate, mouth, 3.0));
                voice.gain = velocity.powf(0.3);
            }
            Kind::Accordion => {
                // Low reeds are tuned further apart in cents, so the beat keeps its pace.
                let cents = MUSETTE_CENTS * chorus * ((60.0 - pitch) / 36.0).exp2().clamp(0.5, 2.0);
                let reeds = [
                    (1.0, 1.0, G_FOUNDATION, 0.0, 1.0),
                    ((cents / 1_200.0).exp2(), 0.8, G_AUX, 0.6, 1.0),
                    ((-0.86 * cents / 1_200.0).exp2(), 0.8, G_AUX, -0.6, 1.0),
                    (0.5 * (-1.5_f32 / 1_200.0).exp2(), 0.9, G_SUB, -0.22, 0.5),
                    (2.0 * (1.8_f32 / 1_200.0).exp2(), 0.6, G_UPPER, 0.22, 2.0),
                ];
                for (ratio, weight, group, pan, shown) in reeds {
                    let reed = Reed {
                        ratio,
                        weight,
                        group,
                        pan,
                        shown,
                        ..Reed::default()
                    };
                    voice.free_reed(reed, fresh(shuffle(&mut random)));
                }
                voice.pan = 1.0;
                voice.seat = ((pitch - 64.0) / 32.0).clamp(-1.0, 1.0) * 0.12;
                voice.slow = 0.0;
                voice.slow_rate = easing(sample_rate, 0.008 + 0.018 * low);
                // A free reed goes a little flat as it is blown harder.
                voice.droop = -0.002 * velocity;
                voice.burst = 1.0;
                voice.burst_fall = fall(sample_rate, 0.008);
                voice.noise_gain = CHUFF;
                voice
                    .filter
                    .set_coefficients(BiquadCoefficients::bandpass(rate, 2_200.0, 1.0));
                voice.gain = velocity;
            }
            Kind::Harmonica => {
                for (ratio, group) in [(1.0, G_FOUNDATION), (0.5, G_SUB)] {
                    let reed = Reed {
                        ratio,
                        weight: 1.0,
                        group,
                        shown: ratio,
                        ..Reed::default()
                    };
                    voice.free_reed(reed, fresh(shuffle(&mut random)));
                }
                voice.slow = 0.0;
                voice.slow_rate = easing(sample_rate, 0.012);
                // The reed starts under its note and is pulled up onto it.
                voice.scoop = -(0.010 + 0.018 * velocity);
                voice.droop = -0.0035 * velocity;
                voice.bloom = 0.0;
                voice.bloom_wait = (0.12 * sample_rate) as u32;
                voice.bloom_step = 1.0 / (0.25 * sample_rate).max(1.0);
                voice.burst = 1.0;
                voice.burst_fall = fall(sample_rate, 0.03);
                voice.breath = BREATH.1;
                voice.noise_gain = BREATH.0;
                voice
                    .filter
                    .set_coefficients(BiquadCoefficients::bandpass(rate, 1_900.0, 0.7));
                voice.gain = velocity;
            }
            Kind::Melodica => {
                let cents = 7.5 * chorus * ((60.0 - pitch) / 36.0).exp2().clamp(0.6, 1.6);
                for (ratio, weight, group, pan, shown) in [
                    (1.0, 1.0, G_FOUNDATION, 0.0, 1.0),
                    ((cents / 1_200.0).exp2(), 0.75, G_AUX, 0.42, 1.0),
                    (0.5, 0.85, G_SUB, -0.14, 0.5),
                ] {
                    let reed = Reed {
                        ratio,
                        weight,
                        group,
                        pan,
                        shown,
                        ..Reed::default()
                    };
                    voice.free_reed(reed, fresh(shuffle(&mut random)));
                }
                voice.pan = 0.65;
                voice.seat = ((pitch - 65.0) / 28.0).clamp(-1.0, 1.0) * 0.18;
                voice.flow = 0.35 + 0.35 * low;
                voice.slow = 0.0;
                voice.slow_rate = easing(sample_rate, 0.006 + 0.010 * low);
                voice.scoop = -(0.0022 + 0.0038 * velocity);
                voice.droop = -0.0014 * velocity;
                voice.bloom = 0.0;
                voice.bloom_wait = (0.09 * sample_rate) as u32;
                voice.bloom_step = 1.0 / (0.20 * sample_rate).max(1.0);
                // Tongued breath puff and plastic pallet-valve lift transient.
                voice.burst = 1.0;
                voice.burst_fall = fall(sample_rate, 0.009);
                voice.breath = 0.06;
                voice.noise_gain = 2.6;
                voice.noise_spread = 0.25;
                voice
                    .filter
                    .set_coefficients(BiquadCoefficients::bandpass(rate, 2_550.0, 1.1));
                voice.gain = velocity.powf(0.75);
            }
            Kind::Cathedral => {
                // Grand Plein Jeu flue ranks plus Bombarde 16', Trompette 8' and Clairon 4'
                // lingual brass reeds, with keyboard mixture breaks in the upper octaves.
                let mut stray = [0.0_f32; GROUPS];
                for cents in &mut stray {
                    *cents = (unit(&mut random) - 0.5) * 1.5 * chorus;
                }
                let together = shuffle(&mut random);
                for rank in &CATHEDRAL_FLUES {
                    let cents = rank.cents * chorus + stray[usize::from(rank.group) % GROUPS];
                    let tuning = (cents / 1_200.0).exp2();
                    for &(harmonic, level) in rank.harmonics {
                        let speech = ((2.0 * harmonic).log2() / 4.0).clamp(0.0, 1.0);
                        voice.partial(
                            Partial {
                                phase: 0,
                                ratio: harmonic * tuning,
                                weight: rank.level * level,
                                group: rank.group,
                                spread: rank.spread,
                                speech,
                                shown: harmonic,
                            },
                            fresh(scramble(together ^ (2.0 * harmonic) as u32)),
                        );
                    }
                }
                let mixture_harmonics = if pitch < 72.0 {
                    CATHEDRAL_MIXTURE_LOW
                } else if pitch < 84.0 {
                    CATHEDRAL_MIXTURE_MID
                } else {
                    CATHEDRAL_MIXTURE_HIGH
                };
                let mix_cents = 5.8 * chorus + stray[usize::from(G_MIXTURE)];
                let mix_tuning = (mix_cents / 1_200.0).exp2();
                for &(harmonic, level) in mixture_harmonics {
                    let speech = ((2.0 * harmonic).log2() / 4.0).clamp(0.0, 1.0);
                    voice.partial(
                        Partial {
                            phase: 0,
                            ratio: harmonic * mix_tuning,
                            weight: 0.72 * level,
                            group: G_MIXTURE,
                            spread: 0.68,
                            speech,
                            shown: harmonic,
                        },
                        fresh(scramble(together ^ (4.0 * harmonic) as u32 ^ 0x51a7)),
                    );
                }
                let chest = if key.rem_euclid(2) == 0 { -1.0 } else { 1.0 };
                let reed_cents = 3.2 * chorus;
                for (ratio, weight, group, pan, shown) in [
                    (
                        (reed_cents / 1_200.0).exp2(),
                        0.82,
                        G_FOUNDATION,
                        0.32 * chest,
                        1.0,
                    ),
                    (
                        0.5 * (-0.8 * reed_cents / 1_200.0).exp2(),
                        0.72,
                        G_SUB,
                        -0.38 * chest,
                        0.5,
                    ),
                    (
                        2.0 * (1.1 * reed_cents / 1_200.0).exp2(),
                        0.58,
                        G_UPPER,
                        0.24 * chest,
                        2.0,
                    ),
                ] {
                    voice.free_reed(
                        Reed {
                            ratio,
                            weight,
                            group,
                            pan,
                            shown,
                            ..Reed::default()
                        },
                        fresh(shuffle(&mut random)),
                    );
                }
                let outward = ((84.0 - pitch) / 60.0).clamp(0.0, 1.0);
                voice.pan = chest * (0.28 + 0.52 * outward);
                voice.flow = 0.55 + 1.35 * low;
                (voice.slow, voice.fast) = (0.0, 0.0);
                voice.slow_rate = easing(sample_rate, 0.016 + 0.042 * low);
                voice.ping = 1.35 * click * (0.55 + 0.85 * drive);
                voice.ping_fall = fall(sample_rate, 0.015 + 0.022 * low);
                voice.burst = 1.0;
                voice.burst_fall = fall(sample_rate, 0.016 + 0.028 * low);
                voice.noise_gain = 7.5 * (0.55 + 0.85 * drive);
                voice.noise_spread = 1.0;
                let shallot = (2.2 * hertz).clamp(280.0, 0.28 * sample_rate);
                voice
                    .filter
                    .set_coefficients(BiquadCoefficients::bandpass(rate, shallot, 2.4));
                voice.gain = velocity.powf(0.32);
            }
            Kind::Combo => {
                // Top-octave divide-down transistor organ: locked octaves and equal-tempered IV
                // mixture tabs, parallel warm Flute partials and nasal pulse-saw divider series.
                let base_phase = shuffle(&mut random);
                for (semitones, harmonic, weight, group, spread) in [
                    (0, 1.0, 0.82, G_FOUNDATION, -0.08),
                    (12, 2.0, 0.62, G_UPPER, 0.10),
                    (19, 3.0, 0.72, G_MIXTURE, -0.26),
                    (24, 4.0, 0.80, G_MIXTURE, 0.28),
                    (31, 6.0, 0.58, G_MIXTURE, -0.34),
                    (36, 8.0, 0.48, G_MIXTURE, 0.36),
                ] {
                    let ratio = (semitones as f32 / 12.0).exp2();
                    voice.partial(
                        Partial {
                            phase: 0,
                            ratio,
                            weight,
                            group,
                            spread,
                            speech: 1.0,
                            shown: harmonic,
                        },
                        fresh(base_phase.wrapping_mul(harmonic as u32)),
                    );
                }
                if percussion != 0 {
                    let (p1, h1, p2, h2) = if percussion == 2 {
                        ((19.0_f32 / 12.0).exp2(), 3.0, (31.0_f32 / 12.0).exp2(), 6.0)
                    } else {
                        (2.0, 2.0, 4.0, 4.0)
                    };
                    voice.partial(
                        Partial {
                            ratio: p1,
                            weight: 0.95,
                            group: G_PERCUSSION,
                            spread: 0.14,
                            speech: 1.0,
                            shown: h1,
                            ..Partial::default()
                        },
                        fresh(base_phase),
                    );
                    voice.partial(
                        Partial {
                            ratio: p2,
                            weight: 0.42,
                            group: G_PERCUSSION,
                            spread: -0.14,
                            speech: 1.0,
                            shown: h2,
                            ..Partial::default()
                        },
                        fresh(base_phase.wrapping_shl(1)),
                    );
                    voice.percussion = 0.55 + 0.45 * velocity;
                    voice.percussion_fall = fall(sample_rate, 0.052);
                }
                let cents = 6.5 * chorus;
                for (ratio, weight, group, pan, shown) in [
                    (0.5, 0.92, G_SUB, -0.10, 0.5),
                    (1.0, 1.0, G_FOUNDATION, 0.06, 1.0),
                    (2.0, 0.78, G_UPPER, -0.12, 2.0),
                    ((cents / 1_200.0).exp2(), 0.72, G_AUX, 0.62, 1.0),
                    (
                        2.0 * (-0.9 * cents / 1_200.0).exp2(),
                        0.58,
                        G_AUX,
                        -0.62,
                        2.0,
                    ),
                ] {
                    voice.free_reed(
                        Reed {
                            ratio,
                            weight,
                            group,
                            pan,
                            shown,
                            ..Reed::default()
                        },
                        fresh(base_phase),
                    );
                }
                voice.pan = 0.85;
                voice.seat = ((pitch - 64.0) / 30.0).clamp(-1.0, 1.0) * 0.16;
                // Silver-wire transistor diode-gate switch transient.
                voice.move_contacts(
                    &mut random,
                    0.0007 + 0.0008 * (1.0 - velocity),
                    0.75,
                    control,
                );
                voice.gain = velocity.powf(0.25);
            }
            Kind::House => {
                // 1990s M1-style club organ: deterministic phase-locked mono sub-octave, hollow
                // equal-tempered fifth and twelfth stack, stereo ensemble detuning and per-note
                // woody percussive knock.
                let fifth = (7.0_f32 / 12.0).exp2();
                let twelfth = (19.0_f32 / 12.0).exp2();
                let larigot = (31.0_f32 / 12.0).exp2();
                let ninth_top = (26.0_f32 / 12.0).exp2();
                let punch_phase = QUARTER / 3;
                for (ratio, shown, weight, group, spread, phase) in [
                    (0.5, 0.5, 1.18, G_SUB, 0.0, 0),
                    (1.0, 1.0, 0.26, G_SUB, 0.0, punch_phase),
                    (1.0, 1.0, 1.0, G_FOUNDATION, 0.0, 0),
                    (2.0, 2.0, 0.18, G_FOUNDATION, 0.10, punch_phase),
                    (fifth, 1.5, 0.58, G_UPPER, -0.22, punch_phase),
                    (twelfth, 3.0, 1.08, G_UPPER, 0.26, 0),
                    (4.0, 4.0, 0.50, G_MIXTURE, -0.32, punch_phase),
                    (ninth_top, 4.5, 0.26, G_MIXTURE, 0.36, 0),
                    (larigot, 6.0, 0.56, G_MIXTURE, -0.38, punch_phase),
                ] {
                    voice.partial(
                        Partial {
                            phase: 0,
                            ratio,
                            weight,
                            group,
                            spread,
                            speech: 1.0,
                            shown,
                        },
                        fresh(phase),
                    );
                }
                let cents = 9.0 * chorus;
                let (up, down) = ((cents / 1_200.0).exp2(), (-0.93 * cents / 1_200.0).exp2());
                let chorus_phase = shuffle(&mut random);
                for (ratio, shown, weight, spread, offset) in [
                    (up, 1.0, 0.90, 0.78, 0_u32),
                    (down, 1.0, 0.90, -0.78, QUARTER),
                    (twelfth * down, 3.0, 0.78, 0.78, QUARTER / 2),
                    (twelfth * up, 3.0, 0.78, -0.78, 3 * (QUARTER / 2)),
                ] {
                    voice.partial(
                        Partial {
                            phase: 0,
                            ratio,
                            weight,
                            group: G_AUX,
                            spread,
                            speech: 1.0,
                            shown,
                        },
                        fresh(chorus_phase.wrapping_add(offset)),
                    );
                }
                if percussion != 0 {
                    let knocks: &[(f32, f32, f32, f32)] = if percussion == 2 {
                        &[(twelfth, 3.0, 1.48, 0.14), (larigot, 6.0, 0.54, -0.18)]
                    } else {
                        &[
                            (2.0, 2.0, 1.32, 0.12),
                            (twelfth, 3.0, 0.72, -0.16),
                            (4.0, 4.0, 0.44, 0.18),
                        ]
                    };
                    for &(ratio, shown, weight, spread) in knocks {
                        voice.partial(
                            Partial {
                                phase: 0,
                                ratio,
                                weight,
                                group: G_PERCUSSION,
                                spread,
                                speech: 1.0,
                                shown,
                            },
                            fresh(punch_phase),
                        );
                    }
                    voice.percussion = 0.65 + 0.55 * velocity;
                    voice.percussion_fall = fall(sample_rate, 0.036);
                }
                // Keep `seat = 0.0` so the 16' sub-octave (`spread = 0.0`) remains strictly
                // dead-centre mono on every key while upper chord harmonics spread in stereo.
                voice.pan = 0.85;
                voice.seat = 0.0;
                // Tight woody attack pitch thump and 1.45 kHz transient knock.
                voice.scoop = 0.011 * click * (0.45 + 0.55 * velocity);
                voice.scoop_fall = fall(sample_rate, 0.0042);
                voice.burst = 1.0;
                voice.burst_fall = fall(sample_rate, 0.0055);
                voice.noise_gain = 3.4;
                voice.noise_spread = 0.18;
                let knock_hz = (1_450.0 + 350.0 * drive).min(0.32 * sample_rate);
                voice
                    .filter
                    .set_coefficients(BiquadCoefficients::bandpass(rate, knock_hz, 2.1));
                voice.gain = velocity.powf(0.55);
            }
        }
        voice.envelope.trigger();
    }

    /// Lets voice `index` go: its contacts open again, one after another.
    fn let_go(&mut self, index: usize) {
        let (control, clock) = (&self.control, self.clock);
        let Some(voice) = self.voices.get_mut(index) else {
            return;
        };
        voice.envelope.release();
        if matches!(control.kind, Kind::Tonewheel | Kind::Combo) {
            let mut random = seed(voice.pitch, clock) ^ 0x5bd1_e995;
            let scale = if control.kind == Kind::Combo {
                RELEASE_CLICK * 0.65
            } else {
                RELEASE_CLICK
            };
            voice.move_contacts(&mut random, RELEASE_CONTACT_SECONDS, scale, control);
        }
    }

    /// Moves the smoothed controls and the modulation on by one sample.
    fn advance(&mut self) {
        let smoothing = self.control.smoothing;
        let (dials, target) = (&mut self.control.dials, &self.target);
        for (gain, heading) in dials.gains.iter_mut().zip(target.gains) {
            approach(gain, heading, smoothing);
        }
        approach(&mut dials.drive, target.drive, smoothing);
        approach(&mut dials.chorus, target.chorus, smoothing);
        approach(&mut dials.bright, target.bright, smoothing);
        approach(&mut dials.reed_mix, target.reed_mix, smoothing);
        approach(&mut dials.roll, target.roll, smoothing);
        approach(&mut dials.cup, target.cup, smoothing);
        approach(&mut dials.width, target.width, smoothing);
        approach(&mut dials.vibrato, target.vibrato, smoothing);
        approach(&mut self.control.pressure, self.expression, smoothing);
        approach(&mut self.bend_now, self.bend, self.bend_rate);
        approach(&mut self.output_gain, self.target_gain, smoothing);

        self.lfo = self.lfo.wrapping_add(self.lfo_step);
        self.hand = self.hand.wrapping_add(self.hand_step);
        let swing = self.sine.sin(self.lfo) * self.control.dials.vibrato;
        self.control.vibrato = swing * SEMITONE;
        self.control.tremolo = swing * self.tremolo;
        let mut pitch = if self.bend_now == 0.0 {
            1.0
        } else {
            (self.bend_now / 12.0).exp2()
        };
        if matches!(self.kind, Kind::Pipe | Kind::Cathedral | Kind::Melodica) {
            // A regulator (or one player's breath shared across held melodica keys) holds the
            // pressure against demand, sagging gently when a full chord arrives together.
            let sudden = self.demand - self.demand_slow;
            self.demand_slow = settle(self.demand_slow + sudden * self.demand_rate);
            let steady = SAG.0 * self.demand / (1.0 + 0.1 * self.demand);
            let onset = SAG.1 * sudden.max(0.0) / (1.0 + 0.05 * sudden.max(0.0));
            self.wind += ((1.0 - steady - onset).max(0.6) - self.wind) * self.wind_rate;
            if matches!(self.kind, Kind::Pipe | Kind::Cathedral) {
                pitch *= 1.0 - SAG_PITCH * (1.0 - self.wind);
            }
        }
        self.control.pitch = pitch;
    }

    /// The preamp: an uneven soft curve, with what it adds at zero hertz taken out again.
    fn saturate(&mut self, input: f32) -> f32 {
        let drive = self.control.dials.drive;
        if drive != self.shaper.drive {
            self.shaper = Shaper::new(drive);
        }
        let shaped = ((self.shaper.gain * input + BIAS).tanh() - self.bias) * self.shaper.makeup;
        let output = settle(shaped - self.dc_in + self.dc_keep * self.dc_out);
        self.dc_in = shaped;
        self.dc_out = output;
        output
    }

    /// The scanner's delay line, `delay` samples back, between samples by a cubic.
    fn tap(&self, delay: f32) -> f32 {
        let length = self.scanner.len();
        let mask = length - 1;
        let delay = delay.clamp(1.0, (length - 3) as f32);
        let whole = delay as usize;
        let fraction = delay - whole as f32;
        let at = |back: usize| self.scanner[(self.scanner_at + length - back) & mask];
        let (newer, here, older, oldest) = (at(whole - 1), at(whole), at(whole + 1), at(whole + 2));
        let slope = 0.5 * (older - newer);
        let curve = newer - 2.5 * here + 2.0 * older - 0.5 * oldest;
        let twist = 0.5 * (oldest - newer) + 1.5 * (here - older);
        ((twist * fraction + curve) * fraction + slope) * fraction + here
    }

    /// Takes the voices' sum through what the instrument has in common: a preamp and scanner,
    /// a windchest, a reed block or a pair of hands. Returns the mid and the side signal.
    fn body(&mut self, sum: Sounding) -> (f32, f32) {
        match self.kind {
            Kind::Tonewheel => {
                let clicks = self.click_filter.process_sample(sum.click);
                let dry = self.saturate((sum.mid + clicks) * PREAMP);
                self.scanner_at = (self.scanner_at + 1) & (self.scanner.len() - 1);
                self.scanner[self.scanner_at] = dry;
                // Two pickups a quarter turn apart on the scanner: together they are the
                // chorus, and what one has that the other has not is its width.
                let chorus = self.control.dials.chorus;
                let sweep = self.scanner_span * (0.35 + 0.65 * chorus);
                let near = self.tap(1.5 + sweep * (1.0 + self.sine.sin(self.lfo)));
                let far = self.tap(1.5 + sweep * (1.0 + self.sine.cos(self.lfo)));
                (
                    dry * (1.0 - 0.5 * chorus) + 0.25 * chorus * (near + far),
                    0.5 * chorus * (near - far) + sum.side * PREAMP,
                )
            }
            Kind::Pipe => {
                let wind = self.wind * self.wind;
                (sum.mid * wind, sum.side * wind)
            }
            Kind::Accordion => {
                let [mid, side] = &mut self.formants;
                (chain(mid, sum.mid), chain(side, sum.side))
            }
            Kind::Harmonica => {
                let reed = self.saturate(sum.mid * MICROPHONE);
                let [closed, open] = &mut self.cup;
                let (closed, open) = (chain(closed, reed), chain(open, reed));
                let flutter = 0.5 * (1.0 + self.sine.sin(self.hand)) * self.control.dials.chorus;
                let cup = (self.control.dials.cup + flutter).clamp(0.0, 1.0);
                let air = open - closed;
                (closed + air * cup, air * HAND_SPREAD)
            }
            Kind::Melodica => {
                // Shared breath compresses chords gently when several pallet valves open together.
                let breath_share = 1.0 / (1.0 + 0.14 * (self.demand - 1.0).max(0.0)).sqrt();
                let reed = self.saturate(sum.mid * 0.42 * breath_share);
                let [hose, direct] = &mut self.melodica;
                let (hose, direct) = (chain(hose, reed), chain(direct, reed));
                let mouthpiece = self.control.dials.cup.clamp(0.0, 1.0);
                let presence = direct - hose;
                (
                    hose + presence * mouthpiece,
                    sum.side * 0.42 * breath_share + presence * 0.20,
                )
            }
            Kind::Cathedral => {
                let wind = self.wind * self.wind;
                let [mid_formant, side_formant] = &mut self.cathedral;
                let mid = chain(mid_formant, sum.mid * wind);
                let side = chain(side_formant, sum.side * wind);
                self.scanner_at = (self.scanner_at + 1) & (self.scanner.len() - 1);
                self.scanner[self.scanner_at] = mid;
                let vault_delay = (0.0032 * self.control.sample_rate).max(2.0);
                let vault = self.tap(vault_delay) * 0.20 * self.control.dials.chorus;
                (mid, side + vault)
            }
            Kind::Combo => {
                let clicks = self.click_filter.process_sample(sum.click);
                let driven_mid = self.saturate((sum.mid + clicks) * 0.36);
                let side_in = sum.side * 0.36;
                let [flute_mid, flute_side] = &mut self.combo_flute;
                let [reed_mid, reed_side] = &mut self.combo_reed;
                let (fm, fs) = (chain(flute_mid, driven_mid), chain(flute_side, side_in));
                let (rm, rs) = (chain(reed_mid, driven_mid), chain(reed_side, side_in));
                let bite = self.control.dials.cup.clamp(0.0, 1.0);
                (fm + (rm - fm) * bite, fs + (rs - fs) * bite)
            }
            Kind::House => {
                let driven_mid = self.saturate(sum.mid * 0.40);
                let side_in = sum.side * 0.40;
                let [house_mid, house_side] = &mut self.house;
                (chain(house_mid, driven_mid), chain(house_side, side_in))
            }
        }
    }

    /// One cycle of voice `index` as it is voiced now, the levels of its first harmonics, and
    /// the share of it that lies above the second.
    fn cycle(
        &self,
        index: usize,
        points: &mut [f32; MOTION_POINTS],
        modes: &mut [f32; MOTION_MODES],
    ) -> f32 {
        points.fill(0.0);
        modes.fill(0.0);
        let Some(voice) = self.voices.get(index) else {
            return 0.0;
        };
        let dials = &self.control.dials;
        let (mut all, mut upper) = (0.0_f32, 0.0_f32);
        let mut add = |harmonic: f32, level: f32, turn: f32| {
            if harmonic <= 0.0 || level == 0.0 {
                return;
            }
            for (at, point) in points.iter_mut().enumerate() {
                let angle = std::f32::consts::TAU * (harmonic * at as f32 / MOTION_POINTS as f32);
                *point += level * (angle + turn).sin();
            }
            let whole = harmonic.round();
            if (harmonic - whole).abs() < 0.01 && (1.0..=MOTION_MODES as f32).contains(&whole) {
                modes[whole as usize - 1] += level.abs();
            }
            all += level.abs();
            if harmonic > 2.5 {
                upper += level.abs();
            }
        };
        for partial in &voice.partials[..voice.count.min(MAX_PARTIALS)] {
            let group = usize::from(partial.group) % GROUPS;
            let gain = if group == usize::from(G_PERCUSSION) {
                voice.percussion
            } else {
                dials.gains[group]
            };
            let level = partial.weight * gain * (1.0 + dials.bright * partial.speech);
            add(partial.shown, level, 0.0);
        }
        for reed in &voice.reed[..voice.reeds.min(MAX_REEDS)] {
            let group_gain = if reed.group == G_AUX {
                dials.gains[usize::from(G_AUX)]
            } else {
                dials.gains[usize::from(reed.group) % GROUPS] * dials.reed_mix
            };
            let gain = reed.weight * reed.norm * group_gain;
            let mut level = gain;
            for harmonic in 1..=16 {
                level *= reed.tilt;
                add(
                    reed.shown * harmonic as f32,
                    level,
                    REED_SKEW.0.atan2(REED_SKEW.1),
                );
            }
        }
        let loudest = modes.iter().fold(0.0_f32, |a, b| a.max(*b));
        if loudest > 1.0e-6 {
            for mode in modes.iter_mut() {
                *mode /= loudest;
            }
        }
        let tallest = points.iter().fold(0.0_f32, |a, b| a.max(b.abs()));
        if tallest > 1.0e-6 {
            for point in points.iter_mut() {
                *point /= tallest;
            }
        }
        if all > 1.0e-6 { upper / all } else { 0.0 }
    }

    /// The newest notes: one cycle of each, its harmonics and how bright it is.
    fn publish_motion(&mut self) {
        let mut frame = MotionFrame {
            geometry: MotionGeometry::Oscillator,
            active: self.allocator.active_count(),
            expression: self.expression,
            pressure: if matches!(self.kind, Kind::Pipe | Kind::Cathedral) {
                self.wind
            } else {
                self.control.pressure
            },
            ..MotionFrame::default()
        };
        let voices = &self.voices;
        let selected = recent_voices(&self.allocator, |index| voices[index].envelope.is_active());
        for (observed, index) in frame.voices.iter_mut().zip(selected) {
            let Some(index) = index else {
                break;
            };
            observed.excitation = self.cycle(index, &mut observed.points, &mut observed.modes);
            let voice = &self.voices[index];
            let level = voice.envelope.level() * voice.gain;
            for point in &mut observed.points {
                *point *= level;
            }
            observed.pitch = voice.pitch + self.bend;
            observed.level = level;
            observed.contact = 0.0;
            observed.held = self
                .allocator
                .slot(index)
                .is_some_and(|slot| slot.state == VoiceState::Held);
        }
        self.observer.publish(&frame);
    }
}

fn descriptors() -> Vec<ParamDescriptor> {
    vec![
        ParamDescriptor::new(P_INSTRUMENT, "instrument", "Instrument", 0.0, 7.0, 0.0)
            .with_choices(INSTRUMENTS)
            .with_description(
                "Tonewheel organ, flue pipe organ, musette accordion, harmonica, melodica, \
                 cathedral reed tutti, 60s transistor combo organ or 90s house organ. Changing it \
                 stops the notes that are sounding.",
            ),
        ParamDescriptor::percent(P_SUB, "sub_drawbars", "Sub Drawbars", 0.55).with_description(
            "Tonewheel: the 16' and 5 1/3' drawbars. Pipe: Bourdon 16'. Accordion: the low reed. \
             Harmonica: an octave reed under the note.",
        ),
        ParamDescriptor::percent(P_FOUNDATION, "foundation", "Foundation", 0.90).with_description(
            "Tonewheel: the 8' and 4' drawbars. Pipe: Principal and Gedackt 8'. Accordion and \
             harmonica: the reeds at the played pitch.",
        ),
        ParamDescriptor::percent(P_UPPER, "upper_drawbars", "Upper Drawbars", 0.45)
            .with_description(
                "Tonewheel: the 2 2/3' and 2' drawbars. Pipe: Octave 4'. Accordion: the high \
                 reed. Harmonica: how far the cupped hands are open.",
            ),
        ParamDescriptor::percent(P_MIXTURE, "mixture", "Mixture", 0.22).with_description(
            "Tonewheel: the 1 3/5', 1 1/3' and 1' drawbars. Pipe: Quint and Superoctave. \
             Accordion and harmonica: how bright the reeds are.",
        ),
        ParamDescriptor::new(P_PERCUSSION, "percussion", "Percussion", 0.0, 2.0, 1.0)
            .with_choices(PERCUSSIONS)
            .with_description(
                "Tonewheel only: a decaying second or third harmonic on the first key of a \
                 phrase. It sounds again once every key has been let go.",
            ),
        ParamDescriptor::percent(P_CLICK, "click", "Key Click", 0.35).with_description(
            "Tonewheel: the click of the key contacts. Pipe: chiff. Accordion and harmonica: \
             the air that starts the reed.",
        ),
        ParamDescriptor::percent(P_DRIVE, "drive", "Drive", 0.20).with_description(
            "Tonewheel: preamp warmth. Harmonica: an overdriven microphone. Pipe and accordion: \
             wind pressure, which brightens the tone.",
        ),
        ParamDescriptor::percent(P_CHORUS, "chorus", "Chorus", 0.35).with_description(
            "Tonewheel: scanner chorus. Pipe: how far the ranks are tuned apart. Accordion: \
             musette detuning. Harmonica: fluttering hands.",
        ),
        ParamDescriptor::new(P_VIBRATO, "vibrato", "Vibrato", 0.0, 0.5, 0.05)
            .with_unit(ParamUnit::Semitones),
        ParamDescriptor::percent(P_WIDTH, "width", "Stereo Width", 0.75),
        ParamDescriptor::new(P_ATTACK, "attack", "Attack", 0.001, 0.5, 0.006)
            .with_unit(ParamUnit::Seconds)
            .with_curve(ParamValueCurve::Power(3.0)),
        ParamDescriptor::new(P_RELEASE, "release", "Release", 0.005, 1.5, 0.045)
            .with_unit(ParamUnit::Seconds)
            .with_curve(ParamValueCurve::Power(3.0)),
        ParamDescriptor::decibels(P_LEVEL, "level", "Level", -60.0, 6.0, -9.0),
    ]
}

impl Parameterized for Organ {
    fn parameters(&self) -> &[ParamDescriptor] {
        self.params.descriptors()
    }

    fn param(&self, id: ParamId) -> f32 {
        self.params.get(id)
    }

    fn set_param(&mut self, id: ParamId, value: f32) {
        if self.params.set(id, value) {
            self.refresh();
        }
    }
}

impl SegmentRenderer for Organ {
    fn handle_event(&mut self, event: &NoteEvent) {
        match *event {
            NoteEvent::NoteOn {
                key,
                pitch,
                velocity,
                ..
            } => self.note_on(key, pitch, velocity),
            NoteEvent::NoteOff { key, .. } => {
                for index in self.allocator.note_off(key) {
                    self.let_go(index);
                }
            }
            NoteEvent::AllNotesOff { .. } => {
                for index in self.allocator.release_all() {
                    if self
                        .voices
                        .get(index)
                        .is_some_and(|voice| !voice.envelope.is_releasing())
                    {
                        self.let_go(index);
                    }
                }
            }
            NoteEvent::AllSoundOff { .. } => {
                for index in self.allocator.release_all() {
                    if let Some(voice) = self.voices.get_mut(index) {
                        voice.envelope.kill();
                        voice.click_left = 0;
                    }
                }
            }
            NoteEvent::PitchBend { semitones, .. } => {
                self.bend = finite_or(semitones, 0.0).clamp(-24.0, 24.0);
            }
            NoteEvent::Controller { number, value, .. } => {
                match number {
                    7 => self.channel_volume = finite_or(value, 1.0).clamp(0.0, 1.0).powi(2),
                    CC_EXPRESSION => self.expression = finite_or(value, 0.0).clamp(0.0, 1.0),
                    CC_MODULATION => self.modulation = finite_or(value, 0.0).clamp(0.0, 1.0),
                    _ => return,
                }
                self.refresh();
            }
        }
    }

    fn render_segment(&mut self, out: &mut AudioBuffer, start: usize, end: usize) {
        for channel in out.channels_mut() {
            channel[start..end].fill(0.0);
        }
        if self.voices.is_empty() || self.scanner.is_empty() {
            return;
        }
        let mut active = [0_usize; VOICE_COUNT];
        let mut count = 0;
        for (slot, voice) in self.voices.iter().enumerate().take(VOICE_COUNT) {
            if voice.envelope.is_active() {
                active[count] = slot;
                count += 1;
            }
        }
        let Some((first, rest)) = out.channels_mut().split_first_mut() else {
            return;
        };
        let mut right = rest.first_mut();
        for frame in start..end {
            self.advance();
            let mut sum = Sounding::default();
            for &slot in &active[..count] {
                let voice = self.voices[slot].next(&self.control, &self.sine);
                sum.mid += voice.mid;
                sum.side += voice.side;
                sum.click += voice.click;
                sum.demand += voice.demand;
            }
            self.demand = sum.demand;
            let (mid, side) = self.body(sum);
            let side = side * self.control.dials.width;
            if let Some(right) = right.as_deref_mut() {
                first[frame] = (mid - side) * self.output_gain;
                right[frame] = (mid + side) * self.output_gain;
            } else {
                first[frame] = mid * self.output_gain;
            }
            self.clock = self.clock.wrapping_add(1);
        }
        for &slot in &active[..count] {
            let voice = &self.voices[slot];
            self.allocator
                .set_level(slot, voice.envelope.level() * voice.gain);
            if voice.envelope.is_finished() {
                self.allocator.retire(slot);
            }
        }
        // Additional buses receive the mono downmix; one- and two-channel buffers are native.
        downmix_to_extra_channels(out, start, end);
    }
}

impl Instrument for Organ {
    fn descriptor(&self) -> PluginDescriptor {
        PluginDescriptor::instrument(
            Self::ID,
            "Physical Organ",
            "Tonewheel organ, flue pipe organ, musette accordion and harmonica from modelled \
             wheels, pipes and free reeds",
            PluginCategory::Synth,
        )
    }

    fn prepare(&mut self, ctx: &PrepareContext) {
        let sample_rate = crate::sample_rate_f32(ctx.sample_rate);
        self.set_rate(sample_rate);
        self.voices = (0..VOICE_COUNT).map(|_| Voice::new(sample_rate)).collect();
        self.allocator.prepare(VOICE_COUNT);
        // Four milliseconds holds the scanner's widest sweep with room to spare; the cap keeps
        // a rate nothing plays at from asking for a line nothing could hold.
        let length = ((sample_rate * 0.004) as usize).clamp(16, 1 << 15);
        self.scanner = vec![0.0; length.next_power_of_two()];
        self.reset();
    }

    fn reset(&mut self) {
        self.bend = 0.0;
        self.modulation = 0.0;
        self.channel_volume = 1.0;
        self.expression = 1.0;
        self.refresh();
        self.settle_controls();
        self.hush();
        self.clock = 0;
        self.lfo = 0;
        self.hand = 0;
        self.shaper = Shaper::new(self.control.dials.drive);
        self.control.pitch = 1.0;
        self.control.vibrato = 0.0;
        self.control.tremolo = 0.0;
        self.observer.reset(MotionGeometry::Oscillator);
    }

    fn process(&mut self, events: &[NoteEvent], out: &mut AudioBuffer, ctx: &ProcessContext) {
        let frames = ctx.block_frames.min(out.frame_count());
        render_segments(self, events, out, frames);
        if self.observer.due(frames, self.control.sample_rate) {
            self.publish_motion();
        }
    }

    fn motion_monitor(&self) -> Option<std::sync::Arc<auris_core::motion::MotionMonitor>> {
        Some(self.observer.monitor())
    }

    fn active_voices(&self) -> usize {
        self.allocator.active_count()
    }
}
