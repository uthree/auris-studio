//! A wordless ensemble instrument with glottal excitation and physical vocal tracts.
//!
//! Each played note is four singers. In each, lung pressure drives a pair of two-mass vocal
//! folds that oscillate on their own (`folds`), and the flow they let through is solved
//! against the pressure coming back down an eight-section Kelly–Lochbaum vocal tract
//! (`tract`), so source and tract act on each other. Calibrated area profiles morph between
//! rounded "oo", open "ah" and front "ee" vowels. No waveform is written anywhere: the pitch
//! is the folds' own, held to the note by measuring every period and correcting the tension,
//! and breath is turbulence riding on the glottal jet. Ensemble variation separates tuning,
//! vibrato phase/rate and tract length. The air the folds let through comes out of each
//! singer's own chest, and the four of a note breathe one after another, so a note held longer
//! than a breath goes on sounding. All storage is prepared off the audio thread, and
//! identical input gives identical stereo output.

use std::f32::consts::TAU;

use auris_core::param::db_to_gain;
use auris_core::plugin::pitch_to_hz;
use auris_core::{
    AudioBuffer, CC_EXPRESSION, CC_MODULATION, Instrument, NoteEvent, ParamDescriptor, ParamId,
    ParamUnit, ParamValueCurve, Parameterized, PluginCategory, PluginDescriptor, PrepareContext,
    ProcessContext,
};
use auris_dsp::Adsr;

use crate::lungs::{self, Chest};
use crate::observe::{Observer, recent_voices};
use crate::params::{ParamBank, finite_or};
use crate::players::Players;
use crate::render::{SegmentRenderer, render_segments};
use crate::voice::{VoiceAllocator, VoiceState};
use auris_core::motion::{MotionFrame, MotionGeometry};

mod folds;
mod tract;

#[cfg(test)]
mod tests;

use folds::{ADDUCTED, Folds, OVERSAMPLE};
use tract::Tract;

const VOICE_COUNT: usize = 16;
const SINGERS: usize = 4;
const P_VOWEL: u32 = 0;
const P_SIZE: u32 = 1;
const P_ENSEMBLE: u32 = 2;
const P_BREATH: u32 = 3;
const P_TONE: u32 = 4;
const P_VIBRATO: u32 = 5;
const P_WIDTH: u32 = 6;
const P_ATTACK: u32 = 7;
const P_RELEASE: u32 = 8;
const P_LEVEL: u32 = 9;
const P_BREATHING: u32 = 10;
const P_LUNGS: u32 = 11;
const P_SINGERS: u32 = 12;
const P_LEGATO: u32 = 13;

const DETUNE: [f32; SINGERS] = [-0.15, 0.13, -0.05, 0.07];
const LENGTH_VARIATION: [f32; SINGERS] = [-0.035, 0.025, -0.015, 0.035];
const PAN: [f32; SINGERS] = [-0.9, -0.3, 0.3, 0.9];
/// Staggered entry delays (seconds at full ensemble) so chord attacks breathe rather than lock
/// on a single sample; singer 0 starts immediately to preserve event-frame timing.
const ONSET_DELAY: [f32; SINGERS] = [0.0, 0.012, 0.022, 0.034];
/// Gentle downward pitch scoop (semitones at full ensemble) as each singer settles onto pitch.
const SCOOP: [f32; SINGERS] = [-0.14, -0.09, -0.05, -0.12];

/// What each singer of a note has left when they breathe in, as a share of what they hold, and
/// how full they breathe: a choir breathes a few at a time, and nobody is let run out.
const BREATHES_AT: [f32; SINGERS] = [0.02, 0.24, 0.13, 0.35];
const BREATHES_TO: f32 = 0.95;
/// Samples between one look at a singer's chest and the next.
const BREATH_TICK: u32 = 32;
/// Seconds a singer takes to stop for a breath and to come back in after it.
const EASES: f32 = 0.06;

struct Singer {
    tract: Tract,
    folds: Folds,
    vibrato_phase: f32,
    drift_phase: f32,
    noise: u32,
    noise_memory: f32,
    source_memory: f32,
    prev_sub_flow: f64,
    width: f32,
    /// The share of the pressure asked for that the singer gives now, and is heading for.
    support: f32,
    supported: f32,
    /// Air let through the folds since the chest was last looked at, in cubic metres a second
    /// summed over samples.
    blown: f64,
    /// Samples elapsed since this singer began the note, staggered entry countdown, and onset gain.
    age_samples: u32,
    onset_wait: u32,
    onset_env: f32,
}

impl Singer {
    fn new(sample_rate: f32) -> Self {
        Self {
            tract: Tract::new(sample_rate),
            folds: Folds::new(sample_rate),
            vibrato_phase: 0.0,
            drift_phase: 0.0,
            noise: 1,
            noise_memory: 0.0,
            source_memory: 0.0,
            prev_sub_flow: 0.0,
            width: 0.0,
            support: 1.0,
            supported: 1.0,
            blown: 0.0,
            age_samples: 0,
            onset_wait: 0,
            onset_env: 1.0,
        }
    }

    fn reset(&mut self, index: usize, ensemble: f32, width: f32, hertz: f32, sample_rate: f32) {
        self.tract.reset();
        self.folds.reset(hertz);
        self.vibrato_phase = index as f32 * 0.193 * ensemble;
        self.drift_phase = index as f32 * 0.211 * ensemble;
        self.noise = 0x9e37_79b9_u32.wrapping_mul(index as u32 + 1);
        self.noise_memory = 0.0;
        self.source_memory = 0.0;
        self.prev_sub_flow = 0.0;
        self.width = width;
        self.age_samples = 0;
        self.onset_wait = (ONSET_DELAY[index] * ensemble * sample_rate) as u32;
        self.onset_env = if self.onset_wait > 0 { 0.0 } else { 1.0 };
    }

    /// One sample of this singer: `lung` is the subglottal pressure in pascals, and `shade`
    /// (`[-0.94, +0.25]`, zero at the calibrated `0.8` dynamic) shapes glottal closure and
    /// spectral brightness with dynamics.
    fn next(
        &mut self,
        index: usize,
        solo: bool,
        frequency: f32,
        lung: f64,
        shade: f32,
        sound: &Sound,
    ) -> f32 {
        if self.onset_wait > 0 {
            self.onset_wait -= 1;
            self.width += (sound.width - self.width) * sound.smoothing;
            return 0.0;
        }
        let age_s = self.age_samples as f32 / sound.sample_rate.max(1.0);
        self.age_samples = self.age_samples.saturating_add(1);
        if self.onset_env < 1.0 {
            let step = 1.0 / (0.025 * sound.sample_rate).max(1.0);
            self.onset_env = (self.onset_env + step).min(1.0);
        }
        let spread = if solo { 0.0 } else { sound.ensemble };
        // Vibrato blooms after each singer settles onto the note instead of starting at frame 0,
        // with gentle rate drift and diaphragmatic subglottal pressure sway.
        let vib_delay = 0.22 + 0.06 * index as f32;
        let vib_t = ((age_s - vib_delay) / 0.28).clamp(0.0, 1.0);
        let vib_env = vib_t * vib_t * (3.0 - 2.0 * vib_t);
        let vib_wave = (TAU * self.vibrato_phase).sin();
        let drift_wave = (TAU * self.drift_phase).sin();
        let vibrato = vib_wave * sound.vibrato * vib_env;
        let drift = drift_wave * 0.04 * spread;
        let scoop = SCOOP[index] * spread * (-age_s / 0.032).exp();
        let pitch_offset = DETUNE[index] * spread + vibrato + drift + scoop;
        let frequency = (frequency * (pitch_offset / 12.0).exp2()).min(sound.sample_rate * 0.2);
        let vibrato_rate =
            (5.1 + (index as f32 - 1.5) * 0.31 * spread) * (1.0 + 0.035 * drift_wave);
        self.vibrato_phase = (self.vibrato_phase + vibrato_rate / sound.sample_rate).fract();
        self.drift_phase =
            (self.drift_phase + (0.19 + index as f32 * 0.047) / sound.sample_rate).fract();

        if self.support != self.supported {
            self.support += (self.supported - self.support) * sound.ease;
        }
        let vib_am = 1.0 + f64::from((0.20 * sound.vibrato * vib_env).min(0.12) * vib_wave);
        let dyn_lung = 1.0 + 0.10 * f64::from(shade.min(0.0));
        let dyn_rest = sound.rest * (1.0 - 0.35 * f64::from(shade.min(0.0)));
        let lung = lung * f64::from(self.support) * vib_am * dyn_lung;
        let incoming = f64::from(self.tract.incoming());
        let z0 = self.tract.glottal_impedance();
        let mut sub_flows = [0.0_f64; OVERSAMPLE];
        let mut breath = 0.0;
        for slot in &mut sub_flows {
            let glottis = self
                .folds
                .step(frequency, lung, dyn_rest, sound.chink, incoming, z0);
            *slot = glottis.flow;
            // Turbulence at the jet: as loud as the pressure it loses, and quieter through a
            // nearly closed slit than an open one.
            let opening = (glottis.area / 0.1e-4).min(3.0).sqrt();
            breath += glottis.drop.abs() * opening;
        }
        // Zero-allocation `[0.25, 0.5, 0.25]` half-band decimation places a double zero at the
        // 2x Nyquist frequency to suppress fold-collision aliasing without adding coupling lag.
        let flow = if OVERSAMPLE == 2 {
            let filtered = 0.25 * self.prev_sub_flow + 0.5 * sub_flows[0] + 0.25 * sub_flows[1];
            self.prev_sub_flow = sub_flows[1];
            filtered
        } else {
            sub_flows.iter().sum::<f64>() / OVERSAMPLE as f64
        };
        breath /= OVERSAMPLE as f64;
        self.blown += flow;

        self.noise ^= self.noise << 13;
        self.noise ^= self.noise >> 17;
        self.noise ^= self.noise << 5;
        let white = self.noise as i32 as f32 / 2_147_483_648.0;
        self.noise_memory += (white - self.noise_memory) * sound.noise_smoothing;
        let turbulence = (white - self.noise_memory) * breath as f32 * sound.aspiration;
        // The closing folds are soft and the tract walls give: the injected flow loses its top,
        // and softer singing rounds the glottal closure further while fortissimo opens it.
        let pressure = (z0 * flow) as f32;
        let dyn_smooth = (sound.source_smoothing * (1.0 + 0.50 * shade)).clamp(0.03, 0.98);
        self.source_memory += dyn_smooth * (pressure - self.source_memory);
        self.width += (sound.width - self.width) * sound.smoothing;
        let radiated = self
            .tract
            .next(incoming as f32 + self.source_memory + turbulence);
        let out = radiated * SOURCE_SCALE * self.onset_env;
        if out.abs() > 1.0 {
            out.signum() * (1.0 + (out.abs() - 1.0).tanh())
        } else {
            out
        }
    }
}

/// Brings a singer's radiated pressure, in pascals at the tract's scale, to the level the
/// instrument was calibrated at.
const SOURCE_SCALE: f32 = 6.2e-4;

/// Lung pressure for a note, in pascals: singers push harder for higher notes.
fn lung_pressure(pitch: f32) -> f64 {
    f64::from(LUNG_PA + LUNG_PER_SEMITONE * (pitch - 55.0)).clamp(f64::from(LUNG_FLOOR), 1_800.0)
}

const LUNG_PA: f32 = 880.0;
/// How hard the singers push, against the pressure a note needs; fitted with the tract.
const LUNG_SCALE: f64 = 0.7736;
const LUNG_PER_SEMITONE: f32 = 30.0;
/// Low notes still need enough pressure to set large folds going against the tract.
const LUNG_FLOOR: f32 = 900.0;
/// Posterior glottal gap at full Breath, square metres before size scaling.
const BREATHY_CHINK: f64 = 0.06e-4;
/// Turbulence per pascal of glottal pressure drop, at the tract's pressure scale.
const ASPIRATION: f32 = 0.016;

struct ChoirVoice {
    singers: [Singer; SINGERS],
    envelope: Adsr,
    pitch: f32,
    target_pitch: f32,
    velocity: f32,
    lung: f64,
    /// Samples until the singers' chests are next looked at.
    look: u32,
    /// Singers in this voice currently drawing a snatched breath.
    snatching: usize,
}

impl ChoirVoice {
    fn new(sample_rate: f32) -> Self {
        let mut envelope = Adsr::new();
        envelope.set_sample_rate(sample_rate);
        Self {
            singers: std::array::from_fn(|_| Singer::new(sample_rate)),
            envelope,
            pitch: 69.0,
            target_pitch: 69.0,
            velocity: 0.0,
            lung: 0.0,
            look: BREATH_TICK,
            snatching: 0,
        }
    }
}

struct Sound {
    sample_rate: f32,
    ensemble: f32,
    singers: usize,
    legato: bool,
    /// A gap at the back of the glottis that never closes, square metres before scaling.
    chink: f64,
    /// Turbulence per pascal of jet pressure drop.
    aspiration: f32,
    /// Half-gap the folds are held at, square metres before size scaling.
    rest: f64,
    /// Factor on every note's lung pressure.
    lung: f64,
    vibrato: f32,
    width: f32,
    noise_smoothing: f32,
    source_smoothing: f32,
    smoothing: f32,
    /// How far a singer stopping for a breath gets each sample.
    ease: f32,
    /// Litres a singer's chest holds, while they have to breathe.
    lungs: Option<f32>,
}

/// A polyphonic, stereo physical vocal-tract ensemble played as an ordinary instrument.
pub struct Choir {
    params: ParamBank,
    voices: Vec<ChoirVoice>,
    allocator: VoiceAllocator,
    /// Which four singers have which voice, and what air each of them has.
    desks: Players,
    chests: Vec<[Chest; SINGERS]>,
    inhale: lungs::Inhale,
    legato_stack: Vec<(u8, f32, f32)>,
    legato_slot: Option<usize>,
    sound: Sound,
    bend: f32,
    modulation: f32,
    channel_volume: f32,
    expression: f32,
    output_gain: f32,
    target_gain: f32,
    observer: Observer,
    #[cfg(feature = "choir-calibration")]
    calibration: ([[f32; 8]; 3], f32, [f32; 3]),
}

impl Default for Choir {
    fn default() -> Self {
        Self::new()
    }
}

impl Choir {
    /// Stable plugin ID stored in project files.
    pub const ID: &'static str = "auris.physical.choir";

    /// Creates a gentle "ah" ensemble with four singers per note and sixteen-note polyphony.
    pub fn new() -> Self {
        let mut choir = Self {
            params: ParamBank::new(descriptors()),
            voices: Vec::new(),
            allocator: VoiceAllocator::new(),
            desks: Players::default(),
            chests: Vec::new(),
            inhale: lungs::Inhale::default(),
            legato_stack: Vec::with_capacity(16),
            legato_slot: None,
            sound: Sound {
                sample_rate: 48_000.0,
                ensemble: 0.0,
                singers: SINGERS,
                legato: false,
                chink: 0.0,
                aspiration: 0.0,
                rest: ADDUCTED,
                lung: LUNG_SCALE,
                vibrato: 0.0,
                width: 0.0,
                noise_smoothing: 0.05,
                source_smoothing: 1.0,
                smoothing: 1.0,
                ease: 1.0,
                lungs: None,
            },
            bend: 0.0,
            modulation: 0.0,
            channel_volume: 1.0,
            expression: 1.0,
            output_gain: 1.0,
            target_gain: 1.0,
            observer: Observer::default(),
            #[cfg(feature = "choir-calibration")]
            calibration: (tract::AREAS, tract::RADIATION_HZ, tract::OUTPUT_GAINS),
        };
        choir.refresh();
        choir.output_gain = choir.target_gain;
        choir
    }

    /// Overrides tract areas, lip radiation and level normalization for offline fitting.
    ///
    /// Available only with the development `choir-calibration` feature. Each profile
    /// contains eight areas in square centimetres, from glottis to lips, ordered
    /// oo/ah/ee; output gains have the same order. Invalid input leaves the instrument
    /// unchanged. Call off the audio thread.
    #[cfg(feature = "choir-calibration")]
    pub fn set_calibration_tract(
        &mut self,
        areas: [[f32; 8]; 3],
        radiation_hz: f32,
        output_gains: [f32; 3],
    ) -> bool {
        if !areas
            .iter()
            .flatten()
            .all(|area| area.is_finite() && (0.1..=10.0).contains(area))
            || !radiation_hz.is_finite()
            || !(30.0..=4_000.0).contains(&radiation_hz)
            || !output_gains
                .iter()
                .all(|gain| gain.is_finite() && (0.05..=20.0).contains(gain))
        {
            return false;
        }
        self.calibration = (areas, radiation_hz, output_gains);
        self.refresh();
        true
    }

    /// Overrides how closed the folds rest (square centimetres of half-gap) and a factor on
    /// lung pressure, for offline fitting. Available only with the development
    /// `choir-calibration` feature; invalid input leaves the instrument unchanged. Call off
    /// the audio thread.
    #[cfg(feature = "choir-calibration")]
    pub fn set_calibration_source(&mut self, adduction: f32, lung: f32) -> bool {
        if !(adduction.is_finite() && (-0.05..=0.3).contains(&adduction))
            || !(lung.is_finite() && (0.4..=2.5).contains(&lung))
        {
            return false;
        }
        self.sound.rest = f64::from(adduction) * 1e-4;
        self.sound.lung = f64::from(lung);
        true
    }

    fn refresh(&mut self) {
        let sample_rate = self.sound.sample_rate;
        self.sound.ensemble = self.params.at(P_ENSEMBLE);
        self.sound.singers = (self.params.at(P_SINGERS).round() as usize).clamp(1, SINGERS);
        self.sound.legato = self.params.at(P_LEGATO) >= 0.5;
        let breath = self.params.at(P_BREATH);
        self.sound.chink = f64::from(breath) * BREATHY_CHINK;
        self.sound.aspiration = ASPIRATION * (0.25 + 2.75 * breath);
        #[cfg(not(feature = "choir-calibration"))]
        {
            // Compensate subglottal drive slightly as posterior chink widens so heavy Breath does
            // not stall while keeping extreme parameter headroom bounded.
            self.sound.lung = LUNG_SCALE * (1.0 + 0.06 * f64::from(breath.clamp(0.0, 1.0)));
        }
        self.sound.vibrato = self.params.at(P_VIBRATO) + self.modulation * 0.3;
        self.sound.width = self.params.at(P_WIDTH);
        self.sound.smoothing = 1.0 - (-1.0 / (sample_rate * 0.02)).exp();
        self.sound.noise_smoothing = 1.0 - (-TAU * 392.0 / sample_rate).exp();
        self.sound.ease = 1.0 - (-1.0 / (sample_rate * EASES)).exp();
        self.sound.lungs = (self.params.at(P_BREATHING) >= 0.5).then(|| self.params.at(P_LUNGS));
        let cutoff = (800.0 + 7_200.0 * self.params.at(P_TONE)).min(sample_rate * 0.4);
        self.sound.source_smoothing = 1.0 - (-TAU * cutoff / sample_rate).exp();
        self.target_gain =
            db_to_gain(self.params.at(P_LEVEL)) * self.expression * self.channel_volume;
        for index in 0..self.voices.len() {
            let voice = &mut self.voices[index];
            voice.envelope.set_adsr(
                self.params.at(P_ATTACK),
                0.08,
                0.9,
                self.params.at(P_RELEASE),
            );
            self.shape(index);
        }
    }

    /// Sets a voice's tracts for its note: the vowel asked for, opened towards "ah" and
    /// shortened where the note would otherwise rise past the vowel's first resonance.
    fn shape(&mut self, index: usize) {
        let sample_rate = self.sound.sample_rate;
        let size = 0.14 + 0.065 * self.params.at(P_SIZE);
        let vowel = self.params.at(P_VOWEL);
        let ensemble = if self.sound.singers <= 1 {
            0.0
        } else {
            self.sound.ensemble
        };
        let bend = self.bend;
        let voice = &mut self.voices[index];
        let hertz = pitch_to_hz(voice.target_pitch + bend);
        for (index, singer) in voice.singers.iter_mut().enumerate() {
            let length = size * (1.0 + LENGTH_VARIATION[index] * ensemble);
            let (vowel, length) = tract::tuned(vowel, length, hertz);
            #[cfg(not(feature = "choir-calibration"))]
            singer.tract.configure(vowel, length, sample_rate);
            #[cfg(feature = "choir-calibration")]
            singer.tract.configure_profile(
                vowel,
                length,
                sample_rate,
                &self.calibration.0,
                self.calibration.1,
                &self.calibration.2,
            );
        }
    }

    fn note_on(&mut self, key: u8, pitch: f32, velocity: f32) {
        let velocity = finite_or(velocity, 1.0).clamp(0.0, 1.0);
        let pitch = crate::params::sounding_pitch(key, pitch);
        if self.sound.legato {
            self.legato_stack.retain(|(k, _, _)| *k != key);
            if self.legato_stack.len() < 16 {
                self.legato_stack.push((key, pitch, velocity));
            }
            if let Some(slot) = self.legato_slot
                && self
                    .voices
                    .get(slot)
                    .is_some_and(|v| v.envelope.is_active())
                && self
                    .allocator
                    .slot(slot)
                    .is_some_and(|s| s.state == VoiceState::Held)
            {
                self.allocator.retarget(slot, key, velocity);
                self.voices[slot].target_pitch = pitch;
                self.voices[slot].velocity = velocity;
                self.voices[slot].lung = lung_pressure(pitch) * self.sound.lung;
                self.shape(slot);
                self.desks.slur(slot, pitch);
                return;
            }
        }
        let Some(assignment) = self.allocator.note_on(key, velocity) else {
            return;
        };
        if self.sound.legato {
            self.legato_slot = Some(assignment.index);
        }
        let Some(voice) = self.voices.get_mut(assignment.index) else {
            return;
        };
        voice.pitch = pitch;
        voice.target_pitch = pitch;
        voice.velocity = velocity;
        voice.lung = lung_pressure(voice.pitch) * self.sound.lung;
        voice.look = BREATH_TICK;
        voice.snatching = 0;
        let (pitch, hertz) = (voice.pitch, pitch_to_hz(voice.pitch));
        self.shape(assignment.index);
        let supports = self.take(assignment.index, pitch);
        let ensemble = if self.sound.singers <= 1 {
            0.0
        } else {
            self.sound.ensemble
        };
        let voice = &mut self.voices[assignment.index];
        if assignment.stolen {
            // A stolen voice keeps its sounding tract and takes the new note's larynx.
            for singer in &mut voice.singers {
                singer.folds.choose_size(hertz);
                singer.age_samples = 0;
            }
        } else {
            let sample_rate = self.sound.sample_rate;
            for (index, singer) in voice.singers.iter_mut().enumerate() {
                singer.reset(index, ensemble, self.sound.width, hertz, sample_rate);
            }
        }
        for (singer, support) in voice.singers.iter_mut().zip(supports) {
            singer.supported = support;
            if !assignment.stolen {
                singer.support = support;
            }
            singer.blown = 0.0;
        }
        voice.envelope.trigger();
    }

    /// Gives the note at `pitch` on voice `index` to four singers, and returns the share of the
    /// pressure each can start it with.
    fn take(&mut self, index: usize, pitch: f32) -> [f32; SINGERS] {
        let Some((desk, rested)) = self.desks.take(index, pitch) else {
            return [1.0; SINGERS];
        };
        let Some(chests) = self.chests.get_mut(desk) else {
            return [1.0; SINGERS];
        };
        chests.each_mut().map(|chest| {
            if let Some(samples) = rested {
                chest.rest(samples as f32 / self.sound.sample_rate);
            }
            chest.pressure()
        })
    }

    /// The singers of voice `index` let their note go.
    fn leave(&mut self, index: usize) {
        if let Some(voice) = self.voices.get_mut(index) {
            voice.snatching = 0;
        }
        self.desks.release(index);
        self.refresh_inhale();
    }

    fn refresh_inhale(&mut self) {
        let total: usize = if self.sound.lungs.is_some() {
            self.voices
                .iter()
                .filter(|v| v.envelope.is_active())
                .map(|v| v.snatching)
                .sum()
        } else {
            0
        };
        let inhale_level = 0.0028 * (0.35 + 0.65 * self.params.at(P_BREATH));
        self.inhale.draw(total, inhale_level);
    }

    /// Takes what the singers of voice `index` have let through their folds out of their chests.
    fn breathe(&mut self, index: usize) {
        let Some(voice) = self.voices.get_mut(index) else {
            return;
        };
        let chests = self
            .desks
            .on(index)
            .and_then(|desk| self.chests.get_mut(desk));
        let Some(chests) = chests else {
            voice.snatching = 0;
            self.refresh_inhale();
            return;
        };
        let seconds = BREATH_TICK as f32 / self.sound.sample_rate;
        let active_singers = self.sound.singers;
        let mut snatching = 0;
        let each = voice.singers.iter_mut().zip(chests).take(active_singers);
        for ((singer, chest), least) in each.zip(BREATHES_AT) {
            let flow = std::mem::take(&mut singer.blown) / f64::from(BREATH_TICK);
            let Some(lungs) = self.sound.lungs else {
                *chest = Chest::default();
                singer.supported = 1.0;
                continue;
            };
            let spent = 1_000.0 * flow as f32 * seconds / lungs.max(0.1);
            chest.blow(spent, seconds, least, BREATHES_TO);
            singer.supported = chest.pressure();
            if chest.is_snatching() {
                snatching += 1;
            }
        }
        voice.snatching = snatching;
        self.refresh_inhale();
    }

    /// The newest notes' first singers: pressure along the tract and the shape of it.
    fn publish_motion(&mut self) {
        let mut frame = MotionFrame {
            geometry: MotionGeometry::Tract,
            active: self.allocator.active_count(),
            expression: self.expression,
            pressure: self.params.at(P_BREATH),
            ..MotionFrame::default()
        };
        let voices = &self.voices;
        let selected = recent_voices(&self.allocator, |index| voices[index].envelope.is_active());
        for (observed, index) in frame.voices.iter_mut().zip(selected) {
            let Some(index) = index else {
                break;
            };
            let voice = &self.voices[index];
            observed.pitch = voice.pitch + self.bend;
            observed.level = voice.envelope.level() * voice.velocity;
            observed.held = self
                .allocator
                .slot(index)
                .is_some_and(|slot| slot.state == VoiceState::Held);
            observed.contact = 0.0;
            observed.excitation = observed.level;
            voice.singers[0]
                .tract
                .motion(&mut observed.points, &mut observed.modes);
            for point in &mut observed.points {
                *point *= TRACT_DISPLAY;
            }
        }
        self.observer.publish(&frame);
    }
}

/// Tract pressure swings about a kilopascal, the lungs' own pressure; this publishes it at
/// the scale a string's displacement is.
const TRACT_DISPLAY: f32 = 4.0e-5;

fn descriptors() -> Vec<ParamDescriptor> {
    vec![
        ParamDescriptor::new(P_VOWEL, "vowel", "Vowel (Oo / Ah / Ee)", 0.0, 2.0, 1.0),
        ParamDescriptor::percent(P_SIZE, "voice_size", "Voice Size", 0.46),
        ParamDescriptor::percent(P_ENSEMBLE, "ensemble", "Ensemble Variation", 0.65),
        ParamDescriptor::percent(P_BREATH, "breath", "Breath", 0.069603),
        ParamDescriptor::percent(P_TONE, "tone", "Tone", 0.787636),
        ParamDescriptor::new(P_VIBRATO, "vibrato", "Vibrato", 0.0, 0.5, 0.09)
            .with_unit(ParamUnit::Semitones),
        ParamDescriptor::percent(P_WIDTH, "width", "Stereo Width", 0.8),
        ParamDescriptor::new(P_ATTACK, "attack", "Attack", 0.001, 3.0, 0.243677)
            .with_unit(ParamUnit::Seconds)
            .with_curve(ParamValueCurve::Power(3.0)),
        ParamDescriptor::new(P_RELEASE, "release", "Release", 0.005, 6.0, 0.7)
            .with_unit(ParamUnit::Seconds)
            .with_curve(ParamValueCurve::Power(3.0)),
        ParamDescriptor::decibels(P_LEVEL, "level", "Level", -60.0, 6.0, -8.5),
        lungs::breathing(P_BREATHING, true),
        lungs::capacity(P_LUNGS),
        ParamDescriptor::new(P_SINGERS, "singers", "Singers", 1.0, 4.0, 4.0)
            .with_steps(SINGERS as u32),
        ParamDescriptor::toggle(P_LEGATO, "legato", "Legato", false),
    ]
}

impl Parameterized for Choir {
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

impl SegmentRenderer for Choir {
    fn handle_event(&mut self, event: &NoteEvent) {
        match *event {
            NoteEvent::NoteOn {
                key,
                pitch,
                velocity,
                ..
            } => self.note_on(key, pitch, velocity),
            NoteEvent::NoteOff { key, .. } => {
                if self.sound.legato {
                    self.legato_stack.retain(|(k, _, _)| *k != key);
                    if let Some(&(prev_key, prev_pitch, prev_vel)) = self.legato_stack.last()
                        && let Some(slot) = self.legato_slot
                        && self
                            .voices
                            .get(slot)
                            .is_some_and(|v| v.envelope.is_active())
                    {
                        self.allocator.retarget(slot, prev_key, prev_vel);
                        self.voices[slot].target_pitch = prev_pitch;
                        self.voices[slot].velocity = prev_vel;
                        self.voices[slot].lung = lung_pressure(prev_pitch) * self.sound.lung;
                        self.shape(slot);
                        self.desks.slur(slot, prev_pitch);
                        return;
                    }
                    self.legato_slot = None;
                }
                for index in self.allocator.note_off(key) {
                    if let Some(voice) = self.voices.get_mut(index) {
                        voice.envelope.release();
                    }
                    self.leave(index);
                }
            }
            NoteEvent::AllNotesOff { .. } | NoteEvent::AllSoundOff { .. } => {
                self.legato_stack.clear();
                self.legato_slot = None;
                for index in self.allocator.release_all() {
                    if let Some(voice) = self.voices.get_mut(index) {
                        if matches!(event, NoteEvent::AllSoundOff { .. }) {
                            voice.envelope.kill();
                        } else {
                            voice.envelope.release();
                        }
                    }
                    self.leave(index);
                }
            }
            NoteEvent::PitchBend { semitones, .. } => {
                let next = finite_or(semitones, 0.0).clamp(-24.0, 24.0);
                if (next - self.bend).abs() > 1.0e-5 {
                    self.bend = next;
                    for index in 0..self.voices.len() {
                        if self.voices[index].envelope.is_active() {
                            self.shape(index);
                        }
                    }
                }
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
        let Some((first, rest)) = out.channels_mut().split_first_mut() else {
            return;
        };
        let mut right = rest.first_mut();
        let active_singers = self.sound.singers.clamp(1, SINGERS);
        let solo = active_singers == 1;
        let glide_step = 1.0 - (-1.0 / (0.018 * self.sound.sample_rate).max(1.0)).exp();
        let mut active_slots = [0_usize; VOICE_COUNT];
        let mut shades = [0.0_f32; VOICE_COUNT];
        let mut active_len = 0;
        for slot in 0..self.voices.len().min(VOICE_COUNT) {
            if self.voices[slot].envelope.is_active() {
                let effort = (self.voices[slot].velocity * self.expression).clamp(0.05, 1.0);
                active_slots[active_len] = slot;
                shades[active_len] = (effort - 0.8) / 0.8;
                active_len += 1;
            }
        }
        for frame in start..end {
            for idx in 0..active_len {
                let slot = active_slots[idx];
                let shade = shades[idx];
                let voice = &mut self.voices[slot];
                if (voice.target_pitch - voice.pitch).abs() > 1.0e-4 {
                    voice.pitch += (voice.target_pitch - voice.pitch) * glide_step;
                } else {
                    voice.pitch = voice.target_pitch;
                }
                let frequency = pitch_to_hz(voice.pitch + self.bend);
                // The envelope is the singer's breath: the folds start when the pressure is
                // enough to set them going and stop when it is not. A fast gate still has the
                // last word, so a killed note is silent when the de-click says it is.
                let envelope = voice.envelope.process();
                let lung = voice.lung * f64::from((envelope * 3.0).min(1.0));
                let gain = envelope * voice.velocity / active_singers as f32;
                for (index, singer) in voice.singers.iter_mut().enumerate().take(active_singers) {
                    let sample =
                        singer.next(index, solo, frequency, lung, shade, &self.sound) * gain;
                    if let Some(right) = right.as_deref_mut() {
                        let pan = if solo {
                            0.0
                        } else {
                            let seat = match active_singers {
                                2 => [-0.55, 0.55, 0.0, 0.0][index],
                                3 => [-0.75, 0.0, 0.75, 0.0][index],
                                _ => PAN[index],
                            };
                            seat * singer.width
                        };
                        first[frame] += sample * (1.0 - pan);
                        right[frame] += sample * (1.0 + pan);
                    } else {
                        first[frame] += sample;
                    }
                }
                voice.look -= 1;
                if voice.look == 0 {
                    voice.look = BREATH_TICK;
                    self.breathe(slot);
                }
            }
            if self.inhale.is_sounding() {
                let hiss = self.inhale.next_sample();
                first[frame] += hiss;
                if let Some(right) = right.as_deref_mut() {
                    right[frame] += hiss;
                }
            }
        }
        for &slot in &active_slots[..active_len] {
            let voice = &self.voices[slot];
            self.allocator
                .set_level(slot, voice.envelope.level() * voice.velocity);
            if voice.envelope.is_finished() {
                self.voices[slot].snatching = 0;
                self.allocator.retire(slot);
            }
        }
        self.refresh_inhale();
        self.desks.rest((end - start) as u64);
        for frame in start..end {
            self.output_gain += (self.target_gain - self.output_gain) * self.sound.smoothing;
            first[frame] *= self.output_gain;
            if let Some(right) = right.as_deref_mut() {
                right[frame] *= self.output_gain;
            }
        }
        // Additional buses receive the mono downmix; one- and two-channel buffers are native.
        if let Some((right, extra)) = rest.split_first_mut() {
            for channel in extra {
                for frame in start..end {
                    channel[frame] = (first[frame] + right[frame]) * 0.5;
                }
            }
        }
    }
}

impl Instrument for Choir {
    fn descriptor(&self) -> PluginDescriptor {
        PluginDescriptor::instrument(
            Self::ID,
            "Physical Choir",
            "Wordless ensemble vowels from self-oscillating vocal folds and vocal-tract waveguides",
            PluginCategory::Synth,
        )
    }

    fn prepare(&mut self, ctx: &PrepareContext) {
        self.sound.sample_rate = crate::sample_rate_f32(ctx.sample_rate);
        self.voices = (0..VOICE_COUNT)
            .map(|_| ChoirVoice::new(self.sound.sample_rate))
            .collect();
        self.allocator.prepare(VOICE_COUNT);
        self.desks.prepare(VOICE_COUNT);
        self.chests = vec![[Chest::default(); SINGERS]; VOICE_COUNT];
        self.inhale.prepare(self.sound.sample_rate);
        self.reset();
    }

    fn reset(&mut self) {
        self.bend = 0.0;
        self.modulation = 0.0;
        self.channel_volume = 1.0;
        self.expression = 1.0;
        self.refresh();
        self.output_gain = self.target_gain;
        for voice in &mut self.voices {
            voice.envelope.silence();
            voice.snatching = 0;
            for (index, singer) in voice.singers.iter_mut().enumerate() {
                singer.reset(
                    index,
                    self.sound.ensemble,
                    self.sound.width,
                    220.0,
                    self.sound.sample_rate,
                );
            }
        }
        self.allocator.clear();
        self.desks.reset();
        self.chests.fill([Chest::default(); SINGERS]);
        self.inhale.reset();
        self.legato_stack.clear();
        self.legato_slot = None;
        self.observer.reset(MotionGeometry::Tract);
    }

    fn process(&mut self, events: &[NoteEvent], out: &mut AudioBuffer, ctx: &ProcessContext) {
        let frames = ctx.block_frames.min(out.frame_count());
        render_segments(self, events, out, frames);
        if self.observer.due(frames, self.sound.sample_rate) {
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
