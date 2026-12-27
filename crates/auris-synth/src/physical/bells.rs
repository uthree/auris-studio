//! Bells: a cast bell, a tubular chime, a handbell and a singing bowl.
//!
//! A bell's partials are not a harmonic series, and which ones it has is the whole of its
//! character. A founder tunes a church bell's lowest five by turning metal off the inside: the
//! hum an octave below the note, the prime on it, the tierce a minor third up — the interval
//! that makes a bell sound like a bell — the quint and the nominal an octave above. A tubular
//! chime has no partial at the note it is heard to play at all: its fourth, fifth and sixth lie
//! close to two, three and four times a pitch the ear supplies.
//!
//! Nothing cast is perfectly round. Each of a bell's modes is really two, with the same shape
//! turned through half a lobe and a frequency a fraction of a hertz apart, and where the
//! clapper lands decides how much of each it rouses. The two beat, and that slow rise and fall
//! in every partial, each at its own rate, is the *warble* — and here, since the two halves of
//! a pair radiate from different parts of the rim, it is also where the bell's width comes from.

use std::borrow::Cow;
use std::f32::consts::TAU;

use auris_core::motion::MotionVoice;
use auris_core::{ParamDescriptor, ParamUnit};

use super::bars::{Impact, contact_spectrum};
use super::body::seeded;
use super::rotors::{Rotor, Rotors, decay_rate, pole};
use super::{Declick, Engine, Mute, Note, Performance, Quality, TICK, hertz};
use crate::ParamBank;

const P_HARDNESS: u32 = 0;
const P_POSITION: u32 = 1;
const P_DECAY: u32 = 2;
const P_DAMPING: u32 = 3;
const P_WARBLE: u32 = 4;
const P_RELEASE: u32 = 5;
const P_BELL: u32 = 6;
const P_TECHNIQUE: u32 = 7;

const TECHNIQUES: &[Cow<'static, str>] = &[Cow::Borrowed("Struck"), Cow::Borrowed("Rubbed")];

/// Most partials of one bell; each is a pair.
const PARTIALS: usize = 12;
const FLOOR: f32 = 1.0e-6;
const DISPLAY: f32 = 0.05;
const REFERENCE_HZ: f32 = 261.63;
/// How far to either side the two halves of a pair are heard, at unit width.
const SPREAD: f32 = 0.45;

/// One partial: its frequency over the strike note's, how strongly a blow rouses it, how long
/// it rings relative to the bell's decay time, and how many lobes it has around the rim.
type Partial = (f32, f32, f32, u8);

/// What is struck.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum Bell {
    /// A cast bell with a minor-third tierce: a church bell, a carillon.
    #[default]
    Cast,
    /// A hung tube, struck at its top.
    Tubular,
    /// A small bell rung by hand: a long-lived fundamental and a bright rim attack.
    Hand,
    /// A bowl struck on its rim, whose pairs beat slowly and for a long time.
    Bowl,
}

const BELLS: &[Cow<'static, str>] = &[
    Cow::Borrowed("Cast bell"),
    Cow::Borrowed("Tubular bell"),
    Cow::Borrowed("Handbell"),
    Cow::Borrowed("Singing bowl"),
];

impl Bell {
    fn from_value(value: f32) -> Self {
        match value.round() as i32 {
            i32::MIN..=0 => Self::Cast,
            1 => Self::Tubular,
            2 => Self::Hand,
            _ => Self::Bowl,
        }
    }

    fn partials(self) -> &'static [Partial] {
        match self {
            // Hum, prime, tierce, quint, nominal, and the upper partials of a tuned bell.
            Self::Cast => &[
                // The hum outlasts the prime. Keep the keyboard tuning of the
                // low modes, but use the relative decay and upper rim spacing
                // of the retuned fifth at Lyminge (Bill Hibbert's recording).
                (0.5, 0.57, 4.0, 2),
                (1.0, 0.82, 2.7, 2),
                (1.2, 0.69, 2.0, 3),
                (1.5, 0.28, 0.85, 3),
                (2.0, 1.32, 0.67, 4),
                (2.462, 0.3, 0.43, 4),
                (2.555, 0.42, 0.36, 5),
                (3.004, 0.92, 0.99, 5),
                (4.163, 0.57, 0.75, 6),
                (5.455, 0.44, 0.61, 7),
                (6.796, 0.3, 0.35, 8),
                (8.215, 0.19, 0.18, 9),
            ],
            // The lower tube follows VSCO 2 CE's C4. Its upper bending
            // modes fall progressively below the ideal slender rod series.
            Self::Tubular => &[
                (0.224, 0.025, 1.8, 1),
                (0.617, 0.055, 1.7, 1),
                (1.225, 0.15, 1.6, 1),
                (2.006, 0.82, 2.4, 1),
                (2.966, 1.25, 2.7, 1),
                (4.088, 1.05, 1.42, 1),
                (5.359, 1.02, 0.8, 1),
                (6.762, 1.17, 0.46, 1),
                (8.287, 1.61, 0.33, 1),
                (9.914, 1.59, 0.23, 1),
                (11.633, 1.41, 0.14, 1),
                (13.439, 0.91, 0.09, 1),
            ],
            Self::Hand => &[
                (1.0, 0.1, 5.0, 2),
                (3.2, 1.05, 2.1, 3),
                (4.739, 0.45, 1.92, 4),
                (5.21, 0.2, 1.32, 4),
                (6.98, 1.08, 0.43, 5),
            ],
            // Struck bowl near C5 (Freesound 2166): the first overtone
            // is prominent at impact, but the fundamental outlasts it.
            Self::Bowl => &[
                (1.0, 0.8, 6.1, 2),
                (2.685, 1.56, 2.9, 3),
                (4.99, 0.32, 1.28, 4),
                (7.84, 0.35, 0.56, 5),
                (11.2, 0.27, 0.32, 6),
                (15.1, 0.18, 0.2, 7),
            ],
        }
    }

    /// The handbell between its two recorded ends, on E6 to F#6 of the same set. Through most of
    /// the sixth octave the rim mode an octave and a sixth up is what a stroke is heard as,
    /// and the fundamental only takes over in the last few small bells: a straight line from
    /// one end to the other hands over far too soon, and leaves the middle of the set dull.
    const HAND_MIDDLE: (f32, [Partial; 5]) = (
        89.0,
        [
            (1.0, 0.2, 4.4, 2),
            (3.37, 1.9, 0.95, 3),
            (3.8, 0.13, 2.3, 4),
            (4.62, 0.05, 1.3, 4),
            (6.2, 0.2, 0.3, 5),
        ],
    );

    // Interpolate measured registers in semitones. Clamp outside the
    // recordings so that the modes stay ordered even at keyboard extremes.
    fn modes(self, pitch: f32, out: &mut [Partial; PARTIALS]) -> usize {
        let reference = self.partials();
        out[..reference.len()].copy_from_slice(reference);
        let (middle, between) = &Self::HAND_MIDDLE;
        if self == Self::Hand && pitch >= *middle {
            out[..between.len()].copy_from_slice(between);
        }
        let (mix, endpoint): (f32, &[(f32, f32, f32)]) = match self {
            // VSCO 2 CE tubular bells, C5 (velocity layer 4).
            Self::Tubular => (
                (pitch - 60.0) / 12.0,
                &[
                    (0.224, 0.02, 2.8),
                    (0.636, 0.05, 2.6),
                    (1.234, 0.32, 5.0),
                    (2.008, 1.15, 1.5),
                    (2.937, 0.36, 0.94),
                    (3.997, 0.84, 0.64),
                    (5.167, 1.17, 0.33),
                    (6.426, 0.35, 0.19),
                    (7.82, 0.16, 0.13),
                    (9.31, 0.11, 0.1),
                    (10.9, 0.075, 0.08),
                    (12.6, 0.04, 0.06),
                ],
            ),
            // InspectorJ's single handbell strikes: low C to the middle of the set, and from
            // there to A. The upper modes are listed against the ones they grow out of, so
            // they come out of order here and are put back in it below.
            Self::Hand if pitch < *middle => (
                (pitch - 84.0) / (middle - 84.0),
                &between.map(|(ratio, strength, decay, _)| (ratio, strength, decay)),
            ),
            Self::Hand => (
                (pitch - middle) / (93.0 - middle),
                &[
                    (1.0, 1.0, 6.2),
                    (3.875, 1.43, 1.1),
                    (3.598, 0.94, 0.55),
                    (2.556, 0.42, 3.1),
                    (5.2, 0.08, 0.15),
                ],
            ),
            // Interpolate away from C5 in both directions: the lower
            // bowl (Freesound 421829) has more widely spaced rim modes.
            Self::Bowl if pitch < 72.0 => (
                (72.0 - pitch) / 11.0,
                &[
                    (1.0, 1.0, 5.6),
                    (2.823, 1.08, 3.24),
                    (5.33, 0.53, 0.88),
                    (8.42, 0.36, 0.39),
                    (12.0, 0.89, 0.26),
                    (16.04, 1.32, 0.2),
                ],
            ),
            // In the 8 cm bowl (Freesound 193022) the fundamental
            // dominates even at impact.
            Self::Bowl => (
                (pitch - 72.0) / 11.0,
                &[
                    (1.0, 0.92, 3.9),
                    (2.666, 0.31, 1.78),
                    (4.84, 0.19, 0.56),
                    (7.44, 0.56, 0.41),
                    (10.4, 0.44, 0.22),
                    (14.0, 0.13, 0.15),
                ],
            ),
            Self::Cast => return reference.len(),
        };
        debug_assert_eq!(reference.len(), endpoint.len());
        let t = mix.clamp(0.0, 1.0);
        for ((ratio, strength, decay, _), &(r, s, d)) in out.iter_mut().zip(endpoint) {
            *ratio += (r - *ratio) * t;
            *strength += (s - *strength) * t;
            *decay += (d - *decay) * t;
        }
        // Below the small recorded handbells, keep a clear pitch when
        // the upper rim resonance moves into the middle register.
        if self == Self::Hand {
            out[0].1 += 0.6 * ((84.0 - pitch) / 18.0).clamp(0.0, 1.0);
            // The more lobes around the rim, the higher the mode, whichever it grew out of.
            out[..reference.len()].sort_unstable_by(|a, b| a.0.total_cmp(&b.0));
            for (partial, &(.., lobes)) in out.iter_mut().zip(reference) {
                partial.3 = lobes;
            }
        }
        reference.len()
    }

    /// How far apart the two halves of each pair are tuned, as a fraction of their frequency,
    /// with the warble control at one.
    fn split(self) -> f32 {
        match self {
            Self::Cast => 2.4e-3,
            Self::Tubular => 8.0e-4,
            Self::Hand => 1.2e-3,
            Self::Bowl => 2.6e-3,
        }
    }

    /// Length of the clapper's contact at middle C and medium hardness, in seconds.
    fn contact(self) -> f32 {
        match self {
            Self::Cast => 0.000_35,
            Self::Tubular => 0.000_135,
            Self::Hand => 0.000_18,
            Self::Bowl => 0.000_17,
        }
    }
}

pub(super) fn descriptors() -> Vec<ParamDescriptor> {
    vec![
        ParamDescriptor::percent(P_HARDNESS, "hardness", "Beater hardness", 0.5),
        ParamDescriptor::new(
            P_POSITION,
            "position",
            "Excitation Position",
            0.05,
            0.45,
            0.3,
        )
        .with_unit(ParamUnit::Percent),
        ParamDescriptor::new(P_DECAY, "decay", "Resonance Decay", 0.1, 30.0, 8.0)
            .with_unit(ParamUnit::Seconds),
        ParamDescriptor::percent(P_DAMPING, "damping", "Damping", 0.0),
        ParamDescriptor::percent(P_WARBLE, "warble", "Warble", 0.5),
        ParamDescriptor::new(P_RELEASE, "release", "Release", 0.01, 6.0, 1.8)
            .with_unit(ParamUnit::Seconds),
        ParamDescriptor::new(P_BELL, "bell", "Bell", 0.0, 3.0, 0.0).with_choices(BELLS),
        ParamDescriptor::new(P_TECHNIQUE, "technique", "Technique", 0.0, 1.0, 0.0)
            .with_choices(TECHNIQUES),
    ]
}

#[derive(Clone, Copy, Debug, Default)]
struct Settings {
    hardness: f32,
    position: f32,
    decay: f32,
    damping: f32,
    warble: f32,
    release: f32,
    bell: Bell,
    rubbed: bool,
}

#[derive(Clone, Debug, Default)]
struct Voice {
    /// The two halves of every pair, each heard on its own side.
    halves: [Rotors; 2],
    hz: [[f32; PARTIALS]; 2],
    nepers: [f32; PARTIALS],
    partials: usize,
    modes: [Partial; PARTIALS],
    /// Orientation of each pair relative to the rim shown in the scope.
    axes: [f32; PARTIALS],
    highest_ratio: f32,
    pitch: f32,
    contact: f32,
    sounding: bool,
    held: bool,
    /// How much of a hand or a damper is on the bell, from none (0) to all of it (1). Tubular
    /// chimes have a damper pedal, which leaves a released chime between the two.
    damped: f32,
    touching: usize,
    /// How long the clapper stayed on the bell, in seconds, and how hard it came down.
    blow: (f32, f32),
    pan: f32,
    pan_now: f32,
    declick: Declick,
    mute: Mute,
    last: f32,
    moving: f32,
    loudest: f32,
    /// Metallic clapper or beater impact transient at the onset of the strike.
    impact: Impact,
    /// Continuous wooden-wand rim rubbing state (Rayleigh stick-slip friction excitation).
    rubbed: bool,
    rub_angle: f32,
    rub_step: f32,
    rub_pressure: f32,
    rub_target: f32,
}

impl Voice {
    fn retune(&mut self, cents: f32, rate: f32) {
        let factor = (cents / 1200.0).exp2();
        for (half, rotors) in self.halves.iter_mut().enumerate() {
            for index in 0..self.partials {
                let hz = self.hz[half][index] * factor;
                if hz >= rate * 0.49 || hz <= 0.0 {
                    rotors.turn(index, 0.0, 0.0);
                    continue;
                }
                let (cosine, sine) = pole(hz, self.nepers[index], rate);
                rotors.turn(index, cosine, sine);
            }
        }
    }
}

/// The bells.
pub(super) struct Bells {
    rate: f32,
    settings: Settings,
    performance: Performance,
    voices: Vec<Voice>,
    pan_step: f32,
}

impl Bells {
    pub(super) fn new() -> Self {
        Self {
            rate: 48_000.0,
            settings: Settings::default(),
            performance: Performance::default(),
            voices: Vec::new(),
            pan_step: 1.0,
        }
    }

    fn set_rates(&mut self, index: usize) {
        let settings = self.settings;
        let Some(voice) = self.voices.get_mut(index) else {
            return;
        };
        let table = &voice.modes[..voice.partials];
        let strike = hertz(voice.pitch);
        // A bell twice the size rings an octave lower and nearly twice as long.
        let seconds = (settings.decay * (REFERENCE_HZ / strike).powf(0.8)).clamp(0.05, 60.0);
        let highest = voice.highest_ratio;
        for (slot, partial) in voice.nepers.iter_mut().zip(table) {
            let mut nepers = decay_rate(seconds * partial.2)
                * (1.0 + 6.0 * settings.damping * partial.0 / highest);
            nepers += voice.damped * decay_rate(settings.release);
            *slot = nepers;
        }
    }
}

impl Bells {
    /// Lays the damper on a released bell, or lifts it, as the damper pedal now stands: the
    /// pedal of a set of tubular chimes, which holds every damper off while it is down.
    fn settle_damper(&mut self, index: usize) {
        let damping = self.performance.damping();
        let Some(voice) = self.voices.get_mut(index) else {
            return;
        };
        let target = if voice.held { 0.0 } else { damping };
        if (target - voice.damped).abs() > 1.0e-6 {
            voice.damped = target;
            self.set_rates(index);
            let (cents, rate) = (self.performance.bend * 100.0, self.rate);
            self.voices[index].retune(cents, rate);
        }
    }
}

impl Engine for Bells {
    fn prepare(&mut self, rate: f32, voices: usize) {
        self.rate = rate;
        self.voices = (0..voices)
            .map(|_| {
                let mut voice = Voice::default();
                for half in &mut voice.halves {
                    half.prepare(PARTIALS);
                }
                voice
            })
            .collect();
        self.pan_step = 1.0 - (-1.0 / (0.010 * rate)).exp();
        self.reset();
    }

    fn reset(&mut self) {
        for voice in &mut self.voices {
            for half in &mut voice.halves {
                half.clear();
            }
            voice.sounding = false;
            voice.held = false;
            voice.declick = Declick::default();
            voice.mute.open();
            voice.last = 0.0;
            voice.impact.reset();
            voice.rubbed = false;
            voice.rub_pressure = 0.0;
        }
    }

    fn configure(&mut self, params: &ParamBank) {
        self.settings = Settings {
            hardness: params.at(P_HARDNESS),
            position: params.at(P_POSITION),
            decay: params.at(P_DECAY),
            damping: params.at(P_DAMPING),
            warble: params.at(P_WARBLE),
            release: params.at(P_RELEASE),
            bell: Bell::from_value(params.at(P_BELL)),
            rubbed: params.at(P_TECHNIQUE) >= 0.5,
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
        let bell = settings.bell;
        let pitch = note.pitch;
        let contact_absorb = decay_rate(0.45) * (0.4 + 0.6 * note.velocity);
        let shrink = (-contact_absorb / rate).exp();
        for other in 0..self.voices.len() {
            if other != index
                && self.voices[other].sounding
                && !self.voices[other].rubbed
                && (self.voices[other].pitch - pitch).abs() < 0.5
            {
                let v = &mut self.voices[other];
                for nepers in v.nepers.iter_mut().take(v.partials) {
                    *nepers += contact_absorb;
                }
                for half in &mut v.halves {
                    half.shrink(shrink);
                }
            }
        }
        let strike = hertz(pitch);
        let contact = note.touch.unwrap_or(settings.position).clamp(0.0, 1.0);
        // A harder clapper and a harder blow both shorten the contact; a bigger bell holds
        // its clapper longer.
        let hardness = self.performance.hardness(settings.hardness);
        // On a bell or bowl, let a firm blow excite the upper rim modes before
        // the first null of the contact spectrum. Keep soft strokes rounded.
        let velocity_exponent = match bell {
            Bell::Cast => -0.60,
            Bell::Bowl => -0.48,
            _ => -0.2,
        };
        let seconds = bell.contact()
            * 6.0_f32.powf(0.5 - hardness)
            * note.velocity.max(0.05).powf(velocity_exponent)
            * (REFERENCE_HZ / strike).clamp(0.2, 5.0).sqrt();
        // Match the reference phrase level for each modal spectrum.
        let amplitude = match bell {
            Bell::Cast => note.velocity * 0.645,
            Bell::Hand => note.velocity * 0.47,
            Bell::Tubular => note.velocity * 0.425,
            Bell::Bowl => note.velocity * 0.268,
        };
        let limit = rate * 0.45;
        let budget = if quality == Quality::Draft {
            6
        } else {
            PARTIALS
        };
        let split = bell.split() * settings.warble;
        // A soft mallet spreads the force over more of the rim, exciting
        // fewer of the short-wavelength modes than a hard, concentrated hit.
        let rim_drive = if bell == Bell::Bowl {
            (hardness - 0.3 + 1.5 * (note.velocity - 0.8)).clamp(-0.75, 1.0)
        } else {
            0.0
        };
        let width = self.performance.width;
        let Some(voice) = self.voices.get_mut(index) else {
            return;
        };
        voice.declick = if note.stolen {
            Declick::from(voice.last, rate)
        } else {
            Declick::default()
        };
        for half in &mut voice.halves {
            half.clear();
        }
        voice.impact.reset();
        let (impact_level, low_hz, high_hz, decay_s) = match bell {
            Bell::Cast => (
                amplitude * (0.08 + 0.18 * hardness),
                2_200.0,
                7_500.0 + 4_000.0 * hardness,
                0.012 - 0.005 * hardness,
            ),
            Bell::Tubular => (
                amplitude * (0.20 + 0.35 * hardness),
                2_000.0,
                8_000.0 + 4_500.0 * hardness,
                0.016 - 0.006 * hardness,
            ),
            Bell::Hand => (
                amplitude * (0.12 + 0.22 * hardness),
                3_000.0,
                8_500.0 + 4_000.0 * hardness,
                0.009 - 0.003 * hardness,
            ),
            Bell::Bowl => (
                amplitude * (0.10 + 0.16 * hardness),
                700.0,
                2_800.0 + 2_200.0 * hardness,
                0.014 - 0.005 * hardness,
            ),
        };
        voice
            .impact
            .trigger(note.seed, impact_level, low_hz, high_hz, decay_s, rate);
        let rubbed = settings.rubbed;
        if rubbed {
            voice.impact.reset();
        }
        voice.rubbed = rubbed;
        voice.rub_angle = TAU * contact;
        // Larger bowls take longer for the wooden mallet to circle the rim (~1.4 to 2.5 Hz).
        let orbit_hz = 1.9 * (strike / REFERENCE_HZ).clamp(0.4, 2.5).powf(0.25);
        voice.rub_step = TAU * orbit_hz / rate;
        voice.rub_pressure = 0.0;
        voice.rub_target = amplitude * (2.30 + 0.70 * hardness);
        voice.mute.open();
        let count = bell.modes(pitch, &mut voice.modes);
        let table = &voice.modes[..count];
        voice.highest_ratio = table[count - 1].0;
        voice.pitch = pitch;
        voice.contact = contact;
        voice.pan = note.pan;
        voice.pan_now = note.pan * width;
        voice.held = true;
        voice.damped = 0.0;
        voice.sounding = true;
        voice.touching = (seconds * rate) as usize;
        voice.blow = (seconds, amplitude);
        voice.partials = table.len().min(budget);
        voice.hz = [[0.0; PARTIALS]; 2];
        for (number, partial) in table.iter().enumerate().take(voice.partials) {
            let (ratio, strength, _, lobes) = *partial;
            let centre = strike * ratio;
            if centre >= limit {
                voice.partials = number;
                break;
            }
            // Every casting is out of round in its own way, the same way every time.
            let apart = if bell == Bell::Bowl && number < 2 {
                // Near C5 the first overtone beats at about 1.4 Hz,
                // much like the smaller bowl's fundamental. A constant
                // fractional split would make its higher modes flutter.
                split * (1050.0 / centre).min(1.0)
            } else {
                split
                    * (0.6
                        + 0.8
                            * seeded(
                                0xBE11 + super::nearest_key(note.pitch) as u32,
                                number as u32,
                            ))
            };
            voice.hz[0][number] = centre * (1.0 - apart * 0.5);
            voice.hz[1][number] = centre * (1.0 + apart * 0.5);
            // A pair's two shapes are the same pattern turned by half a lobe, so where round
            // the rim the clapper lands shares the blow between them.
            // A low bowl rings mostly on one axis of its lowest pair.
            // Rotate that pair relative to the upper modes, preserving
            // the player's ability to excite either axis by moving the hit.
            let offset = match (bell, number) {
                (Bell::Bowl, 0) => -0.38 + 0.46 * ((pitch - 72.0) / 11.0).clamp(0.0, 1.0),
                (Bell::Bowl, 1) => 0.18 * ((83.0 - pitch) / 11.0).clamp(0.0, 1.0),
                _ => 0.0,
            };
            voice.axes[number] = offset;
            let around = TAU * contact * f32::from(lobes) + offset;
            let (sine, cosine) = around.sin_cos();
            let focus = 1.0 + rim_drive * ((ratio - 1.0) / 5.0).clamp(0.0, 1.0);
            let struck = amplitude * strength * focus * contact_spectrum(centre, seconds);
            // Each shape is heard as strongly as it was struck: the two together are as loud
            // as the blow wherever round the rim it lands, and how deeply they beat is what
            // the place decides. Struck on one shape's node, a bell does not warble at all.
            for (half, share) in voice.halves.iter_mut().zip([cosine, sine]) {
                half.set(
                    number,
                    Rotor {
                        listen_im: if rubbed {
                            std::f32::consts::FRAC_1_SQRT_2
                        } else {
                            share
                        },
                        ..Rotor::default()
                    },
                );
                if rubbed {
                    // Quiet initial wand touch (-29 dB below steady ring) seeds the Rayleigh
                    // stick-slip limit cycle promptly without an attack click.
                    let seed_amp = if number < 3 {
                        0.035 * voice.rub_target * strength
                    } else {
                        0.0
                    };
                    half.place(number, seed_amp * share, 0.0);
                } else {
                    half.place(number, struck * share, 0.0);
                }
            }
        }
        let partials = voice.partials;
        for half in &mut voice.halves {
            half.set_len(partials);
        }
        self.set_rates(index);
        let cents = self.performance.bend * 100.0;
        let voice = &mut self.voices[index];
        voice.retune(cents, rate);
        if rubbed {
            voice.moving = 0.0;
            voice.loudest = amplitude.max(1.0e-4);
        } else {
            voice.moving = voice.halves[0].settle(0.0) + voice.halves[1].settle(0.0);
            voice.loudest = voice.moving.max(1.0e-9);
        }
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
            let (cents, rate) = (performance.bend * 100.0, self.rate);
            for voice in self.voices.iter_mut().filter(|voice| voice.sounding) {
                voice.retune(cents, rate);
            }
        }
    }

    fn render(&mut self, mid: &mut [f32], side: &mut [f32], tick: bool) {
        let frames = mid.len().min(side.len()).min(TICK);
        let width = self.performance.width;
        let rub_rise = 1.0 - (-1.0 / (0.025 * self.rate)).exp();
        let rub_fall = 1.0 - (-1.0 / (0.045 * self.rate)).exp();
        let expression = self.performance.expression;
        if tick {
            for voice in self.voices.iter_mut().filter(|voice| voice.sounding) {
                let still_rubbing = voice.rubbed && (voice.held || voice.rub_pressure > 1.0e-4);
                let floor = if still_rubbing { 1.0e-15 } else { FLOOR };
                voice.moving = voice.halves[0].settle(floor) + voice.halves[1].settle(floor);
                voice.loudest = voice.loudest.max(voice.moving);
                if (!still_rubbing && voice.moving == 0.0 && !voice.impact.is_active())
                    || voice.mute.is_closed()
                {
                    voice.sounding = false;
                    for half in &mut voice.halves {
                        half.rest();
                    }
                    voice.impact.reset();
                }
            }
        }
        let (mut near, mut far) = ([0.0_f32; TICK], [0.0_f32; TICK]);
        for voice in self.voices.iter_mut().filter(|voice| voice.sounding) {
            let (near, far) = (&mut near[..frames], &mut far[..frames]);
            near.fill(0.0);
            far.fill(0.0);
            if voice.rubbed && (voice.held || voice.rub_pressure > 1.0e-5) {
                let rub_modes = voice.partials.min(3);
                let rub_rate = 68.0 / self.rate;
                for frame in 0..frames {
                    let target_p = if voice.held { expression } else { 0.0 };
                    let step = if target_p > voice.rub_pressure {
                        rub_rise
                    } else {
                        rub_fall
                    };
                    voice.rub_pressure += (target_p - voice.rub_pressure) * step;
                    voice.rub_angle = (voice.rub_angle + voice.rub_step) % TAU;
                    if voice.rub_pressure > 1.0e-5 {
                        for number in 0..rub_modes {
                            let (_, strength, _, lobes) = voice.modes[number];
                            let mode_weight = match number {
                                0 => 1.0,
                                1 => 0.28 * (0.4 + 0.6 * self.settings.hardness),
                                _ => 0.06 * self.settings.hardness,
                            };
                            let target_amp =
                                (voice.rub_target * voice.rub_pressure * strength * mode_weight)
                                    .max(1.0e-6);
                            let around = voice.rub_angle * f32::from(lobes) + voice.axes[number];
                            let (sine, cosine) = around.sin_cos();
                            let (re0, im0) = voice.halves[0].at(number);
                            let (re1, im1) = voice.halves[1].at(number);
                            let rim_v = re0 * cosine + re1 * sine;
                            let vn = rim_v / target_amp;
                            // Rayleigh self-excited friction law: positive negative-resistance
                            // slope below `target_amp`, smooth dissipative braking above it.
                            let gain =
                                rub_rate * voice.rub_pressure * (1.0 - vn * vn).clamp(-2.0, 1.0);
                            let force = gain * rim_v;
                            voice.halves[0].place(number, re0 + force * cosine, im0);
                            voice.halves[1].place(number, re1 + force * sine, im1);
                        }
                    }
                    let [first, second] = &mut voice.halves;
                    first.ring(std::slice::from_mut(&mut near[frame]));
                    second.ring(std::slice::from_mut(&mut far[frame]));
                }
            } else {
                let [first, second] = &mut voice.halves;
                first.ring(near);
                second.ring(far);
            }
            voice.touching = voice.touching.saturating_sub(frames);
            let target = voice.pan * width;
            for (((near, far), to_mid), to_side) in near
                .iter()
                .zip(far.iter())
                .zip(mid.iter_mut())
                .zip(side.iter_mut())
            {
                let gate = voice.mute.next();
                let heard = (near + far + voice.impact.next()) * gate + voice.declick.next();
                voice.pan_now += (target - voice.pan_now) * self.pan_step;
                voice.last = heard;
                *to_mid += heard;
                // One half of each pair to either side of where the bell hangs.
                *to_side += heard * voice.pan_now + (far - near) * gate * SPREAD * width;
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
        let table = &voice.modes[..voice.partials];
        // The rim, seen from above: each pair is a pattern of lobes and the same pattern
        // turned by half of one.
        let count = picture.points.len() as f32;
        for (at, point) in picture.points.iter_mut().enumerate() {
            let around = TAU * at as f32 / count;
            *point = (0..voice.partials)
                .map(|number| {
                    let lobes = f32::from(table[number].3);
                    let (sine, cosine) = (lobes * around + voice.axes[number]).sin_cos();
                    (voice.halves[0].at(number).1 * cosine + voice.halves[1].at(number).1 * sine)
                        / table[number].0.max(0.2).sqrt()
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
        super::blow_scope(voice.blow.0, voice.blow.1, &mut picture.scope);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_cast_bell_has_a_hum_an_octave_down_and_a_minor_third_above_its_note() {
        let table = Bell::Cast.partials();
        assert_eq!(table[0].0, 0.5);
        assert_eq!(table[1].0, 1.0);
        let third = 1200.0 * table[2].0.log2();
        assert!((third - 316.0).abs() < 2.0, "tierce at {third} cents");
        assert_eq!(table[4].0, 2.0);
    }

    #[test]
    fn a_chime_plays_a_note_it_has_no_partial_at() {
        let table = Bell::Tubular.partials();
        assert!(table.iter().all(|partial| (partial.0 - 1.0).abs() > 0.15));
        // The three modes carrying the most energy give the pitch cue. A higher
        // mode can start louder but die away in a fraction of the time.
        let energy = |p: &Partial| p.1 * p.1 * p.2;
        let mut strongest: Vec<Partial> = table.to_vec();
        strongest.sort_by(|a, b| energy(b).total_cmp(&energy(a)));
        let mut ratios: Vec<f32> = strongest[..3].iter().map(|partial| partial.0).collect();
        ratios.sort_by(f32::total_cmp);
        for (ratio, harmonic) in ratios.iter().zip([2.0, 3.0, 4.0]) {
            assert!(
                (ratio / harmonic - 1.0).abs() < 0.05,
                "{ratio} for {harmonic}"
            );
        }
    }

    #[test]
    fn every_bell_fits_its_voice_and_lists_its_partials_low_to_high() {
        for bell in [Bell::Cast, Bell::Tubular, Bell::Hand, Bell::Bowl] {
            let table = bell.partials();
            assert!(table.len() <= PARTIALS);
            assert!(
                table.windows(2).all(|pair| pair[0].0 < pair[1].0),
                "{bell:?}"
            );
            assert!(
                table
                    .iter()
                    .all(|partial| partial.1 > 0.0 && partial.2 > 0.0)
            );
        }
    }
}
