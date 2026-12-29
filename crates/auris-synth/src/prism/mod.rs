//! **Prism** (`auris.synth.prism`): Auris Studio's flagship multi-oscillator wavetable,
//! spectral-warping and modular-routing synthesiser.
//!
//! # Architecture
//!
//! ```text
//!  OSC 1 (1–16 unison, 16 tables, Spectral Warp + Time Warp / FM / AM / RM) ─┐
//!  OSC 2 (1–16 unison, 16 tables, Spectral Warp + Time Warp / FM / AM / RM) ─┼─► Dual Multi-Mode Filters
//!  OSC 3 (1–16 unison, 16 tables, Spectral Warp + Time Warp / FM / AM / RM) ─┤   (F1 + F2: Serial / Parallel / Split;
//!  Noise (White / Pink / Crackle / Metallic / Bright)                       ─┘    SVF / Notch / Dirty / Ladder / Diode /
//!  Sub   (Sine / Tri / Saw / Square / Pulse; Direct Out or Filtered)        ────► Formant / Comb / Phaser)
//!                                                                                      │
//!                                                                                      ▼
//!                                                                                Amp (Env 1) ─► Reorderable 8-Slot FX Rack
//!                                                                                                (Dist / Hyper-Dim / Phaser /
//!                                                                                                 Flanger / Chorus / Delay /
//!                                                                                                 Reverb / Multiband OTT) ─► Level
//!
//!  Modulation Matrix (up to 32 live routes, Remap curve, Bipolar, Aux depth):
//!    Sources: Env 1–3 (curved AHDSR), LFO 1–4 (drawable MSEG), Random 1–2 (Perlin / S&H / Sine / Lorenz),
//!             Macro 1–4, Velocity, Note, ModWheel, Expression, PitchBend, NoteRandom
//!    Targets: any continuous voice or internal FX parameter by ParamId
//! ```
//!
//! # Realtime & persistence contract
//!
//! * All 183 knobs/switches are exposed as ordinary [`ParamDescriptor`]s so DAW automation, undo,
//!   and agent tools address them uniformly.
//! * Rich structural state (drawable MSEG LFO vertices, modulation matrix routes, and FX rack
//!   order) lives in [`PluginState::extra`] as a [`PrismPatch`] and swaps onto the audio thread
//!   lock-free via [`Instrument::build_runtime_patch`] / [`Instrument::apply_runtime_patch`].
//! * Every factory wavetable and FFT workspace is pre-allocated in `prepare`; `process` performs
//!   zero allocations, locks, or panicking indexing, and is bit-for-bit deterministic.

pub mod envelope;
pub mod filter;
pub mod fx_rack;
pub mod lfo;
pub mod matrix;
pub mod spectral;
pub mod tables;
pub mod unison;
pub mod warp;

use std::borrow::Cow;
use std::f32::consts::TAU;
use std::sync::Arc;

use auris_core::motion::{MOTION_POINTS, MotionFrame, MotionGeometry, MotionMonitor};
use auris_core::param::db_to_gain;
use auris_core::plugin::pitch_to_hz;
use auris_core::synth_monitor::{
    SYNTH_ENV_COUNT, SYNTH_LFO_COUNT, SYNTH_OSC_COUNT, SYNTH_RANDOM_COUNT, SYNTH_WAVE_POINTS,
    SynthCapture, SynthFrame, SynthMonitor,
};
use auris_core::{
    AudioBuffer, CC_EXPRESSION, CC_MODULATION, Instrument, NoteEvent, ParamDescriptor, ParamId,
    ParamUnit, ParamValueCurve, Parameterized, PluginCategory, PluginDescriptor, PluginState,
    PrepareContext, ProcessContext, RuntimePatch,
};

use crate::analog::{DEFAULT_BPM, KEY_TRACK_CENTRE, cutoff_bounds};
use crate::observe::{Observer, harmonics, recent_voices};
use crate::params::{ParamBank, finite_or, sounding_pitch};
use crate::render::{SegmentRenderer, downmix_to_extra_channels, pan_gains, render_segments};
use crate::voice::{VoiceAllocator, VoiceState};

use envelope::{CurvedEnvelope, EnvSettings};
use filter::{FilterModel, FilterRouting, MultiFilter, MultiFilterParams};
use fx_rack::{FX_SLOT_COUNT, FxRack, FxRackParams};
use lfo::{
    LFO_SYNC_CHOICES, LfoMode, MsegLfoState, RandomMode, RandomModulator, lfo_rate_hz, next_bipolar,
};
use matrix::{CompiledPatch, MAX_MOD_ROUTES, ModSource, PrismPatch};
use spectral::{SPEC_SIZE, SpectralSynth, SpectralWarpMode, read_spectral_cycle};
use tables::{FACTORY_TABLE_CHOICES, FactoryTables, nyquist_gain};
use unison::{MAX_PRISM_UNISON, UnisonLayout, UnisonStack, starting_phase};
use warp::{WarpMode, bandwidth_stretch, fast_sine, render_warped, render_warped_with};

/// Maximum polyphony supported by Prism.
pub const MAX_PRISM_VOICES: usize = 16;

/// Control-rate evaluation interval in audio samples (~0.67 ms at 48 kHz).
const CONTROL_BLOCK: usize = 32;

/// Number of base parameters per main wavetable oscillator (indices 0..51).
const OSC_PARAM_STRIDE: u32 = 17;

/// Base parameter index for oscillator `osc` (`0..3`).
const fn osc_base(osc: usize) -> u32 {
    osc as u32 * OSC_PARAM_STRIDE
}

const O_ENABLE: u32 = 0;
const O_TABLE: u32 = 1;
const O_POSITION: u32 = 2;
const O_OCTAVE: u32 = 3;
const O_SEMITONE: u32 = 4;
const O_FINE: u32 = 5;
const O_UNISON: u32 = 6;
const O_DETUNE: u32 = 7;
const O_BLEND: u32 = 8;
const O_WIDTH: u32 = 9;
const O_PHASE: u32 = 10;
const O_PHASE_RAND: u32 = 11;
const O_STACK: u32 = 12;
const O_WARP_MODE: u32 = 13;
const O_WARP: u32 = 14;
const O_PAN: u32 = 15;
const O_LEVEL: u32 = 16;

// Sub oscillator (51..57)
const P_SUB_ENABLE: u32 = 51;
const P_SUB_SHAPE: u32 = 52;
const P_SUB_OCTAVE: u32 = 53;
const P_SUB_DIRECT: u32 = 54;
const P_SUB_PAN: u32 = 55;
const P_SUB_LEVEL: u32 = 56;

// Noise oscillator (57..62)
const P_NOISE_ENABLE: u32 = 57;
const P_NOISE_TYPE: u32 = 58;
const P_NOISE_PITCH: u32 = 59;
const P_NOISE_PAN: u32 = 60;
const P_NOISE_LEVEL: u32 = 61;

// Filter 1 base (62..69)
const P_F1_ENABLE: u32 = 62;
const P_F1_CUTOFF: u32 = 63;
const P_F1_RESONANCE: u32 = 64;
const P_F1_MORPH: u32 = 65;
const P_F1_SLOPE: u32 = 66;
const P_F1_DRIVE: u32 = 67;
const P_F1_KEY_TRACK: u32 = 68;

// Envelopes 1..3 (69..96, 9 params each)
const ENV_BASE: u32 = 69;
const ENV_STRIDE: u32 = 9;
const E_DELAY: u32 = 0;
const E_ATTACK: u32 = 1;
const E_HOLD: u32 = 2;
const E_DECAY: u32 = 3;
const E_SUSTAIN: u32 = 4;
const E_RELEASE: u32 = 5;
const E_ATTACK_CURVE: u32 = 6;
const E_DECAY_CURVE: u32 = 7;
const E_RELEASE_CURVE: u32 = 8;

// LFOs 1..4 (96..112, 4 params each)
const LFO_BASE: u32 = 96;
const LFO_STRIDE: u32 = 4;
const L_SYNC: u32 = 0;
const L_RATE: u32 = 1;
const L_MODE: u32 = 2;
const L_SMOOTH: u32 = 3;

// Random 1..2 (112..118, 3 params each)
const RAND_BASE: u32 = 112;
const RAND_STRIDE: u32 = 3;
const R_SYNC: u32 = 0;
const R_RATE: u32 = 1;
const R_MODE: u32 = 2;

// Macros 1..4 (118..122)
const P_MACRO_1: u32 = 118;
const P_MACRO_2: u32 = 119;
const P_MACRO_3: u32 = 120;
const P_MACRO_4: u32 = 121;

// Voice & Master (122..128)
const P_VOICE_MODE: u32 = 122;
const P_POLYPHONY: u32 = 123;
const P_GLIDE: u32 = 124;
const P_GLIDE_ALWAYS: u32 = 125;
const P_BEND_RANGE: u32 = 126;
const P_LEVEL: u32 = 127;

// Phase 3: Spectral warp per oscillator (128..134)
const SPEC_BASE: u32 = 128;
const SPEC_STRIDE: u32 = 2;
const S_MODE: u32 = 0;
const S_AMOUNT: u32 = 1;

// Phase 3: Filter 1 model/mix + Filter routing + Filter 2 (134..146)
const P_F1_MODEL: u32 = 134;
const P_F1_MIX: u32 = 135;
const P_FILTER_ROUTING: u32 = 136;
const P_F2_ENABLE: u32 = 137;
const P_F2_MODEL: u32 = 138;
const P_F2_CUTOFF: u32 = 139;
const P_F2_RESONANCE: u32 = 140;
const P_F2_MORPH: u32 = 141;
const P_F2_SLOPE: u32 = 142;
const P_F2_DRIVE: u32 = 143;
const P_F2_KEY_TRACK: u32 = 144;
const P_F2_MIX: u32 = 145;

// Phase 4: Reorderable internal FX rack (146..183)
const P_FX_DIST_ENABLE: u32 = 146;
const P_FX_DIST_MODE: u32 = 147;
const P_FX_DIST_DRIVE: u32 = 148;
const P_FX_DIST_MIX: u32 = 149;

const P_FX_DIM_ENABLE: u32 = 150;
const P_FX_DIM_DETUNE: u32 = 151;
const P_FX_DIM_HYPER_MIX: u32 = 152;
const P_FX_DIM_SIZE: u32 = 153;
const P_FX_DIM_MIX: u32 = 154;

const P_FX_PHASER_ENABLE: u32 = 155;
const P_FX_PHASER_RATE: u32 = 156;
const P_FX_PHASER_DEPTH: u32 = 157;
const P_FX_PHASER_CENTER: u32 = 158;
const P_FX_PHASER_FEEDBACK: u32 = 159;
const P_FX_PHASER_MIX: u32 = 160;

const P_FX_FLANGER_ENABLE: u32 = 161;
const P_FX_FLANGER_RATE: u32 = 162;
const P_FX_FLANGER_DEPTH: u32 = 163;
const P_FX_FLANGER_FEEDBACK: u32 = 164;
const P_FX_FLANGER_MIX: u32 = 165;

const P_FX_CHORUS_ENABLE: u32 = 166;
const P_FX_CHORUS_RATE: u32 = 167;
const P_FX_CHORUS_DEPTH: u32 = 168;
const P_FX_CHORUS_MIX: u32 = 169;

const P_FX_DELAY_ENABLE: u32 = 170;
const P_FX_DELAY_TIME: u32 = 171;
const P_FX_DELAY_FEEDBACK: u32 = 172;
const P_FX_DELAY_MIX: u32 = 173;

const P_FX_REVERB_ENABLE: u32 = 174;
const P_FX_REVERB_SIZE: u32 = 175;
const P_FX_REVERB_DAMPING: u32 = 176;
const P_FX_REVERB_MIX: u32 = 177;

const P_FX_OTT_ENABLE: u32 = 178;
const P_FX_OTT_DEPTH: u32 = 179;
const P_FX_OTT_UPWARD: u32 = 180;
const P_FX_OTT_DOWNWARD: u32 = 181;
const P_FX_OTT_TIME: u32 = 182;

const PARAM_COUNT: usize = 183;

/// Default output trim calibrated so the standard reference phrase sits at -23.0 LUFS.
const DEFAULT_LEVEL_DB: f32 = -11.94;

const SUB_SHAPE_CHOICES: &[Cow<'static, str>] = &[
    Cow::Borrowed("Sine"),
    Cow::Borrowed("Triangle"),
    Cow::Borrowed("Saw"),
    Cow::Borrowed("Square"),
    Cow::Borrowed("Pulse"),
];

const NOISE_TYPE_CHOICES: &[Cow<'static, str>] = &[
    Cow::Borrowed("White"),
    Cow::Borrowed("Pink"),
    Cow::Borrowed("Crackle"),
    Cow::Borrowed("Metallic"),
    Cow::Borrowed("Bright"),
];

const FILTER_SLOPE_CHOICES: &[Cow<'static, str>] =
    &[Cow::Borrowed("12 dB"), Cow::Borrowed("24 dB")];

const VOICE_MODE_CHOICES: &[Cow<'static, str>] = &[
    Cow::Borrowed("Poly"),
    Cow::Borrowed("Mono"),
    Cow::Borrowed("Legato"),
];

const FX_DIST_MODE_CHOICES: &[Cow<'static, str>] = &[
    Cow::Borrowed("Soft (tanh)"),
    Cow::Borrowed("Hard Clip"),
    Cow::Borrowed("Fold"),
    Cow::Borrowed("Bitcrush"),
];

/// Voice allocation mode.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum VoiceMode {
    #[default]
    Poly,
    Mono,
    Legato,
}

impl VoiceMode {
    fn from_param(value: f32) -> Self {
        match value.round() as i32 {
            1 => Self::Mono,
            2 => Self::Legato,
            _ => Self::Poly,
        }
    }
}

/// First-order DC blocker removing offset from asymmetric warps or sync.
#[derive(Clone, Copy, Debug, Default)]
struct DcBlocker {
    input: f32,
    output: f32,
}

impl DcBlocker {
    #[inline]
    fn process(&mut self, x: f32, pole: f32) -> f32 {
        self.output = x - self.input + pole * self.output;
        self.input = x;
        self.output
    }
}

/// Per-oscillator runtime phase state inside one voice.
#[derive(Clone, Copy, Debug)]
struct OscVoiceState {
    phases: [f32; MAX_PRISM_UNISON],
    last_mono: f32,
}

impl Default for OscVoiceState {
    fn default() -> Self {
        Self {
            phases: [0.0; MAX_PRISM_UNISON],
            last_mono: 0.0,
        }
    }
}

/// Per-voice DSP state.
#[derive(Clone, Debug)]
struct PrismVoice {
    oscs: [OscVoiceState; SYNTH_OSC_COUNT],
    sub_phase: f32,
    noise_rng: u32,
    noise_lp: f32,
    noise_pink: [f32; 3],
    noise_hold: f32,
    noise_counter: f32,
    envelopes: [CurvedEnvelope; SYNTH_ENV_COUNT],
    lfos: [MsegLfoState; SYNTH_LFO_COUNT],
    randoms: [RandomModulator; SYNTH_RANDOM_COUNT],
    filter1: [MultiFilter; 2],
    filter2: [MultiFilter; 2],
    dc: [DcBlocker; 2],
    pitch: f32,
    frequency: f32,
    velocity: f32,
    note_random: f32,
    note_rng: u32,
    /// Last evaluated modulation state for telemetry and FX modulation reuse.
    last_osc_pos: [f32; SYNTH_OSC_COUNT],
    last_osc_warp: [f32; SYNTH_OSC_COUNT],
    last_osc_level: [f32; SYNTH_OSC_COUNT],
    last_cutoff: [f32; 2],
    last_resonance: [f32; 2],
    last_mod_slots: [f32; MAX_MOD_ROUTES],
    last_sources: [f32; ModSource::COUNT],
}

impl PrismVoice {
    fn new(index: usize, sample_rate: f32) -> Self {
        let base_seed = (index as u32).wrapping_mul(0x9e37_79b9) ^ 0x517c_c1b7 | 1;
        Self {
            oscs: [OscVoiceState::default(); SYNTH_OSC_COUNT],
            sub_phase: 0.0,
            noise_rng: base_seed ^ 0x2545_f491 | 1,
            noise_lp: 0.0,
            noise_pink: [0.0; 3],
            noise_hold: 0.0,
            noise_counter: 0.0,
            envelopes: std::array::from_fn(|_| CurvedEnvelope::new(sample_rate)),
            lfos: [MsegLfoState::default(); SYNTH_LFO_COUNT],
            randoms: [
                RandomModulator::new(base_seed ^ 0x1357_9bdf),
                RandomModulator::new(base_seed ^ 0x2468_ace1),
            ],
            filter1: [MultiFilter::new(), MultiFilter::new()],
            filter2: [MultiFilter::new(), MultiFilter::new()],
            dc: [DcBlocker::default(); 2],
            pitch: 60.0,
            frequency: 261.625_55,
            velocity: 0.0,
            note_random: 0.0,
            note_rng: base_seed,
            last_osc_pos: [0.0; SYNTH_OSC_COUNT],
            last_osc_warp: [0.0; SYNTH_OSC_COUNT],
            last_osc_level: [0.0; SYNTH_OSC_COUNT],
            last_cutoff: [2_200.0, 4_000.0],
            last_resonance: [0.15, 0.15],
            last_mod_slots: [0.0; MAX_MOD_ROUTES],
            last_sources: [0.0; ModSource::COUNT],
        }
    }

    fn reset_hard(&mut self, index: usize, sample_rate: f32) {
        let base_seed = (index as u32).wrapping_mul(0x9e37_79b9) ^ 0x517c_c1b7 | 1;
        self.oscs = [OscVoiceState::default(); SYNTH_OSC_COUNT];
        self.sub_phase = 0.0;
        self.noise_rng = base_seed ^ 0x2545_f491 | 1;
        self.noise_lp = 0.0;
        self.noise_pink = [0.0; 3];
        self.noise_hold = 0.0;
        self.noise_counter = 0.0;
        for env in &mut self.envelopes {
            env.set_sample_rate(sample_rate);
            env.silence();
        }
        self.lfos = [MsegLfoState::default(); SYNTH_LFO_COUNT];
        self.randoms[0].reset(base_seed ^ 0x1357_9bdf);
        self.randoms[1].reset(base_seed ^ 0x2468_ace1);
        for f in self.filter1.iter_mut().chain(&mut self.filter2) {
            f.reset();
        }
        self.dc = [DcBlocker::default(); 2];
        self.pitch = 60.0;
        self.frequency = 261.625_55;
        self.velocity = 0.0;
        self.note_random = 0.0;
        self.note_rng = base_seed;
        self.last_sources = [0.0; ModSource::COUNT];
    }

    fn restart_phases(
        &mut self,
        osc_phase: [f32; SYNTH_OSC_COUNT],
        osc_phase_rand: [f32; SYNTH_OSC_COUNT],
    ) {
        self.note_random = next_bipolar(&mut self.note_rng);
        for osc_idx in 0..SYNTH_OSC_COUNT {
            let jitter = 0.5 * (next_bipolar(&mut self.note_rng) + 1.0);
            for (slot, phase) in self.oscs[osc_idx].phases.iter_mut().enumerate() {
                *phase = starting_phase(slot, osc_phase[osc_idx], osc_phase_rand[osc_idx], jitter);
            }
            self.oscs[osc_idx].last_mono = 0.0;
        }
        self.sub_phase = 0.0;
        for f in self.filter1.iter_mut().chain(&mut self.filter2) {
            f.reset();
        }
        self.dc = [DcBlocker::default(); 2];
    }

    #[inline]
    fn next_noise(&mut self, kind: usize, pitch: f32, sample_rate: f32) -> f32 {
        let white = next_bipolar(&mut self.noise_rng);
        match kind {
            // Pink (3-pole Kellet approximation)
            1 => {
                self.noise_pink[0] = 0.997 * self.noise_pink[0] + white * 0.0299;
                self.noise_pink[1] = 0.985 * self.noise_pink[1] + white * 0.0325;
                self.noise_pink[2] = 0.950 * self.noise_pink[2] + white * 0.0482;
                (self.noise_pink[0] + self.noise_pink[1] + self.noise_pink[2] + white * 0.1848)
                    .clamp(-1.0, 1.0)
            }
            // Crackle / vinyl grit
            2 => {
                let threshold = 0.996 - 0.04 * pitch.clamp(0.0, 1.0);
                if white.abs() > threshold {
                    white.signum()
                } else {
                    white * 0.04
                }
            }
            // Metallic stepped noise (rate-reduced S&H controlled by noise_pitch)
            3 => {
                let hold_hz = 200.0 * (80.0f32).powf(pitch.clamp(0.0, 1.0));
                self.noise_counter += hold_hz / sample_rate.max(1.0);
                if self.noise_counter >= 1.0 {
                    self.noise_counter -= self.noise_counter.floor();
                    self.noise_hold = white;
                }
                self.noise_hold
            }
            // Bright air (1-pole high-pass)
            4 => {
                let coeff = 0.05 + 0.85 * pitch.clamp(0.0, 1.0);
                self.noise_lp += (white - self.noise_lp) * coeff;
                (white - self.noise_lp).clamp(-1.0, 1.0)
            }
            // White with gentle colour filter from noise_pitch
            _ => {
                let coeff = 0.03 + 0.97 * pitch.clamp(0.0, 1.0).powi(2);
                self.noise_lp += (white - self.noise_lp) * coeff;
                self.noise_lp
            }
        }
    }
}

/// The Prism multi-oscillator wavetable, spectral-warping & modular synthesiser.
#[derive(Clone)]
pub struct Prism {
    params: ParamBank,
    patch: PrismPatch,
    compiled_patch: Arc<CompiledPatch>,
    tables: Option<&'static FactoryTables>,
    spectral: SpectralSynth,
    spec_cycles: Box<[[f32; SPEC_SIZE + 1]; SYNTH_OSC_COUNT]>,
    fx_rack: FxRack,
    voices: Vec<PrismVoice>,
    allocator: VoiceAllocator,
    sample_rate: f32,
    bpm: f32,
    song_seconds: f64,
    dc_pole: f32,
    glide_coeff: f32,
    output_gain: f32,
    bend_norm: f32,
    mod_wheel: f32,
    expression: f32,
    channel_volume: f32,
    last_voice: Option<usize>,
    held_keys: [u8; 16],
    held_pitches: [f32; 16],
    held_len: usize,
    osc_layouts: [UnisonLayout; SYNTH_OSC_COUNT],
    mod_offsets: [f32; PARAM_COUNT],
    observer: Observer,
    synth_capture: SynthCapture,
}

impl Default for Prism {
    fn default() -> Self {
        Self::new()
    }
}

impl Prism {
    /// Stable plugin registry id stored in project files.
    pub const ID: &'static str = "auris.synth.prism";

    /// Creates a new Prism synthesiser at its default patch.
    pub fn new() -> Self {
        let descs = build_descriptors();
        let patch = PrismPatch::default();
        let compiled_patch = Arc::new(patch.compile(&descs));
        let mut synth = Self {
            params: ParamBank::new(descs),
            patch,
            compiled_patch,
            tables: None,
            spectral: SpectralSynth::new(),
            spec_cycles: Box::new([[0.0; SPEC_SIZE + 1]; SYNTH_OSC_COUNT]),
            fx_rack: FxRack::new(),
            voices: Vec::new(),
            allocator: VoiceAllocator::new(),
            sample_rate: 48_000.0,
            bpm: DEFAULT_BPM,
            song_seconds: 0.0,
            dc_pole: 0.0,
            glide_coeff: 1.0,
            output_gain: 1.0,
            bend_norm: 0.0,
            mod_wheel: 0.0,
            expression: 1.0,
            channel_volume: 1.0,
            last_voice: None,
            held_keys: [0; 16],
            held_pitches: [0.0; 16],
            held_len: 0,
            osc_layouts: [UnisonLayout::default(); SYNTH_OSC_COUNT],
            mod_offsets: [0.0; PARAM_COUNT],
            observer: Observer::default(),
            synth_capture: SynthCapture::default(),
        };
        synth.refresh();
        synth
    }

    /// Returns the current serialisable structural patch (modulation matrix, LFO shapes, FX order).
    pub fn patch(&self) -> &PrismPatch {
        &self.patch
    }

    /// Replaces the structural patch and immediately compiles it for rendering.
    pub fn set_patch(&mut self, patch: PrismPatch) {
        self.compiled_patch = Arc::new(patch.compile(self.params.descriptors()));
        self.patch = patch;
    }

    fn refresh(&mut self) {
        self.output_gain = db_to_gain(self.params.at(P_LEVEL));
        self.dc_pole = (-TAU * 4.0 / self.sample_rate.max(1.0)).exp();
        let glide = self.params.at(P_GLIDE);
        self.glide_coeff = if glide <= 0.0 {
            1.0
        } else {
            1.0 - (-9.4907 / (glide * self.sample_rate).max(1.0)).exp()
        };

        for osc in 0..SYNTH_OSC_COUNT {
            let base = osc_base(osc);
            self.osc_layouts[osc] = UnisonLayout::compute(
                self.params.at(base + O_UNISON).round().max(1.0) as usize,
                self.params.at(base + O_DETUNE),
                self.params.at(base + O_BLEND),
                self.params.at(base + O_WIDTH),
                UnisonStack::from_param(self.params.at(base + O_STACK)),
            );
        }

        let env_settings: [EnvSettings; SYNTH_ENV_COUNT] = std::array::from_fn(|e| {
            let b = ENV_BASE + e as u32 * ENV_STRIDE;
            EnvSettings {
                delay: self.params.at(b + E_DELAY),
                attack: self.params.at(b + E_ATTACK),
                hold: self.params.at(b + E_HOLD),
                decay: self.params.at(b + E_DECAY),
                sustain: self.params.at(b + E_SUSTAIN),
                release: self.params.at(b + E_RELEASE),
                attack_curve: self.params.at(b + E_ATTACK_CURVE),
                decay_curve: self.params.at(b + E_DECAY_CURVE),
                release_curve: self.params.at(b + E_RELEASE_CURVE),
            }
        });
        for voice in &mut self.voices {
            for (env, settings) in voice.envelopes.iter_mut().zip(env_settings) {
                env.set_settings(settings);
            }
        }
    }

    #[inline]
    fn effective(&self, id: u32) -> f32 {
        let idx = id as usize;
        let offset = self.mod_offsets[idx];
        let base = self.params.at(id);
        if offset.abs() <= 1e-6 {
            return base;
        }
        let desc = &self.params.descriptors()[idx];
        let norm = (desc.normalize(base) + offset).clamp(0.0, 1.0);
        desc.denormalize(norm)
    }

    fn osc_phase_params(&self) -> ([f32; SYNTH_OSC_COUNT], [f32; SYNTH_OSC_COUNT]) {
        let mut base_p = [0.0; SYNTH_OSC_COUNT];
        let mut rand_p = [0.0; SYNTH_OSC_COUNT];
        for i in 0..SYNTH_OSC_COUNT {
            let b = osc_base(i);
            base_p[i] = self.params.at(b + O_PHASE);
            rand_p[i] = self.params.at(b + O_PHASE_RAND);
        }
        (base_p, rand_p)
    }

    fn target_frequency(&self, pitch: f32) -> f32 {
        let bend_semi = self.bend_norm * self.params.at(P_BEND_RANGE);
        pitch_to_hz(pitch + bend_semi).min(0.5 * self.sample_rate)
    }

    fn push_held_key(&mut self, key: u8, pitch: f32) {
        self.remove_held_key(key);
        if self.held_len < self.held_keys.len() {
            self.held_keys[self.held_len] = key;
            self.held_pitches[self.held_len] = pitch;
            self.held_len += 1;
        }
    }

    fn remove_held_key(&mut self, key: u8) {
        if let Some(pos) = self.held_keys[..self.held_len]
            .iter()
            .position(|&k| k == key)
        {
            for i in pos..self.held_len - 1 {
                self.held_keys[i] = self.held_keys[i + 1];
                self.held_pitches[i] = self.held_pitches[i + 1];
            }
            self.held_len -= 1;
        }
    }

    fn note_on(&mut self, key: u8, pitch: f32, velocity: f32) {
        if self.voices.is_empty() {
            return;
        }
        let velocity = finite_or(velocity, 1.0).clamp(0.0, 1.0);
        let pitch = sounding_pitch(key, pitch);
        let mode = VoiceMode::from_param(self.params.at(P_VOICE_MODE));
        let glide_always = self.params.at(P_GLIDE_ALWAYS) >= 0.5;
        let had_held = self.held_len > 0;
        self.push_held_key(key, pitch);

        let lfo_modes: [LfoMode; SYNTH_LFO_COUNT] = std::array::from_fn(|i| {
            LfoMode::from_param(self.params.at(LFO_BASE + i as u32 * LFO_STRIDE + L_MODE))
        });
        let (osc_phase, osc_rand) = self.osc_phase_params();

        if matches!(mode, VoiceMode::Mono | VoiceMode::Legato) {
            for idx in 1..self.voices.len() {
                self.voices[idx].envelopes[0].release();
                self.allocator.release(idx);
            }
            let target = self.target_frequency(pitch);
            let start = if self.glide_coeff < 1.0 && (glide_always || had_held) {
                self.voices[0].frequency
            } else {
                target
            };
            let was_active = self.voices[0].envelopes[0].is_active();
            let retrigger = !(mode == VoiceMode::Legato && had_held && was_active);
            let voice = &mut self.voices[0];
            if !was_active {
                voice.restart_phases(osc_phase, osc_rand);
            }
            voice.pitch = pitch;
            voice.velocity = velocity;
            voice.frequency = start;
            if retrigger {
                for env in &mut voice.envelopes {
                    env.trigger();
                }
                for (lfo_idx, lfo) in voice.lfos.iter_mut().enumerate() {
                    lfo.trigger(lfo_modes[lfo_idx], &self.compiled_patch.lfo_shapes[lfo_idx]);
                }
            }
            if !self.allocator.retarget(0, key, velocity) {
                let _ = self.allocator.note_on(key, velocity);
            }
            self.last_voice = Some(0);
            return;
        }

        let poly_cap = (self.params.at(P_POLYPHONY).round() as usize).clamp(1, self.voices.len());
        if self.allocator.active_count() >= poly_cap {
            for idx in poly_cap..self.voices.len() {
                self.voices[idx].envelopes[0].release();
                self.allocator.release(idx);
            }
        }
        let Some(assignment) = self.allocator.note_on(key, velocity) else {
            return;
        };
        let target = self.target_frequency(pitch);
        let start = if self.glide_coeff < 1.0 && (glide_always || had_held) {
            self.last_voice
                .and_then(|idx| self.voices.get(idx))
                .map_or(target, |v| v.frequency)
        } else {
            target
        };
        let Some(voice) = self.voices.get_mut(assignment.index) else {
            return;
        };
        if !assignment.stolen {
            voice.restart_phases(osc_phase, osc_rand);
        }
        voice.pitch = pitch;
        voice.velocity = velocity;
        voice.frequency = start;
        for env in &mut voice.envelopes {
            env.trigger();
        }
        for (lfo_idx, lfo) in voice.lfos.iter_mut().enumerate() {
            lfo.trigger(lfo_modes[lfo_idx], &self.compiled_patch.lfo_shapes[lfo_idx]);
        }
        self.last_voice = Some(assignment.index);
    }

    fn note_off(&mut self, key: u8) {
        self.remove_held_key(key);
        let mode = VoiceMode::from_param(self.params.at(P_VOICE_MODE));
        if matches!(mode, VoiceMode::Mono | VoiceMode::Legato) && !self.voices.is_empty() {
            if self.held_len > 0 {
                let fallback_pitch = self.held_pitches[self.held_len - 1];
                self.voices[0].pitch = fallback_pitch;
                if self.glide_coeff >= 1.0 {
                    self.voices[0].frequency = self.target_frequency(fallback_pitch);
                }
                return;
            }
            for env in &mut self.voices[0].envelopes {
                env.release();
            }
            let _ = self.allocator.release_all();
            return;
        }
        for index in self.allocator.note_off(key) {
            if let Some(voice) = self.voices.get_mut(index) {
                for env in &mut voice.envelopes {
                    env.release();
                }
            }
        }
    }

    /// Evaluates modulation matrix once for post-voice-sum FX parameters using the newest active
    /// voice's modulators (or global Macros / MIDI controllers when idle) and runs the FX rack.
    fn process_fx_rack(&mut self, out: &mut AudioBuffer, ctx: &ProcessContext) {
        let enabled: [bool; FX_SLOT_COUNT] = [
            self.params.at(P_FX_DIST_ENABLE) >= 0.5,
            self.params.at(P_FX_DIM_ENABLE) >= 0.5,
            self.params.at(P_FX_PHASER_ENABLE) >= 0.5,
            self.params.at(P_FX_FLANGER_ENABLE) >= 0.5,
            self.params.at(P_FX_CHORUS_ENABLE) >= 0.5,
            self.params.at(P_FX_DELAY_ENABLE) >= 0.5,
            self.params.at(P_FX_REVERB_ENABLE) >= 0.5,
            self.params.at(P_FX_OTT_ENABLE) >= 0.5,
        ];
        if !enabled.iter().any(|&on| on) {
            return;
        }

        let voices = &self.voices;
        let rep = recent_voices(&self.allocator, |idx| voices[idx].envelopes[0].is_active())[0];
        let sources = match rep {
            Some(idx) => self.voices[idx].last_sources,
            None => {
                let mut s = [0.0f32; ModSource::COUNT];
                s[ModSource::Macro1.index()] = self.params.at(P_MACRO_1);
                s[ModSource::Macro2.index()] = self.params.at(P_MACRO_2);
                s[ModSource::Macro3.index()] = self.params.at(P_MACRO_3);
                s[ModSource::Macro4.index()] = self.params.at(P_MACRO_4);
                s[ModSource::ModWheel.index()] = self.mod_wheel;
                s[ModSource::Expression.index()] = self.expression;
                s[ModSource::PitchBend.index()] = self.bend_norm;
                s
            }
        };
        let compiled = Arc::clone(&self.compiled_patch);
        let mut slot_out = [0.0f32; MAX_MOD_ROUTES];
        compiled.evaluate(&sources, &mut self.mod_offsets, &mut slot_out);

        let fx_params = FxRackParams {
            enabled,
            dist_mode: self.params.at(P_FX_DIST_MODE),
            dist_drive_db: self.effective(P_FX_DIST_DRIVE),
            dist_mix: self.effective(P_FX_DIST_MIX),
            dim_detune: self.effective(P_FX_DIM_DETUNE),
            dim_hyper_mix: self.effective(P_FX_DIM_HYPER_MIX),
            dim_size: self.effective(P_FX_DIM_SIZE),
            dim_mix: self.effective(P_FX_DIM_MIX),
            phaser_rate: self.effective(P_FX_PHASER_RATE),
            phaser_depth: self.effective(P_FX_PHASER_DEPTH),
            phaser_center: self.effective(P_FX_PHASER_CENTER),
            phaser_feedback: self.effective(P_FX_PHASER_FEEDBACK),
            phaser_mix: self.effective(P_FX_PHASER_MIX),
            flanger_rate: self.effective(P_FX_FLANGER_RATE),
            flanger_depth: self.effective(P_FX_FLANGER_DEPTH),
            flanger_feedback: self.effective(P_FX_FLANGER_FEEDBACK),
            flanger_mix: self.effective(P_FX_FLANGER_MIX),
            chorus_rate: self.effective(P_FX_CHORUS_RATE),
            chorus_depth: self.effective(P_FX_CHORUS_DEPTH),
            chorus_mix: self.effective(P_FX_CHORUS_MIX),
            delay_time_ms: self.effective(P_FX_DELAY_TIME),
            delay_feedback: self.effective(P_FX_DELAY_FEEDBACK),
            delay_mix: self.effective(P_FX_DELAY_MIX),
            reverb_size: self.effective(P_FX_REVERB_SIZE),
            reverb_damping: self.effective(P_FX_REVERB_DAMPING),
            reverb_mix: self.effective(P_FX_REVERB_MIX),
            ott_depth: self.effective(P_FX_OTT_DEPTH),
            ott_upward: self.effective(P_FX_OTT_UPWARD),
            ott_downward: self.effective(P_FX_OTT_DOWNWARD),
            ott_time: self.effective(P_FX_OTT_TIME),
        };
        self.fx_rack
            .process(out, ctx, &compiled.fx_order, &fx_params);
    }

    fn publish_telemetry(&mut self, block_frames: usize) {
        let watch_motion = self.observer.due(block_frames, self.sample_rate);
        let watch_synth = self.synth_capture.is_watched();
        if !watch_motion && !watch_synth {
            return;
        }
        let Some(tables) = self.tables else {
            return;
        };

        let voices = &self.voices;
        let selected = recent_voices(&self.allocator, |idx| voices[idx].envelopes[0].is_active());
        let rep_idx = selected[0];
        let mut wave_cycle = [0.0f32; SYNTH_WAVE_POINTS];
        let active_osc = (0..SYNTH_OSC_COUNT)
            .find(|&i| self.params.at(osc_base(i) + O_ENABLE) >= 0.5)
            .unwrap_or(0);
        let table_idx = self
            .params
            .at(osc_base(active_osc) + O_TABLE)
            .round()
            .max(0.0) as usize;
        let pos = rep_idx.map_or_else(
            || self.params.at(osc_base(active_osc) + O_POSITION),
            |idx| self.voices[idx].last_osc_pos[active_osc],
        );
        let warp_mode = WarpMode::from_param(self.params.at(osc_base(active_osc) + O_WARP_MODE));
        let warp_amt = rep_idx.map_or_else(
            || self.params.at(osc_base(active_osc) + O_WARP),
            |idx| self.voices[idx].last_osc_warp[active_osc],
        );
        let spec_mode = SpectralWarpMode::from_param(
            self.params
                .at(SPEC_BASE + active_osc as u32 * SPEC_STRIDE + S_MODE),
        );
        let spec_amt = self
            .params
            .at(SPEC_BASE + active_osc as u32 * SPEC_STRIDE + S_AMOUNT);
        let table = tables.get(table_idx);
        if spec_mode != SpectralWarpMode::Off && spec_amt > 1e-4 {
            let mut spec_buf = [0.0f32; SPEC_SIZE + 1];
            self.spectral
                .render_cycle(table, pos, spec_mode, spec_amt, 0.02, &mut spec_buf);
            for (i, sample) in wave_cycle.iter_mut().enumerate() {
                let phase = i as f32 / SYNTH_WAVE_POINTS as f32;
                *sample = render_warped_with(
                    |p| read_spectral_cycle(&spec_buf, p),
                    phase,
                    warp_mode,
                    warp_amt,
                    0.0,
                    0.02,
                );
            }
        } else {
            let reader = table.reader(pos, 0.02);
            for (i, sample) in wave_cycle.iter_mut().enumerate() {
                let phase = i as f32 / SYNTH_WAVE_POINTS as f32;
                *sample = render_warped(&reader, phase, warp_mode, warp_amt, 0.0, 0.02);
            }
        }

        if watch_synth {
            let mut frame = SynthFrame {
                active_voices: self.allocator.active_count(),
                wave_preview: wave_cycle,
                ..SynthFrame::default()
            };
            if let Some(idx) = rep_idx {
                let v = &self.voices[idx];
                frame.osc_position = v.last_osc_pos;
                frame.osc_warp = v.last_osc_warp;
                frame.osc_level = v.last_osc_level;
                frame.env_level = std::array::from_fn(|i| v.envelopes[i].level());
                frame.lfo_phase = std::array::from_fn(|i| v.lfos[i].phase());
                frame.lfo_value = std::array::from_fn(|i| {
                    self.compiled_patch.lfo_shapes[i].sample(v.lfos[i].phase())
                });
                frame.random_value = std::array::from_fn(|i| v.randoms[i].value());
                frame.filter_cutoff_hz = v.last_cutoff;
                frame.filter_resonance = v.last_resonance;
                frame.mod_outputs = v.last_mod_slots;
            } else {
                for i in 0..SYNTH_OSC_COUNT {
                    let b = osc_base(i);
                    frame.osc_position[i] = self.params.at(b + O_POSITION);
                    frame.osc_warp[i] = self.params.at(b + O_WARP);
                    frame.osc_level[i] = self.params.at(b + O_LEVEL);
                }
                frame.filter_cutoff_hz = [self.params.at(P_F1_CUTOFF), self.params.at(P_F2_CUTOFF)];
                frame.filter_resonance = [
                    self.params.at(P_F1_RESONANCE),
                    self.params.at(P_F2_RESONANCE),
                ];
            }
            self.synth_capture.publish(&frame);
        }

        if watch_motion {
            let mut frame = MotionFrame {
                geometry: MotionGeometry::Oscillator,
                active: self.allocator.active_count(),
                expression: self.channel_volume * self.expression,
                ..MotionFrame::default()
            };
            for (observed, index) in frame.voices.iter_mut().zip(selected) {
                let Some(index) = index else {
                    break;
                };
                let voice = &self.voices[index];
                let level = voice.envelopes[0].level() * voice.velocity;
                harmonics(&wave_cycle, &mut observed.modes);
                for (dst, &src) in observed
                    .points
                    .iter_mut()
                    .take(MOTION_POINTS)
                    .zip(&wave_cycle)
                {
                    *dst = src * level;
                }
                observed.pitch = voice.pitch + self.bend_norm * self.params.at(P_BEND_RANGE);
                observed.level = level;
                observed.excitation = voice.last_cutoff[0];
                observed.held = self
                    .allocator
                    .slot(index)
                    .is_some_and(|slot| slot.state == VoiceState::Held);
            }
            self.observer.publish(&frame);
        }
    }
}

/// Evaluates one sample of the sub oscillator at `phase` (`0..1`).
#[inline]
fn sample_sub(shape: usize, phase: f32) -> f32 {
    let p = phase - phase.floor();
    match shape {
        1 => 1.0 - 4.0 * (p - 0.5).abs(),
        2 => 2.0 * p - 1.0,
        3 => {
            if p < 0.5 {
                0.85
            } else {
                -0.85
            }
        }
        4 => {
            if p < 0.25 {
                0.9
            } else {
                -0.3
            }
        }
        _ => fast_sine(p),
    }
}

impl Parameterized for Prism {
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

    fn save_state(&self) -> PluginState {
        PluginState {
            params: self
                .parameters()
                .iter()
                .map(|p| (p.key.to_string(), self.param(p.id)))
                .collect(),
            extra: self.patch.to_extra(),
        }
    }

    fn load_state(&mut self, state: &PluginState) {
        for (key, value) in &state.params {
            self.set_param_by_key(key, *value);
        }
        if !state.extra.is_null() {
            let patch = PrismPatch::from_extra(&state.extra);
            self.set_patch(patch);
        }
    }
}

impl SegmentRenderer for Prism {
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
                self.held_len = 0;
                for index in self.allocator.release_all() {
                    if let Some(voice) = self.voices.get_mut(index) {
                        for env in &mut voice.envelopes {
                            env.release();
                        }
                    }
                }
            }
            NoteEvent::AllSoundOff { .. } => {
                self.held_len = 0;
                for index in self.allocator.release_all() {
                    if let Some(voice) = self.voices.get_mut(index) {
                        voice.envelopes[0].kill();
                    }
                }
                self.last_voice = None;
            }
            NoteEvent::PitchBend { semitones, .. } => {
                let range = self.params.at(P_BEND_RANGE).max(1.0);
                self.bend_norm = (finite_or(semitones, 0.0) / range).clamp(-1.0, 1.0);
            }
            NoteEvent::Controller { number, value, .. } => {
                let value = finite_or(value, 0.0).clamp(0.0, 1.0);
                if number == 7 {
                    self.channel_volume = value * value;
                } else if number == CC_MODULATION {
                    self.mod_wheel = value;
                } else if number == CC_EXPRESSION {
                    self.expression = value;
                }
            }
        }
    }

    fn render_segment(&mut self, out: &mut AudioBuffer, start: usize, end: usize) {
        let Some((first, rest)) = out.channels_mut().split_first_mut() else {
            return;
        };
        let Some(left) = first.get_mut(start..end) else {
            return;
        };
        let mut right = rest
            .first_mut()
            .and_then(|channel| channel.get_mut(start..end));
        left.fill(0.0);
        if let Some(right) = right.as_deref_mut() {
            right.fill(0.0);
        }
        let Some(tables) = self.tables else {
            return;
        };

        let rate = self.sample_rate.max(1.0);
        let nyquist = 0.5 * rate;
        let (min_cut, max_cut) = cutoff_bounds(rate);
        let bpm = self.bpm;
        let master_gain = self.output_gain * self.channel_volume * self.expression;

        let osc_enabled: [bool; SYNTH_OSC_COUNT] =
            std::array::from_fn(|i| self.params.at(osc_base(i) + O_ENABLE) >= 0.5);
        let osc_table_idx: [usize; SYNTH_OSC_COUNT] = std::array::from_fn(|i| {
            self.params.at(osc_base(i) + O_TABLE).round().max(0.0) as usize
        });
        let osc_warp_mode: [WarpMode; SYNTH_OSC_COUNT] = std::array::from_fn(|i| {
            WarpMode::from_param(self.params.at(osc_base(i) + O_WARP_MODE))
        });
        let osc_spec_mode: [SpectralWarpMode; SYNTH_OSC_COUNT] = std::array::from_fn(|i| {
            SpectralWarpMode::from_param(
                self.params.at(SPEC_BASE + i as u32 * SPEC_STRIDE + S_MODE),
            )
        });

        let sub_enabled = self.params.at(P_SUB_ENABLE) >= 0.5;
        let sub_shape = self.params.at(P_SUB_SHAPE).round().max(0.0) as usize;
        let sub_octave = self.params.at(P_SUB_OCTAVE).round();
        let sub_direct = self.params.at(P_SUB_DIRECT) >= 0.5;

        let noise_enabled = self.params.at(P_NOISE_ENABLE) >= 0.5;
        let noise_type = self.params.at(P_NOISE_TYPE).round().max(0.0) as usize;

        let f1_enabled = self.params.at(P_F1_ENABLE) >= 0.5;
        let f1_model = FilterModel::from_param(self.params.at(P_F1_MODEL));
        let f1_four_pole = self.params.at(P_F1_SLOPE) >= 0.5;

        let f2_enabled = self.params.at(P_F2_ENABLE) >= 0.5;
        let f2_model = FilterModel::from_param(self.params.at(P_F2_MODEL));
        let f2_four_pole = self.params.at(P_F2_SLOPE) >= 0.5;

        let routing = FilterRouting::from_param(self.params.at(P_FILTER_ROUTING));

        let lfo_modes: [LfoMode; SYNTH_LFO_COUNT] = std::array::from_fn(|i| {
            LfoMode::from_param(self.params.at(LFO_BASE + i as u32 * LFO_STRIDE + L_MODE))
        });
        let rand_modes: [RandomMode; SYNTH_RANDOM_COUNT] = std::array::from_fn(|i| {
            RandomMode::from_param(self.params.at(RAND_BASE + i as u32 * RAND_STRIDE + R_MODE))
        });
        let macros = [
            self.params.at(P_MACRO_1),
            self.params.at(P_MACRO_2),
            self.params.at(P_MACRO_3),
            self.params.at(P_MACRO_4),
        ];

        let compiled = Arc::clone(&self.compiled_patch);
        let seg_len = end - start;
        let active_mask = self.allocator.active_mask();

        for voice_idx in active_mask {
            let mut offset = 0usize;
            while offset < seg_len {
                let chunk = (seg_len - offset).min(CONTROL_BLOCK);
                let dt = chunk as f32 / rate;
                let block_song_seconds = self.song_seconds + offset as f64 / f64::from(rate);

                let (sources, target_freq) = {
                    let voice = &mut self.voices[voice_idx];
                    if !voice.envelopes[0].is_active() {
                        break;
                    }
                    let env1_lvl = voice.envelopes[0].level();
                    let env2_lvl = voice.envelopes[1].advance(chunk);
                    let env3_lvl = voice.envelopes[2].advance(chunk);

                    let mut lfo_vals = [0.0f32; SYNTH_LFO_COUNT];
                    for i in 0..SYNTH_LFO_COUNT {
                        let b = LFO_BASE + i as u32 * LFO_STRIDE;
                        let hz = lfo_rate_hz(
                            self.params.at(b + L_SYNC),
                            self.params.at(b + L_RATE),
                            bpm,
                        );
                        let smooth = self.params.at(b + L_SMOOTH);
                        lfo_vals[i] = voice.lfos[i].advance(
                            dt,
                            hz,
                            lfo_modes[i],
                            smooth,
                            &compiled.lfo_shapes[i],
                            block_song_seconds,
                        );
                    }
                    let mut rand_vals = [0.0f32; SYNTH_RANDOM_COUNT];
                    for i in 0..SYNTH_RANDOM_COUNT {
                        let b = RAND_BASE + i as u32 * RAND_STRIDE;
                        let hz = lfo_rate_hz(
                            self.params.at(b + R_SYNC),
                            self.params.at(b + R_RATE),
                            bpm,
                        );
                        rand_vals[i] = voice.randoms[i].advance(dt, hz, rand_modes[i]);
                    }

                    let mut s = [0.0f32; ModSource::COUNT];
                    s[ModSource::Env1.index()] = env1_lvl;
                    s[ModSource::Env2.index()] = env2_lvl;
                    s[ModSource::Env3.index()] = env3_lvl;
                    for i in 0..SYNTH_LFO_COUNT {
                        s[ModSource::Lfo1.index() + i] = lfo_vals[i];
                    }
                    s[ModSource::Random1.index()] = rand_vals[0];
                    s[ModSource::Random2.index()] = rand_vals[1];
                    for i in 0..4 {
                        s[ModSource::Macro1.index() + i] = macros[i];
                    }
                    s[ModSource::Velocity.index()] = voice.velocity;
                    s[ModSource::Note.index()] =
                        ((voice.pitch - KEY_TRACK_CENTRE) / 60.0).clamp(-1.0, 1.0);
                    s[ModSource::ModWheel.index()] = self.mod_wheel;
                    s[ModSource::Expression.index()] = self.expression;
                    s[ModSource::PitchBend.index()] = self.bend_norm;
                    s[ModSource::NoteRandom.index()] = voice.note_random;

                    let bend_semi = self.bend_norm * self.params.at(P_BEND_RANGE);
                    let freq = pitch_to_hz(voice.pitch + bend_semi).min(nyquist);
                    (s, freq)
                };

                let mut slot_out = [0.0f32; MAX_MOD_ROUTES];
                compiled.evaluate(&sources, &mut self.mod_offsets, &mut slot_out);

                let mut osc_pos = [0.0f32; SYNTH_OSC_COUNT];
                let mut osc_warp = [0.0f32; SYNTH_OSC_COUNT];
                let mut osc_spec_amt = [0.0f32; SYNTH_OSC_COUNT];
                let mut osc_use_spec = [false; SYNTH_OSC_COUNT];
                let mut osc_level = [0.0f32; SYNTH_OSC_COUNT];
                let mut osc_pan_lr = [(1.0f32, 1.0f32); SYNTH_OSC_COUNT];
                let mut osc_pitch_mult = [1.0f32; SYNTH_OSC_COUNT];
                let mut osc_layouts = self.osc_layouts;

                let voice_hz_est = self.voices[voice_idx].frequency;
                for i in 0..SYNTH_OSC_COUNT {
                    if !osc_enabled[i] {
                        continue;
                    }
                    let b = osc_base(i);
                    osc_pos[i] = self.effective(b + O_POSITION);
                    osc_warp[i] = self.effective(b + O_WARP);
                    osc_spec_amt[i] = self.effective(SPEC_BASE + i as u32 * SPEC_STRIDE + S_AMOUNT);
                    osc_level[i] = self.effective(b + O_LEVEL);
                    osc_pan_lr[i] = pan_gains(self.effective(b + O_PAN));
                    let semi = self.params.at(b + O_OCTAVE).round() * 12.0
                        + self.params.at(b + O_SEMITONE).round()
                        + self.effective(b + O_FINE);
                    osc_pitch_mult[i] = (semi / 12.0).exp2();
                    if self.mod_offsets[(b + O_DETUNE) as usize].abs() > 1e-5
                        || self.mod_offsets[(b + O_BLEND) as usize].abs() > 1e-5
                        || self.mod_offsets[(b + O_WIDTH) as usize].abs() > 1e-5
                    {
                        osc_layouts[i] = UnisonLayout::compute(
                            self.params.at(b + O_UNISON).round().max(1.0) as usize,
                            self.effective(b + O_DETUNE),
                            self.effective(b + O_BLEND),
                            self.effective(b + O_WIDTH),
                            UnisonStack::from_param(self.params.at(b + O_STACK)),
                        );
                    }
                    // Synthesise frequency-domain spectrally warped cycle once per control block.
                    if osc_spec_mode[i] != SpectralWarpMode::Off && osc_spec_amt[i] > 1e-4 {
                        let reach = (voice_hz_est * osc_pitch_mult[i] / nyquist)
                            * osc_layouts[i].top_ratio
                            * bandwidth_stretch(osc_warp_mode[i], osc_warp[i]);
                        let table = compiled.custom_tables[i]
                            .as_deref()
                            .unwrap_or_else(|| tables.get(osc_table_idx[i]));
                        self.spectral.render_cycle(
                            table,
                            osc_pos[i],
                            osc_spec_mode[i],
                            osc_spec_amt[i],
                            reach,
                            &mut self.spec_cycles[i],
                        );
                        osc_use_spec[i] = true;
                    }
                }

                let sub_level = if sub_enabled {
                    self.effective(P_SUB_LEVEL)
                } else {
                    0.0
                };
                let sub_pan = pan_gains(self.effective(P_SUB_PAN));
                let sub_mult = sub_octave.exp2();

                let noise_level = if noise_enabled {
                    self.effective(P_NOISE_LEVEL)
                } else {
                    0.0
                };
                let noise_pitch = self.effective(P_NOISE_PITCH);
                let noise_pan = pan_gains(self.effective(P_NOISE_PAN));

                let voice_pitch = self.voices[voice_idx].pitch;
                let f1_kt = self.effective(P_F1_KEY_TRACK);
                let f1_cutoff = (self.effective(P_F1_CUTOFF)
                    * (f1_kt * (voice_pitch - KEY_TRACK_CENTRE) / 12.0).exp2())
                .clamp(min_cut, max_cut);
                let f1_res = self.effective(P_F1_RESONANCE);
                let f1_params = MultiFilterParams {
                    model: f1_model,
                    cutoff_hz: f1_cutoff,
                    resonance: f1_res,
                    morph: self.effective(P_F1_MORPH),
                    four_pole: f1_four_pole,
                    drive: self.effective(P_F1_DRIVE),
                    mix: self.effective(P_F1_MIX),
                    sample_rate: rate,
                };

                let f2_kt = self.effective(P_F2_KEY_TRACK);
                let f2_cutoff = (self.effective(P_F2_CUTOFF)
                    * (f2_kt * (voice_pitch - KEY_TRACK_CENTRE) / 12.0).exp2())
                .clamp(min_cut, max_cut);
                let f2_res = self.effective(P_F2_RESONANCE);
                let f2_params = MultiFilterParams {
                    model: f2_model,
                    cutoff_hz: f2_cutoff,
                    resonance: f2_res,
                    morph: self.effective(P_F2_MORPH),
                    four_pole: f2_four_pole,
                    drive: self.effective(P_F2_DRIVE),
                    mix: self.effective(P_F2_MIX),
                    sample_rate: rate,
                };

                let voice = &mut self.voices[voice_idx];
                voice.last_osc_pos = osc_pos;
                voice.last_osc_warp = osc_warp;
                voice.last_osc_level = osc_level;
                voice.last_cutoff = [f1_cutoff, f2_cutoff];
                voice.last_resonance = [f1_res, f2_res];
                voice.last_mod_slots = slot_out;
                voice.last_sources = sources;

                let glide_coeff = self.glide_coeff;
                let dc_pole = self.dc_pole;
                let spec_cycles = &*self.spec_cycles;

                for sample_offset in 0..chunk {
                    let frame_idx = offset + sample_offset;
                    let amp_env = voice.envelopes[0].process();
                    if amp_env <= 0.0 && !voice.envelopes[0].is_active() {
                        break;
                    }
                    voice.frequency += (target_freq - voice.frequency) * glide_coeff;
                    let base_hz = voice.frequency;

                    let sub_sample = if sub_enabled && sub_level > 0.0 {
                        let s = sample_sub(sub_shape, voice.sub_phase);
                        voice.sub_phase += (base_hz * sub_mult) / rate;
                        voice.sub_phase -= voice.sub_phase.floor();
                        s
                    } else {
                        0.0
                    };
                    let noise_sample = if noise_enabled && noise_level > 0.0 {
                        voice.next_noise(noise_type, noise_pitch, rate)
                    } else {
                        0.0
                    };

                    let prev_osc = [
                        voice.oscs[0].last_mono,
                        voice.oscs[1].last_mono,
                        voice.oscs[2].last_mono,
                    ];

                    // Bus A feeds Filter 1 in Split mode (OSC 1 + OSC 2); Bus B feeds Filter 2 (OSC 3 + Noise).
                    let mut bus_a = [0.0f32; 2];
                    let mut bus_b = [0.0f32; 2];

                    for i in 0..SYNTH_OSC_COUNT {
                        if !osc_enabled[i] || osc_level[i] <= 0.0 {
                            voice.oscs[i].last_mono = 0.0;
                            continue;
                        }
                        let osc_hz = base_hz * osc_pitch_mult[i];
                        let reach = osc_hz / nyquist;
                        let aud = nyquist_gain(reach);
                        if aud <= 0.0 {
                            voice.oscs[i].last_mono = 0.0;
                            continue;
                        }
                        let mode = osc_warp_mode[i];
                        let warp_amt = osc_warp[i];
                        let stretch = bandwidth_stretch(mode, warp_amt);
                        let layout = &osc_layouts[i];
                        let mod_signal = match mode {
                            WarpMode::FmNext | WarpMode::AmNext | WarpMode::RmNext => {
                                prev_osc[(i + 1) % SYNTH_OSC_COUNT]
                            }
                            WarpMode::FmSub => sub_sample,
                            WarpMode::FmNoise => noise_sample,
                            _ => 0.0,
                        };

                        let mut osc_l = 0.0f32;
                        let mut osc_r = 0.0f32;
                        let base_step = osc_hz / rate;
                        if osc_use_spec[i] {
                            let cycle = &spec_cycles[i];
                            for slot in 0..layout.count {
                                let phase = voice.oscs[i].phases[slot];
                                let s = render_warped_with(
                                    |p| read_spectral_cycle(cycle, p),
                                    phase,
                                    mode,
                                    warp_amt,
                                    mod_signal,
                                    reach,
                                );
                                let (gl, gr) = layout.gains[slot];
                                osc_l += s * gl;
                                osc_r += s * gr;
                                let next_p = phase + base_step * layout.ratios[slot];
                                voice.oscs[i].phases[slot] = next_p - next_p.floor();
                            }
                        } else {
                            let table = compiled.custom_tables[i]
                                .as_deref()
                                .unwrap_or_else(|| tables.get(osc_table_idx[i]));
                            let reader =
                                table.reader(osc_pos[i], reach * layout.top_ratio * stretch);
                            for slot in 0..layout.count {
                                let phase = voice.oscs[i].phases[slot];
                                let s = render_warped(
                                    &reader, phase, mode, warp_amt, mod_signal, reach,
                                );
                                let (gl, gr) = layout.gains[slot];
                                osc_l += s * gl;
                                osc_r += s * gr;
                                let next_p = phase + base_step * layout.ratios[slot];
                                voice.oscs[i].phases[slot] = next_p - next_p.floor();
                            }
                        }
                        let lvl = osc_level[i] * aud;
                        voice.oscs[i].last_mono = 0.5 * (osc_l + osc_r);
                        let (pl, pr) = osc_pan_lr[i];
                        let dst = if routing == FilterRouting::Split && i == 2 {
                            &mut bus_b
                        } else {
                            &mut bus_a
                        };
                        dst[0] += osc_l * pl * lvl;
                        dst[1] += osc_r * pr * lvl;
                    }

                    if noise_enabled && noise_level > 0.0 {
                        let dst = if routing == FilterRouting::Split {
                            &mut bus_b
                        } else {
                            &mut bus_a
                        };
                        dst[0] += noise_sample * noise_pan.0 * noise_level;
                        dst[1] += noise_sample * noise_pan.1 * noise_level;
                    }
                    if sub_enabled && !sub_direct && sub_level > 0.0 {
                        bus_a[0] += sub_sample * sub_pan.0 * sub_level;
                        bus_a[1] += sub_sample * sub_pan.1 * sub_level;
                    }

                    // Route through Filter 1 and Filter 2 according to Serial / Parallel / Split.
                    let (mut mix_l, mut mix_r) = match routing {
                        FilterRouting::Serial => {
                            let mut l = voice.dc[0].process(bus_a[0], dc_pole);
                            let mut r = voice.dc[1].process(bus_a[1], dc_pole);
                            if f1_enabled {
                                l = voice.filter1[0].process(l, f1_params);
                                r = voice.filter1[1].process(r, f1_params);
                            }
                            if f2_enabled {
                                l = voice.filter2[0].process(l, f2_params);
                                r = voice.filter2[1].process(r, f2_params);
                            }
                            (l, r)
                        }
                        FilterRouting::Parallel => {
                            let l_in = voice.dc[0].process(bus_a[0], dc_pole);
                            let r_in = voice.dc[1].process(bus_a[1], dc_pole);
                            match (f1_enabled, f2_enabled) {
                                (true, true) => {
                                    let l1 = voice.filter1[0].process(l_in, f1_params);
                                    let r1 = voice.filter1[1].process(r_in, f1_params);
                                    let l2 = voice.filter2[0].process(l_in, f2_params);
                                    let r2 = voice.filter2[1].process(r_in, f2_params);
                                    (0.5 * (l1 + l2), 0.5 * (r1 + r2))
                                }
                                (true, false) => (
                                    voice.filter1[0].process(l_in, f1_params),
                                    voice.filter1[1].process(r_in, f1_params),
                                ),
                                (false, true) => (
                                    voice.filter2[0].process(l_in, f2_params),
                                    voice.filter2[1].process(r_in, f2_params),
                                ),
                                (false, false) => (l_in, r_in),
                            }
                        }
                        FilterRouting::Split => {
                            let mut l1 = voice.dc[0].process(bus_a[0], dc_pole);
                            let mut r1 = voice.dc[1].process(bus_a[1], dc_pole);
                            if f1_enabled {
                                l1 = voice.filter1[0].process(l1, f1_params);
                                r1 = voice.filter1[1].process(r1, f1_params);
                            }
                            let (l2, r2) = if f2_enabled {
                                (
                                    voice.filter2[0].process(bus_b[0], f2_params),
                                    voice.filter2[1].process(bus_b[1], f2_params),
                                )
                            } else {
                                (bus_b[0], bus_b[1])
                            };
                            (l1 + l2, r1 + r2)
                        }
                    };

                    if sub_enabled && sub_direct && sub_level > 0.0 {
                        mix_l += sub_sample * sub_pan.0 * sub_level;
                        mix_r += sub_sample * sub_pan.1 * sub_level;
                    }

                    let gain = amp_env * voice.velocity * master_gain;
                    let out_l = mix_l * gain;
                    let out_r = mix_r * gain;

                    if let Some(right_buf) = right.as_deref_mut() {
                        left[frame_idx] += out_l;
                        right_buf[frame_idx] += out_r;
                    } else {
                        left[frame_idx] += 0.5 * (out_l + out_r);
                    }
                }

                offset += chunk;
            }

            let voice = &self.voices[voice_idx];
            if !voice.envelopes[0].is_active() {
                self.allocator.retire(voice_idx);
            } else {
                self.allocator
                    .set_level(voice_idx, voice.envelopes[0].level() * voice.velocity);
            }
        }

        self.song_seconds += seg_len as f64 / f64::from(rate);
        downmix_to_extra_channels(out, start, end);
    }
}

impl Instrument for Prism {
    fn motion_monitor(&self) -> Option<Arc<MotionMonitor>> {
        Some(self.observer.monitor())
    }

    fn synth_monitor(&self) -> Option<Arc<SynthMonitor>> {
        Some(self.synth_capture.monitor())
    }

    fn build_runtime_patch(&self, extra: &serde_json::Value) -> Option<RuntimePatch> {
        let patch = PrismPatch::from_extra(extra);
        Some(patch.compile_runtime(self.params.descriptors()))
    }

    fn apply_runtime_patch(&mut self, patch: RuntimePatch) -> Option<RuntimePatch> {
        match Arc::downcast::<CompiledPatch>(patch) {
            Ok(compiled) => {
                let previous = std::mem::replace(&mut self.compiled_patch, compiled);
                Some(previous)
            }
            Err(unmatched) => Some(unmatched),
        }
    }

    fn descriptor(&self) -> PluginDescriptor {
        PluginDescriptor::instrument(
            Self::ID,
            "Prism Synth",
            "Multi-oscillator wavetable synthesiser with spectral/time warping, dual multi-mode filters, modulation matrix and FX rack",
            PluginCategory::Synth,
        )
    }

    fn prepare(&mut self, ctx: &PrepareContext) {
        self.sample_rate = crate::sample_rate_f32(ctx.sample_rate);
        let tables = FactoryTables::shared();
        tables.warm_all();
        self.tables = Some(tables);

        self.fx_rack.prepare(ctx);
        self.allocator.prepare(MAX_PRISM_VOICES);
        self.voices.clear();
        self.voices.reserve(MAX_PRISM_VOICES);
        for index in 0..MAX_PRISM_VOICES {
            self.voices.push(PrismVoice::new(index, self.sample_rate));
        }
        self.held_len = 0;
        self.last_voice = None;
        self.song_seconds = 0.0;
        self.refresh();
    }

    fn reset(&mut self) {
        self.allocator.clear();
        for (index, voice) in self.voices.iter_mut().enumerate() {
            voice.reset_hard(index, self.sample_rate);
        }
        self.fx_rack.reset();
        self.held_len = 0;
        self.last_voice = None;
        self.song_seconds = 0.0;
        self.bend_norm = 0.0;
        self.mod_wheel = 0.0;
        self.expression = 1.0;
        self.channel_volume = 1.0;
        self.observer.reset(MotionGeometry::Oscillator);
        self.refresh();
    }

    fn process(&mut self, events: &[NoteEvent], out: &mut AudioBuffer, ctx: &ProcessContext) {
        self.bpm = if ctx.bpm.is_finite() && ctx.bpm > 1.0 {
            ctx.bpm as f32
        } else {
            DEFAULT_BPM
        };
        if ctx.sample_rate.is_finite() && ctx.sample_rate > 0.0 {
            self.song_seconds = ctx.playhead_samples as f64 / ctx.sample_rate;
        }
        render_segments(self, events, out, ctx.block_frames);
        self.process_fx_rack(out, ctx);
        self.publish_telemetry(ctx.block_frames);
    }

    fn active_voices(&self) -> usize {
        self.allocator.active_count()
    }
}

fn build_descriptors() -> Vec<ParamDescriptor> {
    let mut list = Vec::with_capacity(PARAM_COUNT);

    let choice = |id: u32,
                  key: &'static str,
                  name: &'static str,
                  choices: &'static [Cow<'static, str>],
                  default: f32| {
        ParamDescriptor::new(id, key, name, 0.0, (choices.len() - 1) as f32, default)
            .with_choices(choices)
    };
    let seconds = |id: u32, key: &'static str, name: &'static str, max: f32, default: f32| {
        ParamDescriptor::new(id, key, name, 0.0, max, default)
            .with_unit(ParamUnit::Seconds)
            .with_curve(ParamValueCurve::Power(3.0))
    };

    // OSC 1..3 (0..51)
    struct OscDefaults {
        prefix: &'static str,
        label: &'static str,
        enabled: bool,
        pos: f32,
        unison: f32,
        detune: f32,
        width: f32,
        level: f32,
    }
    let osc_specs: [OscDefaults; SYNTH_OSC_COUNT] = [
        OscDefaults {
            prefix: "osc1",
            label: "Osc 1",
            enabled: true,
            pos: 0.43,
            unison: 3.0,
            detune: 0.14,
            width: 0.70,
            level: 0.85,
        },
        OscDefaults {
            prefix: "osc2",
            label: "Osc 2",
            enabled: false,
            pos: 0.00,
            unison: 1.0,
            detune: 0.08,
            width: 0.50,
            level: 0.75,
        },
        OscDefaults {
            prefix: "osc3",
            label: "Osc 3",
            enabled: false,
            pos: 0.00,
            unison: 1.0,
            detune: 0.08,
            width: 0.50,
            level: 0.75,
        },
    ];
    for (idx, spec) in osc_specs.iter().enumerate() {
        let OscDefaults {
            prefix,
            label,
            enabled,
            pos,
            unison,
            detune,
            width,
            level,
        } = *spec;
        let b = osc_base(idx);
        let k = |suffix: &str| -> Cow<'static, str> { Cow::Owned(format!("{prefix}_{suffix}")) };
        let n = |suffix: &str| -> Cow<'static, str> { Cow::Owned(format!("{label} {suffix}")) };

        let mut push_desc =
            |mut d: ParamDescriptor, key: Cow<'static, str>, name: Cow<'static, str>| {
                d.key = key;
                d.name = name;
                list.push(d);
            };

        push_desc(
            ParamDescriptor::toggle(b + O_ENABLE, "", "", enabled),
            k("enable"),
            n("Enable"),
        );
        push_desc(
            choice(b + O_TABLE, "", "", FACTORY_TABLE_CHOICES, 0.0),
            k("table"),
            n("Wavetable"),
        );
        push_desc(
            ParamDescriptor::percent(b + O_POSITION, "", "", pos),
            k("position"),
            n("Position"),
        );
        push_desc(
            ParamDescriptor::new(b + O_OCTAVE, "", "", -4.0, 4.0, 0.0).with_steps(9),
            k("octave"),
            n("Octave"),
        );
        push_desc(
            ParamDescriptor::new(b + O_SEMITONE, "", "", -12.0, 12.0, 0.0)
                .with_unit(ParamUnit::Semitones)
                .with_steps(25),
            k("semitone"),
            n("Semitone"),
        );
        push_desc(
            ParamDescriptor::new(b + O_FINE, "", "", -1.0, 1.0, 0.0)
                .with_unit(ParamUnit::Semitones),
            k("fine"),
            n("Fine Tune"),
        );
        push_desc(
            ParamDescriptor::new(b + O_UNISON, "", "", 1.0, MAX_PRISM_UNISON as f32, unison)
                .with_steps(MAX_PRISM_UNISON as u32),
            k("unison"),
            n("Unison"),
        );
        push_desc(
            ParamDescriptor::new(b + O_DETUNE, "", "", 0.0, 2.0, detune)
                .with_unit(ParamUnit::Semitones)
                .with_curve(ParamValueCurve::Power(2.0)),
            k("detune"),
            n("Detune"),
        );
        push_desc(
            ParamDescriptor::percent(b + O_BLEND, "", "", 0.75),
            k("blend"),
            n("Unison Blend"),
        );
        push_desc(
            ParamDescriptor::percent(b + O_WIDTH, "", "", width),
            k("width"),
            n("Stereo Width"),
        );
        push_desc(
            ParamDescriptor::percent(b + O_PHASE, "", "", 0.0),
            k("phase"),
            n("Phase"),
        );
        push_desc(
            ParamDescriptor::percent(b + O_PHASE_RAND, "", "", 1.0),
            k("phase_rand"),
            n("Phase Random"),
        );
        push_desc(
            choice(b + O_STACK, "", "", UnisonStack::CHOICES, 0.0),
            k("stack"),
            n("Unison Stack"),
        );
        push_desc(
            choice(b + O_WARP_MODE, "", "", WarpMode::CHOICES, 0.0),
            k("warp_mode"),
            n("Warp Mode"),
        );
        push_desc(
            ParamDescriptor::percent(b + O_WARP, "", "", 0.0),
            k("warp"),
            n("Warp Amount"),
        );
        push_desc(
            ParamDescriptor::new(b + O_PAN, "", "", -1.0, 1.0, 0.0).with_unit(ParamUnit::Pan),
            k("pan"),
            n("Pan"),
        );
        push_desc(
            ParamDescriptor::percent(b + O_LEVEL, "", "", level),
            k("level"),
            n("Level"),
        );
    }

    // Sub oscillator (51..57)
    list.push(ParamDescriptor::toggle(
        P_SUB_ENABLE,
        "sub_enable",
        "Sub Enable",
        false,
    ));
    list.push(choice(
        P_SUB_SHAPE,
        "sub_shape",
        "Sub Shape",
        SUB_SHAPE_CHOICES,
        0.0,
    ));
    list.push(
        ParamDescriptor::new(P_SUB_OCTAVE, "sub_octave", "Sub Octave", -2.0, 2.0, -1.0)
            .with_steps(5),
    );
    list.push(ParamDescriptor::toggle(
        P_SUB_DIRECT,
        "sub_direct",
        "Sub Direct Out",
        true,
    ));
    list.push(
        ParamDescriptor::new(P_SUB_PAN, "sub_pan", "Sub Pan", -1.0, 1.0, 0.0)
            .with_unit(ParamUnit::Pan),
    );
    list.push(ParamDescriptor::percent(
        P_SUB_LEVEL,
        "sub_level",
        "Sub Level",
        0.5,
    ));

    // Noise oscillator (57..62)
    list.push(ParamDescriptor::toggle(
        P_NOISE_ENABLE,
        "noise_enable",
        "Noise Enable",
        false,
    ));
    list.push(choice(
        P_NOISE_TYPE,
        "noise_type",
        "Noise Type",
        NOISE_TYPE_CHOICES,
        0.0,
    ));
    list.push(ParamDescriptor::percent(
        P_NOISE_PITCH,
        "noise_pitch",
        "Noise Pitch",
        0.5,
    ));
    list.push(
        ParamDescriptor::new(P_NOISE_PAN, "noise_pan", "Noise Pan", -1.0, 1.0, 0.0)
            .with_unit(ParamUnit::Pan),
    );
    list.push(ParamDescriptor::percent(
        P_NOISE_LEVEL,
        "noise_level",
        "Noise Level",
        0.3,
    ));

    // Filter 1 base (62..69)
    list.push(ParamDescriptor::toggle(
        P_F1_ENABLE,
        "filter1_enable",
        "Filter 1 Enable",
        true,
    ));
    list.push(ParamDescriptor::hertz(
        P_F1_CUTOFF,
        "filter1_cutoff",
        "Filter 1 Cutoff",
        20.0,
        20_000.0,
        2_200.0,
    ));
    list.push(ParamDescriptor::percent(
        P_F1_RESONANCE,
        "filter1_resonance",
        "Filter 1 Resonance",
        0.15,
    ));
    list.push(ParamDescriptor::percent(
        P_F1_MORPH,
        "filter1_morph",
        "Filter 1 Morph",
        0.0,
    ));
    list.push(choice(
        P_F1_SLOPE,
        "filter1_slope",
        "Filter 1 Slope",
        FILTER_SLOPE_CHOICES,
        1.0,
    ));
    list.push(ParamDescriptor::percent(
        P_F1_DRIVE,
        "filter1_drive",
        "Filter 1 Drive",
        0.0,
    ));
    list.push(ParamDescriptor::percent(
        P_F1_KEY_TRACK,
        "filter1_key_track",
        "Filter 1 Key Track",
        0.4,
    ));

    // Envelopes 1..3 (69..96)
    let env_defaults: [(f32, f32, f32, f32); SYNTH_ENV_COUNT] = [
        (0.004, 0.6, 0.80, 0.30),
        (0.005, 0.8, 0.35, 0.35),
        (0.010, 0.4, 0.00, 0.20),
    ];
    for (idx, &(atk, dec, sus, rel)) in env_defaults.iter().enumerate() {
        let b = ENV_BASE + idx as u32 * ENV_STRIDE;
        let num = idx + 1;
        let mut add = |mut d: ParamDescriptor, key: String, name: String| {
            d.key = Cow::Owned(key);
            d.name = Cow::Owned(name);
            list.push(d);
        };
        add(
            seconds(b + E_DELAY, "", "", 2.0, 0.0),
            format!("env{num}_delay"),
            format!("Env {num} Delay"),
        );
        add(
            seconds(b + E_ATTACK, "", "", 8.0, atk),
            format!("env{num}_attack"),
            format!("Env {num} Attack"),
        );
        add(
            seconds(b + E_HOLD, "", "", 2.0, 0.0),
            format!("env{num}_hold"),
            format!("Env {num} Hold"),
        );
        add(
            seconds(b + E_DECAY, "", "", 10.0, dec),
            format!("env{num}_decay"),
            format!("Env {num} Decay"),
        );
        add(
            ParamDescriptor::percent(b + E_SUSTAIN, "", "", sus),
            format!("env{num}_sustain"),
            format!("Env {num} Sustain"),
        );
        add(
            seconds(b + E_RELEASE, "", "", 10.0, rel),
            format!("env{num}_release"),
            format!("Env {num} Release"),
        );
        add(
            ParamDescriptor::new(b + E_ATTACK_CURVE, "", "", -1.0, 1.0, 0.0),
            format!("env{num}_attack_curve"),
            format!("Env {num} Attack Curve"),
        );
        add(
            ParamDescriptor::new(b + E_DECAY_CURVE, "", "", -1.0, 1.0, -0.55),
            format!("env{num}_decay_curve"),
            format!("Env {num} Decay Curve"),
        );
        add(
            ParamDescriptor::new(b + E_RELEASE_CURVE, "", "", -1.0, 1.0, -0.55),
            format!("env{num}_release_curve"),
            format!("Env {num} Release Curve"),
        );
    }

    // LFOs 1..4 (96..112)
    let lfo_defaults: [(f32, f32); SYNTH_LFO_COUNT] =
        [(6.0, 2.0), (0.0, 5.5), (5.0, 1.0), (3.0, 0.5)];
    for (idx, &(sync, rate)) in lfo_defaults.iter().enumerate() {
        let b = LFO_BASE + idx as u32 * LFO_STRIDE;
        let num = idx + 1;
        let mut add = |mut d: ParamDescriptor, key: String, name: String| {
            d.key = Cow::Owned(key);
            d.name = Cow::Owned(name);
            list.push(d);
        };
        add(
            choice(b + L_SYNC, "", "", LFO_SYNC_CHOICES, sync),
            format!("lfo{num}_sync"),
            format!("LFO {num} Sync"),
        );
        add(
            ParamDescriptor::hertz(b + L_RATE, "", "", 0.02, 40.0, rate),
            format!("lfo{num}_rate"),
            format!("LFO {num} Rate"),
        );
        add(
            choice(b + L_MODE, "", "", LfoMode::CHOICES, 0.0),
            format!("lfo{num}_mode"),
            format!("LFO {num} Mode"),
        );
        add(
            ParamDescriptor::percent(b + L_SMOOTH, "", "", 0.0),
            format!("lfo{num}_smooth"),
            format!("LFO {num} Smooth"),
        );
    }

    // Random 1..2 (112..118)
    let rand_defaults: [(f32, f32); SYNTH_RANDOM_COUNT] = [(1.5, 0.0), (4.0, 1.0)];
    for (idx, &(rate, mode)) in rand_defaults.iter().enumerate() {
        let b = RAND_BASE + idx as u32 * RAND_STRIDE;
        let num = idx + 1;
        let mut add = |mut d: ParamDescriptor, key: String, name: String| {
            d.key = Cow::Owned(key);
            d.name = Cow::Owned(name);
            list.push(d);
        };
        add(
            choice(b + R_SYNC, "", "", LFO_SYNC_CHOICES, 0.0),
            format!("rand{num}_sync"),
            format!("Random {num} Sync"),
        );
        add(
            ParamDescriptor::hertz(b + R_RATE, "", "", 0.02, 40.0, rate),
            format!("rand{num}_rate"),
            format!("Random {num} Rate"),
        );
        add(
            choice(b + R_MODE, "", "", RandomMode::CHOICES, mode),
            format!("rand{num}_mode"),
            format!("Random {num} Mode"),
        );
    }

    // Macros 1..4 (118..122)
    list.push(ParamDescriptor::percent(
        P_MACRO_1, "macro_1", "Macro 1", 0.0,
    ));
    list.push(ParamDescriptor::percent(
        P_MACRO_2, "macro_2", "Macro 2", 0.0,
    ));
    list.push(ParamDescriptor::percent(
        P_MACRO_3, "macro_3", "Macro 3", 0.0,
    ));
    list.push(ParamDescriptor::percent(
        P_MACRO_4, "macro_4", "Macro 4", 0.0,
    ));

    // Voice & Master (122..128)
    list.push(choice(
        P_VOICE_MODE,
        "voice_mode",
        "Voice Mode",
        VOICE_MODE_CHOICES,
        0.0,
    ));
    list.push(
        ParamDescriptor::new(
            P_POLYPHONY,
            "polyphony",
            "Polyphony",
            1.0,
            MAX_PRISM_VOICES as f32,
            12.0,
        )
        .with_steps(MAX_PRISM_VOICES as u32),
    );
    list.push(
        ParamDescriptor::new(P_GLIDE, "glide", "Glide", 0.0, 2.0, 0.0)
            .with_unit(ParamUnit::Seconds)
            .with_curve(ParamValueCurve::Power(2.0)),
    );
    list.push(ParamDescriptor::toggle(
        P_GLIDE_ALWAYS,
        "glide_always",
        "Always Glide",
        false,
    ));
    list.push(
        ParamDescriptor::new(
            P_BEND_RANGE,
            "bend_range",
            "Pitch Bend Range",
            1.0,
            24.0,
            2.0,
        )
        .with_unit(ParamUnit::Semitones)
        .with_steps(24),
    );
    list.push(ParamDescriptor::decibels(
        P_LEVEL,
        "level",
        "Level",
        -60.0,
        6.0,
        DEFAULT_LEVEL_DB,
    ));

    // Phase 3: Spectral warp per OSC (128..134)
    for idx in 0..SYNTH_OSC_COUNT {
        let b = SPEC_BASE + idx as u32 * SPEC_STRIDE;
        let num = idx + 1;
        let mut mode_desc = choice(b + S_MODE, "", "", SpectralWarpMode::CHOICES, 0.0);
        mode_desc.key = Cow::Owned(format!("osc{num}_spec_mode"));
        mode_desc.name = Cow::Owned(format!("Osc {num} Spectral Mode"));
        list.push(mode_desc);

        let mut amt_desc = ParamDescriptor::percent(b + S_AMOUNT, "", "", 0.0);
        amt_desc.key = Cow::Owned(format!("osc{num}_spec_warp"));
        amt_desc.name = Cow::Owned(format!("Osc {num} Spectral Warp"));
        list.push(amt_desc);
    }

    // Phase 3: Filter 1 model/mix + Routing + Filter 2 (134..146)
    list.push(choice(
        P_F1_MODEL,
        "filter1_model",
        "Filter 1 Model",
        FilterModel::CHOICES,
        0.0,
    ));
    list.push(ParamDescriptor::percent(
        P_F1_MIX,
        "filter1_mix",
        "Filter 1 Mix",
        1.0,
    ));
    list.push(choice(
        P_FILTER_ROUTING,
        "filter_routing",
        "Filter Routing",
        FilterRouting::CHOICES,
        0.0,
    ));
    list.push(ParamDescriptor::toggle(
        P_F2_ENABLE,
        "filter2_enable",
        "Filter 2 Enable",
        false,
    ));
    list.push(choice(
        P_F2_MODEL,
        "filter2_model",
        "Filter 2 Model",
        FilterModel::CHOICES,
        0.0,
    ));
    list.push(ParamDescriptor::hertz(
        P_F2_CUTOFF,
        "filter2_cutoff",
        "Filter 2 Cutoff",
        20.0,
        20_000.0,
        4_000.0,
    ));
    list.push(ParamDescriptor::percent(
        P_F2_RESONANCE,
        "filter2_resonance",
        "Filter 2 Resonance",
        0.15,
    ));
    list.push(ParamDescriptor::percent(
        P_F2_MORPH,
        "filter2_morph",
        "Filter 2 Morph",
        0.0,
    ));
    list.push(choice(
        P_F2_SLOPE,
        "filter2_slope",
        "Filter 2 Slope",
        FILTER_SLOPE_CHOICES,
        1.0,
    ));
    list.push(ParamDescriptor::percent(
        P_F2_DRIVE,
        "filter2_drive",
        "Filter 2 Drive",
        0.0,
    ));
    list.push(ParamDescriptor::percent(
        P_F2_KEY_TRACK,
        "filter2_key_track",
        "Filter 2 Key Track",
        0.0,
    ));
    list.push(ParamDescriptor::percent(
        P_F2_MIX,
        "filter2_mix",
        "Filter 2 Mix",
        1.0,
    ));

    // Phase 4: Internal FX rack (146..183)
    list.push(ParamDescriptor::toggle(
        P_FX_DIST_ENABLE,
        "fx_dist_enable",
        "FX Distortion",
        false,
    ));
    list.push(choice(
        P_FX_DIST_MODE,
        "fx_dist_mode",
        "FX Dist Mode",
        FX_DIST_MODE_CHOICES,
        0.0,
    ));
    list.push(ParamDescriptor::decibels(
        P_FX_DIST_DRIVE,
        "fx_dist_drive",
        "FX Dist Drive",
        0.0,
        48.0,
        12.0,
    ));
    list.push(ParamDescriptor::percent(
        P_FX_DIST_MIX,
        "fx_dist_mix",
        "FX Dist Mix",
        0.5,
    ));

    list.push(ParamDescriptor::toggle(
        P_FX_DIM_ENABLE,
        "fx_dim_enable",
        "FX Hyper Dimension",
        false,
    ));
    list.push(ParamDescriptor::percent(
        P_FX_DIM_DETUNE,
        "fx_dim_detune",
        "FX Hyper Detune",
        0.35,
    ));
    list.push(ParamDescriptor::percent(
        P_FX_DIM_HYPER_MIX,
        "fx_dim_hyper_mix",
        "FX Hyper Mix",
        0.35,
    ));
    list.push(ParamDescriptor::percent(
        P_FX_DIM_SIZE,
        "fx_dim_size",
        "FX Dimension Size",
        0.4,
    ));
    list.push(ParamDescriptor::percent(
        P_FX_DIM_MIX,
        "fx_dim_mix",
        "FX Dimension Mix",
        0.35,
    ));

    list.push(ParamDescriptor::toggle(
        P_FX_PHASER_ENABLE,
        "fx_phaser_enable",
        "FX Phaser",
        false,
    ));
    list.push(ParamDescriptor::hertz(
        P_FX_PHASER_RATE,
        "fx_phaser_rate",
        "FX Phaser Rate",
        0.05,
        8.0,
        0.5,
    ));
    list.push(ParamDescriptor::percent(
        P_FX_PHASER_DEPTH,
        "fx_phaser_depth",
        "FX Phaser Depth",
        0.7,
    ));
    list.push(ParamDescriptor::hertz(
        P_FX_PHASER_CENTER,
        "fx_phaser_center",
        "FX Phaser Center",
        120.0,
        6_000.0,
        900.0,
    ));
    list.push(ParamDescriptor::new(
        P_FX_PHASER_FEEDBACK,
        "fx_phaser_feedback",
        "FX Phaser Feedback",
        -0.9,
        0.9,
        0.45,
    ));
    list.push(ParamDescriptor::percent(
        P_FX_PHASER_MIX,
        "fx_phaser_mix",
        "FX Phaser Mix",
        0.5,
    ));

    list.push(ParamDescriptor::toggle(
        P_FX_FLANGER_ENABLE,
        "fx_flanger_enable",
        "FX Flanger",
        false,
    ));
    list.push(ParamDescriptor::hertz(
        P_FX_FLANGER_RATE,
        "fx_flanger_rate",
        "FX Flanger Rate",
        0.05,
        8.0,
        0.35,
    ));
    list.push(
        ParamDescriptor::new(
            P_FX_FLANGER_DEPTH,
            "fx_flanger_depth",
            "FX Flanger Depth",
            0.0,
            5.0,
            1.8,
        )
        .with_unit(ParamUnit::Milliseconds),
    );
    list.push(ParamDescriptor::new(
        P_FX_FLANGER_FEEDBACK,
        "fx_flanger_feedback",
        "FX Flanger Feedback",
        -0.92,
        0.92,
        0.5,
    ));
    list.push(ParamDescriptor::percent(
        P_FX_FLANGER_MIX,
        "fx_flanger_mix",
        "FX Flanger Mix",
        0.5,
    ));

    list.push(ParamDescriptor::toggle(
        P_FX_CHORUS_ENABLE,
        "fx_chorus_enable",
        "FX Chorus",
        false,
    ));
    list.push(ParamDescriptor::hertz(
        P_FX_CHORUS_RATE,
        "fx_chorus_rate",
        "FX Chorus Rate",
        0.05,
        8.0,
        0.8,
    ));
    list.push(
        ParamDescriptor::new(
            P_FX_CHORUS_DEPTH,
            "fx_chorus_depth",
            "FX Chorus Depth",
            0.0,
            8.0,
            2.0,
        )
        .with_unit(ParamUnit::Milliseconds),
    );
    list.push(ParamDescriptor::percent(
        P_FX_CHORUS_MIX,
        "fx_chorus_mix",
        "FX Chorus Mix",
        0.4,
    ));

    list.push(ParamDescriptor::toggle(
        P_FX_DELAY_ENABLE,
        "fx_delay_enable",
        "FX Delay",
        false,
    ));
    list.push(
        ParamDescriptor::new(
            P_FX_DELAY_TIME,
            "fx_delay_time",
            "FX Delay Time",
            10.0,
            1_500.0,
            250.0,
        )
        .with_unit(ParamUnit::Milliseconds)
        .with_curve(ParamValueCurve::Logarithmic),
    );
    list.push(ParamDescriptor::percent(
        P_FX_DELAY_FEEDBACK,
        "fx_delay_feedback",
        "FX Delay Feedback",
        0.35,
    ));
    list.push(ParamDescriptor::percent(
        P_FX_DELAY_MIX,
        "fx_delay_mix",
        "FX Delay Mix",
        0.3,
    ));

    list.push(ParamDescriptor::toggle(
        P_FX_REVERB_ENABLE,
        "fx_reverb_enable",
        "FX Reverb",
        false,
    ));
    list.push(ParamDescriptor::percent(
        P_FX_REVERB_SIZE,
        "fx_reverb_size",
        "FX Reverb Size",
        0.5,
    ));
    list.push(ParamDescriptor::percent(
        P_FX_REVERB_DAMPING,
        "fx_reverb_damping",
        "FX Reverb Damping",
        0.4,
    ));
    list.push(ParamDescriptor::percent(
        P_FX_REVERB_MIX,
        "fx_reverb_mix",
        "FX Reverb Mix",
        0.25,
    ));

    list.push(ParamDescriptor::toggle(
        P_FX_OTT_ENABLE,
        "fx_ott_enable",
        "FX Multiband OTT",
        false,
    ));
    list.push(ParamDescriptor::percent(
        P_FX_OTT_DEPTH,
        "fx_ott_depth",
        "FX OTT Depth",
        0.5,
    ));
    list.push(ParamDescriptor::percent(
        P_FX_OTT_UPWARD,
        "fx_ott_upward",
        "FX OTT Upward",
        0.65,
    ));
    list.push(ParamDescriptor::percent(
        P_FX_OTT_DOWNWARD,
        "fx_ott_downward",
        "FX OTT Downward",
        0.7,
    ));
    list.push(ParamDescriptor::new(
        P_FX_OTT_TIME,
        "fx_ott_time",
        "FX OTT Time",
        0.1,
        2.0,
        1.0,
    ));

    debug_assert_eq!(list.len(), PARAM_COUNT);
    list
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::prism::fx_rack::FxKind;
    use crate::prism::lfo::{MsegPreset, MsegShape};
    use crate::prism::matrix::ModRoute;
    use crate::test_support::{Rig, peak, rms};

    const SR: f64 = 48_000.0;

    #[test]
    fn parameter_ids_match_their_slice_positions() {
        let synth = Prism::new();
        assert_eq!(synth.parameters().len(), PARAM_COUNT);
        for (idx, desc) in synth.parameters().iter().enumerate() {
            assert_eq!(desc.id.index(), idx, "key {} at wrong id", desc.key);
        }
    }

    #[test]
    fn modulation_matrix_and_runtime_patch_swap_change_timbre_live() {
        let mut synth = Prism::new();
        synth.set_param_by_key("filter1_cutoff", 400.0);
        synth.set_param_by_key("macro_1", 1.0);
        let flat_patch = PrismPatch {
            lfo_shapes: matrix::default_lfo_shapes(),
            modulations: vec![],
            fx_order: matrix::default_fx_order(),
            custom_tables: Default::default(),
        };
        synth.set_patch(flat_patch);

        let mut rig = Rig::new(Box::new(synth), SR, 256, 2);
        let dark = rig.render(8_192, &[NoteEvent::note_on(0, 48, 0.8)]);

        let bright_patch = PrismPatch {
            lfo_shapes: [
                MsegShape::preset(MsegPreset::Wobble),
                MsegShape::preset(MsegPreset::Sine),
                MsegShape::preset(MsegPreset::Pluck),
                MsegShape::preset(MsegPreset::RampDown),
            ],
            modulations: vec![ModRoute::new(ModSource::Macro1, "filter1_cutoff", 0.85)],
            fx_order: matrix::default_fx_order(),
            custom_tables: Default::default(),
        };
        let extra = bright_patch.to_extra();
        let runtime = rig.instrument.build_runtime_patch(&extra).unwrap();
        let retired = rig.instrument.apply_runtime_patch(runtime);
        assert!(retired.is_some());

        rig.instrument.reset();
        let bright = rig.render(8_192, &[NoteEvent::note_on(0, 48, 0.8)]);

        assert!(rms(&dark) > 0.005);
        assert!(
            rms(&bright) > rms(&dark) * 1.4,
            "Macro 1 -> cutoff modulation did not open the filter: dark={} bright={}",
            rms(&dark),
            rms(&bright)
        );
    }

    #[test]
    fn dual_filter_and_spectral_plus_time_dual_warp_render_cleanly() {
        let mut synth = Prism::new();
        synth.set_param_by_key("osc1_spec_mode", 1.0); // Harmonic Stretch
        synth.set_param_by_key("osc1_spec_warp", 0.75);
        synth.set_param_by_key("osc1_warp_mode", 12.0); // Wavefold
        synth.set_param_by_key("osc1_warp", 0.5);
        synth.set_param_by_key("filter1_model", 3.0); // Ladder
        synth.set_param_by_key("filter1_cutoff", 1_800.0);
        synth.set_param_by_key("filter2_enable", 1.0);
        synth.set_param_by_key("filter2_model", 5.0); // Formant
        synth.set_param_by_key("filter2_morph", 0.6);
        synth.set_param_by_key("filter_routing", 1.0); // Parallel

        let mut rig = Rig::new(Box::new(synth), SR, 256, 2);
        let (left, right) = rig.render_stereo(12_000, &[NoteEvent::note_on(0, 48, 0.85)]);
        assert!(left.iter().chain(&right).all(|s| s.is_finite()));
        assert!(peak(&left) > 0.01 && peak(&right) > 0.01);
    }

    #[test]
    fn internal_fx_rack_reordering_and_fx_modulation_work_end_to_end() {
        let mut synth = Prism::new();
        synth.set_param_by_key("fx_dist_enable", 1.0);
        synth.set_param_by_key("fx_dist_drive", 18.0);
        synth.set_param_by_key("fx_dist_mix", 0.0);
        synth.set_param_by_key("fx_dim_enable", 1.0);
        synth.set_param_by_key("fx_ott_enable", 1.0);
        synth.set_param_by_key("fx_reverb_enable", 1.0);
        synth.set_param_by_key("macro_1", 1.0);

        // Route Macro 1 -> fx_dist_mix (+1.0) and reorder OTT before Reverb.
        let mut order = FxKind::DEFAULT_ORDER;
        order.swap(6, 7);
        synth.set_patch(PrismPatch {
            lfo_shapes: matrix::default_lfo_shapes(),
            modulations: vec![ModRoute::new(ModSource::Macro1, "fx_dist_mix", 1.0)],
            fx_order: order,
            custom_tables: Default::default(),
        });

        let mut rig = Rig::new(Box::new(synth), SR, 256, 2);
        let wet = rig.render(12_000, &[NoteEvent::note_on(0, 52, 0.8)]);

        // Compare against Macro 1 = 0.0 (distortion mix remains 0).
        rig.instrument.set_param_by_key("macro_1", 0.0);
        rig.instrument.reset();
        let dry_dist = rig.render(12_000, &[NoteEvent::note_on(0, 52, 0.8)]);

        assert!(wet.iter().all(|s| s.is_finite()));
        assert!(rms(&wet) > 0.01);
        assert_ne!(
            wet, dry_dist,
            "ModMatrix -> FX parameter did not affect output"
        );
    }

    #[test]
    fn multi_oscillator_cross_fm_and_sub_direct_render_cleanly() {
        let mut synth = Prism::new();
        synth.set_param_by_key("osc1_warp_mode", 13.0);
        synth.set_param_by_key("osc1_warp", 0.6);
        synth.set_param_by_key("osc2_enable", 1.0);
        synth.set_param_by_key("osc2_octave", 1.0);
        synth.set_param_by_key("osc3_enable", 1.0);
        synth.set_param_by_key("osc3_stack", 5.0);
        synth.set_param_by_key("osc3_unison", 6.0);
        synth.set_param_by_key("sub_enable", 1.0);
        synth.set_param_by_key("noise_enable", 1.0);
        synth.set_param_by_key("filter1_cutoff", 3_000.0);
        synth.set_param_by_key("filter1_morph", 0.2);

        let mut rig = Rig::new(Box::new(synth), SR, 256, 2);
        let (left, right) = rig.render_stereo(
            12_000,
            &[
                NoteEvent::note_on(0, 48, 0.85),
                NoteEvent::note_on(2_400, 55, 0.8),
            ],
        );
        assert!(left.iter().chain(&right).all(|s| s.is_finite()));
        assert!(peak(&left) > 0.02 && peak(&right) > 0.02);
        assert_ne!(left, right, "stereo unison should spread across L/R");
    }

    #[test]
    fn state_save_and_load_preserves_params_mod_matrix_and_fx_order() {
        let mut synth = Prism::new();
        synth.set_param_by_key("osc1_table", 4.0);
        synth.set_param_by_key("macro_2", 0.72);
        let mut fx_order = FxKind::DEFAULT_ORDER;
        fx_order.reverse();
        let custom = PrismPatch {
            lfo_shapes: [
                MsegShape::preset(MsegPreset::StepGate),
                MsegShape::preset(MsegPreset::Pump),
                MsegShape::preset(MsegPreset::Pluck),
                MsegShape::preset(MsegPreset::RampUp),
            ],
            modulations: vec![ModRoute::new(ModSource::Lfo1, "osc1_position", 0.65)],
            fx_order,
            custom_tables: Default::default(),
        };
        synth.set_patch(custom.clone());
        let saved = synth.save_state();

        let mut restored = Prism::new();
        restored.load_state(&saved);
        assert_eq!(restored.param_by_key("osc1_table"), Some(4.0));
        assert_eq!(restored.param_by_key("macro_2"), Some(0.72));
        assert_eq!(restored.patch(), &custom);
    }

    #[test]
    fn synth_monitor_publishes_live_telemetry_when_watched() {
        let synth = Prism::new();
        let monitor = synth.synth_monitor().unwrap();
        monitor.watch(true);

        let mut rig = Rig::new(Box::new(synth), SR, 256, 2);
        let _ = rig.render(1_024, &[NoteEvent::note_on(0, 60, 0.9)]);
        let frame = monitor.read().expect("telemetry frame published");
        assert_eq!(frame.active_voices, 1);
        assert!(frame.env_level[0] > 0.1);
        assert!(frame.filter_cutoff_hz[0] > 2_200.0);
        assert!(frame.wave_preview.iter().any(|&s| s.abs() > 0.05));
    }
}
