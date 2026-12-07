//! The `auris.synth.sfx` instrument: game sound effects from one oscillator and a pitch program.
//!
//! The palette is the chiptune voice's — pulse, saw, triangle and register noise — so what it
//! makes is the retro, 8-bit sound of sfxr and its descendants. It suits chiptune and pixel-art
//! games; realistic or cinematic effects want recordings (`audio_assets`) or other instruments.
//!
//! A sound effect is not a note. A coin is two notes a fourth apart and nothing else, a laser is
//! a pitch falling a couple of octaves in a fifth of a second, an explosion is noise clocked
//! slowly and swept down. What they share is that the *shape over time* is the sound — where
//! the pitch goes after the key is struck, how the pulse narrows, how fast the filter closes —
//! so this voice is one oscillator under a small program of such movements:
//!
//! * **Pitch** slides at a constant rate with an acceleration on top, jumps once by an interval
//!   after a set time, and wobbles with a vibrato. **Retrigger** restarts that program at a rate,
//!   which turns a rising slide into a stepped power-up.
//! * **Pulse width** sweeps, **cutoff** and **high-pass** sweep in octaves per second, and a
//!   **flange** comb moves its delay.
//! * The **envelope** is attack, hold, decay, with a **punch** that starts the hold louder. In
//!   one-shot mode — the default — the whole envelope plays however long the key is held,
//!   because an effect is triggered rather than performed; turned off, the hold lasts as long as
//!   the key does, for alarms and engines.
//! * A **crusher** holds samples at a lower rate and quantises them to fewer bits.
//!
//! Every random choice belongs to the patch rather than to the moment: the noise register starts
//! from the **Seed** parameter on every note, so a saved project plays the same effect each time.
//! [`generate`] and [`mutate`] write whole patches from a category and a seed — the familiar
//! "press a button, get a coin sound" workflow — and the result is ordinary parameter values the
//! document stores, never a seed the instrument re-rolls.

use std::borrow::Cow;

use auris_core::param::db_to_gain;
use auris_core::plugin::pitch_to_hz;
use auris_core::{
    AudioBuffer, Instrument, NoteEvent, ParamDescriptor, ParamId, ParamUnit, ParamValueCurve,
    Parameterized, PluginCategory, PluginDescriptor, PrepareContext, ProcessContext,
};
use auris_dsp::{Biquad, BiquadCoefficients};

use crate::oscillator::{Oscillator, Waveform};
use crate::params::{ParamBank, finite_or};
use crate::render::{SegmentRenderer, render_segments, spread_to_all_channels};
use crate::voice::VoiceAllocator;

/// Voices in the pool: enough for a burst of overlapping hits.
const VOICE_COUNT: usize = 8;

/// The longest flange delay, in seconds.
const MAX_FLANGE_SECONDS: f32 = 0.02;

/// Frames between filter coefficient updates while a cutoff sweeps.
///
/// A third of a millisecond at 48 kHz: far finer than any sweep in octaves per second can be
/// heard to step, and it keeps the trigonometry of a biquad design out of the per-sample loop.
const FILTER_UPDATE_FRAMES: u32 = 16;

/// The shortest attack and decay ramp, in seconds, so a zero time starts and stops without a
/// step edge.
const MIN_RAMP_SECONDS: f32 = 0.000_5;

/// How long a force-silenced voice takes to fade, in seconds.
const KILL_SECONDS: f32 = 0.005;

/// Widest pitch bend followed, in semitones.
const MAX_BEND_SEMITONES: f32 = 24.0;

const P_WAVEFORM: u32 = 0;
const P_TRANSPOSE: u32 = 1;
const P_DUTY: u32 = 2;
const P_DUTY_SWEEP: u32 = 3;
const P_SLIDE: u32 = 4;
const P_SLIDE_ACCEL: u32 = 5;
const P_JUMP: u32 = 6;
const P_JUMP_TIME: u32 = 7;
const P_RETRIGGER: u32 = 8;
const P_VIBRATO: u32 = 9;
const P_VIBRATO_RATE: u32 = 10;
const P_ATTACK: u32 = 11;
const P_HOLD: u32 = 12;
const P_PUNCH: u32 = 13;
const P_DECAY: u32 = 14;
const P_ONE_SHOT: u32 = 15;
const P_CUTOFF: u32 = 16;
const P_CUTOFF_SWEEP: u32 = 17;
const P_RESONANCE: u32 = 18;
const P_HIGH_PASS: u32 = 19;
const P_HIGH_PASS_SWEEP: u32 = 20;
const P_FLANGE: u32 = 21;
const P_FLANGE_SWEEP: u32 = 22;
const P_BITS: u32 = 23;
const P_CRUSH_RATE: u32 = 24;
const P_SEED: u32 = 25;
const P_LEVEL: u32 = 26;

/// The cutoff at which the low-pass counts as open.
const OPEN_CUTOFF: f32 = 20_000.0;
/// The high-pass corner at which it counts as off.
const CLOSED_HIGH_PASS: f32 = 20.0;
/// The crusher rate at which it counts as off.
const OPEN_CRUSH_RATE: f32 = 48_000.0;

/// Where a voice is in its envelope.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Stage {
    Idle,
    Attack,
    Hold,
    Decay,
    /// The fade after a forced stop.
    Kill,
}

/// One sounding effect.
#[derive(Clone, Debug)]
struct SfxVoice {
    oscillator: Oscillator,
    low_pass: Biquad,
    high_pass: Biquad,
    /// Recent dry samples for the flange comb, as a ring.
    flange: Vec<f32>,
    flange_write: usize,
    stage: Stage,
    /// Seconds spent in the current stage.
    stage_time: f32,
    /// Level at the moment the current stage began, so a decay starts where the hold left off.
    stage_start: f32,
    level: f32,
    /// Seconds since the note started; the sweeps read this.
    age: f32,
    /// Seconds since the pitch program last restarted; the slide and jump read this.
    program_time: f32,
    pitch: f32,
    velocity: f32,
    held: bool,
    filter_countdown: u32,
    /// The crusher's held sample and how far towards the next one it has got.
    crush_hold: f32,
    crush_phase: f32,
}

impl SfxVoice {
    fn new(sample_rate: f32) -> Self {
        let mut oscillator = Oscillator::new();
        oscillator.set_sample_rate(sample_rate);
        let length = (MAX_FLANGE_SECONDS * sample_rate).ceil() as usize + 2;
        Self {
            oscillator,
            low_pass: Biquad::new(BiquadCoefficients::identity()),
            high_pass: Biquad::new(BiquadCoefficients::identity()),
            flange: vec![0.0; length.max(2)],
            flange_write: 0,
            stage: Stage::Idle,
            stage_time: 0.0,
            stage_start: 0.0,
            level: 0.0,
            age: 0.0,
            program_time: 0.0,
            pitch: 60.0,
            velocity: 0.0,
            held: false,
            filter_countdown: 0,
            crush_hold: 0.0,
            crush_phase: 1.0,
        }
    }

    fn enter(&mut self, stage: Stage) {
        self.stage = stage;
        self.stage_time = 0.0;
        self.stage_start = self.level;
    }
}

/// The patch as numbers the render loop reads, refreshed on every parameter write.
#[derive(Clone, Copy, Debug)]
struct Patch {
    waveform: Waveform,
    transpose: f32,
    duty: f32,
    duty_sweep: f32,
    slide: f32,
    slide_accel: f32,
    jump: f32,
    jump_time: f32,
    retrigger_period: f32,
    vibrato: f32,
    vibrato_rate: f32,
    attack: f32,
    hold: f32,
    punch: f32,
    decay: f32,
    one_shot: bool,
    cutoff: f32,
    cutoff_sweep: f32,
    q: f32,
    low_pass_on: bool,
    high_pass: f32,
    high_pass_sweep: f32,
    high_pass_on: bool,
    flange: f32,
    flange_sweep: f32,
    flange_on: bool,
    crush_levels: f32,
    crush_rate: f32,
    seed: u16,
    gain: f32,
}

/// A one-oscillator sound-effect voice with a pitch program, sweeps and a crusher.
#[derive(Clone, Debug)]
pub struct Sfx {
    params: ParamBank,
    voices: Vec<SfxVoice>,
    allocator: VoiceAllocator,
    sample_rate: f32,
    patch: Patch,
    bend: f32,
    channel_volume: f32,
}

impl Default for Sfx {
    fn default() -> Self {
        Sfx::new()
    }
}

impl Sfx {
    /// Stable plugin id stored in project files.
    pub const ID: &'static str = "auris.synth.sfx";

    /// Builds the instrument with its default patch: a short square blip.
    pub fn new() -> Self {
        let params = ParamBank::new(descriptors());
        let patch = patch_from(&params);
        Self {
            params,
            voices: Vec::new(),
            allocator: VoiceAllocator::new(),
            sample_rate: 48_000.0,
            patch,
            bend: 0.0,
            channel_volume: 1.0,
        }
    }

    fn refresh(&mut self) {
        self.patch = patch_from(&self.params);
    }

    fn note_on(&mut self, key: u8, pitch: f32, velocity: f32) {
        let velocity = finite_or(velocity, 1.0).clamp(0.0, 1.0);
        let pitch = crate::params::sounding_pitch(key, pitch);
        let Some(assignment) = self.allocator.note_on(key, velocity) else {
            return;
        };
        let seed = self.patch.seed;
        let sample_rate = self.sample_rate;
        let Some(voice) = self.voices.get_mut(assignment.index) else {
            return;
        };
        // Every note is the same effect: the noise register restarts from the patch's seed, the
        // filters and the comb forget the last one.
        voice.oscillator = Oscillator::with_seed(seed);
        voice.oscillator.set_sample_rate(sample_rate);
        voice.low_pass.reset();
        voice.high_pass.reset();
        voice.flange.fill(0.0);
        voice.flange_write = 0;
        voice.pitch = pitch;
        voice.velocity = velocity;
        voice.held = true;
        voice.age = 0.0;
        voice.program_time = 0.0;
        voice.filter_countdown = 0;
        voice.crush_hold = 0.0;
        voice.crush_phase = 1.0;
        voice.level = 0.0;
        voice.enter(Stage::Attack);
    }

    fn note_off(&mut self, key: u8) {
        let one_shot = self.patch.one_shot;
        for index in self.allocator.note_off(key) {
            if let Some(voice) = self.voices.get_mut(index) {
                voice.held = false;
                // A one-shot plays out its envelope; a gated one lets go now.
                if !one_shot && matches!(voice.stage, Stage::Attack | Stage::Hold) {
                    voice.enter(Stage::Decay);
                }
            }
        }
    }

    fn kill_all(&mut self) {
        for index in self.allocator.release_all() {
            if let Some(voice) = self.voices.get_mut(index)
                && voice.stage != Stage::Idle
            {
                voice.enter(Stage::Kill);
            }
        }
    }
}

/// The level the envelope asks for at `voice`'s point in it, advancing the stage when one ends.
fn envelope_step(voice: &mut SfxVoice, patch: &Patch, dt: f32) -> f32 {
    let level = envelope_level(voice, patch, dt);
    voice.level = level;
    level
}

fn envelope_level(voice: &mut SfxVoice, patch: &Patch, dt: f32) -> f32 {
    voice.stage_time += dt;
    let t = voice.stage_time;
    match voice.stage {
        Stage::Idle => 0.0,
        Stage::Attack => {
            let length = patch.attack.max(MIN_RAMP_SECONDS);
            // Up to the punch, so the hold starts where the attack arrived.
            if t >= length {
                voice.level = 1.0 + patch.punch;
                voice.enter(Stage::Hold);
                voice.level
            } else {
                (1.0 + patch.punch) * t / length
            }
        }
        Stage::Hold => {
            // The punch fades out over the hold; a gated hold then stays at full level.
            let punch = if patch.hold > 0.0 {
                patch.punch * (1.0 - (t / patch.hold).min(1.0))
            } else {
                0.0
            };
            let gated = !patch.one_shot && voice.held;
            if t >= patch.hold && !gated {
                let level = 1.0 + punch;
                voice.level = level;
                voice.enter(Stage::Decay);
                level
            } else {
                1.0 + punch
            }
        }
        Stage::Decay => {
            let length = patch.decay.max(MIN_RAMP_SECONDS);
            if t >= length {
                voice.enter(Stage::Idle);
                0.0
            } else {
                voice.stage_start * (1.0 - t / length)
            }
        }
        Stage::Kill => {
            if t >= KILL_SECONDS {
                voice.enter(Stage::Idle);
                0.0
            } else {
                voice.stage_start * (1.0 - t / KILL_SECONDS)
            }
        }
    }
}

/// The pitch offset, in semitones, that the program asks for `t` seconds after it (re)started.
///
/// Free so it can be asserted on its own: the slide is a constant rate plus an acceleration, and
/// the jump lands once its time has come.
fn program_offset(patch: &Patch, t: f32) -> f32 {
    let jump = if patch.jump_time > 0.0 && t >= patch.jump_time {
        patch.jump
    } else {
        0.0
    };
    patch.slide * t + 0.5 * patch.slide_accel * t * t + jump
}

fn patch_from(params: &ParamBank) -> Patch {
    let cutoff = params.at(P_CUTOFF);
    let cutoff_sweep = params.at(P_CUTOFF_SWEEP);
    let high_pass = params.at(P_HIGH_PASS);
    let high_pass_sweep = params.at(P_HIGH_PASS_SWEEP);
    let flange = params.at(P_FLANGE);
    let flange_sweep = params.at(P_FLANGE_SWEEP);
    let bits = params.at(P_BITS).round().clamp(1.0, 16.0);
    let retrigger = params.at(P_RETRIGGER);
    Patch {
        waveform: Waveform::from_param(params.at(P_WAVEFORM)),
        transpose: params.at(P_TRANSPOSE),
        duty: params.at(P_DUTY),
        duty_sweep: params.at(P_DUTY_SWEEP),
        slide: params.at(P_SLIDE),
        slide_accel: params.at(P_SLIDE_ACCEL),
        jump: params.at(P_JUMP),
        jump_time: params.at(P_JUMP_TIME),
        retrigger_period: if retrigger > 0.0 {
            1.0 / retrigger
        } else {
            0.0
        },
        vibrato: params.at(P_VIBRATO),
        vibrato_rate: params.at(P_VIBRATO_RATE),
        attack: params.at(P_ATTACK),
        hold: params.at(P_HOLD),
        punch: params.at(P_PUNCH),
        decay: params.at(P_DECAY),
        one_shot: params.at(P_ONE_SHOT) >= 0.5,
        cutoff,
        cutoff_sweep,
        // Resonance 0..1 as Q from a flat Butterworth to a strong peak.
        q: std::f32::consts::FRAC_1_SQRT_2 + params.at(P_RESONANCE) * 7.0,
        low_pass_on: cutoff < OPEN_CUTOFF || cutoff_sweep < 0.0,
        high_pass,
        high_pass_sweep,
        high_pass_on: high_pass > CLOSED_HIGH_PASS || high_pass_sweep > 0.0,
        flange,
        flange_sweep,
        flange_on: flange > 0.0 || flange_sweep > 0.0,
        crush_levels: if bits >= 16.0 {
            0.0
        } else {
            (bits - 1.0).exp2()
        },
        crush_rate: params.at(P_CRUSH_RATE),
        seed: params.at(P_SEED).round().clamp(0.0, 65_535.0) as u16,
        gain: db_to_gain(params.at(P_LEVEL)),
    }
}

/// The waveform labels, the same five the chiptune voice offers.
const WAVEFORM_CHOICES: &[Cow<'static, str>] = Waveform::CHOICES;

fn descriptors() -> Vec<ParamDescriptor> {
    vec![
        ParamDescriptor::new(P_WAVEFORM, "waveform", "Waveform", 0.0, 4.0, 1.0)
            .with_choices(WAVEFORM_CHOICES),
        ParamDescriptor::new(P_TRANSPOSE, "transpose", "Transpose", -48.0, 48.0, 0.0)
            .with_unit(ParamUnit::Semitones)
            .with_steps(97),
        ParamDescriptor::new(P_DUTY, "pulse_width", "Pulse Width", 0.05, 0.95, 0.5)
            .with_unit(ParamUnit::Percent),
        ParamDescriptor::new(P_DUTY_SWEEP, "pulse_sweep", "Pulse Sweep", -2.0, 2.0, 0.0),
        ParamDescriptor::new(P_SLIDE, "slide", "Pitch Slide", -192.0, 192.0, 0.0)
            .with_unit(ParamUnit::Semitones),
        ParamDescriptor::new(
            P_SLIDE_ACCEL,
            "slide_accel",
            "Slide Acceleration",
            -768.0,
            768.0,
            0.0,
        )
        .with_unit(ParamUnit::Semitones),
        ParamDescriptor::new(P_JUMP, "jump", "Pitch Jump", -24.0, 24.0, 0.0)
            .with_unit(ParamUnit::Semitones)
            .with_steps(49),
        ParamDescriptor::new(P_JUMP_TIME, "jump_time", "Jump Time", 0.0, 1.0, 0.0)
            .with_unit(ParamUnit::Seconds)
            .with_curve(ParamValueCurve::Power(2.0)),
        ParamDescriptor::new(P_RETRIGGER, "retrigger", "Retrigger Rate", 0.0, 30.0, 0.0)
            .with_unit(ParamUnit::Hertz),
        ParamDescriptor::new(P_VIBRATO, "vibrato", "Vibrato", 0.0, 12.0, 0.0)
            .with_unit(ParamUnit::Semitones)
            .with_curve(ParamValueCurve::Power(2.0)),
        ParamDescriptor::new(
            P_VIBRATO_RATE,
            "vibrato_rate",
            "Vibrato Rate",
            0.1,
            40.0,
            6.0,
        )
        .with_unit(ParamUnit::Hertz),
        ParamDescriptor::new(P_ATTACK, "attack", "Attack", 0.0, 2.0, 0.0)
            .with_unit(ParamUnit::Seconds)
            .with_curve(ParamValueCurve::Power(3.0)),
        ParamDescriptor::new(P_HOLD, "hold", "Hold", 0.0, 4.0, 0.08)
            .with_unit(ParamUnit::Seconds)
            .with_curve(ParamValueCurve::Power(3.0)),
        ParamDescriptor::percent(P_PUNCH, "punch", "Punch", 0.0),
        ParamDescriptor::new(P_DECAY, "decay", "Decay", 0.0, 4.0, 0.25)
            .with_unit(ParamUnit::Seconds)
            .with_curve(ParamValueCurve::Power(3.0)),
        ParamDescriptor::toggle(P_ONE_SHOT, "one_shot", "One Shot", true),
        ParamDescriptor::hertz(P_CUTOFF, "cutoff", "Cutoff", 50.0, OPEN_CUTOFF, OPEN_CUTOFF),
        ParamDescriptor::new(
            P_CUTOFF_SWEEP,
            "cutoff_sweep",
            "Cutoff Sweep",
            -8.0,
            8.0,
            0.0,
        ),
        ParamDescriptor::percent(P_RESONANCE, "resonance", "Resonance", 0.0),
        ParamDescriptor::hertz(
            P_HIGH_PASS,
            "high_pass",
            "High-pass",
            CLOSED_HIGH_PASS,
            10_000.0,
            CLOSED_HIGH_PASS,
        ),
        ParamDescriptor::new(
            P_HIGH_PASS_SWEEP,
            "high_pass_sweep",
            "High-pass Sweep",
            -8.0,
            8.0,
            0.0,
        ),
        ParamDescriptor::new(P_FLANGE, "flange", "Flange", 0.0, 20.0, 0.0)
            .with_unit(ParamUnit::Milliseconds),
        ParamDescriptor::new(
            P_FLANGE_SWEEP,
            "flange_sweep",
            "Flange Sweep",
            -40.0,
            40.0,
            0.0,
        )
        .with_unit(ParamUnit::Milliseconds),
        ParamDescriptor::new(P_BITS, "bits", "Bit Depth", 1.0, 16.0, 16.0).with_steps(16),
        ParamDescriptor::hertz(
            P_CRUSH_RATE,
            "crush_rate",
            "Crush Rate",
            500.0,
            OPEN_CRUSH_RATE,
            OPEN_CRUSH_RATE,
        ),
        ParamDescriptor::new(P_SEED, "seed", "Seed", 0.0, 65_535.0, 1.0).with_steps(65_536),
        ParamDescriptor::decibels(P_LEVEL, "level", "Level", -60.0, 6.0, DEFAULT_LEVEL_DB),
    ]
}

/// The default patch's level, set so its reference phrase reads at the shared loudness.
const DEFAULT_LEVEL_DB: f32 = -18.9;

impl Parameterized for Sfx {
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

impl SegmentRenderer for Sfx {
    fn handle_event(&mut self, event: &NoteEvent) {
        match *event {
            NoteEvent::NoteOn {
                key,
                pitch,
                velocity,
                ..
            } => self.note_on(key, pitch, velocity),
            NoteEvent::NoteOff { key, .. } => self.note_off(key),
            NoteEvent::AllNotesOff { .. } => {
                for index in self.allocator.release_all() {
                    if let Some(voice) = self.voices.get_mut(index) {
                        voice.held = false;
                        if matches!(voice.stage, Stage::Attack | Stage::Hold) {
                            voice.enter(Stage::Decay);
                        }
                    }
                }
            }
            NoteEvent::AllSoundOff { .. } => self.kill_all(),
            NoteEvent::PitchBend { semitones, .. } => {
                self.bend =
                    finite_or(semitones, 0.0).clamp(-MAX_BEND_SEMITONES, MAX_BEND_SEMITONES);
            }
            NoteEvent::Controller { number, value, .. } => {
                if number == 7 {
                    self.channel_volume = finite_or(value, 1.0).clamp(0.0, 1.0).powi(2);
                }
            }
        }
    }

    fn render_segment(&mut self, out: &mut AudioBuffer, start: usize, end: usize) {
        let Some((mono, _)) = out.channels_mut().split_first_mut() else {
            return;
        };
        let Some(dst) = mono.get_mut(start..end) else {
            return;
        };
        dst.fill(0.0);

        let patch = self.patch;
        let sample_rate = self.sample_rate;
        let dt = 1.0 / sample_rate;
        let nyquist_guard = sample_rate * 0.45;
        let bend = self.bend;
        let crush_step = (patch.crush_rate / sample_rate).min(1.0);
        let crushing_rate = patch.crush_rate < OPEN_CRUSH_RATE.min(sample_rate);

        for (index, voice) in self.voices.iter_mut().enumerate() {
            if voice.stage == Stage::Idle {
                continue;
            }
            let base = voice.pitch + patch.transpose + bend;
            let gain = patch.gain * voice.velocity;
            for sample in dst.iter_mut() {
                if patch.retrigger_period > 0.0 && voice.program_time >= patch.retrigger_period {
                    voice.program_time -= patch.retrigger_period;
                }
                let vibrato = if patch.vibrato > 0.0 {
                    patch.vibrato * (std::f32::consts::TAU * patch.vibrato_rate * voice.age).sin()
                } else {
                    0.0
                };
                let pitch = (base + program_offset(&patch, voice.program_time) + vibrato)
                    .clamp(-36.0, 140.0);
                voice.oscillator.set_frequency(pitch_to_hz(pitch));
                voice.oscillator.set_pulse_width(
                    (patch.duty + patch.duty_sweep * voice.program_time).clamp(0.05, 0.95),
                );
                let mut x = voice.oscillator.next(patch.waveform);

                if voice.filter_countdown == 0 {
                    voice.filter_countdown = FILTER_UPDATE_FRAMES;
                    if patch.low_pass_on {
                        let cutoff = (patch.cutoff * (patch.cutoff_sweep * voice.age).exp2())
                            .clamp(20.0, nyquist_guard);
                        voice.low_pass.set_coefficients(BiquadCoefficients::lowpass(
                            f64::from(sample_rate),
                            cutoff,
                            patch.q,
                        ));
                    }
                    if patch.high_pass_on {
                        let corner = (patch.high_pass * (patch.high_pass_sweep * voice.age).exp2())
                            .clamp(10.0, nyquist_guard);
                        voice
                            .high_pass
                            .set_coefficients(BiquadCoefficients::highpass(
                                f64::from(sample_rate),
                                corner,
                                std::f32::consts::FRAC_1_SQRT_2,
                            ));
                    }
                }
                voice.filter_countdown -= 1;
                if patch.low_pass_on {
                    x = voice.low_pass.process_sample(x);
                }
                if patch.high_pass_on {
                    x = voice.high_pass.process_sample(x);
                }

                if patch.flange_on {
                    let length = voice.flange.len();
                    let delay_ms = (patch.flange + patch.flange_sweep * voice.age)
                        .clamp(0.0, MAX_FLANGE_SECONDS * 1_000.0);
                    let delay = (delay_ms * 0.001 * sample_rate).min((length - 2) as f32);
                    if let Some(slot) = voice.flange.get_mut(voice.flange_write) {
                        *slot = x;
                    }
                    let whole = delay.floor();
                    let frac = delay - whole;
                    let read = |offset: usize| {
                        let position = (voice.flange_write + length - offset) % length;
                        voice.flange.get(position).copied().unwrap_or(0.0)
                    };
                    let whole = whole as usize;
                    let delayed = read(whole) * (1.0 - frac) + read(whole + 1) * frac;
                    voice.flange_write = (voice.flange_write + 1) % length;
                    x = 0.5 * (x + delayed);
                }

                if crushing_rate {
                    voice.crush_phase += crush_step;
                    if voice.crush_phase >= 1.0 {
                        voice.crush_phase -= 1.0;
                        voice.crush_hold = x;
                    }
                    x = voice.crush_hold;
                }

                let envelope = envelope_step(voice, &patch, dt);
                *sample += x * envelope * gain;
                voice.age += dt;
                voice.program_time += dt;
                if voice.stage == Stage::Idle {
                    break;
                }
            }

            let level = match voice.stage {
                Stage::Idle => 0.0,
                _ => voice.velocity,
            };
            self.allocator.set_level(index, level);
            if voice.stage == Stage::Idle {
                self.allocator.retire(index);
            }
        }

        // The bit depth quantises the summed voices, the way a single output stage would.
        if patch.crush_levels > 0.0 {
            let levels = patch.crush_levels;
            for sample in dst.iter_mut() {
                *sample = (*sample * levels).round() / levels;
            }
        }
        let volume = self.channel_volume;
        if volume != 1.0 {
            for sample in dst.iter_mut() {
                *sample *= volume;
            }
        }
    }
}

impl Instrument for Sfx {
    fn descriptor(&self) -> PluginDescriptor {
        PluginDescriptor::instrument(
            Self::ID,
            "Sound Effects",
            "Retro 8-bit game sound effects (sfxr style): one chiptune oscillator under a pitch program, sweeps and a crusher",
            PluginCategory::Synth,
        )
    }

    fn prepare(&mut self, ctx: &PrepareContext) {
        self.sample_rate = crate::sample_rate_f32(ctx.sample_rate);
        self.voices.clear();
        self.voices.reserve(VOICE_COUNT);
        for _ in 0..VOICE_COUNT {
            self.voices.push(SfxVoice::new(self.sample_rate));
        }
        self.allocator.prepare(VOICE_COUNT);
        self.bend = 0.0;
        self.channel_volume = 1.0;
        self.refresh();
    }

    fn reset(&mut self) {
        for voice in &mut self.voices {
            voice.stage = Stage::Idle;
            voice.level = 0.0;
            voice.low_pass.reset();
            voice.high_pass.reset();
            voice.flange.fill(0.0);
        }
        self.allocator.clear();
        self.bend = 0.0;
        self.channel_volume = 1.0;
    }

    fn process(&mut self, events: &[NoteEvent], out: &mut AudioBuffer, ctx: &ProcessContext) {
        let frames = ctx.block_frames.min(out.frame_count());
        render_segments(self, events, out, frames);
        spread_to_all_channels(out, frames);
    }

    fn active_voices(&self) -> usize {
        self.allocator.active_count()
    }
}

/// The kinds of effect [`generate`] knows how to write.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum SfxCategory {
    /// A coin or item: a bright blip that jumps up an interval.
    Pickup,
    /// A shot: a pitch falling fast.
    Laser,
    /// Slow noise, swept down, with a punch.
    Explosion,
    /// A rising slide, often stepped by a retrigger.
    Powerup,
    /// A short falling hit, harsh or noisy.
    Hit,
    /// A short rising slide.
    Jump,
    /// A menu blip: short, clean and high.
    Blip,
}

impl SfxCategory {
    /// Every category, in a stable order.
    pub const ALL: [SfxCategory; 7] = [
        SfxCategory::Pickup,
        SfxCategory::Laser,
        SfxCategory::Explosion,
        SfxCategory::Powerup,
        SfxCategory::Hit,
        SfxCategory::Jump,
        SfxCategory::Blip,
    ];

    /// The name a tool or a command line writes.
    pub fn key(self) -> &'static str {
        match self {
            SfxCategory::Pickup => "pickup",
            SfxCategory::Laser => "laser",
            SfxCategory::Explosion => "explosion",
            SfxCategory::Powerup => "powerup",
            SfxCategory::Hit => "hit",
            SfxCategory::Jump => "jump",
            SfxCategory::Blip => "blip",
        }
    }

    /// The category a [`key`](Self::key) names.
    pub fn from_key(key: &str) -> Option<SfxCategory> {
        SfxCategory::ALL
            .into_iter()
            .find(|category| category.key() == key)
    }
}

/// A small, fixed random number generator, so a seed means the same patch on every platform
/// and in every build that keeps these recipes.
#[derive(Clone, Debug)]
struct Draw(u64);

impl Draw {
    fn new(seed: u64) -> Self {
        Draw(seed ^ 0x9e37_79b9_7f4a_7c15)
    }

    /// SplitMix64.
    fn next_u64(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        z ^ (z >> 31)
    }

    /// Uniform in `0..1`.
    fn unit(&mut self) -> f32 {
        (self.next_u64() >> 40) as f32 / (1u64 << 24) as f32
    }

    fn range(&mut self, low: f32, high: f32) -> f32 {
        low + (high - low) * self.unit()
    }

    fn chance(&mut self, probability: f32) -> bool {
        self.unit() < probability
    }

    fn pick<T: Copy>(&mut self, options: &[T]) -> T {
        let index = (self.unit() * options.len() as f32) as usize;
        options[index.min(options.len().saturating_sub(1))]
    }
}

/// One parameter value of a written patch, by descriptor key.
pub type PatchValue = (String, f32);

/// A whole patch for `category`, drawn from `seed`.
///
/// Every parameter is written — the ones a category does not use go back to their defaults — so
/// generating over an earlier patch leaves nothing of it behind. The pitch is written into
/// **Transpose** for a note at middle C, which is the note to play it from.
pub fn generate(category: SfxCategory, seed: u64) -> Vec<PatchValue> {
    let mut draw = Draw::new(seed ^ (category as u64).wrapping_mul(0x2545_f491_4f6c_dd1d));
    let mut values: Vec<PatchValue> = descriptors()
        .iter()
        .map(|descriptor| (descriptor.key.to_string(), descriptor.default))
        .collect();
    let mut set = |key: &str, value: f32| {
        if let Some(slot) = values.iter_mut().find(|(k, _)| k == key) {
            slot.1 = value;
        }
    };
    let square = Waveform::Square.index() as f32;
    let saw = Waveform::Saw.index() as f32;
    let sine = Waveform::Sine.index() as f32;
    let triangle = Waveform::Triangle.index() as f32;
    let noise = Waveform::Noise.index() as f32;
    set("seed", (seed & 0xffff) as f32);
    match category {
        SfxCategory::Pickup => {
            set("waveform", draw.pick(&[square, square, saw]));
            set("transpose", draw.range(12.0, 30.0).round());
            set("pulse_width", draw.range(0.2, 0.5));
            set("hold", draw.range(0.02, 0.1));
            set("punch", draw.range(0.3, 0.6));
            set("decay", draw.range(0.1, 0.4));
            if draw.chance(0.7) {
                set("jump", draw.pick(&[4.0, 5.0, 7.0, 12.0]));
                set("jump_time", draw.range(0.04, 0.1));
            }
        }
        SfxCategory::Laser => {
            set("waveform", draw.pick(&[square, saw, sine]));
            set("transpose", draw.range(12.0, 36.0).round());
            set("slide", draw.range(-150.0, -40.0));
            if draw.chance(0.4) {
                set("slide_accel", draw.range(-200.0, 100.0));
            }
            set("pulse_width", draw.range(0.1, 0.5));
            if draw.chance(0.5) {
                set("pulse_sweep", draw.range(-0.8, 0.8));
            }
            set("hold", draw.range(0.05, 0.2));
            set("punch", draw.range(0.0, 0.3));
            set("decay", draw.range(0.05, 0.3));
            if draw.chance(0.3) {
                set("high_pass", draw.range(100.0, 600.0));
            }
        }
        SfxCategory::Explosion => {
            set("waveform", noise);
            set("transpose", draw.range(-24.0, 0.0).round());
            set("slide", draw.range(-24.0, 6.0));
            set("hold", draw.range(0.1, 0.35));
            set("punch", draw.range(0.2, 0.8));
            set("decay", draw.range(0.3, 1.2));
            if draw.chance(0.5) {
                set("flange", draw.range(1.0, 8.0));
                set("flange_sweep", draw.range(-10.0, 10.0));
            }
            if draw.chance(0.4) {
                set("cutoff", draw.range(1_500.0, 8_000.0));
                set("cutoff_sweep", draw.range(-3.0, 0.0));
            }
            if draw.chance(0.3) {
                set("retrigger", draw.range(8.0, 20.0));
            }
        }
        SfxCategory::Powerup => {
            set("waveform", draw.pick(&[square, saw, sine, triangle]));
            set("transpose", draw.range(0.0, 12.0).round());
            set("slide", draw.range(20.0, 60.0));
            if draw.chance(0.5) {
                set("retrigger", draw.range(8.0, 16.0));
            }
            if draw.chance(0.5) {
                set("vibrato", draw.range(0.3, 1.0));
                set("vibrato_rate", draw.range(8.0, 15.0));
            }
            set("hold", draw.range(0.1, 0.4));
            set("decay", draw.range(0.1, 0.4));
        }
        SfxCategory::Hit => {
            set("waveform", draw.pick(&[square, saw, noise]));
            set("transpose", draw.range(-12.0, 12.0).round());
            set("slide", draw.range(-80.0, -20.0));
            set("hold", draw.range(0.01, 0.06));
            set("punch", draw.range(0.0, 0.5));
            set("decay", draw.range(0.05, 0.25));
            if draw.chance(0.5) {
                set("high_pass", draw.range(200.0, 1_000.0));
            }
        }
        SfxCategory::Jump => {
            set("waveform", square);
            set("transpose", draw.range(-5.0, 12.0).round());
            set("pulse_width", draw.range(0.2, 0.5));
            set("slide", draw.range(30.0, 80.0));
            set("hold", draw.range(0.05, 0.2));
            set("decay", draw.range(0.05, 0.25));
            if draw.chance(0.5) {
                set("high_pass", draw.range(100.0, 500.0));
            }
            if draw.chance(0.5) {
                set("cutoff", draw.range(2_000.0, 8_000.0));
            }
        }
        SfxCategory::Blip => {
            set("waveform", draw.pick(&[square, sine, triangle]));
            set("transpose", draw.range(0.0, 24.0).round());
            set("pulse_width", draw.range(0.2, 0.5));
            set("hold", draw.range(0.02, 0.08));
            set("decay", draw.range(0.02, 0.12));
            if draw.chance(0.3) {
                set("high_pass", draw.range(100.0, 400.0));
            }
        }
    }
    values
}

/// Parameters [`mutate`] leaves alone: they choose *which* sound rather than nudge it.
const FIXED_UNDER_MUTATION: &[&str] = &["waveform", "one_shot", "seed", "level"];

/// `current` with its continuous parameters nudged by up to `amount` of their range, drawn from
/// `seed`.
///
/// `amount` is a fraction of each range, clamped to `0..=1`; about half the parameters move on
/// any one draw. The waveform, the gate, the seed and the level stay — a mutation is a near
/// neighbour of the same effect, not a different one. Values are clamped and snapped to their
/// descriptors, so the result is always a valid patch.
pub fn mutate(current: &[PatchValue], seed: u64, amount: f32) -> Vec<PatchValue> {
    let amount = finite_or(amount, 0.1).clamp(0.0, 1.0);
    if amount == 0.0 {
        return current.to_vec();
    }
    let mut draw = Draw::new(seed.wrapping_mul(0xd134_2543_de82_ef95));
    let descriptors = descriptors();
    current
        .iter()
        .map(|(key, value)| {
            let (key, value) = (key.clone(), *value);
            let Some(descriptor) = descriptors.iter().find(|d| d.key == key) else {
                return (key, value);
            };
            // Drawn for every parameter so a value's draw does not depend on the ones before it.
            let moves = draw.chance(0.5);
            let delta = draw.range(-1.0, 1.0) * amount;
            if FIXED_UNDER_MUTATION.contains(&key.as_str()) || !moves {
                return (key, value);
            }
            let normalized = descriptor.normalize(value) + delta;
            (key, descriptor.clamp(descriptor.denormalize(normalized)))
        })
        .collect()
}

/// The descriptor keys of every parameter, in order.
pub fn parameter_keys() -> Vec<String> {
    descriptors()
        .iter()
        .map(|descriptor| descriptor.key.to_string())
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use auris_core::{AudioBuffer, PrepareContext, ProcessContext};

    fn render(synth: &mut Sfx, frames: usize, events: &[NoteEvent]) -> Vec<f32> {
        synth.prepare(&PrepareContext::new(48_000.0, 256, 1));
        let mut buffer = AudioBuffer::new(1, 256, 48_000.0);
        let mut out = Vec::with_capacity(frames);
        let mut done = 0usize;
        while done < frames {
            let this = 256.min(frames - done);
            buffer.set_frame_count(this);
            let (start, end) = (done as u32, (done + this) as u32);
            let block: Vec<NoteEvent> = events
                .iter()
                .filter(|event| (start..end).contains(&event.frame()))
                .map(|event| event.with_frame(event.frame() - start))
                .collect();
            let ctx = ProcessContext::realtime(48_000.0, this, done as u64, 120.0, true);
            synth.process(&block, &mut buffer, &ctx);
            out.extend_from_slice(buffer.channel(0));
            done += this;
        }
        out
    }

    fn set(synth: &mut Sfx, key: &str, value: f32) {
        let id = synth
            .parameters()
            .iter()
            .find(|descriptor| descriptor.key == key)
            .map(|descriptor| descriptor.id)
            .unwrap();
        synth.set_param(id, value);
    }

    /// Frequency from positive-going zero crossings over `samples`.
    fn frequency(samples: &[f32]) -> f32 {
        let crossings: Vec<usize> = samples
            .windows(2)
            .enumerate()
            .filter(|(_, w)| w[0] <= 0.0 && w[1] > 0.0)
            .map(|(i, _)| i)
            .collect();
        let (Some(first), Some(last)) = (crossings.first(), crossings.last()) else {
            return 0.0;
        };
        (crossings.len() - 1) as f32 * 48_000.0 / (last - first) as f32
    }

    fn peak(samples: &[f32]) -> f32 {
        samples.iter().fold(0.0f32, |acc, s| acc.max(s.abs()))
    }

    #[test]
    fn a_one_shot_plays_its_whole_envelope_whatever_the_key_does() {
        let mut synth = Sfx::new();
        set(&mut synth, "waveform", 0.0);
        set(&mut synth, "hold", 0.1);
        set(&mut synth, "decay", 0.1);
        // Released after one millisecond: the effect still lasts hold plus decay.
        let events = [
            NoteEvent::note_on(0, 69, 1.0),
            NoteEvent::NoteOff { frame: 48, key: 69 },
        ];
        let out = render(&mut synth, 24_000, &events);
        assert!(peak(&out[4_800..9_000]) > 0.01, "the hold was cut short");
        assert!(peak(&out[10_000..]) == 0.0, "the decay did not finish");
        assert_eq!(synth.active_voices(), 0);
    }

    #[test]
    fn a_gated_effect_holds_while_the_key_does() {
        let mut synth = Sfx::new();
        set(&mut synth, "one_shot", 0.0);
        set(&mut synth, "hold", 0.01);
        set(&mut synth, "decay", 0.05);
        let events = [
            NoteEvent::note_on(0, 69, 1.0),
            NoteEvent::NoteOff {
                frame: 24_000,
                key: 69,
            },
        ];
        let out = render(&mut synth, 36_000, &events);
        assert!(peak(&out[20_000..23_000]) > 0.01, "a held gate fell silent");
        assert!(peak(&out[27_000..]) == 0.0, "the release did not finish");
    }

    #[test]
    fn the_slide_moves_the_pitch_at_its_rate() {
        let mut synth = Sfx::new();
        set(&mut synth, "waveform", 0.0);
        set(&mut synth, "hold", 1.0);
        set(&mut synth, "slide", 12.0);
        let out = render(&mut synth, 48_000, &[NoteEvent::note_on(0, 57, 1.0)]);
        // An octave per second from A3: 220 Hz at the start, 440 Hz a second later. Measured
        // over 100 ms windows centred a little after the start and a little before the end.
        let early = frequency(&out[2_400..7_200]);
        let late = frequency(&out[40_800..45_600]);
        let expect = |t: f32| 220.0 * (t).exp2();
        assert!((early / expect(0.1) - 1.0).abs() < 0.02, "early {early}");
        assert!((late / expect(0.9) - 1.0).abs() < 0.02, "late {late}");
    }

    #[test]
    fn the_jump_lands_its_interval_after_its_time() {
        let mut synth = Sfx::new();
        set(&mut synth, "waveform", 0.0);
        set(&mut synth, "hold", 1.0);
        set(&mut synth, "jump", 12.0);
        set(&mut synth, "jump_time", 0.25);
        let out = render(&mut synth, 48_000, &[NoteEvent::note_on(0, 57, 1.0)]);
        let before = frequency(&out[2_400..9_600]);
        let after = frequency(&out[19_200..43_200]);
        assert!((before / 220.0 - 1.0).abs() < 0.01, "before {before}");
        assert!((after / 440.0 - 1.0).abs() < 0.01, "after {after}");
    }

    #[test]
    fn the_retrigger_restarts_the_program() {
        let patch = patch_from(&{
            let mut synth = Sfx::new();
            set(&mut synth, "slide", 24.0);
            synth.params.clone()
        });
        assert_eq!(program_offset(&patch, 0.0), 0.0);
        assert!((program_offset(&patch, 0.5) - 12.0).abs() < 1e-4);
        // And with a retrigger at 4 Hz the rendered pitch at 0.3 s is the one at 0.05 s.
        let mut synth = Sfx::new();
        set(&mut synth, "waveform", 0.0);
        set(&mut synth, "hold", 1.0);
        set(&mut synth, "slide", 24.0);
        set(&mut synth, "retrigger", 4.0);
        let out = render(&mut synth, 24_000, &[NoteEvent::note_on(0, 57, 1.0)]);
        let first = frequency(&out[0..4_800]);
        let third = frequency(&out[24_000 - 12_000..24_000 - 7_200]);
        assert!((first / third - 1.0).abs() < 0.03, "{first} vs {third}");
    }

    #[test]
    fn every_note_of_a_noise_patch_is_the_same_noise() {
        let mut synth = Sfx::new();
        set(&mut synth, "waveform", 4.0);
        set(&mut synth, "seed", 1234.0);
        let events = [
            NoteEvent::note_on(0, 60, 1.0),
            NoteEvent::note_on(24_000, 60, 1.0),
        ];
        let out = render(&mut synth, 36_000, &events);
        assert!(peak(&out[..4_800]) > 0.0);
        assert_eq!(&out[..4_800], &out[24_000..28_800]);
    }

    #[test]
    fn a_closing_cutoff_sweep_darkens_the_sound() {
        let energy = |sweep: f32| {
            let mut synth = Sfx::new();
            set(&mut synth, "waveform", 2.0);
            set(&mut synth, "hold", 1.0);
            set(&mut synth, "cutoff", 8_000.0);
            set(&mut synth, "cutoff_sweep", sweep);
            let out = render(&mut synth, 48_000, &[NoteEvent::note_on(0, 48, 1.0)]);
            // High-frequency content late in the note: first differences weight the top.
            out[36_000..42_000]
                .windows(2)
                .map(|w| (w[1] - w[0]).powi(2))
                .sum::<f32>()
        };
        assert!(energy(-6.0) < energy(0.0) * 0.1);
    }

    #[test]
    fn a_kill_fades_rather_than_steps() {
        let mut synth = Sfx::new();
        set(&mut synth, "waveform", 0.0);
        set(&mut synth, "hold", 1.0);
        let events = [
            NoteEvent::note_on(0, 60, 1.0),
            NoteEvent::AllSoundOff { frame: 4_800 },
        ];
        let out = render(&mut synth, 9_600, &events);
        let step = out
            .windows(2)
            .skip(4_800)
            .map(|w| (w[1] - w[0]).abs())
            .fold(0.0f32, f32::max);
        assert!(step < 0.01, "a step of {step} at the kill");
        assert!(peak(&out[4_800 + 400..]) == 0.0);
    }

    #[test]
    fn generation_is_a_function_of_its_category_and_seed() {
        for category in SfxCategory::ALL {
            assert_eq!(generate(category, 7), generate(category, 7));
            assert_ne!(generate(category, 7), generate(category, 8), "{category:?}");
            assert_eq!(SfxCategory::from_key(category.key()), Some(category));
        }
    }

    #[test]
    fn every_generated_patch_is_valid_and_sounds() {
        let descriptors = descriptors();
        for category in SfxCategory::ALL {
            for seed in 0..16 {
                let values = generate(category, seed);
                assert_eq!(values.len(), descriptors.len());
                let mut synth = Sfx::new();
                for (key, value) in &values {
                    let descriptor = descriptors.iter().find(|d| d.key == *key).unwrap();
                    assert_eq!(
                        descriptor.clamp(*value),
                        *value,
                        "{category:?}/{seed}: {key} = {value} is not a valid value"
                    );
                    set(&mut synth, key, *value);
                }
                let out = render(&mut synth, 96_000, &[NoteEvent::note_on(0, 60, 0.8)]);
                let loudest = peak(&out);
                assert!(
                    loudest > 0.005 && loudest.is_finite(),
                    "{category:?}/{seed} peaked at {loudest}"
                );
                assert!(loudest < 1.0, "{category:?}/{seed} peaked at {loudest}");
            }
        }
    }

    #[test]
    fn a_mutation_stays_near_and_keeps_the_identity() {
        let original = generate(SfxCategory::Laser, 3);
        let mutated = mutate(&original, 11, 0.1);
        assert_eq!(mutated, mutate(&original, 11, 0.1));
        assert_ne!(mutated, original);
        let descriptors = descriptors();
        for ((key, before), (_, after)) in original.iter().zip(&mutated) {
            let descriptor = descriptors.iter().find(|d| d.key == *key).unwrap();
            if FIXED_UNDER_MUTATION.contains(&key.as_str()) {
                assert_eq!(before, after, "{key} moved");
            }
            let moved = (descriptor.normalize(*after) - descriptor.normalize(*before)).abs();
            // Plus half a step for the parameters that snap: transpose and jump.
            assert!(moved <= 0.1 + 0.011, "{key} moved {moved} of its range");
            assert_eq!(descriptor.clamp(*after), *after);
        }
        assert_eq!(mutate(&original, 11, 0.0), original);
    }
}
