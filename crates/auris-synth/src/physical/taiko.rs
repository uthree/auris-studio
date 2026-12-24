//! Melodic percussion: a taiko, a concert tom, an electronic drum, an agogo bell and a
//! woodblock — five things struck with a stick that each give a note, played across the keyboard.
//!
//! A *nagado-daiko* is not a kettledrum with a wooden kettle. A timpano has one thin head over
//! a closed bowl, whose air pulls the head's modes into a fifth, an octave and a tenth. A taiko
//! has two thick cowhides tacked to either end of a barrel hollowed from one piece of keyaki,
//! and the air between them is shut in by both. Each mode of one hide therefore comes twice.
//! With the hides moving the same way the air only rides along, and the mode stands where the
//! hide alone would put it; with them moving against each other they squeeze the air, which
//! pushes back. For the modes that have nodal diameters the air a hide displaces on one side
//! of a diameter is taken up on the other, the push is slight, and the two come out a few cents
//! apart and beat. For the modes that have none it is the whole stiffness of the barrel's air:
//! those are thrown far up, pump air in and out of the room with both hides at once, and are
//! gone in a tenth of a second. They are the boom of the blow, the *don*; what rings on under
//! them is the note, the hides swaying together.
//!
//! A hide driven as far as a *bachi* drives it is also stretched by its own dent, so the drum
//! speaks sharp — by a semitone for a firm stroke, three for a hard one — and falls to its note
//! as the blow's large motion is handed to the air. Toward the rim the hide hardly moves and the
//! stick meets the tacked edge and the wood under it instead: the *ka* of a rim stroke, which is
//! the barrel's own modes and very little head.
//!
//! The concert tom is the same membrane in plastic: one thin head on an open shell, whose air
//! loads the lowest mode most and leaves it standing clear under the rest, with a quicker and
//! shallower fall in pitch. The electronic drum has no membrane to model, only the circuit a
//! pad triggers: an oscillator between a triangle and a sine, thrown up by the hit and falling
//! back to the note it is tuned to, a burst of noise through a resonant filter that falls with
//! it, and the knock of the stick on the pad itself. The agogo is a cone of sheet iron brazed
//! along a seam, which is never quite round: its lowest modes come in pairs a fifth of a
//! semitone apart, and the pair's beating is the bell's hollow clink. The woodblock is a lip of
//! hardwood over a slot, cut until the lip's first bending mode stands on the note of the air
//! in the slot; the lip hands its motion to that air and stops, and the air rings a little
//! longer.
//!
//! All five are the same voice: a table of modes, a stick whose time on the surface decides how
//! high the stroke reaches, and where on the surface it lands. Mode ratios are a membrane's,
//! a bar's and a bell's own, moved the way the text above says air and stiffness move them;
//! none is fitted to a recording.

use std::borrow::Cow;
use std::f32::consts::FRAC_1_SQRT_2;

use auris_core::motion::MotionVoice;
use auris_core::{ParamDescriptor, ParamUnit, ParamValueCurve};
use auris_dsp::{Biquad, BiquadCoefficients};

use super::bars::{Impact, contact_spectrum};
use super::kettle::bessel;
use super::rotors::{Rotor, Rotors, decay_rate, pole};
use super::{Declick, Engine, Mute, Note, Performance, Quality, TICK, blow_scope, hertz};
use crate::ParamBank;

const P_INSTRUMENT: u32 = 0;
const P_HARDNESS: u32 = 1;
const P_POSITION: u32 = 2;
const P_PITCH_DROP: u32 = 3;
const P_DECAY: u32 = 4;
const P_DAMPING: u32 = 5;
const P_SHELL: u32 = 6;
const P_RELEASE: u32 = 7;
const P_TECHNIQUE: u32 = 8;
const P_ROLL_RATE: u32 = 9;

const INSTRUMENTS: &[Cow<'static, str>] = &[
    Cow::Borrowed("Taiko"),
    Cow::Borrowed("Melodic Tom"),
    Cow::Borrowed("Synth Drum"),
    Cow::Borrowed("Agogo"),
    Cow::Borrowed("Woodblock"),
];
const TECHNIQUES: &[Cow<'static, str>] = &[Cow::Borrowed("Single"), Cow::Borrowed("Roll")];

/// Most modes any of the five has: the taiko's.
const COUNT: usize = 21;
/// Two phasors a mode: the mode itself and the twin that rings a little above it.
const PHASORS: usize = 2 * COUNT;
const FLOOR: f32 = 1.0e-6;
const DISPLAY: f32 = 0.05;
/// The note at which the decay control is the ring of an instrument's longest mode: C3.
const REFERENCE_HZ: f32 = 130.81;
/// How much sooner than the note a mode an octave above it dies with the damping control all
/// the way up, as a multiple of its own loss.
const DAMPING_REACH: f32 = 1.2;
/// How much of the note itself the damping control takes at the top of its travel.
const DAMPING_WHOLE: f32 = 3.0;
/// How far out from the middle a stroke begins to catch the rim, as a share of the radius.
const RIM_FROM: f32 = 0.62;
/// Seconds in which a stroke stops what an earlier one left ringing at the same pitch: the
/// stick comes down on a surface that is already moving, and takes some of that with it.
const RESTRIKE_SECONDS: f32 = 0.25;
/// How far each roll stroke's strength wanders from the last, and how far its timing does,
/// as a share of the time between strokes.
const ROLL_SCATTER: f32 = 0.18;
const ROLL_JITTER: f32 = 0.08;
/// How hard a roll's strokes are against a single stroke at the same velocity, and how hard
/// the stroke that opens it is.
const ROLL_STRENGTH: f32 = 0.5;
const ROLL_OPENING: f32 = 0.75;
/// Power of how much higher a note is by which the stick leaves its surface sooner.
const CONTACT_SLOPE: f32 = 0.75;
/// Cents under which a falling pitch is taken to have arrived.
const ARRIVED: f32 = 0.02;
/// How sharp the electronic drum's noise filter is, and how far it follows the oscillator's
/// sweep.
const NOISE_Q: f32 = 2.2;
const NOISE_FOLLOWS: f32 = 0.5;

/// What a mode is a mode of, which decides how a stroke reaches it and what moves it.
#[derive(Clone, Copy, Debug)]
enum Part {
    /// A mode of a stretched head with `diameters` nodal diameters, shaped as Bessel's function
    /// of that order out to its zero at `zero`. It is struck by where the stick lands on the
    /// head and rises with the head's tension.
    Head { diameters: u32, zero: f32 },
    /// A mode of what the sounding part is mounted on or encloses — a barrel's wood, a shell,
    /// the air in a slot. It answers the shell control, is struck `centre` in the middle and
    /// `edge` at the rim, and no stroke retunes it.
    Body { centre: f32, edge: f32 },
    /// A mode of the sounding part where that is not a head: an iron cone, a wooden lip, an
    /// oscillator's harmonic. Struck `centre` at one end of the position control and `edge`
    /// at the other.
    Tone { centre: f32, edge: f32 },
}

/// One mode: its frequency over the note's, how long it rings against the instrument's
/// longest, how much of it reaches the room, how many cents above it its twin rings (none
/// at zero) and how much of a stroke the twin takes against the mode itself.
#[derive(Clone, Copy, Debug)]
struct Mode {
    part: Part,
    ratio: f32,
    sustain: f32,
    radiates: f32,
    split: f32,
    twin: f32,
}

const fn head(
    diameters: u32,
    zero: f32,
    ratio: f32,
    sustain: f32,
    radiates: f32,
    split: f32,
    twin: f32,
) -> Mode {
    Mode {
        part: Part::Head { diameters, zero },
        ratio,
        sustain,
        radiates,
        split,
        twin,
    }
}

const fn body(ratio: f32, sustain: f32, radiates: f32, centre: f32, edge: f32) -> Mode {
    Mode {
        part: Part::Body { centre, edge },
        ratio,
        sustain,
        radiates,
        split: 0.0,
        twin: 0.0,
    }
}

const fn tone(
    ratio: f32,
    sustain: f32,
    radiates: f32,
    split: f32,
    twin: f32,
    centre: f32,
    edge: f32,
) -> Mode {
    Mode {
        part: Part::Tone { centre, edge },
        ratio,
        sustain,
        radiates,
        split,
        twin,
    }
}

/// The taiko. The note is the first mode, the two hides swaying together; the modes with no
/// nodal diameter that follow it in the table are the hides squeezing the barrel's air, set
/// well above where a hide alone would have them and short. Thick hide is stiff as well as
/// stretched, which sharpens the upper modes a little more than a membrane's own ratios.
/// The last four are the barrel's wood, heard under a stroke on the head and almost alone
/// under one on the rim.
const TAIKO: [Mode; 21] = [
    head(0, 2.404_8, 1.0, 1.0, 1.0, 0.0, 0.0),
    head(0, 2.404_8, 1.52, 0.14, 1.0, 0.0, 0.0),
    head(1, 3.831_7, 1.61, 0.52, 0.85, 16.0, 0.6),
    head(2, 5.135_6, 2.17, 0.40, 0.60, 21.0, 0.6),
    head(0, 5.520_1, 2.50, 0.11, 0.9, 0.0, 0.0),
    head(3, 6.380_2, 2.73, 0.32, 0.42, 24.0, 0.55),
    head(1, 7.015_6, 3.02, 0.27, 0.50, 19.0, 0.5),
    head(4, 7.588_3, 3.28, 0.23, 0.30, 27.0, 0.5),
    head(2, 8.417_2, 3.67, 0.20, 0.40, 22.0, 0.5),
    head(0, 8.653_7, 3.75, 0.09, 0.7, 0.0, 0.0),
    head(5, 8.771_5, 3.84, 0.18, 0.24, 29.0, 0.45),
    head(3, 9.761_0, 4.33, 0.15, 0.32, 25.0, 0.45),
    head(6, 9.936_1, 4.41, 0.14, 0.20, 31.0, 0.4),
    head(1, 10.173_5, 4.53, 0.13, 0.30, 23.0, 0.4),
    head(4, 11.064_7, 4.94, 0.11, 0.25, 28.0, 0.4),
    head(7, 11.086_4, 5.00, 0.10, 0.16, 33.0, 0.4),
    head(0, 11.791_5, 5.05, 0.07, 0.55, 0.0, 0.0),
    body(4.0, 0.040, 0.9, 0.10, 1.0),
    body(6.6, 0.034, 0.7, 0.06, 1.0),
    body(10.2, 0.028, 0.5, 0.03, 0.9),
    body(15.7, 0.022, 0.35, 0.02, 0.8),
];

/// The concert tom: one plastic head on an open shell. The air a thin head moves is heavy
/// against it and lowers its first mode most, so the rest stand further above the note than a
/// bare membrane's would; a head tuned at its lugs is never quite even, and its modes with
/// nodal diameters come in pairs a few cents apart. The last three are the shell: the column
/// of air in it, and the hoop and the wood.
const TOM: [Mode; 14] = [
    head(0, 2.404_8, 1.0, 1.0, 1.0, 0.0, 0.0),
    head(1, 3.831_7, 1.83, 0.42, 0.70, 7.0, 0.5),
    head(2, 5.135_6, 2.56, 0.30, 0.50, 9.0, 0.5),
    head(0, 5.520_1, 2.83, 0.16, 0.90, 0.0, 0.0),
    head(3, 6.380_2, 3.24, 0.22, 0.35, 11.0, 0.5),
    head(1, 7.015_6, 3.60, 0.19, 0.40, 8.0, 0.45),
    head(4, 7.588_3, 3.92, 0.16, 0.25, 12.0, 0.45),
    head(2, 8.417_2, 4.37, 0.13, 0.30, 10.0, 0.4),
    head(0, 8.653_7, 4.52, 0.09, 0.60, 0.0, 0.0),
    head(5, 8.771_5, 4.58, 0.11, 0.20, 13.0, 0.4),
    head(3, 9.761_0, 5.10, 0.09, 0.22, 11.0, 0.4),
    body(3.7, 0.10, 0.7, 0.45, 0.30),
    body(7.9, 0.040, 0.6, 0.06, 1.0),
    body(12.6, 0.030, 0.45, 0.03, 0.9),
];

/// The electronic drum's oscillator: the first odd harmonics of a triangle on its way to a
/// sine, the upper two closing a little before the note does as its filter does.
const SYNTH: [Mode; 3] = [
    tone(1.0, 1.0, 1.0, 0.0, 0.0, 1.0, 0.7),
    tone(3.0, 0.70, -0.085, 0.0, 0.0, 1.0, 0.7),
    tone(5.0, 0.50, 0.024, 0.0, 0.0, 1.0, 0.7),
];

/// The agogo: the lip's and the cone's modes, the lowest of them in the pairs a seam and an
/// oval mouth split them into — the note with its twin at 1.012, the next at 2.38 and 2.41.
/// Neighbouring modes swing opposite ways where the ear is, as a shell's do. The last is the
/// air in the cone, which is what is hollow about the sound.
const AGOGO: [Mode; 9] = [
    tone(1.0, 1.0, 1.0, 20.65, 0.45, 0.60, 1.0),
    tone(2.38, 0.70, -0.80, 21.69, 0.60, 1.0, 0.80),
    tone(3.86, 0.48, 0.55, 12.0, 0.40, 1.0, 0.70),
    tone(5.15, 0.34, -0.40, 9.0, 0.40, 0.90, 0.75),
    tone(6.72, 0.24, 0.30, 0.0, 0.0, 0.80, 0.80),
    tone(8.45, 0.17, -0.22, 0.0, 0.0, 0.70, 0.85),
    tone(10.4, 0.12, 0.15, 0.0, 0.0, 0.60, 0.90),
    tone(12.7, 0.09, -0.10, 0.0, 0.0, 0.50, 0.90),
    body(1.68, 0.06, 0.60, 0.50, 0.50),
];

/// The woodblock: the lip's bending modes, the first of them on the note, and the air in the
/// slot under it, tuned to the same note and ringing twice as long. A bar's neighbouring
/// modes swing opposite ways at its end.
const WOODBLOCK: [Mode; 6] = [
    tone(1.0, 0.34, 1.0, 0.0, 0.0, 1.0, 0.80),
    body(1.0, 1.0, 0.52, 1.0, 1.0),
    tone(2.76, 0.26, -0.60, 0.0, 0.0, 0.50, 1.0),
    tone(5.40, 0.18, 0.40, 0.0, 0.0, 0.30, 1.0),
    tone(8.93, 0.13, -0.25, 0.0, 0.0, 0.20, 0.90),
    tone(13.34, 0.09, 0.15, 0.0, 0.0, 0.15, 0.80),
];

/// The orders and zeros a mode that is not a head's is drawn with, by its place in its table:
/// a bell seen from its mouth and a pad seen from above have nodal lines too.
const DRAWN: [(u32, f32); 8] = [
    (0, 2.404_8),
    (2, 5.135_6),
    (1, 3.831_7),
    (3, 6.380_2),
    (0, 5.520_1),
    (4, 7.588_3),
    (1, 7.015_6),
    (2, 8.417_2),
];

/// How far a head's mode of order `diameters` with its zero at `zero` moves at `radius` from
/// the middle, as a share of the rim, scaled so that modes of the same energy are struck alike.
fn membrane(diameters: u32, zero: f32, radius: f32) -> f32 {
    let norm = bessel(diameters + 1, zero).abs().max(1.0e-6);
    let single = if diameters == 0 { FRAC_1_SQRT_2 } else { 1.0 };
    bessel(diameters, zero * radius.clamp(0.0, 1.0)) / norm * single
}

/// How much of a stroke at `contact` from the middle lands on the rim: none of it inside
/// [`RIM_FROM`], all of it at the edge.
fn rim_share(contact: f32) -> f32 {
    let along = ((contact - RIM_FROM) / (1.0 - RIM_FROM)).clamp(0.0, 1.0);
    along * along * (3.0 - 2.0 * along)
}

impl Mode {
    /// Where the mode sounds for a note at `note` hertz. A body's modes follow the note only as
    /// the power `follows` of it: a drum tuned an octave up is a smaller drum, not one of half
    /// the size.
    fn hz(&self, note: f32, follows: f32) -> f32 {
        match self.part {
            Part::Body { .. } => self.ratio * REFERENCE_HZ * (note / REFERENCE_HZ).powf(follows),
            _ => self.ratio * note,
        }
    }

    /// How much of a stroke at `contact` from the middle, `rim` of it on the rim, the mode
    /// takes, with the shell control at `shell`.
    fn taken(&self, contact: f32, rim: f32, shell: f32) -> f32 {
        match self.part {
            Part::Head { diameters, zero } => membrane(diameters, zero, contact),
            Part::Body { centre, edge } => (centre + (edge - centre) * rim) * 2.0 * shell,
            Part::Tone { centre, edge } => centre + (edge - centre) * contact,
        }
    }

    /// Whether the stroke that retunes the instrument retunes this mode.
    fn follows_sweep(&self) -> bool {
        !matches!(self.part, Part::Body { .. })
    }

    /// The order and zero the mode at `index` of its table is drawn with.
    fn drawn(&self, index: usize) -> (u32, f32) {
        match self.part {
            Part::Head { diameters, zero } => (diameters, zero),
            _ => DRAWN[index % DRAWN.len()],
        }
    }
}

/// Which of the five instruments a note is played on.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum Drum {
    #[default]
    Taiko,
    Tom,
    Synth,
    Agogo,
    Woodblock,
}

/// What differs between the instruments besides their modes.
#[derive(Clone, Copy, Debug)]
struct Voicing {
    /// How long the longest mode rings at the reference note, as a share of the decay control.
    ring: f32,
    /// Power of how much higher a note is by which its modes die faster.
    loss_slope: f32,
    /// Semitones the hardest stroke starts above the note with the sweep control all the way up.
    sweep: f32,
    /// Seconds in which the sweep falls to a third of itself, at the reference note.
    settle: f32,
    /// Seconds the softest stick stays on the surface at the reference note.
    contact: f32,
    /// Power of the note that the body's modes follow.
    body_follows: f32,
    /// Modes kept at draft quality.
    draft: usize,
    /// Gain that puts the instrument beside the taiko on the level reference's phrase.
    level: f32,
}

impl Drum {
    fn from_value(value: f32) -> Self {
        match value.round() as i32 {
            i32::MIN..=0 => Self::Taiko,
            1 => Self::Tom,
            2 => Self::Synth,
            3 => Self::Agogo,
            _ => Self::Woodblock,
        }
    }

    fn modes(self) -> &'static [Mode] {
        match self {
            Self::Taiko => &TAIKO,
            Self::Tom => &TOM,
            Self::Synth => &SYNTH,
            Self::Agogo => &AGOGO,
            Self::Woodblock => &WOODBLOCK,
        }
    }

    const fn voicing(self) -> Voicing {
        match self {
            Self::Taiko => Voicing {
                ring: 1.0,
                loss_slope: 0.5,
                sweep: 7.0,
                settle: 0.055,
                contact: 0.004_5,
                body_follows: 0.5,
                draft: 9,
                level: 1.0,
            },
            Self::Tom => Voicing {
                ring: 0.5,
                loss_slope: 0.5,
                sweep: 5.0,
                settle: 0.022,
                contact: 0.003,
                body_follows: 0.6,
                draft: 7,
                level: 1.410,
            },
            Self::Synth => Voicing {
                ring: 0.25,
                loss_slope: 0.15,
                sweep: 22.0,
                settle: 0.045,
                contact: 0.002_5,
                body_follows: 1.0,
                draft: 3,
                level: 2.267,
            },
            Self::Agogo => Voicing {
                ring: 0.52,
                loss_slope: 0.26,
                sweep: 0.0,
                settle: 0.05,
                contact: 0.000_75,
                body_follows: 1.0,
                draft: 5,
                level: 1.455,
            },
            Self::Woodblock => Voicing {
                ring: 0.168,
                loss_slope: 0.3,
                sweep: 0.0,
                settle: 0.05,
                contact: 0.001_20,
                body_follows: 1.0,
                draft: 4,
                level: 2.530,
            },
        }
    }
}

impl Voicing {
    /// Cents a stroke of `strength` starts the instrument above its note: a head's stretch
    /// goes as the square of how far it is driven, and the least touch still dents it.
    fn sweep_cents(&self, pitch_drop: f32, strength: f32) -> f32 {
        100.0 * self.sweep * pitch_drop * (0.1 + 0.9 * strength * strength)
    }

    /// How long a stick of `hardness` stays on a surface tuned to `note` hertz: a soft stick
    /// keeps it there longer, a faster stroke less, as the fifth root of its speed. A drum
    /// tuned higher is a smaller and tauter one played with a lighter stick, which leaves it
    /// sooner by nearly as much as the note is higher — so a stroke reaches about as far up
    /// the modes of a small drum as of a large one.
    fn contact_seconds(&self, hardness: f32, note: f32, velocity: f32) -> f32 {
        self.contact
            * 0.2_f32.powf(hardness)
            * velocity.max(0.05).powf(-0.2)
            * (REFERENCE_HZ / note).clamp(0.05, 8.0).powf(CONTACT_SLOPE)
    }
}

pub(super) fn descriptors() -> Vec<ParamDescriptor> {
    vec![
        ParamDescriptor::new(P_INSTRUMENT, "instrument", "Instrument", 0.0, 4.0, 0.0)
            .with_choices(INSTRUMENTS),
        ParamDescriptor::percent(P_HARDNESS, "hardness", "Stick Hardness", 0.58),
        ParamDescriptor::percent(P_POSITION, "position", "Strike Position", 0.28),
        ParamDescriptor::percent(P_PITCH_DROP, "pitch_drop", "Pitch Sweep", 0.45),
        ParamDescriptor::new(P_DECAY, "decay", "Decay", 0.15, 10.0, 2.4)
            .with_unit(ParamUnit::Seconds)
            .with_curve(ParamValueCurve::Logarithmic),
        ParamDescriptor::percent(P_DAMPING, "damping", "Damping", 0.28),
        ParamDescriptor::percent(P_SHELL, "shell", "Shell & Noise", 0.55),
        ParamDescriptor::new(P_RELEASE, "release", "Release", 0.04, 4.0, 1.2)
            .with_unit(ParamUnit::Seconds)
            .with_curve(ParamValueCurve::Logarithmic),
        ParamDescriptor::new(P_TECHNIQUE, "technique", "Technique", 0.0, 1.0, 0.0)
            .with_choices(TECHNIQUES),
        ParamDescriptor::new(P_ROLL_RATE, "roll_rate", "Roll Rate", 4.0, 24.0, 11.5)
            .with_unit(ParamUnit::Hertz),
    ]
}

#[derive(Clone, Copy, Debug, Default)]
struct Settings {
    drum: Drum,
    hardness: f32,
    /// How far out from the middle the stick lands, as a share of the radius.
    position: f32,
    pitch_drop: f32,
    decay: f32,
    damping: f32,
    shell: f32,
    release: f32,
    roll: bool,
    roll_rate: f32,
}

/// Brings an oscillator's harmonic at `re + i·im` up to `level` without moving where it is
/// heard: a pad retriggers the envelope, it does not push on something already swinging.
fn retrigger(re: f32, im: f32, level: f32) -> f32 {
    let reach = (level * level - im * im).max(0.0).sqrt();
    if re >= 0.0 {
        re.max(reach)
    } else {
        re.min(-reach)
    }
}

#[derive(Clone, Debug, Default)]
struct Voice {
    rotors: Rotors,
    /// The instrument the note was started on; choosing another leaves it to ring as it is.
    drum: Drum,
    /// Where each mode sounds once the stroke's sweep has fallen away; zero for a mode the
    /// sample rate has no room for.
    hz: [f32; COUNT],
    nepers: [f32; COUNT],
    /// How each mode takes a stroke where this note's stick lands, before the contact.
    shapes: [f32; COUNT],
    modes: usize,
    pitch: f32,
    velocity: f32,
    /// How long the stick stays on the surface for this note, in seconds.
    seconds: f32,
    hardness: f32,
    contact: f32,
    rim: f32,
    level: f32,
    sounding: bool,
    held: bool,
    /// Cents the stroke has the head or the oscillator above its note now, what is left of
    /// them a tick later, and the cents and the bend the poles were last set for.
    sweep: f32,
    sweep_keep: f32,
    tuned: f32,
    bent: f32,
    /// Whether the modes' losses have changed since the poles were set.
    stale: bool,
    /// Loss a later stroke at the same pitch has added to every mode.
    absorbed: f32,
    /// Samples to the next stroke of a roll, and how many have been played.
    next_stroke: f32,
    strokes: u32,
    /// A number that differs from note to note, for the roll's unevenness.
    seed: u32,
    /// Samples the stick is still on the surface, for the picture.
    touching: usize,
    blow: (f32, f32),
    pan: f32,
    pan_now: f32,
    declick: Declick,
    mute: Mute,
    last: f32,
    moving: f32,
    loudest: f32,
    /// The stick on the surface.
    stick: Impact,
    /// The stick on the rim, or the electronic drum's noise.
    slap: Impact,
    /// The electronic drum's noise filter and where it rests, in hertz.
    noise: Option<Biquad>,
    noise_hz: f32,
}

impl Voice {
    /// Sets every pole for the sweep as it stands and a bend of `bend` cents.
    fn retune(&mut self, bend: f32, rate: f32) {
        let ceiling = rate * 0.49;
        for (index, spec) in self.drum.modes().iter().enumerate().take(self.modes) {
            let cents = bend
                + if spec.follows_sweep() {
                    self.sweep
                } else {
                    0.0
                };
            for half in 0..2 {
                let phasor = 2 * index + half;
                if self.hz[index] <= 0.0 || (half == 1 && spec.split <= 0.0) {
                    self.rotors.turn(phasor, 0.0, 0.0);
                    continue;
                }
                let above = cents + half as f32 * spec.split;
                // A bend or a sweep past the band edge waits there and comes back down.
                let hz = (self.hz[index] * (above / 1200.0).exp2()).min(ceiling);
                let (cosine, sine) = pole(hz, self.nepers[index], rate);
                self.rotors.turn(phasor, cosine, sine);
            }
        }
        self.tuned = self.sweep;
        self.bent = bend;
        self.stale = false;
    }

    /// The stick comes down with `strength`: every mode is pushed by what the contact gives
    /// it, the head or the oscillator is thrown sharp, and the stick's own sound is added.
    fn strike(
        &mut self,
        strength: f32,
        seconds: f32,
        hardness: f32,
        settings: &Settings,
        rate: f32,
    ) {
        let drum = self.drum;
        for (mode, spec) in drum.modes().iter().enumerate().take(self.modes) {
            if self.hz[mode] <= 0.0 {
                continue;
            }
            // Nothing touches an oscillator: the pad only tells it when.
            let spectrum = if drum == Drum::Synth {
                1.0
            } else {
                contact_spectrum(self.hz[mode], seconds)
            };
            let push = strength * self.shapes[mode] * spectrum;
            for (half, share) in [1.0, spec.twin].into_iter().enumerate() {
                if half == 1 && spec.split <= 0.0 {
                    break;
                }
                let phasor = 2 * mode + half;
                let (re, im) = self.rotors.at(phasor);
                // Struck into the velocity half and heard on the other.
                let re = if drum == Drum::Synth {
                    retrigger(re, im, push * share)
                } else {
                    re + push * share
                };
                self.rotors.place(phasor, re, im);
            }
        }
        self.sweep = self
            .sweep
            .max(drum.voicing().sweep_cents(settings.pitch_drop, strength));
        let hardness = hardness.clamp(0.0, 1.0);
        let rim = self.rim;
        let seed = self
            .seed
            .wrapping_add(self.strokes.wrapping_mul(0x85EB_CA6B));
        let other = seed ^ 0x5BD1_E995;
        match drum {
            // Oak on hide, a dull slap; and on the tacked rim, wood on wood.
            Drum::Taiko => {
                self.stick.trigger(
                    seed,
                    strength * (0.10 + 0.24 * hardness) * (1.0 - 0.5 * rim),
                    140.0,
                    800.0 + 2_400.0 * hardness,
                    0.012 - 0.005 * hardness,
                    rate,
                );
                self.slap.trigger(
                    other,
                    strength * rim * (0.9 + 1.2 * hardness),
                    1_500.0,
                    8_000.0,
                    0.004,
                    rate,
                );
            }
            // Hickory on plastic, and on the steel hoop.
            Drum::Tom => {
                self.stick.trigger(
                    seed,
                    strength * (0.10 + 0.26 * hardness) * (1.0 - 0.5 * rim),
                    250.0,
                    1_800.0 + 5_000.0 * hardness,
                    0.008 - 0.004 * hardness,
                    rate,
                );
                self.slap.trigger(
                    other,
                    strength * rim * (1.6 + 2.0 * hardness),
                    2_000.0,
                    9_000.0,
                    0.003,
                    rate,
                );
            }
            // The knock of the stick on the pad's hard face, and the noise the hit lets
            // through the filter: more of it the harder the hit, by more than the tone grows.
            Drum::Synth => {
                self.stick.trigger(
                    seed,
                    strength * (0.16 + 0.50 * hardness) * (1.0 + 0.6 * rim),
                    1_800.0,
                    3_500.0,
                    0.002_5,
                    rate,
                );
                let ring = settings.decay * drum.voicing().ring;
                self.slap.trigger(
                    other,
                    strength * strength.sqrt() * settings.shell * 1.6,
                    300.0,
                    12_000.0,
                    (0.012 + 0.03 * ring).min(0.12),
                    rate,
                );
            }
            // Wood on sheet iron: a bright metallic tick, over before the bell has turned twice.
            Drum::Agogo => {
                self.stick.trigger(
                    seed,
                    strength * (0.12 + 0.32 * hardness),
                    3_800.0,
                    12_500.0,
                    0.001_4,
                    rate,
                );
            }
            // Wood on wood, the knock that is the front of the block's note.
            Drum::Woodblock => {
                self.stick.trigger(
                    seed,
                    strength * (0.10 + 0.25 * hardness),
                    1_200.0,
                    7_000.0,
                    0.002,
                    rate,
                );
            }
        }
        self.touching = (seconds * rate) as usize;
    }

    /// Where the electronic drum's noise filter stands with the sweep as it is.
    fn noise_coefficients(&self, rate: f32) -> BiquadCoefficients {
        let hz = self.noise_hz * (NOISE_FOLLOWS * self.sweep / 1200.0).exp2();
        BiquadCoefficients::bandpass(rate.into(), hz.min(rate * 0.4), NOISE_Q)
    }

    /// A number between zero and one that is the same for the same stroke of the same note.
    fn scatter(&self, salt: u32) -> f32 {
        let mut x = self
            .seed
            .wrapping_mul(0x9E37_79B9)
            .wrapping_add(self.strokes.wrapping_mul(0x85EB_CA6B))
            .wrapping_add(salt.wrapping_mul(0xC2B2_AE35));
        x ^= x >> 16;
        x = x.wrapping_mul(0x7FEB_352D);
        x ^= x >> 15;
        x as f32 / u32::MAX as f32
    }
}

/// The five melodic percussion instruments.
pub(super) struct Drums {
    rate: f32,
    settings: Settings,
    performance: Performance,
    voices: Vec<Voice>,
    pan_step: f32,
}

impl Drums {
    pub(super) fn new() -> Self {
        Self {
            rate: 48_000.0,
            settings: Settings::default(),
            performance: Performance::default(),
            voices: Vec::new(),
            pan_step: 1.0,
        }
    }

    /// Works out how fast each mode of voice `index` dies, for the controls as they stand.
    fn set_rates(&mut self, index: usize) {
        let settings = self.settings;
        let Some(voice) = self.voices.get_mut(index) else {
            return;
        };
        let voicing = voice.drum.voicing();
        let note = hertz(voice.pitch);
        let base = decay_rate(settings.decay * voicing.ring)
            * (note / REFERENCE_HZ).max(0.05).powf(voicing.loss_slope);
        let whole = 1.0 + DAMPING_WHOLE * settings.damping.powi(3);
        let let_go = if voice.held {
            0.0
        } else {
            decay_rate(settings.release)
        };
        for (mode, spec) in voice.drum.modes().iter().enumerate().take(voice.modes) {
            // A palm or a cloth on the surface takes the high modes first, and so does the
            // hand that stops a note.
            let above = (voice.hz[mode] / note - 1.0).max(0.0);
            voice.nepers[mode] = base / spec.sustain
                * (whole + DAMPING_REACH * settings.damping * above)
                + let_go * (1.0 + 0.5 * above)
                + voice.absorbed;
        }
        voice.stale = true;
    }
}

impl Engine for Drums {
    fn prepare(&mut self, rate: f32, voices: usize) {
        self.rate = rate;
        self.voices = (0..voices)
            .map(|_| {
                let mut voice = Voice::default();
                voice.rotors.prepare(PHASORS);
                voice
            })
            .collect();
        self.pan_step = 1.0 - (-1.0 / (0.010 * rate)).exp();
        self.reset();
    }

    fn reset(&mut self) {
        for voice in &mut self.voices {
            voice.rotors.clear();
            voice.sounding = false;
            voice.held = false;
            voice.declick = Declick::default();
            voice.mute.open();
            voice.last = 0.0;
            voice.stick.reset();
            voice.slap.reset();
            voice.noise = None;
        }
    }

    fn configure(&mut self, params: &ParamBank) {
        self.settings = Settings {
            drum: Drum::from_value(params.at(P_INSTRUMENT)),
            hardness: params.at(P_HARDNESS),
            position: params.at(P_POSITION),
            pitch_drop: params.at(P_PITCH_DROP),
            decay: params.at(P_DECAY),
            damping: params.at(P_DAMPING),
            shell: params.at(P_SHELL),
            release: params.at(P_RELEASE),
            roll: params.at(P_TECHNIQUE) >= 0.5,
            roll_rate: params.at(P_ROLL_RATE),
        };
        for index in 0..self.voices.len() {
            if self.voices[index].sounding {
                self.set_rates(index);
            }
        }
    }

    fn start(&mut self, index: usize, note: &Note, quality: Quality) {
        let (rate, settings) = (self.rate, self.settings);
        let drum = settings.drum;
        let absorb = decay_rate(RESTRIKE_SECONDS) * (0.4 + 0.6 * note.velocity);
        for (other, voice) in self.voices.iter_mut().enumerate() {
            if other != index
                && voice.sounding
                && voice.drum == drum
                && (voice.pitch - note.pitch).abs() < 0.5
            {
                voice.absorbed += absorb;
                for nepers in voice.nepers.iter_mut().take(voice.modes) {
                    *nepers += absorb;
                }
                voice.stale = true;
            }
        }
        let voicing = drum.voicing();
        let table = drum.modes();
        // The note written is the one heard: the first mode of every table.
        let hz = hertz(note.pitch);
        let contact = match note.touch {
            Some(at) => at.clamp(0.0, 1.0),
            None => settings.position,
        };
        let rim = rim_share(contact);
        let hardness = self.performance.hardness(settings.hardness);
        let seconds = voicing.contact_seconds(hardness, hz, note.velocity);
        let budget = if quality == Quality::Draft {
            voicing.draft
        } else {
            table.len()
        };
        let limit = rate * 0.45;
        let width = self.performance.width;
        let bend = self.performance.bend * 100.0;
        let Some(voice) = self.voices.get_mut(index) else {
            return;
        };
        voice.declick = if note.stolen {
            Declick::from(voice.last, rate)
        } else {
            Declick::default()
        };
        voice.rotors.clear();
        voice.stick.reset();
        voice.slap.reset();
        voice.mute.open();
        voice.drum = drum;
        voice.pitch = note.pitch;
        voice.velocity = note.velocity;
        voice.seconds = seconds;
        voice.hardness = hardness;
        voice.contact = contact;
        voice.rim = rim;
        voice.level = voicing.level;
        voice.pan = note.pan;
        voice.pan_now = note.pan * width;
        voice.held = true;
        voice.sounding = true;
        voice.seed = note.seed;
        voice.strokes = 1;
        voice.next_stroke = rate / settings.roll_rate.max(1.0);
        voice.blow = (seconds, note.velocity);
        voice.absorbed = 0.0;
        voice.sweep = 0.0;
        // A large slack head takes longer to give up its stretch than a small taut one.
        let settle = voicing.settle * (REFERENCE_HZ / hz).clamp(0.25, 4.0).powf(0.2);
        voice.sweep_keep = (-(TICK as f32) / (settle * rate)).exp();
        voice.modes = budget.min(table.len()).min(COUNT);
        for (mode, spec) in table.iter().enumerate().take(voice.modes) {
            let sounding = spec.hz(hz, voicing.body_follows);
            let fits = sounding < limit;
            voice.hz[mode] = if fits { sounding } else { 0.0 };
            voice.shapes[mode] = if fits {
                spec.taken(contact, rim, settings.shell)
            } else {
                0.0
            };
        }
        voice.rotors.set_len(2 * voice.modes);
        for (mode, spec) in table.iter().enumerate().take(voice.modes) {
            for half in 0..2 {
                let heard = half == 0 || spec.split > 0.0;
                voice.rotors.set(
                    2 * mode + half,
                    Rotor {
                        cosine: 0.0,
                        sine: 0.0,
                        drive: 0.0,
                        listen_re: 0.0,
                        listen_im: if heard { spec.radiates } else { 0.0 },
                    },
                );
            }
        }
        voice.noise_hz = (hz * 5.0).clamp(1_400.0, 5_200.0);
        self.set_rates(index);
        let voice = &mut self.voices[index];
        let opening = if settings.roll { ROLL_OPENING } else { 1.0 };
        voice.strike(note.velocity * opening, seconds, hardness, &settings, rate);
        voice.retune(bend, rate);
        voice.noise = (drum == Drum::Synth).then(|| Biquad::new(voice.noise_coefficients(rate)));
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
        self.set_rates(index);
    }

    fn silence(&mut self, index: usize) {
        let rate = self.rate;
        if let Some(voice) = self.voices.get_mut(index) {
            voice.held = false;
            voice.mute.close(rate);
        }
    }

    fn perform(&mut self, performance: &Performance) {
        self.performance = *performance;
    }

    fn render(&mut self, mid: &mut [f32], side: &mut [f32], tick: bool) {
        let frames = mid.len().min(side.len()).min(TICK);
        let width = self.performance.width;
        let (rate, settings) = (self.rate, self.settings);
        let bend = self.performance.bend * 100.0;
        if tick {
            for voice in self.voices.iter_mut().filter(|voice| voice.sounding) {
                voice.moving = voice.rotors.settle(FLOOR);
                let rolling = settings.roll && voice.held;
                let quiet = voice.moving == 0.0
                    && !voice.stick.is_active()
                    && !voice.slap.is_active()
                    && !rolling;
                if quiet || voice.mute.is_closed() {
                    voice.sounding = false;
                    voice.rotors.rest();
                    voice.stick.reset();
                    voice.slap.reset();
                    continue;
                }
                voice.loudest = voice.loudest.max(voice.moving);
                voice.sweep *= voice.sweep_keep;
                if voice.sweep < ARRIVED {
                    voice.sweep = 0.0;
                }
                if rolling {
                    voice.next_stroke -= TICK as f32;
                    if voice.next_stroke <= 0.0 {
                        voice.strokes = voice.strokes.wrapping_add(1);
                        let hand = if voice.strokes.is_multiple_of(2) {
                            1.0
                        } else {
                            -1.0
                        };
                        let strength = voice.velocity
                            * ROLL_STRENGTH
                            * (1.0 + 0.04 * hand)
                            * (1.0 + ROLL_SCATTER * (2.0 * voice.scatter(1) - 1.0));
                        let seconds = voice.seconds * (1.0 - 0.06 * hand);
                        let hardness = (voice.hardness + 0.05 * hand).clamp(0.0, 1.0);
                        voice.strike(strength, seconds, hardness, &settings, rate);
                        let gap = rate / settings.roll_rate.max(1.0);
                        voice.next_stroke +=
                            gap * (1.0 + ROLL_JITTER * (2.0 * voice.scatter(2) - 1.0));
                    }
                }
                if voice.stale || voice.sweep != voice.tuned || bend != voice.bent {
                    voice.retune(bend, rate);
                    if voice.slap.is_active() && voice.noise.is_some() {
                        let coefficients = voice.noise_coefficients(rate);
                        if let Some(filter) = voice.noise.as_mut() {
                            filter.set_coefficients(coefficients);
                        }
                    }
                }
            }
        }
        let mut surface = [0.0_f32; TICK];
        for voice in self.voices.iter_mut().filter(|voice| voice.sounding) {
            let surface = &mut surface[..frames];
            surface.fill(0.0);
            voice.rotors.ring(surface);
            voice.touching = voice.touching.saturating_sub(frames);
            let target = voice.pan * width;
            for ((sample, to_mid), to_side) in
                surface.iter().zip(mid.iter_mut()).zip(side.iter_mut())
            {
                let stick = voice.stick.next();
                // A filter left running on silence only wears its state down to nothing.
                let slap = if voice.slap.is_active() {
                    let slap = voice.slap.next();
                    voice
                        .noise
                        .as_mut()
                        .map_or(slap, |filter| filter.process_sample(slap))
                } else {
                    0.0
                };
                let heard = (*sample + stick + slap) * voice.level * voice.mute.next()
                    + voice.declick.next();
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
        self.voices.get(index).is_some_and(|voice| voice.held)
    }

    fn observe(&self, index: usize, picture: &mut MotionVoice) {
        let Some(voice) = self.voices.get(index) else {
            return;
        };
        picture.level = self.level(index);
        picture.contact = voice.contact;
        picture.excitation = if voice.touching > 0 { 1.0 } else { 0.0 };
        let table = voice.drum.modes();
        // The surface seen from above on an eight-by-eight grid, each mode and its twin at
        // right angles.
        let side = (picture.points.len() as f32).sqrt().round() as usize;
        for (at, point) in picture.points.iter_mut().enumerate() {
            let (row, column) = (at / side.max(1), at % side.max(1));
            let x = (column as f32 + 0.5) / side as f32 * 2.0 - 1.0;
            let y = (row as f32 + 0.5) / side as f32 * 2.0 - 1.0;
            let radius = x.hypot(y);
            *point = if radius > 1.0 {
                0.0
            } else {
                let angle = y.atan2(x);
                table
                    .iter()
                    .enumerate()
                    .take(voice.modes)
                    .map(|(mode, spec)| {
                        let (diameters, zero) = spec.drawn(mode);
                        let turn = diameters as f32 * angle;
                        let moving = voice.rotors.at(2 * mode).1 * turn.cos()
                            + voice.rotors.at(2 * mode + 1).1 * turn.sin();
                        moving / spec.ratio.sqrt() * membrane(diameters, zero, radius)
                    })
                    .sum::<f32>()
                    * DISPLAY
            };
        }
        for (mode, value) in picture.partials.iter_mut().enumerate() {
            *value = if mode < voice.modes {
                let (a, b) = (voice.rotors.at(2 * mode), voice.rotors.at(2 * mode + 1));
                a.0.hypot(a.1).hypot(b.0.hypot(b.1)) * DISPLAY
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
    use std::ops::Range;

    use auris_core::motion::{MotionGeometry, TOUCH_CONTROLLER};
    use auris_core::{
        AudioBuffer, Instrument, NoteEvent, ParamId, Parameterized, PrepareContext, ProcessContext,
    };
    use auris_dsp::loudness::integrated_lufs;

    use super::*;
    use crate::level_reference::{REFERENCE_LUFS, phrase, render};
    use crate::test_support::{Rig, count_allocations, goertzel, max_step, peak, rms};
    use crate::{Model, Physical};

    const RATE: f64 = 48_000.0;
    const ALL: [Drum; 5] = [
        Drum::Taiko,
        Drum::Tom,
        Drum::Synth,
        Drum::Agogo,
        Drum::Woodblock,
    ];

    fn drum(kind: Drum) -> Physical {
        let mut instrument = Physical::new(Model::Taiko);
        assert!(instrument.set_param_by_key("instrument", f32::from(kind as u8)));
        instrument
    }

    fn rig(kind: Drum) -> Rig {
        Rig::new(Box::new(drum(kind)), RATE, 256, 2)
    }

    /// A rig with `controls` set by key before anything is played.
    fn set(kind: Drum, controls: &[(&str, f32)]) -> Rig {
        let mut rig = rig(kind);
        for (key, value) in controls {
            rig.set_param(key, *value);
        }
        rig
    }

    fn on(frame: u32, pitch: u8, velocity: f32) -> NoteEvent {
        NoteEvent::note_on(frame, pitch, velocity)
    }

    fn off(frame: u32, pitch: u8) -> NoteEvent {
        NoteEvent::NoteOff { frame, key: pitch }
    }

    fn hz(pitch: u8) -> f64 {
        440.0 * ((f64::from(pitch) - 69.0) / 12.0).exp2()
    }

    fn db(ratio: f64) -> f64 {
        20.0 * ratio.max(1.0e-12).log10()
    }

    /// How much of `samples` is at `hz`, read through a Hann window so that a mode a few
    /// hundred hertz away does not leak into a short stretch.
    fn windowed(samples: &[f32], hz: f64) -> f64 {
        let last = (samples.len() - 1) as f64;
        let shaped: Vec<f32> = samples
            .iter()
            .enumerate()
            .map(|(n, sample)| {
                let window = 0.5 - 0.5 * (std::f64::consts::TAU * n as f64 / last).cos();
                (f64::from(*sample) * window * 2.0) as f32
            })
            .collect();
        goertzel(&shaped, RATE, hz)
    }

    /// Cents from `hz` at which the windowed spectrum of `samples` peaks, searched over
    /// `cents` in steps of `step`.
    fn peak_cents(samples: &[f32], hz: f64, cents: Range<i32>, step: usize) -> f64 {
        cents
            .step_by(step)
            .map(f64::from)
            .max_by(|a, b| {
                let strength = |cents: f64| windowed(samples, hz * (cents / 1200.0).exp2());
                strength(*a).total_cmp(&strength(*b))
            })
            .unwrap()
    }

    /// What of `samples` lies between `low` and `high` hertz, through two second-order
    /// sections at each end.
    fn band(samples: &[f32], low: f32, high: f32) -> Vec<f32> {
        let q = std::f32::consts::FRAC_1_SQRT_2;
        let mut sections = [
            Biquad::new(BiquadCoefficients::highpass(RATE, low, q)),
            Biquad::new(BiquadCoefficients::highpass(RATE, low, q)),
            Biquad::new(BiquadCoefficients::lowpass(RATE, high, q)),
            Biquad::new(BiquadCoefficients::lowpass(RATE, high, q)),
        ];
        samples
            .iter()
            .map(|sample| {
                sections
                    .iter_mut()
                    .fold(*sample, |x, section| section.process_sample(x))
            })
            .collect()
    }

    /// Seconds until the level of `samples`, read ten milliseconds at a time, has fallen
    /// `drop` decibels under its loudest for good.
    fn ring_seconds(samples: &[f32], drop: f64) -> f64 {
        let levels: Vec<f32> = samples.chunks(480).map(rms).collect();
        let floor =
            f64::from(levels.iter().fold(0.0_f32, |a, b| a.max(*b))) * 10f64.powf(-drop / 20.0);
        let last = levels
            .iter()
            .rposition(|level| f64::from(*level) >= floor)
            .unwrap_or(0);
        (last + 1) as f64 * 0.01
    }

    fn seconds(value: f64) -> usize {
        (value * RATE) as usize
    }

    #[test]
    fn the_controls_are_the_ten_listed_and_then_the_common_three() {
        let instrument = Physical::new(Model::Taiko);
        let expected: [(&str, &str, f32, f32, f32); 13] = [
            ("instrument", "Instrument", 0.0, 4.0, 0.0),
            ("hardness", "Stick Hardness", 0.0, 1.0, 0.58),
            ("position", "Strike Position", 0.0, 1.0, 0.28),
            ("pitch_drop", "Pitch Sweep", 0.0, 1.0, 0.45),
            ("decay", "Decay", 0.15, 10.0, 2.4),
            ("damping", "Damping", 0.0, 1.0, 0.28),
            ("shell", "Shell & Noise", 0.0, 1.0, 0.55),
            ("release", "Release", 0.04, 4.0, 1.2),
            ("technique", "Technique", 0.0, 1.0, 0.0),
            ("roll_rate", "Roll Rate", 4.0, 24.0, 11.5),
            ("level", "Level", -60.0, 6.0, -12.0),
            ("width", "Stereo Width", 0.0, 2.0, 1.0),
            ("quality", "Quality", 0.0, 2.0, 1.0),
        ];
        let parameters = instrument.parameters();
        assert_eq!(parameters.len(), expected.len());
        for (index, (descriptor, (key, name, min, max, default))) in
            parameters.iter().zip(expected).enumerate()
        {
            assert_eq!(descriptor.id.index(), index, "`{key}`");
            assert_eq!(descriptor.key, key);
            assert_eq!(descriptor.name, name);
            assert_eq!((descriptor.min, descriptor.max), (min, max), "`{key}`");
            assert_eq!(descriptor.default, default, "`{key}`");
        }
        let labels = |key: &str| -> Vec<String> {
            instrument
                .descriptor_for_key(key)
                .unwrap()
                .choices
                .iter()
                .map(ToString::to_string)
                .collect()
        };
        assert_eq!(
            labels("instrument"),
            ["Taiko", "Melodic Tom", "Synth Drum", "Agogo", "Woodblock"]
        );
        assert_eq!(labels("technique"), ["Single", "Roll"]);
        for key in ["decay", "release"] {
            assert_eq!(
                instrument.descriptor_for_key(key).unwrap().curve,
                ParamValueCurve::Logarithmic,
                "`{key}`"
            );
        }
    }

    #[test]
    fn the_model_is_wired_as_melodic_percussion() {
        let model = Model::Taiko;
        assert_eq!(model.id(), "auris.physical.taiko");
        assert_eq!(model.name(), "Physical Melodic Percussion");
        assert_eq!(Model::from_id("auris.physical.taiko"), Some(model));
        assert!(Model::ALL.contains(&model));
        assert_eq!(model.voices(), 16);
        assert_eq!(model.geometry(), MotionGeometry::Membrane);
        assert!(!model.is_sustained() && !model.has_dampers());
        let image = model.stereo_image();
        assert_eq!(image.position(56.0), 0.0);
        assert!((image.position(80.0) - 0.30).abs() < 1.0e-6);
        assert!((image.position(44.0) + 0.15).abs() < 1.0e-6);
        let selector = model.instrument_selector().expect("an instrument control");
        assert_eq!(
            (selector.key.as_ref(), selector.choices.len()),
            ("instrument", 5)
        );
        let instrument = Physical::new(model);
        assert_eq!(instrument.descriptor().id, "auris.physical.taiko");
        assert_eq!(instrument.descriptor().name, "Physical Melodic Percussion");
    }

    #[test]
    fn every_table_fits_a_voice_and_starts_on_its_note() {
        for kind in ALL {
            let table = kind.modes();
            let voicing = kind.voicing();
            assert!(table.len() <= COUNT, "{kind:?} has {} modes", table.len());
            assert!((1..=table.len()).contains(&voicing.draft), "{kind:?}");
            assert_eq!(table[0].ratio, 1.0, "{kind:?}");
            assert_eq!(Drum::from_value(f32::from(kind as u8)), kind);
            for (index, spec) in table.iter().enumerate() {
                assert!(
                    spec.sustain > 0.0 && spec.sustain <= 1.0,
                    "{kind:?} {index}"
                );
                if let Part::Head { diameters, zero } = spec.part {
                    assert!(
                        bessel(diameters, zero).abs() < 2.0e-4,
                        "{kind:?} mode {index}: J{diameters}({zero}) is not a zero"
                    );
                }
                // Nothing that follows the stroke stands within a third of the note but the
                // note: the ear has one pitch to find.
                let near = (0.8..1.25).contains(&spec.ratio) && spec.follows_sweep();
                assert!(
                    index == 0 || !near,
                    "{kind:?} mode {index} at {}",
                    spec.ratio
                );
            }
        }
        assert_eq!(TAIKO.len(), 21);
        assert_eq!(Drum::from_value(f32::NAN), Drum::Taiko);
        assert_eq!(Drum::from_value(9.0), Drum::Woodblock);
    }

    #[test]
    fn the_agogo_and_the_woodblock_have_the_ratios_of_a_split_shell_and_a_bar() {
        let twin = |spec: &Mode| spec.ratio * (spec.split / 1200.0).exp2();
        assert!(
            (twin(&AGOGO[0]) - 1.012).abs() < 1.0e-4,
            "{}",
            twin(&AGOGO[0])
        );
        assert!(
            (twin(&AGOGO[1]) - 2.41).abs() < 1.0e-3,
            "{}",
            twin(&AGOGO[1])
        );
        let ratios: Vec<f32> = AGOGO.iter().take(5).map(|spec| spec.ratio).collect();
        assert_eq!(ratios, [1.0, 2.38, 3.86, 5.15, 6.72]);
        let lip: Vec<f32> = WOODBLOCK
            .iter()
            .filter(|spec| matches!(spec.part, Part::Tone { .. }))
            .take(3)
            .map(|spec| spec.ratio)
            .collect();
        assert_eq!(lip, [1.0, 2.76, 5.40]);
        // The air in the slot is tuned to the lip, and outlasts it.
        let cavity = WOODBLOCK
            .iter()
            .find(|spec| matches!(spec.part, Part::Body { .. }))
            .unwrap();
        assert_eq!(cavity.ratio, 1.0);
        assert!(cavity.sustain > 2.0 * WOODBLOCK[0].sustain);
    }

    #[test]
    fn a_stroke_in_the_middle_wakes_only_the_modes_with_no_nodal_diameter() {
        assert!(membrane(0, 2.404_8, 0.0) > 0.5);
        for (diameters, zero) in [(1, 3.831_7), (2, 5.135_6), (3, 6.380_2)] {
            assert!(membrane(diameters, zero, 0.0).abs() < 1.0e-6);
            assert!(membrane(diameters, zero, 0.5).abs() > 0.2);
            // The hide is tacked down at the rim and does not move there.
            assert!(membrane(diameters, zero, 1.0).abs() < 2.0e-3);
        }
        assert_eq!(rim_share(0.15), 0.0);
        assert_eq!(rim_share(RIM_FROM), 0.0);
        assert_eq!(rim_share(1.0), 1.0);
        assert!(rim_share(0.8) < rim_share(0.92));
    }

    #[test]
    fn every_instrument_sounds_the_key_it_is_played_on() {
        // Once the stroke's sweep has fallen away, and while there is still something to hear.
        let heard = |kind: Drum| match kind {
            Drum::Taiko => 0.25..0.85,
            Drum::Tom => 0.15..0.60,
            Drum::Synth => 0.30..0.60,
            Drum::Agogo => 0.05..0.50,
            Drum::Woodblock => 0.01..0.15,
        };
        for kind in ALL {
            for pitch in [48_u8, 60, 72, 84] {
                let mut rig = rig(kind);
                let audio = rig.render(seconds(0.9), &[on(0, pitch, 0.8)]);
                let window = heard(kind);
                let steady = &audio[seconds(window.start)..seconds(window.end)];
                let cents = peak_cents(steady, hz(pitch), -150..151, 1);
                assert!(cents.abs() <= 8.0, "{kind:?} MIDI {pitch}: {cents} cents");
                assert!(
                    windowed(steady, hz(pitch)) > 1.0e-5,
                    "{kind:?} MIDI {pitch} has no fundamental"
                );
            }
        }
    }

    #[test]
    fn the_whole_keyboard_plays_and_comes_to_rest() {
        for kind in ALL {
            let mut rig = set(kind, &[("release", 0.1)]);
            for pitch in [0_u8, 12, 24, 108, 120, 127] {
                let audio = rig.render(seconds(0.25), &[on(0, pitch, 0.9), off(2_400, pitch)]);
                assert!(audio.iter().all(|sample| sample.is_finite()));
                assert!(peak(&audio) > 1.0e-4, "{kind:?} MIDI {pitch} is silent");
            }
            rig.render(seconds(2.0), &[]);
            assert_eq!(rig.instrument.active_voices(), 0, "{kind:?}");
        }
    }

    /// Cents above the note a stroke is heard at over its first `length` seconds.
    fn opening_cents(kind: Drum, controls: &[(&str, f32)], velocity: f32, length: f64) -> f64 {
        let mut rig = set(kind, controls);
        let audio = rig.render(seconds(0.2), &[on(0, 72, velocity)]);
        peak_cents(&audio[..seconds(length)], hz(72), -300..1500, 10)
    }

    #[test]
    fn a_hard_blow_starts_the_taiko_sharp_and_it_falls_to_its_note() {
        let sharp = opening_cents(Drum::Taiko, &[], 1.0, 0.02);
        let flat = opening_cents(Drum::Taiko, &[("pitch_drop", 0.0)], 1.0, 0.02);
        // A hard stroke at the default sweep starts three semitones up; twenty milliseconds
        // hear it on its way down from there.
        assert!((120.0..350.0).contains(&sharp), "opens {sharp} cents sharp");
        assert!(flat.abs() <= 30.0, "opens {flat} cents off with no sweep");
        let mut rig = rig(Drum::Taiko);
        let audio = rig.render(seconds(0.9), &[on(0, 72, 1.0)]);
        let settled = peak_cents(&audio[seconds(0.25)..seconds(0.85)], hz(72), -150..151, 1);
        assert!(settled.abs() <= 6.0, "settles {settled} cents off");
    }

    #[test]
    fn a_harder_blow_stretches_the_hide_further() {
        let hard = opening_cents(Drum::Taiko, &[], 1.0, 0.02);
        let soft = opening_cents(Drum::Taiko, &[], 0.4, 0.02);
        assert!(hard > soft + 60.0, "hard {hard} cents, soft {soft}");
        assert!(soft > 20.0, "a soft blow still dents the hide: {soft}");
    }

    #[test]
    fn the_pitch_sweep_control_sets_how_far_each_drum_falls() {
        for kind in [Drum::Taiko, Drum::Tom, Drum::Synth] {
            let none = opening_cents(kind, &[("pitch_drop", 0.0), ("shell", 0.0)], 1.0, 0.02);
            let some = opening_cents(kind, &[("pitch_drop", 0.45), ("shell", 0.0)], 1.0, 0.02);
            let full = opening_cents(kind, &[("pitch_drop", 1.0), ("shell", 0.0)], 1.0, 0.02);
            assert!(none.abs() <= 40.0, "{kind:?} with no sweep: {none}");
            assert!(some > none + 60.0, "{kind:?}: {none} then {some}");
            assert!(full > some + 60.0, "{kind:?}: {some} then {full}");
        }
    }

    #[test]
    fn a_tom_reaches_its_note_sooner_than_a_taiko() {
        let later = |kind: Drum| {
            let mut rig = rig(kind);
            let audio = rig.render(seconds(0.2), &[on(0, 72, 1.0)]);
            peak_cents(&audio[seconds(0.05)..seconds(0.09)], hz(72), -200..401, 2)
        };
        let (taiko, tom) = (later(Drum::Taiko), later(Drum::Tom));
        assert!(tom.abs() <= 16.0, "the tom is still {tom} cents off");
        assert!(taiko > tom + 20.0, "taiko {taiko} cents, tom {tom}");
    }

    #[test]
    fn the_synth_drum_sweeps_down_onto_its_note() {
        let quiet = [("shell", 0.0), ("hardness", 0.0)];
        let opening = opening_cents(Drum::Synth, &quiet, 1.0, 0.012);
        // Ten semitones at the default sweep, a hard hit, falling for the twelve milliseconds
        // it is listened to.
        assert!(
            (600.0..1000.0).contains(&opening),
            "opens {opening} cents up"
        );
        let mut rig = set(Drum::Synth, &quiet);
        let audio = rig.render(seconds(0.7), &[on(0, 60, 1.0)]);
        let settled = peak_cents(&audio[seconds(0.3)..seconds(0.6)], hz(60), -150..151, 1);
        assert!(settled.abs() <= 6.0, "settles {settled} cents off");
        // It falls without a step: no sample jumps further than the oscillator turns at the
        // top of its sweep.
        let top = hz(60) * (opening.max(990.0) / 1200.0).exp2();
        let turn = std::f64::consts::TAU * top / RATE;
        let loudest = f64::from(peak(&audio));
        assert!(
            f64::from(max_step(&audio[seconds(0.005)..])) < 1.5 * turn * loudest,
            "a step of {}",
            max_step(&audio[seconds(0.005)..])
        );
    }

    #[test]
    fn the_synth_oscillator_is_a_triangle_on_its_way_to_a_sine() {
        let mut rig = set(
            Drum::Synth,
            &[
                ("shell", 0.0),
                ("hardness", 0.0),
                ("pitch_drop", 0.0),
                ("damping", 0.0),
            ],
        );
        let audio = rig.render(seconds(0.2), &[on(0, 57, 0.9)]);
        let steady = &audio[seconds(0.03)..seconds(0.13)];
        let at = |harmonic: f64| windowed(steady, hz(57) * harmonic);
        let (first, second, third, fifth) = (at(1.0), at(2.0), at(3.0), at(5.0));
        assert!(
            second < first * 0.004,
            "an even harmonic: {second} of {first}"
        );
        assert!(
            (0.04..0.12).contains(&(third / first)),
            "the third is {} of the first",
            third / first
        );
        assert!(fifth < third && fifth > first * 0.005, "{fifth} of {first}");
    }

    #[test]
    fn the_pitch_sweep_leaves_the_bell_and_the_block_alone() {
        for kind in [Drum::Agogo, Drum::Woodblock] {
            let play = |sweep: f32| {
                set(kind, &[("pitch_drop", sweep)]).render(seconds(0.3), &[on(0, 64, 0.9)])
            };
            assert!(play(0.0) == play(1.0), "{kind:?} answered the sweep");
        }
    }

    #[test]
    fn a_stroke_at_the_rim_is_wood_and_little_head() {
        for kind in [Drum::Taiko, Drum::Tom] {
            let play = |position: f32| {
                set(kind, &[("position", position)]).render(seconds(0.5), &[on(0, 55, 0.9)])
            };
            let (head, rim) = (play(0.15), play(0.92));
            let click = |audio: &[f32]| rms(&band(&audio[..seconds(0.03)], 2_000.0, 8_000.0));
            let note = |audio: &[f32]| windowed(&audio[seconds(0.1)..seconds(0.4)], hz(55));
            assert!(
                click(&rim) > 2.0 * click(&head),
                "{kind:?}: the click is {} at the rim and {} on the head",
                click(&rim),
                click(&head)
            );
            assert!(
                note(&rim) < 0.5 * note(&head),
                "{kind:?}: the note is {} at the rim and {} on the head",
                note(&rim),
                note(&head)
            );
        }
    }

    #[test]
    fn the_shell_control_brings_up_the_barrel_under_a_rim_stroke() {
        let barrel = TAIKO[17].hz(hz(55) as f32, Drum::Taiko.voicing().body_follows);
        let play = |shell: f32| {
            let mut rig = set(Drum::Taiko, &[("position", 1.0), ("shell", shell)]);
            let audio = rig.render(seconds(0.1), &[on(0, 55, 0.9)]);
            windowed(&audio[..seconds(0.04)], f64::from(barrel))
        };
        let (bare, half, full) = (play(0.0), play(0.5), play(1.0));
        assert!(half > 3.0 * bare, "the barrel is {half} against {bare}");
        assert!(full > 1.6 * half, "the barrel is {full} against {half}");
    }

    #[test]
    fn a_stroke_off_the_middle_wakes_the_taikos_ringing_modes() {
        let play = |position: f32| {
            let mut rig = set(Drum::Taiko, &[("position", position), ("damping", 0.0)]);
            let audio = rig.render(seconds(0.4), &[on(0, 48, 0.8)]);
            windowed(&audio[seconds(0.1)..seconds(0.35)], hz(48) * 1.61)
        };
        let (middle, off_centre) = (play(0.0), play(0.5));
        assert!(off_centre > 20.0 * middle, "{off_centre} against {middle}");
    }

    #[test]
    fn an_agogo_beats_between_the_two_halves_of_its_note() {
        let mut rig = set(Drum::Agogo, &[("decay", 8.0), ("damping", 0.0)]);
        let audio = rig.render(seconds(0.8), &[on(0, 72, 0.8)]);
        // The note's level five milliseconds at a time, read between the pair.
        let levels: Vec<f64> = (0..150)
            .map(|frame| windowed(&audio[frame * 240..frame * 240 + 960], hz(72) * 1.006))
            .collect();
        let dips: Vec<usize> = (2..levels.len() - 2)
            .filter(|at| {
                levels[*at] < levels[at - 1]
                    && levels[*at] <= levels[at + 1]
                    && levels[*at] < levels[at - 2]
                    && levels[*at] <= levels[at + 2]
            })
            .collect();
        assert!(dips.len() >= 2, "no beating: {dips:?}");
        // Pairs 1.2 percent apart at 523 Hz pass each other 6.3 times a second.
        let period = (dips[1] - dips[0]) as f64 * 0.005;
        let expected = 1.0 / (hz(72) * 0.012);
        assert!(
            (period - expected).abs() < 0.02,
            "beats every {period} s, not {expected}"
        );
        let swell = levels[dips[0]..dips[1]]
            .iter()
            .fold(0.0_f64, |a, b| a.max(*b));
        assert!(
            swell > 1.5 * levels[dips[0]],
            "the beat is {swell} over {}",
            levels[dips[0]]
        );
    }

    #[test]
    fn an_agogos_upper_modes_clink_and_are_gone_before_its_note() {
        let mut rig = rig(Drum::Agogo);
        let audio = rig.render(seconds(0.6), &[on(0, 60, 0.8)]);
        let at = |window: Range<f64>, ratio: f64| {
            windowed(
                &audio[seconds(window.start)..seconds(window.end)],
                hz(60) * ratio,
            )
        };
        for ratio in [2.38, 3.86, 5.15] {
            let (early, late) = (
                at(0.0..0.04, ratio) / at(0.0..0.04, 1.0),
                at(0.3..0.4, ratio) / at(0.3..0.4, 1.0),
            );
            assert!(
                early > 0.1,
                "mode {ratio} is {early} of the note at the stroke"
            );
            assert!(late < 0.5 * early, "mode {ratio}: {early} then {late}");
        }
        // And it is not harmonic: nothing stands on the octave.
        assert!(at(0.0..0.04, 2.0) < 0.5 * at(0.0..0.04, 2.38));
    }

    #[test]
    fn a_woodblock_is_gone_while_a_taiko_still_rings() {
        let ring = |kind: Drum| {
            let audio = rig(kind).render(seconds(4.0), &[on(0, 48, 0.8)]);
            ring_seconds(&audio, 40.0)
        };
        let (block, taiko) = (ring(Drum::Woodblock), ring(Drum::Taiko));
        assert!(block < 0.4, "the woodblock rings {block} s");
        assert!(taiko > 1.0, "the taiko rings {taiko} s");
        // The others lie between them, the bell and the tom well short of the taiko.
        for kind in [Drum::Tom, Drum::Synth, Drum::Agogo] {
            let between = ring(kind);
            assert!(
                block < between && between < taiko,
                "{kind:?} rings {between} s"
            );
        }
    }

    #[test]
    fn a_woodblocks_lip_rings_at_a_bars_ratios_over_its_cavity() {
        let mut rig = rig(Drum::Woodblock);
        let audio = rig.render(seconds(0.3), &[on(0, 60, 0.8)]);
        let at = |ratio: f64| windowed(&audio[..seconds(0.03)], hz(60) * ratio);
        assert!(at(2.76) > 3.0 * at(2.0), "{} against {}", at(2.76), at(2.0));
        assert!(at(5.40) > 3.0 * at(4.0), "{} against {}", at(5.40), at(4.0));
        assert!(at(1.0) > at(2.76) && at(2.76) > at(5.40));
        // With the slot stopped up the block is only its lip, which is gone twice as soon.
        let tail = |shell: f32| {
            let mut rig = set(Drum::Woodblock, &[("shell", shell)]);
            let audio = rig.render(seconds(0.3), &[on(0, 60, 0.8)]);
            windowed(&audio[seconds(0.08)..seconds(0.16)], hz(60))
        };
        assert!(
            tail(0.55) > 4.0 * tail(0.0),
            "{} against {}",
            tail(0.55),
            tail(0.0)
        );
    }

    #[test]
    fn the_decay_control_sets_how_long_every_instrument_rings() {
        for kind in ALL {
            let ring = |decay: f32| {
                let mut rig = set(kind, &[("decay", decay)]);
                ring_seconds(&rig.render(seconds(6.0), &[on(0, 55, 0.8)]), 40.0)
            };
            let (short, long) = (ring(1.0), ring(5.0));
            assert!(long > 2.0 * short, "{kind:?}: {short} s then {long} s");
        }
    }

    #[test]
    fn low_keys_ring_longer_than_high_ones() {
        for kind in [Drum::Taiko, Drum::Tom, Drum::Agogo, Drum::Woodblock] {
            let ring = |pitch: u8| {
                ring_seconds(&rig(kind).render(seconds(5.0), &[on(0, pitch, 0.8)]), 40.0)
            };
            let (low, high) = (ring(40), ring(76));
            assert!(low > 1.3 * high, "{kind:?}: {low} s at E2, {high} s at E5");
        }
    }

    #[test]
    fn damping_takes_the_upper_modes_before_the_note() {
        let play = |damping: f32| {
            let mut rig = set(Drum::Taiko, &[("damping", damping), ("position", 0.5)]);
            let audio = rig.render(seconds(0.5), &[on(0, 48, 0.8)]);
            let steady = &audio[seconds(0.15)..seconds(0.40)];
            (windowed(steady, hz(48)), windowed(steady, hz(48) * 1.61))
        };
        let ((open_note, open_mode), (damped_note, damped_mode)) = (play(0.0), play(0.6));
        let (note, mode) = (db(damped_note / open_note), db(damped_mode / open_mode));
        assert!(note > -6.0, "the note fell {note} dB");
        assert!(
            mode < note - 6.0,
            "the mode fell {mode} dB, the note {note}"
        );
        // All the way up it deadens the note as well.
        let (dead, _) = play(1.0);
        assert!(db(dead / open_note) < -6.0, "{}", db(dead / open_note));
    }

    #[test]
    fn letting_the_key_go_stops_the_note_in_the_release_time() {
        for kind in [Drum::Taiko, Drum::Tom, Drum::Agogo] {
            let later = |release: f32, events: &[NoteEvent]| {
                let mut rig = set(kind, &[("release", release), ("decay", 6.0)]);
                f64::from(rms(
                    &rig.render(seconds(0.7), events)[seconds(0.5)..seconds(0.6)]
                ))
            };
            let held = later(0.15, &[on(0, 48, 0.8)]);
            let stopped = later(0.15, &[on(0, 48, 0.8), off(4_800, 48)]);
            let slow = later(4.0, &[on(0, 48, 0.8), off(4_800, 48)]);
            assert!(
                db(stopped / held) < -40.0,
                "{kind:?}: {}",
                db(stopped / held)
            );
            assert!(db(slow / held) > -8.0, "{kind:?}: {}", db(slow / held));
        }
    }

    #[test]
    fn a_roll_keeps_striking_while_the_key_is_held_and_stops_when_it_is_let_go() {
        for kind in ALL {
            let play = |technique: f32| {
                let mut rig = set(kind, &[("technique", technique), ("release", 0.2)]);
                let audio = rig.render(seconds(3.5), &[on(0, 60, 0.8), off(72_000, 60)]);
                (
                    f64::from(rms(&audio[seconds(1.0)..seconds(1.5)])),
                    f64::from(rms(&audio[seconds(2.5)..seconds(3.0)])),
                    rig.instrument.active_voices(),
                )
            };
            let (single, _, _) = play(0.0);
            let (rolled, after, voices) = play(1.0);
            assert!(rolled > 1.0e-3, "{kind:?}: a roll at {rolled}");
            assert!(
                rolled > 8.0 * single,
                "{kind:?}: {rolled} rolled, {single} once"
            );
            assert!(after < 1.0e-3 * rolled, "{kind:?}: {after} after {rolled}");
            assert_eq!(voices, 0, "{kind:?}");
        }
    }

    #[test]
    fn the_roll_rate_is_how_many_strokes_a_second() {
        let strokes = |rate: f32| {
            let mut rig = set(Drum::Woodblock, &[("technique", 1.0), ("roll_rate", rate)]);
            let audio = rig.render(seconds(2.0), &[on(0, 72, 0.8)]);
            // The stick's knock, a millisecond at a time.
            let knocks: Vec<f32> = band(&audio, 5_000.0, 12_000.0)
                .chunks(48)
                .map(rms)
                .collect();
            let gate = 0.3 * knocks.iter().fold(0.0_f32, |a, b| a.max(*b));
            let (mut count, mut last) = (0, None::<usize>);
            for (at, level) in knocks.iter().enumerate() {
                if *level > gate && last.is_none_or(|before| at - before > 20) {
                    count += 1;
                    last = Some(at);
                }
            }
            count
        };
        let (slow, fast) = (strokes(6.0), strokes(18.0));
        assert!(
            (11..=13).contains(&slow),
            "{slow} strokes in two seconds at 6 Hz"
        );
        assert!(
            (34..=38).contains(&fast),
            "{fast} strokes in two seconds at 18 Hz"
        );
    }

    #[test]
    fn a_synth_drum_roll_retriggers_its_envelope_and_does_not_pile_up() {
        let play = |technique: f32| {
            let mut rig = set(
                Drum::Synth,
                &[
                    ("technique", technique),
                    ("roll_rate", 24.0),
                    ("decay", 10.0),
                    ("damping", 0.0),
                    ("shell", 0.0),
                    ("hardness", 0.0),
                ],
            );
            rig.render(seconds(3.0), &[on(0, 60, 0.8)])
        };
        let (single, rolled) = (play(0.0), play(1.0));
        assert!(
            peak(&rolled) <= peak(&single),
            "{} over {}",
            peak(&rolled),
            peak(&single)
        );
        let late = rms(&rolled[seconds(2.5)..]);
        assert!(
            late > 0.3 * rms(&rolled[seconds(0.5)..seconds(1.0)]),
            "the roll fades: {late}"
        );
    }

    #[test]
    fn striking_a_ringing_key_again_does_not_click() {
        for kind in ALL {
            let mut rig = rig(kind);
            let audio = rig.render(seconds(0.4), &[on(0, 55, 0.8), on(6_000, 55, 0.8)]);
            let (first, second) = (max_step(&audio[..400]), max_step(&audio[5_990..6_400]));
            assert!(
                second <= 1.6 * first + 1.0e-3,
                "{kind:?}: a step of {second} at the second stroke, {first} at the first"
            );
            assert!(rig.instrument.active_voices() <= 2, "{kind:?}");
        }
    }

    fn engine(kind: Drum, voices: usize) -> Drums {
        let mut bank = ParamBank::new(descriptors());
        bank.set(ParamId(P_INSTRUMENT), f32::from(kind as u8));
        let mut engine = Drums::new();
        engine.prepare(RATE as f32, voices);
        engine.configure(&bank);
        engine
    }

    fn note(pitch: f32, velocity: f32, stolen: bool) -> Note {
        Note {
            key: pitch as u8,
            pitch,
            velocity,
            pan: 0.0,
            touch: None,
            stolen,
            seed: 7,
        }
    }

    #[test]
    fn a_stolen_voice_fades_out_from_where_it_was() {
        for kind in ALL {
            let across = |stolen: bool| {
                let mut engine = engine(kind, 1);
                engine.start(0, &note(52.0, 0.9, false), Quality::Standard);
                let (mut mid, mut side) = ([0.0_f32; TICK], [0.0_f32; TICK]);
                // To a sample where the voice stands well away from zero.
                let mut before = 0.0_f32;
                for _ in 0..40 {
                    mid.fill(0.0);
                    side.fill(0.0);
                    engine.render(&mut mid, &mut side, true);
                    before = mid[TICK - 1];
                    if before.abs() > 0.05 {
                        break;
                    }
                }
                engine.start(0, &note(100.0, 1.0e-4, stolen), Quality::Standard);
                mid.fill(0.0);
                side.fill(0.0);
                engine.render(&mut mid, &mut side, true);
                (before, mid[0])
            };
            let (before, after) = across(true);
            assert!(before.abs() > 0.02, "{kind:?} was at {before}");
            assert!(
                (after - before).abs() < 0.1 * before.abs(),
                "{kind:?}: stolen at {before}, then {after}"
            );
            // Without the fade the same change of note is a step the size of the sample.
            let (before, after) = across(false);
            assert!((after - before).abs() > 0.8 * before.abs(), "{kind:?}");
        }
    }

    #[test]
    fn nothing_in_process_allocates() {
        for kind in ALL {
            for technique in [0.0, 1.0] {
                let mut instrument = drum(kind);
                instrument.set_param_by_key("technique", technique);
                instrument.prepare(&PrepareContext::new(RATE, 256, 2));
                let monitor = instrument.motion_monitor().unwrap();
                monitor.watch(true);
                let mut buffer = AudioBuffer::stereo(256, RATE);
                let ctx = ProcessContext::realtime(RATE, 256, 0, 120.0, true);
                let controls: Vec<(ParamId, f32, f32)> = instrument
                    .parameters()
                    .iter()
                    .filter(|descriptor| descriptor.key != "instrument")
                    .map(|descriptor| (descriptor.id, descriptor.min, descriptor.max))
                    .collect();
                let allocations = count_allocations(|| {
                    for pitch in 20..110_u8 {
                        // Every control is moved, and more notes struck than there are voices.
                        let (id, min, max) = controls[usize::from(pitch) % controls.len()];
                        instrument.set_param(id, if pitch % 2 == 0 { min } else { max });
                        instrument.process(
                            &[
                                NoteEvent::Controller {
                                    frame: 0,
                                    number: TOUCH_CONTROLLER,
                                    value: 0.7,
                                },
                                on(1, pitch, 0.8),
                                on(40, pitch + 5, 1.0),
                                NoteEvent::PitchBend {
                                    frame: 90,
                                    semitones: 0.5,
                                },
                                off(200, pitch.saturating_sub(3)),
                            ],
                            &mut buffer,
                            &ctx,
                        );
                    }
                    instrument.process(&[NoteEvent::AllSoundOff { frame: 9 }], &mut buffer, &ctx);
                    instrument.reset();
                });
                assert_eq!(allocations, 0, "{kind:?} technique {technique} allocated");
            }
        }
    }

    #[test]
    fn a_render_is_the_same_at_any_block_size() {
        for kind in ALL {
            for technique in [0.0, 1.0] {
                let events = [
                    on(73, 57, 0.8),
                    on(1_301, 64, 0.5),
                    NoteEvent::PitchBend {
                        frame: 2_000,
                        semitones: 0.5,
                    },
                    on(2_777, 57, 1.0),
                    NoteEvent::Controller {
                        frame: 3_000,
                        number: 11,
                        value: 0.6,
                    },
                    off(3_333, 57),
                    off(9_100, 64),
                ];
                let renders: Vec<_> = [64, 250, 1_024]
                    .into_iter()
                    .map(|block| {
                        let mut instrument = drum(kind);
                        instrument.set_param_by_key("technique", technique);
                        Rig::new(Box::new(instrument), RATE, block, 2)
                            .render_stereo(seconds(0.4), &events)
                    })
                    .collect();
                assert!(peak(&renders[0].0) > 0.0);
                assert!(
                    renders[0] == renders[1],
                    "{kind:?} {technique}: 64 against 250"
                );
                assert!(
                    renders[0] == renders[2],
                    "{kind:?} {technique}: 64 against 1024"
                );
            }
        }
    }

    #[test]
    fn a_reset_instrument_plays_the_same_again() {
        for kind in ALL {
            let mut rig = set(kind, &[("technique", 1.0)]);
            let events = [on(0, 60, 0.8), on(500, 67, 0.6)];
            let first = rig.render(seconds(0.3), &events);
            rig.instrument.reset();
            assert!(first == rig.render(seconds(0.3), &events), "{kind:?}");
        }
    }

    #[test]
    fn the_mono_downmix_is_the_centred_instrument() {
        for kind in ALL {
            let chord = [on(0, 40, 0.8), on(1_000, 60, 0.8), on(2_000, 79, 0.8)];
            let play = |width: f32, channels: usize| {
                let mut instrument = drum(kind);
                instrument.set_param_by_key("width", width);
                Rig::new(Box::new(instrument), RATE, 256, channels)
                    .render_stereo(seconds(0.25), &chord)
            };
            let (left, right) = play(0.0, 2);
            assert_eq!(left, right, "{kind:?} at zero width is not mono");
            let (wide_left, wide_right) = play(1.0, 2);
            assert_ne!(wide_left, wide_right, "{kind:?} has no stereo image");
            // Low keys to the left, as the row of drums stands.
            assert!(rms(&wide_left[..900]) > rms(&wide_right[..900]), "{kind:?}");
            let error = |other: &[f32]| {
                let apart: Vec<f32> = other.iter().zip(&left).map(|(a, b)| a - b).collect();
                peak(&apart)
            };
            let downmix: Vec<f32> = wide_left
                .iter()
                .zip(&wide_right)
                .map(|(l, r)| (l + r) * 0.5)
                .collect();
            assert!(error(&downmix) <= peak(&left) * 1.0e-4, "{kind:?} downmix");
            assert!(
                error(&play(1.0, 1).0) <= peak(&left) * 1.0e-4,
                "{kind:?} mono bus"
            );
        }
    }

    #[test]
    fn every_instrument_is_finite_and_sounds_from_8_to_192_kilohertz() {
        for kind in ALL {
            for rate in [8_000.0, 11_025.0, 22_050.0, 44_100.0, 96_000.0, 192_000.0] {
                for technique in [0.0, 1.0] {
                    let mut instrument = drum(kind);
                    instrument.set_param_by_key("technique", technique);
                    let mut rig = Rig::new(Box::new(instrument), rate, 256, 2);
                    let events: Vec<NoteEvent> = [0_u8, 31, 60, 96, 127]
                        .into_iter()
                        .enumerate()
                        .map(|(at, pitch)| on(at as u32 * 100, pitch, 1.0))
                        .collect();
                    let audio = rig.render((rate * 0.3) as usize, &events);
                    assert!(
                        audio.iter().all(|sample| sample.is_finite()),
                        "{kind:?} at {rate} went non-finite"
                    );
                    let loudest = peak(&audio);
                    assert!(
                        (0.01..4.0).contains(&loudest),
                        "{kind:?} at {rate}: a peak of {loudest}"
                    );
                }
            }
        }
    }

    #[test]
    fn the_note_is_the_same_note_at_every_sample_rate() {
        for kind in [Drum::Taiko, Drum::Tom, Drum::Agogo] {
            for rate in [8_000.0, 44_100.0, 192_000.0] {
                let mut rig = Rig::new(Box::new(drum(kind)), rate, 256, 2);
                let audio = rig.render((rate * 0.6) as usize, &[on(0, 60, 0.8)]);
                let steady = &audio[(rate * 0.25) as usize..(rate * 0.55) as usize];
                let cents = (-600..=600)
                    .map(|tenths| f64::from(tenths) * 0.1)
                    .max_by(|a, b| {
                        let strength =
                            |cents: f64| goertzel(steady, rate, hz(60) * (cents / 1200.0).exp2());
                        strength(*a).total_cmp(&strength(*b))
                    })
                    .unwrap();
                assert!(cents.abs() <= 8.0, "{kind:?} at {rate}: {cents} cents");
            }
        }
    }

    #[test]
    fn nothing_goes_non_finite_under_wild_input() {
        for kind in ALL {
            for wild in [f32::NAN, f32::INFINITY, f32::NEG_INFINITY, 1.0e30, -1.0e30] {
                let mut rig = rig(kind);
                let ids: Vec<ParamId> = rig
                    .instrument
                    .parameters()
                    .iter()
                    .filter(|descriptor| descriptor.key != "instrument")
                    .map(|descriptor| descriptor.id)
                    .collect();
                for id in ids {
                    rig.instrument.set_param(id, wild);
                }
                let events = [
                    NoteEvent::Controller {
                        frame: 0,
                        number: TOUCH_CONTROLLER,
                        value: wild,
                    },
                    NoteEvent::NoteOn {
                        frame: 0,
                        key: 60,
                        pitch: wild,
                        velocity: 0.9,
                    },
                    on(10, 72, wild),
                    on(20, 36, 1.0),
                    NoteEvent::PitchBend {
                        frame: 300,
                        semitones: wild,
                    },
                    NoteEvent::Controller {
                        frame: 400,
                        number: 74,
                        value: wild,
                    },
                    NoteEvent::Controller {
                        frame: 500,
                        number: 11,
                        value: wild,
                    },
                ];
                let audio = rig.render(seconds(0.3), &events);
                assert!(
                    audio.iter().all(|sample| sample.is_finite()),
                    "{kind:?} went non-finite at {wild}"
                );
                assert!(peak(&audio) < 16.0, "{kind:?} at {wild}: {}", peak(&audio));
            }
        }
    }

    #[test]
    fn a_two_octave_bend_stays_finite_and_the_note_comes_back_from_it() {
        for kind in ALL {
            for bend in [24.0, -24.0] {
                let mut rig = set(kind, &[("decay", 8.0), ("technique", 1.0)]);
                let events = [
                    on(0, 60, 0.9),
                    on(0, 100, 0.9),
                    NoteEvent::PitchBend {
                        frame: 2_400,
                        semitones: bend,
                    },
                    NoteEvent::PitchBend {
                        frame: 12_000,
                        semitones: 0.0,
                    },
                ];
                let audio = rig.render(seconds(0.7), &events);
                assert!(
                    audio.iter().all(|sample| sample.is_finite()),
                    "{kind:?} {bend}"
                );
                assert!(peak(&audio) < 8.0, "{kind:?} {bend}: {}", peak(&audio));
                let steady = &audio[seconds(0.35)..seconds(0.65)];
                assert!(
                    windowed(steady, hz(60)) > 1.0e-3,
                    "{kind:?} lost its note to a bend of {bend}"
                );
            }
        }
    }

    #[test]
    fn the_bend_wheel_moves_a_sounding_drum() {
        let mut rig = set(Drum::Tom, &[("decay", 8.0)]);
        let events = [
            on(0, 60, 0.8),
            NoteEvent::PitchBend {
                frame: 4_800,
                semitones: 2.0,
            },
        ];
        let audio = rig.render(seconds(0.5), &events);
        let bent = peak_cents(&audio[seconds(0.15)..seconds(0.45)], hz(60), -100..401, 1);
        assert!((bent - 200.0).abs() <= 6.0, "bent to {bent} cents");
    }

    fn phrase_level(kind: Drum) -> (f32, f32) {
        let mut instrument = drum(kind);
        let rendered = render(&mut instrument, &phrase(Model::Taiko.id()));
        let lufs = integrated_lufs(&rendered).unwrap_or(f32::NEG_INFINITY);
        let loudest = (0..2)
            .flat_map(|channel| rendered.channel(channel).iter())
            .fold(0.0_f32, |acc, sample| acc.max(sample.abs()));
        (lufs, 20.0 * loudest.log10())
    }

    #[test]
    fn every_instrument_plays_the_phrase_at_the_reference_loudness() {
        for kind in ALL {
            let (lufs, peak) = phrase_level(kind);
            assert!(
                (lufs - REFERENCE_LUFS).abs() <= 0.30,
                "{kind:?} plays the phrase at {lufs:.2} LUFS"
            );
            assert!(peak < -1.5, "{kind:?} peaks at {peak:.2} dBFS");
        }
    }

    #[test]
    fn velocity_is_level_on_every_instrument() {
        for kind in ALL {
            let play = |velocity: f32| {
                let mut rig = rig(kind);
                f64::from(rms(&rig.render(seconds(0.2), &[on(0, 60, velocity)])))
            };
            let (soft, firm, hard) = (play(0.3), play(0.6), play(0.9));
            assert!(
                soft > 0.0 && firm > 1.5 * soft,
                "{kind:?}: {soft} then {firm}"
            );
            assert!(hard > 1.3 * firm, "{kind:?}: {firm} then {hard}");
            assert!(hard < 6.0 * soft, "{kind:?}: {soft} then {hard}");
        }
    }

    #[test]
    fn a_harder_stick_is_a_brighter_stroke() {
        for kind in ALL {
            let top = |hardness: f32| {
                let mut rig = set(kind, &[("hardness", hardness), ("shell", 0.0)]);
                let audio = rig.render(seconds(0.05), &[on(0, 55, 0.8)]);
                f64::from(rms(&band(&audio, 1_800.0, 3_500.0))) / f64::from(rms(&audio))
            };
            let (soft, hard) = (top(0.1), top(0.9));
            assert!(hard > 1.4 * soft, "{kind:?}: {soft} soft, {hard} hard");
        }
    }

    #[test]
    fn controller_74_is_a_harder_or_softer_stick() {
        let play = |brightness: Option<f32>| {
            let mut rig = rig(Drum::Taiko);
            let mut events = vec![on(0, 55, 0.8)];
            if let Some(value) = brightness {
                events.insert(
                    0,
                    NoteEvent::Controller {
                        frame: 0,
                        number: 74,
                        value,
                    },
                );
            }
            rig.render(seconds(0.05), &events)
        };
        let top = |audio: &[f32]| rms(&band(audio, 1_800.0, 6_000.0)) / rms(audio);
        let plain = play(None);
        assert!(
            play(Some(0.5)) == plain,
            "the middle of the controller moved the stick"
        );
        assert!(top(&play(Some(1.0))) > 1.2 * top(&plain));
        assert!(top(&play(Some(0.0))) < top(&plain));
    }

    #[test]
    fn the_synth_drums_noise_answers_the_shell_control_and_the_velocity() {
        let play = |shell: f32, velocity: f32| {
            let mut rig = set(
                Drum::Synth,
                &[("shell", shell), ("pitch_drop", 0.0), ("hardness", 0.0)],
            );
            let audio = rig.render(seconds(0.06), &[on(0, 60, velocity)]);
            let noise = f64::from(rms(&band(&audio[..seconds(0.04)], 3_600.0, 9_000.0)));
            (noise, windowed(&audio[..seconds(0.04)], hz(60)))
        };
        let (none, _) = play(0.0, 1.0);
        let (some, tone) = play(0.55, 1.0);
        let (full, _) = play(1.0, 1.0);
        assert!(some > 5.0 * none, "the noise is {some} against {none}");
        assert!(full > 1.5 * some, "the noise is {full} against {some}");
        // A harder hit lets more of it through than it raises the tone.
        let (soft_noise, soft_tone) = play(0.55, 0.4);
        let (hard, soft) = (some / tone, soft_noise / soft_tone);
        assert!(
            hard > 1.3 * soft,
            "noise over tone: {soft} soft, {hard} hard"
        );
    }

    #[test]
    fn the_synth_drums_noise_is_a_band_around_its_filter() {
        let mut rig = set(
            Drum::Synth,
            &[("shell", 1.0), ("pitch_drop", 0.0), ("hardness", 0.0)],
        );
        // C3's filter rests at its floor, 1.4 kHz.
        let audio = rig.render(seconds(0.06), &[on(0, 48, 1.0)]);
        let at = |low: f32, high: f32| f64::from(rms(&band(&audio, low, high)));
        let (under, around, over) = (at(500.0, 700.0), at(1_250.0, 1_550.0), at(6_000.0, 8_000.0));
        assert!(
            around > 1.5 * under && around > 3.0 * over,
            "{under} {around} {over}"
        );
    }

    #[test]
    fn draft_keeps_the_note_and_gives_up_the_top_of_the_table() {
        let play = |quality: f32| {
            let mut rig = set(Drum::Taiko, &[("quality", quality), ("position", 1.0)]);
            rig.render(seconds(0.5), &[on(0, 50, 0.8)])
        };
        let (draft, full, high) = (play(0.0), play(1.0), play(2.0));
        assert!(full == high);
        assert!(draft != full);
        let note = |audio: &[f32]| windowed(&audio[seconds(0.1)..seconds(0.4)], hz(50));
        assert!(db(note(&draft) / note(&full)).abs() < 0.5);
        // The barrel is at the end of the table: a rim stroke at draft has no wood in it.
        let barrel = f64::from(TAIKO[17].hz(hz(50) as f32, 0.5));
        let wood = |audio: &[f32]| windowed(&audio[..seconds(0.04)], barrel);
        assert!(
            wood(&full) > 4.0 * wood(&draft),
            "{} against {}",
            wood(&full),
            wood(&draft)
        );
    }

    #[test]
    fn choosing_another_instrument_leaves_a_sounding_note_alone() {
        let play = |change: Option<f32>| {
            let mut rig = set(Drum::Taiko, &[("technique", 1.0)]);
            let mut audio = rig.render(seconds(0.1), &[on(0, 55, 0.8)]);
            if let Some(choice) = change {
                rig.set_param("instrument", choice);
            }
            audio.extend(rig.render(seconds(0.4), &[]));
            audio
        };
        let plain = play(None);
        for choice in [2.0, 3.0, 4.0] {
            assert!(
                play(Some(choice)) == plain,
                "the note changed with choice {choice}"
            );
        }
        // The next note is the new instrument's.
        let mut rig = rig(Drum::Taiko);
        rig.render(seconds(0.1), &[on(0, 55, 0.8)]);
        rig.set_param("instrument", 4.0);
        let block = rig.render(seconds(0.5), &[on(0, 79, 0.8)]);
        assert!(ring_seconds(&band(&block, 600.0, 1_000.0), 40.0) < 0.3);
    }

    #[test]
    fn the_picture_shows_the_stroke_where_it_landed() {
        for kind in ALL {
            let mut rig = rig(kind);
            let monitor = rig.instrument.motion_monitor().unwrap();
            monitor.watch(true);
            let mut loudest = 0.0_f32;
            for block in 0..6 {
                let events = if block == 0 {
                    vec![on(0, 67, 0.8)]
                } else {
                    Vec::new()
                };
                rig.render(2_400, &events);
                let frame = monitor.read().expect("a published frame");
                assert_eq!(frame.geometry, MotionGeometry::Membrane);
                let voice = &frame.voices[0];
                assert_eq!(voice.contact, 0.28, "{kind:?}");
                assert!(voice.points.iter().all(|point| point.is_finite()));
                assert!(
                    voice.points.iter().any(|point| point.abs() > 1.0e-6),
                    "{kind:?}"
                );
                // The corners of the grid lie outside the rim.
                assert_eq!(voice.points[0], 0.0);
                assert!(voice.scope.iter().all(|force| *force >= 0.0));
                loudest = voice.partials.iter().fold(loudest, |a, b| a.max(*b));
            }
            // Drawn at the size of the string or the bar beside it.
            assert!(
                (0.002..0.1).contains(&loudest),
                "{kind:?}: a partial of {loudest}"
            );
            rig.instrument.reset();
            let touched = [
                NoteEvent::Controller {
                    frame: 0,
                    number: TOUCH_CONTROLLER,
                    value: 0.9,
                },
                on(0, 67, 0.8),
            ];
            rig.render(2_400, &touched);
            assert_eq!(monitor.read().unwrap().voices[0].contact, 0.9, "{kind:?}");
        }
    }

    #[test]
    fn a_touch_at_the_rim_is_a_rim_stroke() {
        let play = |touch: Option<f32>| {
            let mut rig = rig(Drum::Taiko);
            let mut events = vec![on(0, 55, 0.9)];
            if let Some(value) = touch {
                events.insert(
                    0,
                    NoteEvent::Controller {
                        frame: 0,
                        number: TOUCH_CONTROLLER,
                        value,
                    },
                );
            }
            rig.render(seconds(0.03), &events)
        };
        let click = |audio: &[f32]| rms(&band(audio, 2_000.0, 8_000.0));
        assert!(click(&play(Some(0.95))) > 2.0 * click(&play(None)));
        let mut at_the_rim = set(Drum::Taiko, &[("position", 0.95)]);
        assert!(play(Some(0.95)) == at_the_rim.render(seconds(0.03), &[on(0, 55, 0.9)]));
    }
}
