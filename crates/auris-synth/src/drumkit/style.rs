//! The kit's three styles: what changes when the sticks are swapped for wire brushes, or the
//! drum set for an orchestra's percussion section.
//!
//! A style never replaces the model. It re-voices the same membranes, plates and diffuse
//! fields — another tuning, another set of losses, another beater — and adds the two things a
//! stick cannot do: a contact that takes milliseconds to arrive, and a brush that never
//! leaves the head. [`KitStyle::Stick`] adds nothing at all, so a kit left on it renders what
//! it always has.

use auris_dsp::{Biquad, BiquadCoefficients};

use super::acoustics::{self, Acoustics};
use super::lines::{Rng, SPLIT_HZ};
use super::{BANDS, Hit, KICK_CLICK_GAIN, KICK_CLICK_HZ, KICK_CLICK_WIDTH, Pad, Profile, STICK_Q};

/// Which kit the keys play: the three choices of the `kit_mode` parameter, in its order.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum KitStyle {
    /// The drum set under hickory sticks.
    Stick,
    /// The same set under fanned wire brushes: General MIDI's Brush Kit.
    Brush,
    /// Concert bass drum, concert snare, hand cymbals and timpani: General MIDI's Orchestra Kit.
    Orchestra,
}

impl KitStyle {
    pub(super) const ALL: [Self; 3] = [Self::Stick, Self::Brush, Self::Orchestra];
    pub(super) const COUNT: usize = Self::ALL.len();

    /// The style a stored parameter value names.
    pub(super) fn from_param(value: f32) -> Self {
        match value.round() as i32 {
            1 => Self::Brush,
            2 => Self::Orchestra,
            _ => Self::Stick,
        }
    }

    /// What the whole kit is trimmed by so that the reference beat reads the same loudness in
    /// every style: choosing another kit must not ask for the fader.
    pub(super) fn trim(self) -> f32 {
        match self {
            Self::Stick => 1.0,
            Self::Brush => BRUSH_TRIM,
            Self::Orchestra => ORCHESTRA_TRIM,
        }
    }

    /// The burst the `kick_click` control adds to a bass drum.
    pub(super) fn click(self) -> Click {
        match self {
            Self::Stick => Click {
                hz: KICK_CLICK_HZ,
                width: KICK_CLICK_WIDTH,
                gain: KICK_CLICK_GAIN,
            },
            // Felt on a coated head: an octave lower, twice as long and half as loud.
            Self::Brush => Click {
                hz: 1_700.0,
                width: 0.006,
                gain: KICK_CLICK_GAIN * 0.5,
            },
            // Wool on calfskin has no click, only the slap of the mallet's core.
            Self::Orchestra => Click {
                hz: 900.0,
                width: 0.009,
                gain: KICK_CLICK_GAIN * 0.3,
            },
        }
    }

    /// Voices `pitch` for this style: moves `profile` and `bands` to the instrument the key
    /// plays and returns everything about it they cannot hold.
    pub(super) fn voice(
        self,
        pad: Pad,
        pitch: u8,
        profile: &mut Profile,
        bands: &mut Acoustics,
    ) -> Voicing {
        match self {
            Self::Stick => {
                Hit::voice_alternate(pitch, profile, bands);
                Voicing::stick(pad, pitch)
            }
            Self::Brush => brush(pad, pitch, profile, bands),
            Self::Orchestra => orchestra(pad, pitch, profile, bands),
        }
    }
}

/// Output trims of the two added styles, set so `level_reference::beat` reads -23 LUFS.
const BRUSH_TRIM: f32 = 1.070;
const ORCHESTRA_TRIM: f32 = 0.840;

/// The beater burst of a bass drum: a windowed noise burst through a bandpass at `hz`.
#[derive(Clone, Copy, Debug)]
pub(super) struct Click {
    pub(super) hz: f32,
    /// Seconds the window lasts.
    pub(super) width: f32,
    pub(super) gain: f32,
}

/// How the diffuse field's noise is driven.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Texture {
    /// Free noise: a shell, a beater, a plate's unresolved modes.
    Plain,
    /// Snare wires, thrown against the head by the head's own motion.
    Wires,
    /// Several palms landing one after another, then the room.
    Clap,
}

/// What rings under the strike.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Body {
    /// The pad's membrane or plate modes.
    Modes,
    /// The two damped circuits of an electronic snare.
    Circuits,
    /// A membrane over a kettle, whose air pulls its modes into a harmonic series.
    Kettle,
}

/// Everything about one key's instrument that its measured bands do not say.
#[derive(Clone, Copy, Debug)]
pub(super) struct Voicing {
    pub(super) texture: Texture,
    pub(super) body: Body,
    /// Added to the beater hardness the controls and the calibration arrive at.
    pub(super) tip: f32,
    /// Added to the strike position, from the centre out.
    pub(super) radius: f32,
    /// Whether the upper field is snare wires, which the `snare_wires` control scales.
    pub(super) wired: bool,
    /// Whether the `snare_tune` control moves this key when it is on the snare pad.
    pub(super) tuned: bool,
    /// Seconds the contact takes to arrive at the softest and at the hardest strike; zero for
    /// a stick, which is on the head within the envelope's own millisecond.
    pub(super) onset: (f32, f32),
    /// Sharpness of the two bandpasses the contact burst passes through.
    pub(super) burst_q: f32,
    /// Length of the contact burst's window in onsets, or zero to keep the measured one.
    pub(super) burst_span: f32,
    /// Whether the key is a brush drawn across the head rather than a strike.
    pub(super) sweep: bool,
    /// Whether a strike lands on what the last one left ringing and takes part of it away, as
    /// on any one drum that rings for seconds. The cymbal pads do this whatever this says.
    pub(super) absorbs: bool,
    /// Hertz between the two lines of each pair a plate's modes split into.
    pub(super) split_hz: (f32, f32),
    /// Folded into the seed of the line layout, so two cymbals of one pad are two cymbals.
    pub(super) line_seed: u32,
    /// The key's level against the stick kit's, for the balance of the style's own kit.
    pub(super) trim: f32,
}

impl Voicing {
    /// The stick kit's voicing of `pitch`.
    pub(super) fn stick(pad: Pad, pitch: u8) -> Self {
        let (tip, radius) = match pitch {
            37 => (0.42, 0.39),
            44 => (-0.38, 0.0),
            53 => (0.25, -0.36),

            _ => (0.0, 0.0),
        };
        Self {
            texture: match pitch {
                38 => Texture::Wires,
                39 => Texture::Clap,
                _ => Texture::Plain,
            },
            body: if pitch == 40 {
                Body::Circuits
            } else {
                Body::Modes
            },
            tip,
            radius,
            wired: pad == Pad::Snare && matches!(pitch, 38 | 40),
            tuned: pitch != 39,
            onset: (0.0, 0.0),
            burst_q: STICK_Q,
            burst_span: 0.0,
            sweep: false,
            absorbs: false,
            split_hz: SPLIT_HZ,
            line_seed: 0,
            trim: 1.0,
        }
    }

    /// A struck drum or plate with none of the stick kit's special cases.
    fn struck() -> Self {
        Self {
            texture: Texture::Plain,
            body: Body::Modes,
            tip: 0.0,
            radius: 0.0,
            wired: false,
            tuned: true,
            ..Self::stick(Pad::Kick, 36)
        }
    }

    /// Seconds the contact takes to arrive at `velocity`; zero when it is immediate.
    pub(super) fn onset_seconds(&self, velocity: f32) -> f32 {
        self.onset.0 + (self.onset.1 - self.onset.0) * velocity
    }
}

/// A fanned brush lands as a cluster of bristles spread over this long: longest played softly,
/// when the fan is still opening as it arrives.
const FAN_ONSET: (f32, f32) = (0.018, 0.008);
/// Centre and sharpness of the bristles' own sound, the sizzle of steel wire on a coated head
/// or on bronze: a burst three decibels down at about 3 and 11 kHz.
const SIZZLE_HZ: f32 = 5_800.0;
const SIZZLE_Q: f32 = 0.8;
/// The sizzle outlasts the arrival: the last bristles are still landing as the first lift.
const SIZZLE_SPAN: f32 = 1.6;

/// Replaces the stick's burst with the bristles' sizzle at `db`.
fn sizzle(bands: &mut Acoustics, voicing: &mut Voicing, db: f32) {
    bands.stick_delay = 0.0;
    bands.stick_width = FAN_ONSET.1 * SIZZLE_SPAN;
    bands.stick_hz = SIZZLE_HZ;
    bands.stick_db = db;
    voicing.burst_q = SIZZLE_Q;
    voicing.burst_span = SIZZLE_SPAN;
}

/// The jazz kit under wire brushes.
fn brush(pad: Pad, pitch: u8, profile: &mut Profile, bands: &mut Acoustics) -> Voicing {
    // The pedal hat is a foot's and the side stick a stick's, whatever the hands hold.
    if matches!(pitch, 37 | 44) {
        return KitStyle::Stick.voice(pad, pitch, profile, bands);
    }
    if pad == Pad::Snare {
        return brushed_snare(pitch, profile, bands);
    }
    Hit::voice_alternate(pitch, profile, bands);
    let mut voicing = Voicing::stick(pad, pitch);
    voicing.onset = FAN_ONSET;
    match pad {
        Pad::Kick => {
            // A small jazz bass drum, both heads on and nothing inside, feathered with a felt
            // beater: tuned a fourth up, ringing half as long again, and with the beater's
            // knock and click left in the felt.
            profile.tone *= 1.32;
            profile.glide *= 0.6;
            bands.t30[0] *= 1.5;
            bands.t30[1] *= 1.5;
            bands.field_db[2] -= 5.0;
            for db in &mut bands.field_db[4..] {
                *db -= 10.0;
            }
            voicing.tip -= 0.3;
            // One beater, not a fan: only as long as felt takes to compress.
            voicing.onset = (0.005, 0.003);
            voicing.trim = 0.80;
        }
        Pad::Tom => {
            profile.body *= 0.75;
            bands.field_db[2] -= 5.0;
            bands.field_db[3] -= 3.0;
            voicing.tip -= 0.25;
            sizzle(bands, &mut voicing, -3.0);
        }
        Pad::ClosedHat | Pad::OpenHat => {
            // Wire on bronze has no clank: the low field goes and the hiss is what is left.
            for db in &mut bands.field_db[..5] {
                *db -= 5.0;
            }
            voicing.tip -= 0.3;
            sizzle(bands, &mut voicing, -8.0);
        }
        Pad::Ride => {
            // No ping to speak of: the bell modes are barely excited, the stick's transient
            // goes, and more of the wash is hiss than line, as on a cymbal with rivets.
            profile.body *= 0.6;
            for db in &mut bands.second_db {
                *db -= 8.0;
            }
            for share in &mut bands.line_share[6..] {
                *share *= 0.75;
            }
            voicing.tip -= 0.3;
            sizzle(bands, &mut voicing, -5.0);
        }
        Pad::Crash => {
            // The sizzle replaces the stick's thwack on the crashes that have one.
            voicing.tip -= 0.25;
            sizzle(bands, &mut voicing, 0.0);
        }
        Pad::Snare => {}
    }
    voicing
}

/// The three brush strokes of General MIDI's Brush Kit: tap (38), slap (39) and swirl (40).
fn brushed_snare(pitch: u8, profile: &mut Profile, bands: &mut Acoustics) -> Voicing {
    let mut voicing = Voicing::struck();
    voicing.texture = Texture::Wires;
    voicing.wired = true;
    match pitch {
        38 => {
            // The fan dropped on a coated head: the head speaks warmly and late, the wires
            // rattle a little, and the bristles themselves are the attack.
            profile.tone = 185.0;
            profile.body = 0.5;
            for db in &mut bands.field_db[5..] {
                *db -= 4.0;
            }
            bands.second_db[2] += 3.0;
            bands.second_db[3] += 3.0;
            voicing.tip = -0.25;
            voicing.onset = FAN_ONSET;
            sizzle(bands, &mut voicing, -3.0);
        }
        39 => {
            // The fan thrown flat, the handle catching the rim: almost at once, a bark from
            // the head's middle octaves and the wires snapping against it.
            profile.tone = 215.0;
            profile.body = 0.8;
            profile.glide = 0.02;
            bands.field_db[3] += 8.0;
            bands.field_db[4] += 10.0;
            for band in 5..8 {
                bands.field_db[band] += 7.0;
                bands.t30[band] *= 0.55;
            }
            voicing.tip = 0.1;
            voicing.radius = 0.25;
            voicing.onset = (0.007, 0.003);
            sizzle(bands, &mut voicing, 9.0);
            bands.stick_hz = 6_500.0;
            voicing.trim = 1.1;
        }
        _ => {
            // The swirl is not a strike: nothing hits the head, so its modes are not struck
            // either. The sweep drives them, and the wires answer it faintly and late.
            profile.tone = 185.0;
            profile.body = 0.0;
            profile.glide = 0.0;
            bands.field_db = [
                -80.0, -80.0, -80.0, -60.0, -40.0, -26.0, -24.0, -28.0, -36.0,
            ];
            bands.t30 = [0.22; BANDS];
            bands.bloom = [0.05; BANDS];
            bands.bloom_depth = [1.0; BANDS];
            bands.second_db = [-120.0; BANDS];
            voicing.sweep = true;
            voicing.trim = 1.0;
        }
    }
    voicing
}

/// The percussion section: the keys General MIDI's Orchestra Kit changes, and the stick kit's
/// voicing of every other.
fn orchestra(pad: Pad, pitch: u8, profile: &mut Profile, bands: &mut Acoustics) -> Voicing {
    match (pad, pitch) {
        (Pad::Kick, _) => gran_cassa(pitch, profile, bands),
        (Pad::Snare, 38 | 40) => concert_snare(pitch, profile, bands),
        (Pad::Snare, 39) => castanets(profile, bands),
        (Pad::Crash, 49 | 57) => piatti(pitch, profile, bands),
        (Pad::Crash, 55) => suspended_cymbal(profile, bands),
        (Pad::Tom, _) => timpani(pitch, profile, bands),
        _ => KitStyle::Stick.voice(pad, pitch, profile, bands),
    }
}

/// A 36-inch concert bass drum under a soft wool mallet.
fn gran_cassa(pitch: u8, profile: &mut Profile, bands: &mut Acoustics) -> Voicing {
    // Two calf heads a yard across settle between 35 and 38 Hz and start a sixth of that
    // sharp when struck hard: a fundamental that moves through 34-44 Hz.
    *profile = Profile {
        tone: if pitch == 35 { 35.0 } else { 38.0 },
        body: 0.95,
        glide: 0.16,
    };
    *bands = acoustics::KICK;
    // The head rings for over a second and the hall for longer; calfskin carries warm low-mid
    // modes across 125-320 Hz while the wool mallet leaves nothing above the thud.
    bands.t30 = [1.3, 1.0, 0.60, 0.40, 0.20, 0.15, 0.12, 0.12, 0.12];
    bands.field_db = [-30.0, -36.0, -3.0, -15.0, -33.0, -39.0, -49.0, -80.0, -90.0];
    bands.second_t30 = [2.4, 2.1, 1.6, 1.2, 0.9, 0.7, 0.5, 0.3, 0.3];
    bands.second_db = [
        -14.0, -14.0, -18.0, -22.0, -30.0, -40.0, -50.0, -120.0, -120.0,
    ];
    let mut voicing = Voicing::struck();
    voicing.tip = -0.35;
    // Struck a hand's width off the centre, where the drum speaks rather than thuds.
    voicing.radius = 0.12;
    // The mallet's wool is still compressing while the head moves off: the sub blooms.
    voicing.onset = (0.012, 0.006);
    voicing.absorbs = true;
    voicing.trim = 0.55;
    voicing
}

/// A concert snare drum: a thin head pulled tight over cable snares.
fn concert_snare(pitch: u8, profile: &mut Profile, bands: &mut Acoustics) -> Voicing {
    *profile = Profile {
        tone: 235.0,
        body: if pitch == 40 { 0.65 } else { 0.8 },
        glide: 0.03,
    };
    *bands = acoustics::SNARE;
    // Cable and gut speak at once and stop at once, and brighter than coiled wire.
    for t30 in &mut bands.t30[5..] {
        *t30 *= 0.7;
    }
    bands.field_db[5] += 2.0;
    bands.field_db[6] += 3.0;
    bands.field_db[7] += 6.0;
    bands.field_db[8] += 7.0;
    // The hall the section sits in.
    for db in &mut bands.second_db {
        *db += 2.0;
    }
    let mut voicing = Voicing::struck();
    voicing.texture = Texture::Wires;
    voicing.wired = true;
    // Small-tipped concert sticks; the second key plays nearer the edge, as the quiet hand
    // of a roll does.
    voicing.tip = 0.12;
    voicing.radius = if pitch == 40 { 0.22 } else { 0.0 };
    voicing
}

/// A pair of castanets: two hardwood shells closing on their own cavity.
fn castanets(profile: &mut Profile, bands: &mut Acoustics) -> Voicing {
    *profile = Profile {
        tone: 1_750.0,
        body: 0.6,
        glide: 0.0,
    };
    *bands = acoustics::SNARE;
    bands.t30 = [0.025; BANDS];
    bands.field_db = [-80.0, -80.0, -60.0, -36.0, -15.0, -5.0, -5.0, -7.0, -13.0];
    // Nothing of the clack rings on, only the hall's answer to it.
    bands.second_t30 = [0.6; BANDS];
    bands.second_db = [
        -120.0, -120.0, -120.0, -34.0, -30.0, -30.0, -32.0, -36.0, -120.0,
    ];
    let mut voicing = Voicing::struck();
    voicing.tuned = false;
    voicing.tip = 0.3;
    voicing.trim = 0.8;
    voicing
}

/// A pair of hand cymbals clashed together.
fn piatti(pitch: u8, profile: &mut Profile, bands: &mut Acoustics) -> Voicing {
    // Heavier plates than a crash, so lower; the second key is a smaller pair.
    *profile = Profile {
        tone: if pitch == 57 { 720.0 } else { 640.0 },
        body: 0.2,
        glide: 0.0,
    };
    *bands = acoustics::CRASH;
    for band in 0..BANDS {
        bands.t30[band] *= 1.5;
        // Edge meets edge, so the top is there from the contact and does not have to bloom.
        bands.bloom_depth[band] *= 0.6;
        bands.line_share[band] = (bands.line_share[band] * 1.1).min(0.9);
    }
    // Two plates: half as many modes again as one, all the lines a hit can carry.
    bands.lines = [0, 0, 8, 16, 16, 48, 88, 136, 64];
    // The plates are cupped, and the air between them has to leave before they meet: a rush
    // of air where a stick would be, two octaves wide, so far lower in gain than a stick's
    // narrow burst for the same loudness.
    bands.stick_delay = 0.0;
    bands.stick_hz = 1_500.0;
    bands.stick_db = 11.0;
    let mut voicing = Voicing::struck();
    voicing.tip = 0.1;
    voicing.radius = 0.3;
    // The plates roll onto each other from one edge: 12 ms when clashed hard, 25 softly.
    voicing.onset = (0.025, 0.012);
    voicing.burst_q = 0.6;
    voicing.burst_span = 1.0;
    // Two plates are never one pitch: every mode is a pair that beats, and faster than the
    // pairs of one plate that is merely not round.
    voicing.split_hz = (0.6, 9.0);
    voicing.line_seed = u32::from(pitch);
    voicing
}

/// A suspended cymbal under soft mallets.
fn suspended_cymbal(profile: &mut Profile, bands: &mut Acoustics) -> Voicing {
    *profile = Profile {
        tone: 560.0,
        body: 0.3,
        glide: 0.0,
    };
    *bands = acoustics::CRASH;
    for t30 in &mut bands.t30 {
        *t30 *= 1.05;
    }
    // Yarn puts the energy in at the bottom; the plate carries it upwards over a couple of
    // tenths of a second, while the highest bronze octaves stay far softer than under hickory.
    bands.bloom = [0.0, 0.0, 0.01, 0.02, 0.04, 0.09, 0.17, 0.24, 0.28];
    bands.bloom_depth = [1.0; BANDS];
    bands.field_db[6] -= 3.0;
    bands.field_db[7] -= 18.0;
    bands.field_db[8] -= 28.0;
    bands.line_share[7] *= 0.45;
    bands.line_share[8] *= 0.25;
    bands.stick_db = -120.0;
    let mut voicing = Voicing::struck();
    // A yarn mallet stays on the plate long enough to leave its upper modes alone.
    voicing.tip = -0.85;
    voicing.radius = 0.2;
    voicing.onset = (0.012, 0.006);
    voicing.line_seed = 55;
    voicing
}

/// A kettledrum where each tom was, tuned to its own key: F2 on 41 to D3 on 50.
fn timpani(pitch: u8, profile: &mut Profile, bands: &mut Acoustics) -> Voicing {
    *profile = Profile {
        tone: 440.0 * ((f32::from(pitch) - 69.0) / 12.0).exp2(),
        body: 0.9,
        glide: 0.03,
    };
    // A kettledrum is nearly all modes. What noise there is, is the felt.
    bands.t30 = [2.6, 2.4, 1.9, 1.2, 0.5, 0.2, 0.12, 0.1, 0.1];
    bands.field_db = [
        -40.0, -36.0, -26.0, -24.0, -28.0, -36.0, -48.0, -80.0, -90.0,
    ];
    bands.second_t30 = [2.5, 2.8, 2.4, 1.8, 1.2, 0.8, 0.5, 0.3, 0.3];
    bands.second_db = [
        -120.0, -22.0, -22.0, -24.0, -30.0, -40.0, -50.0, -120.0, -120.0,
    ];
    let mut voicing = Voicing::struck();
    voicing.body = Body::Kettle;
    voicing.tip = -0.2;
    // A quarter of the way in from the rim: at the centre every mode that carries the pitch
    // has a node.
    voicing.radius = 0.35;
    voicing.onset = (0.006, 0.003);
    voicing.absorbs = true;
    voicing
}

/// Where the sweep's bandpass sits when the brush is barely moving, and at the fastest point
/// of the hardest stroke: friction on a coated head is brighter the faster the wire travels.
const SWEEP_HZ: (f32, f32) = (1_200.0, 6_500.0);
/// The top of the softest stroke.
const SWEEP_SOFT_TOP_HZ: f32 = 3_600.0;
/// Damping of the sweep's bandpass: the reciprocal of a Q of 1.1.
const SWEEP_DAMPING: f32 = 1.0 / 1.1;
/// Seconds one stroke lasts, softest and hardest: a slow circle or a quick flick.
const SWEEP_SECONDS: (f32, f32) = (0.32, 0.16);
/// The wire catches and slips on the coating as it travels: how often, and how deeply.
const SWEEP_FLUTTER_HZ: (f32, f32) = (26.0, 44.0);
const SWEEP_FLUTTER_DEPTH: f32 = 0.22;
/// Level of the friction against the kit, and of the head modes it drives against the friction.
const SWEEP_GAIN: f32 = 1.0;
const SWEEP_HEAD_GAIN: f32 = 1.0;
/// Sharpness of the two head modes the friction drives.
const SWEEP_HEAD_Q: f32 = 12.0;
/// How far across the image the brush travels, as a share of its own level.
const SWEEP_TRAVEL: f32 = 0.3;

/// A wire brush drawn across a coated head: friction noise through a bandpass that follows the
/// brush's speed, and the head's two lowest modes driven by the same friction.
///
/// The speed is a half sine over the stroke, kept as a rotating phasor so that no sample takes
/// a trigonometric call; so is the flutter. The bandpass is a trapezoidal state-variable
/// filter, which stays stable while its frequency moves every sample.
#[derive(Clone, Debug)]
pub(super) struct Sweep {
    /// Frames the stroke lasts and how many of them have gone by.
    length: u32,
    clock: u32,
    /// Cosine and sine of the stroke's phase, and of its advance per frame.
    speed: [f32; 2],
    speed_turn: [f32; 2],
    flutter: [f32; 2],
    flutter_turn: [f32; 2],
    /// The bandpass's warped frequency at rest, and how far the fastest point raises it.
    slow: f32,
    reach: f32,
    state: [f32; 2],
    gain: f32,
    head: [Biquad; 2],
    head_hz: f32,
    /// Which way across the head this stroke travels.
    direction: f32,
}

impl Sweep {
    /// No sweep: a struck key.
    pub(super) fn none() -> Self {
        Self {
            length: 0,
            clock: 0,
            speed: [1.0, 0.0],
            speed_turn: [1.0, 0.0],
            flutter: [1.0, 0.0],
            flutter_turn: [1.0, 0.0],
            slow: 0.0,
            reach: 0.0,
            state: [0.0; 2],
            gain: 0.0,
            head: std::array::from_fn(|_| Biquad::default()),
            head_hz: 0.0,
            direction: 1.0,
        }
    }

    /// A sweep across a head whose lowest mode is at `head_hz`.
    pub(super) fn prepared(rate: f32, head_hz: f32) -> Self {
        let mut sweep = Self {
            slow: warped(SWEEP_HZ.0, rate),
            // White noise of a fixed variance spreads thinner per hertz at a higher rate.
            gain: SWEEP_GAIN * (rate / 48_000.0).sqrt(),
            head_hz,
            ..Self::none()
        };
        sweep.tune_head(rate);
        sweep
    }

    fn tune_head(&mut self, rate: f32) {
        // The (0,1) and (1,1) modes of the head, the two a brush can be heard to drive.
        for (filter, ratio) in self.head.iter_mut().zip([1.0, 1.593]) {
            let hz = self.head_hz * ratio;
            filter.set_coefficients(if hz < rate * 0.45 {
                BiquadCoefficients::bandpass(f64::from(rate), hz, SWEEP_HEAD_Q)
            } else {
                BiquadCoefficients::identity()
            });
        }
    }

    /// Whether the key has a sweep at all.
    pub(super) fn is_prepared(&self) -> bool {
        self.gain > 0.0
    }

    /// Whether the stroke is over, or there never was one.
    pub(super) fn is_done(&self) -> bool {
        self.clock >= self.length
    }

    /// Moves the head modes with the snare's tuning.
    pub(super) fn retune(&mut self, ratio: f32, rate: f32) {
        self.head_hz *= ratio;
        self.tune_head(rate);
    }

    /// Starts a stroke: longer and darker played softly, a quick bright flick played hard.
    pub(super) fn start(&mut self, velocity: f32, rate: f32, direction: f32, rng: &mut Rng) {
        let seconds = SWEEP_SECONDS.0 + (SWEEP_SECONDS.1 - SWEEP_SECONDS.0) * velocity;
        self.length = (seconds * rate).max(1.0) as u32;
        self.clock = 0;
        let (sine, cosine) = (std::f32::consts::PI / self.length as f32).sin_cos();
        self.speed = [1.0, 0.0];
        self.speed_turn = [cosine, sine];
        let hz = SWEEP_FLUTTER_HZ.0 + (SWEEP_FLUTTER_HZ.1 - SWEEP_FLUTTER_HZ.0) * rng.uniform();
        let (sine, cosine) = (std::f32::consts::TAU * hz / rate).sin_cos();
        self.flutter_turn = [cosine, sine];
        let (sine, cosine) = (std::f32::consts::TAU * rng.uniform()).sin_cos();
        self.flutter = [cosine, sine];
        let top = SWEEP_SOFT_TOP_HZ + (SWEEP_HZ.1 - SWEEP_SOFT_TOP_HZ) * velocity;
        self.reach = (warped(top, rate) - self.slow).max(0.0);
        self.state = [0.0; 2];
        for filter in &mut self.head {
            filter.reset();
        }
        self.direction = direction;
    }

    /// One frame of the stroke from one of `noise`: its sound, and how far that leans right.
    pub(super) fn next(&mut self, noise: f32) -> (f32, f32) {
        let (speed, travel) = if self.clock < self.length {
            let [cosine, sine] = self.speed;
            let [turn_cosine, turn_sine] = self.speed_turn;
            self.speed = [
                cosine * turn_cosine - sine * turn_sine,
                cosine * turn_sine + sine * turn_cosine,
            ];
            self.clock += 1;
            (sine.max(0.0), -cosine)
        } else {
            // The stroke is over; the filters ring down on nothing.
            (0.0, 1.0)
        };
        let [cosine, sine] = self.flutter;
        let [turn_cosine, turn_sine] = self.flutter_turn;
        self.flutter = [
            cosine * turn_cosine - sine * turn_sine,
            cosine * turn_sine + sine * turn_cosine,
        ];
        // The hand leans on the brush as it sets off and lets up as it gathers speed, so the
        // friction is evener than the speed is; and the wire catches as it goes.
        let drive =
            noise * speed * (1.6 - 0.6 * speed) * (1.0 + SWEEP_FLUTTER_DEPTH * sine) * self.gain;
        let g = self.slow + self.reach * speed;
        let a1 = 1.0 / (1.0 + g * (g + SWEEP_DAMPING));
        let a2 = g * a1;
        let [s1, s2] = self.state;
        let v3 = drive - s2;
        let v1 = a1 * s1 + a2 * v3;
        let v2 = s2 + a2 * s1 + g * a2 * v3;
        self.state = [2.0 * v1 - s1, 2.0 * v2 - s2];
        let friction = SWEEP_DAMPING * v1;
        let head = self.head[0].process_sample(drive) + 0.6 * self.head[1].process_sample(drive);
        (
            friction + head * SWEEP_HEAD_GAIN,
            friction * travel * self.direction * SWEEP_TRAVEL,
        )
    }
}

/// The trapezoidal filter's frequency coefficient for `hz`, kept below Nyquist.
fn warped(hz: f32, rate: f32) -> f32 {
    (std::f32::consts::PI * hz.min(rate * 0.4) / rate).tan()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_stick_style_is_the_kit_as_it_was() {
        assert_eq!(KitStyle::from_param(0.0), KitStyle::Stick);
        assert_eq!(KitStyle::from_param(1.0), KitStyle::Brush);
        assert_eq!(KitStyle::from_param(2.0), KitStyle::Orchestra);
        assert_eq!(KitStyle::from_param(f32::NAN), KitStyle::Stick);
        assert_eq!(KitStyle::Stick.trim(), 1.0);
        let click = KitStyle::Stick.click();
        assert_eq!(
            (click.hz, click.width, click.gain),
            (KICK_CLICK_HZ, KICK_CLICK_WIDTH, KICK_CLICK_GAIN)
        );
        for key in 0..=127 {
            let Some(pad) = Pad::at_key(key) else {
                continue;
            };
            let voicing = Voicing::stick(pad, key);
            assert_eq!(voicing.onset_seconds(1.0), 0.0);
            assert!(!voicing.sweep && !voicing.absorbs && voicing.trim == 1.0);
        }
    }

    #[test]
    fn a_sweep_lasts_its_stroke_and_stays_finite_at_every_rate() {
        for rate in [8_000.0, 22_050.0, 48_000.0, 192_000.0] {
            for velocity in [0.05, 0.5, 1.0] {
                let mut sweep = Sweep::prepared(rate, 185.0);
                assert!(sweep.is_prepared() && sweep.is_done());
                sweep.start(velocity, rate, 1.0, &mut Rng(7));
                let seconds = SWEEP_SECONDS.0 + (SWEEP_SECONDS.1 - SWEEP_SECONDS.0) * velocity;
                let mut noise = Rng(99);
                let mut peak = 0.0f32;
                for frame in 0..(rate * 0.5) as usize {
                    let (sound, lean) = sweep.next(2.0 * noise.uniform() - 1.0);
                    assert!(sound.is_finite() && lean.is_finite());
                    peak = peak.max(sound.abs());
                    let done = frame as f32 + 1.0 >= (seconds * rate).floor();
                    assert_eq!(sweep.is_done(), done, "{rate} Hz, frame {frame}");
                }
                assert!(peak > 0.01, "{rate} Hz at {velocity}: {peak}");
            }
        }
        assert!(!Sweep::none().is_prepared() && Sweep::none().is_done());
    }
}
