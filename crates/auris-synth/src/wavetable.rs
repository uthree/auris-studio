//! The wavetable and four-operator FM hybrid behind `auris.synth.wavetable` and its five
//! siblings.
//!
//! One engine, six patches, on the same terms as [`Analog`](crate::Analog): every patch is a
//! separate instrument in the browser, they all share one parameter set, and any of them can be
//! turned into any other by its knobs.
//!
//! # The voice
//!
//! ```text
//!  wave position ← filter envelope · tempo-synced LFO
//!        │
//!  unison stack (1–7 detuned copies of the synth mode, panned left and right)
//!        │         depth ← mod envelopes · velocity
//!        ▼
//!  24 dB low-pass ← filter envelope · key · velocity · tempo-synced LFO
//!        │
//!        + sine sub (clean, an octave down) ─ amp envelope ─ level
//! ```
//!
//! # The modes
//!
//! * **Wavetable** reads the table and nothing else. The FM depth leans the read phase, which
//!   sharpens one half of the cycle and slackens the other.
//! * **Warp Sync** reads the table `1 + depth · ratio` times a cycle and restarts it with the
//!   note, the sound of a hard-synced oscillator. The end of each cycle is crossfaded into the
//!   start of the next, so there is no edge at the restart and nothing to alias.
//! * **Wavefold** drives the table's wave through a sine, which folds it back on itself.
//! * **FM 2x2** is the electric piano's arrangement: a body (an operator at the note modulating
//!   the carrier) and a tine (a feedback operator at the FM ratio modulating a second carrier)
//!   that dies away sooner and answers velocity more.
//! * **FM 4-Op** is a stack of four: a feedback operator into a second at the same ratio, into
//!   one at the note, into the carrier.
//!
//! In the FM modes the carrier reads the wavetable, and the tables all begin at a sine or close
//! to one: at position zero the modes are plain FM, and turning the position up is what makes
//! the instrument a hybrid.
//!
//! # Band limiting
//!
//! Every frame of every table is stored nine times, from [`MAX_HARMONICS`] harmonics down to a
//! sine, each holding half the harmonics of the one before. A voice reads the richest copy whose
//! top harmonic stays under the Nyquist frequency *after* what the mode does to it, crossfaded
//! into the next so a glide never steps. Modulation depth is held to what the sample rate can
//! carry in the same way: the sidebands of an operator pair reach about `(index + 1)` times the
//! modulator's frequency, so the index falls as the note climbs. A note above the Nyquist
//! frequency is silent rather than somewhere else.
//!
//! # Realtime behaviour
//!
//! The tables are computed once per process, on the first `prepare`, and shared by every
//! instance. The position, depth, ratio and cutoff knobs are followed over a few milliseconds by
//! each voice, so turning one under a held note does not zip.

use std::borrow::Cow;
use std::f32::consts::{PI, SQRT_2, TAU};
use std::sync::OnceLock;

use auris_core::motion::{MOTION_POINTS, MotionFrame, MotionGeometry};
use auris_core::param::db_to_gain;
use auris_core::plugin::pitch_to_hz;
use auris_core::{
    AudioBuffer, CC_MODULATION, Instrument, NoteEvent, ParamDescriptor, ParamId, ParamUnit,
    ParamValueCurve, Parameterized, PluginCategory, PluginDescriptor, PrepareContext,
    ProcessContext,
};
use auris_dsp::Adsr;
use auris_dsp::adsr::SEGMENT_TIME_CONSTANTS;

use crate::analog::{
    DEFAULT_BPM, Filter, KEY_TRACK_CENTRE, LFO_DIVISION_CHOICES, LFO_DIVISIONS, MAX_UNISON,
    START_PHASES, SvfCoefficients, cutoff_bounds, damping, filter_cycle, unison_layout,
};
use crate::lfo::Lfo;
use crate::observe::{Observer, harmonics, recent_voices};
use crate::params::{ParamBank, finite_or};
use crate::render::{SegmentRenderer, downmix_to_extra_channels, render_segments};
use crate::voice::{VoiceAllocator, VoiceState};

/// Voices in the pool.
const VOICE_COUNT: usize = 10;

/// Samples in one stored cycle, eight for each period of the richest copy's top harmonic: at
/// that spacing linear interpolation leaves its images more than 80 dB under the fundamental.
const TABLE_SIZE: usize = 2_048;

/// Harmonics in the richest copy of a frame, enough to fill the band down to the lowest octave
/// of a piano.
pub const MAX_HARMONICS: usize = 256;

/// Copies of each frame, halving the harmonics from [`MAX_HARMONICS`] to one.
const MIP_LEVELS: usize = 9;

/// Frames a table morphs through.
const FRAMES: usize = 8;

/// RMS level every frame is stored at, so moving the position changes the tone and not the
/// loudness.
const FRAME_RMS: f32 = 0.5;

/// Peak of a sine at [`FRAME_RMS`], which the bare sine carrier is brought to.
const SINE_PEAK: f32 = FRAME_RMS * SQRT_2;

const P_TABLE: u32 = 0;
const P_MODE: u32 = 1;
const P_POSITION: u32 = 2;
const P_WAVE_ENV: u32 = 3;
const P_WAVE_LFO: u32 = 4;
const P_FM_AMOUNT: u32 = 5;
const P_FM_RATIO: u32 = 6;
const P_FM_DECAY: u32 = 7;
const P_FM_FEEDBACK: u32 = 8;
const P_UNISON: u32 = 9;
const P_DETUNE: u32 = 10;
const P_MIX: u32 = 11;
const P_WIDTH: u32 = 12;
const P_SINE_SUB: u32 = 13;
const P_CUTOFF: u32 = 14;
const P_RESONANCE: u32 = 15;
const P_FILTER_ENV: u32 = 16;
const P_KEY_TRACK: u32 = 17;
const P_FILTER_VELOCITY: u32 = 18;
const P_FILTER_ATTACK: u32 = 19;
const P_FILTER_DECAY: u32 = 20;
const P_FILTER_SUSTAIN: u32 = 21;
const P_FILTER_RELEASE: u32 = 22;
const P_FILTER_LFO: u32 = 23;
const P_LFO_RATE: u32 = 24;
const P_ATTACK: u32 = 25;
const P_DECAY: u32 = 26;
const P_SUSTAIN: u32 = 27;
const P_RELEASE: u32 = 28;
const P_GLIDE: u32 = 29;
const P_VIBRATO_RATE: u32 = 30;
const P_VIBRATO: u32 = 31;
const P_MOD_DEPTH: u32 = 32;
const P_LEVEL: u32 = 33;

/// Labels for the wavetable choice, in the order the banks are stored.
const TABLE_CHOICES: &[Cow<'static, str>] = &[
    Cow::Borrowed("Classic"),
    Cow::Borrowed("Formant"),
    Cow::Borrowed("Glass"),
    Cow::Borrowed("Metallic"),
];

/// Labels for the mode choice, in the order of [`Mode::ALL`].
const MODE_CHOICES: &[Cow<'static, str>] = &[
    Cow::Borrowed("Wavetable"),
    Cow::Borrowed("Warp Sync"),
    Cow::Borrowed("Wavefold"),
    Cow::Borrowed("FM 2x2"),
    Cow::Borrowed("FM 4-Op"),
];

/// Widest pitch bend followed, in semitones.
const MAX_BEND_SEMITONES: f32 = 24.0;

/// Time the smoothed controls take to cover most of a change.
const SMOOTH_SECONDS: f32 = 0.005;

/// Corner of the blocker that takes the standing offset off a synced or fed-back wave.
const DC_CORNER_HZ: f32 = 4.0;

/// Attack of the modulation envelopes. Not zero, because a stolen voice keeps its phases and a
/// depth that jumped would move the carrier's read position in one sample.
const MOD_ATTACK_SECONDS: f32 = 0.002;

/// The tine's decay against the body's.
const CRISP_DECAY: f32 = 0.4;

/// How far the modulation of the wavetable modes, and of the FM modes' body, falls as its
/// envelope runs out. The tine falls to nothing.
const WAVE_MOD_FLOOR: f32 = 0.5;
const FM_BODY_FLOOR: f32 = 0.3;

/// Modulation left at a velocity of nothing in the FM modes: a soft touch is a mellow one.
const SOFT_TOUCH: f32 = 0.35;

/// How much of a cycle the read phase leans at full depth, as a slope: under one, so the phase
/// never runs backwards.
const MAX_LEAN: f32 = 0.9;

/// The part of a synced cycle that is crossfaded into the start of the next.
const SYNC_FADE: f32 = 0.4;

/// The folder's gain at no depth and what full depth adds to it.
const FOLD_DRIVE: (f32, f32) = (1.0, 3.0);

/// Peak phase deviations at full depth, in radians: the electric piano pairs' body and tine.
const BODY_INDEX: f32 = 3.0;
const TINE_INDEX: f32 = 4.0;

/// The tine carrier's level at full depth and velocity, against the body's.
const TINE_LEVEL: f32 = 0.8;

/// Peak phase deviations of the four-operator stack at full depth, from the carrier up.
const STACK_INDEX: [f32; 3] = [4.0, 2.5, 1.5];

/// Phase deviation an operator gives itself at full feedback, in cycles: about where a sine has
/// turned into a saw, short of the noise beyond.
const MAX_FEEDBACK_CYCLES: f32 = 0.2;

/// One of the patches the hybrid engine ships with, each its own instrument.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum WavetablePatch {
    /// The general-purpose one: a small stack whose wave opens with every note.
    Wavetable,
    /// Seven wide copies that swell open: future bass and pop chords.
    FutureChord,
    /// The 1980s digital electric piano: a warm body under a crystal tine.
    FmEp,
    /// An inharmonic FM bell over a glassy table, ringing long after the note.
    GlassBell,
    /// A short, centred four-operator donk with a metallic edge.
    ModernBass,
    /// A gliding lead whose table moves through the vowels.
    FormantLead,
}

impl WavetablePatch {
    /// Every patch, in the order the browser lists them.
    pub const ALL: [Self; 6] = [
        Self::Wavetable,
        Self::FutureChord,
        Self::FmEp,
        Self::GlassBell,
        Self::ModernBass,
        Self::FormantLead,
    ];

    /// Whether the patch's default settings put the same signal in both channels.
    pub fn is_mono(self) -> bool {
        self.defaults().width <= 0.0
    }

    /// Stable plugin id stored in a project.
    pub const fn id(self) -> &'static str {
        match self {
            Self::Wavetable => "auris.synth.wavetable",
            Self::FutureChord => "auris.synth.future_chord",
            Self::FmEp => "auris.synth.fm_ep",
            Self::GlassBell => "auris.synth.glass_bell",
            Self::ModernBass => "auris.synth.modern_bass",
            Self::FormantLead => "auris.synth.formant_lead",
        }
    }

    /// The patch an id names, if it is one of these.
    pub fn from_id(id: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|patch| patch.id() == id)
    }

    fn name(self) -> &'static str {
        match self {
            Self::Wavetable => "Wavetable Synth",
            Self::FutureChord => "Future Chord",
            Self::FmEp => "FM Electric Piano",
            Self::GlassBell => "Glass Bell",
            Self::ModernBass => "Modern FM Bass",
            Self::FormantLead => "Formant Lead",
        }
    }

    fn description(self) -> &'static str {
        match self {
            Self::Wavetable => "Morphing wavetable stack with sync, folding and four-operator FM",
            Self::FutureChord => "Seven wide wavetable copies that swell open: future bass chords",
            Self::FmEp => "Four-operator electric piano: a warm body under a crystal tine",
            Self::GlassBell => "Inharmonic FM bell over a glassy wavetable, with a long ring",
            Self::ModernBass => "Punchy four-operator FM bass with a metallic edge, centred",
            Self::FormantLead => "Gliding lead whose wavetable moves through the vowels",
        }
    }

    /// The patch's own settings, as the parameters' defaults.
    fn defaults(self) -> Defaults {
        let base = Defaults::default();
        match self {
            Self::Wavetable => Defaults {
                position: 0.3,
                wave_env: 0.35,
                wave_lfo: 0.12,
                fm_amount: 0.15,
                unison: 3.0,
                detune: 0.1,
                mix: 0.7,
                width: 0.6,
                cutoff: 2_200.0,
                resonance: 0.15,
                filter_env: 24.0,
                key_track: 0.5,
                filter_velocity: 0.3,
                filter_attack: 0.005,
                filter_decay: 1.2,
                filter_sustain: 0.45,
                filter_release: 0.4,
                lfo_rate: 1.0,
                attack: 0.004,
                decay: 0.6,
                sustain: 0.8,
                release: 0.35,
                level: -16.3,
                ..base
            },
            Self::FutureChord => Defaults {
                position: 0.4,
                wave_env: 0.12,
                unison: 7.0,
                detune: 0.24,
                mix: 0.85,
                width: 1.0,
                sine_sub: 0.12,
                cutoff: 700.0,
                resonance: 0.12,
                filter_env: 50.0,
                key_track: 0.4,
                filter_velocity: 0.3,
                filter_attack: 0.18,
                filter_decay: 1.5,
                filter_sustain: 0.75,
                filter_release: 0.5,
                attack: 0.025,
                decay: 0.6,
                sustain: 0.9,
                release: 0.4,
                level: -18.0,
                ..base
            },
            // A warm 1:1 pair and a 14:1 tine, the ratios the digital electric pianos of the
            // 1980s were programmed with; the two quiet side copies are their chorus.
            Self::FmEp => Defaults {
                mode: 3.0,
                fm_amount: 0.42,
                fm_ratio: 14.0,
                fm_decay: 2.4,
                fm_feedback: 0.1,
                unison: 3.0,
                detune: 0.05,
                mix: 0.3,
                width: 0.9,
                cutoff: 12_000.0,
                attack: 0.002,
                decay: 6.0,
                sustain: 0.0,
                release: 0.45,
                level: -14.8,
                ..base
            },
            Self::GlassBell => Defaults {
                table: 2.0,
                mode: 3.0,
                position: 0.12,
                wave_env: 0.45,
                fm_amount: 0.55,
                fm_ratio: 3.51,
                fm_decay: 5.0,
                fm_feedback: 0.05,
                unison: 3.0,
                detune: 0.07,
                mix: 0.5,
                width: 1.0,
                cutoff: 14_000.0,
                filter_attack: 0.001,
                filter_decay: 1.5,
                filter_sustain: 0.0,
                filter_release: 1.5,
                attack: 0.002,
                decay: 8.0,
                sustain: 0.0,
                release: 3.0,
                level: -16.9,
                ..base
            },
            Self::ModernBass => Defaults {
                table: 3.0,
                mode: 4.0,
                wave_env: 0.12,
                fm_amount: 0.65,
                fm_ratio: 2.0,
                fm_decay: 1.1,
                fm_feedback: 0.4,
                width: 0.0,
                sine_sub: 0.25,
                cutoff: 600.0,
                resonance: 0.2,
                filter_env: 42.0,
                key_track: 0.4,
                filter_velocity: 0.4,
                filter_attack: 0.001,
                filter_decay: 0.7,
                filter_sustain: 0.35,
                filter_release: 0.1,
                attack: 0.001,
                decay: 0.8,
                sustain: 0.55,
                release: 0.08,
                level: -11.3,
                ..base
            },
            Self::FormantLead => Defaults {
                table: 1.0,
                position: 0.3,
                wave_env: 0.55,
                wave_lfo: 0.2,
                fm_amount: 0.2,
                unison: 3.0,
                detune: 0.08,
                mix: 0.5,
                width: 0.5,
                cutoff: 6_000.0,
                resonance: 0.1,
                filter_env: 12.0,
                key_track: 0.4,
                filter_velocity: 0.3,
                filter_attack: 0.06,
                filter_decay: 0.8,
                filter_sustain: 0.5,
                filter_release: 0.25,
                lfo_rate: 2.0,
                attack: 0.008,
                decay: 0.3,
                sustain: 0.9,
                release: 0.18,
                glide: 0.06,
                vibrato: 0.08,
                level: -16.6,
                ..base
            },
        }
    }
}

/// The defaults a patch writes into the shared parameter set.
#[derive(Clone, Copy, Debug)]
struct Defaults {
    table: f32,
    mode: f32,
    position: f32,
    wave_env: f32,
    wave_lfo: f32,
    fm_amount: f32,
    fm_ratio: f32,
    fm_decay: f32,
    fm_feedback: f32,
    unison: f32,
    detune: f32,
    mix: f32,
    width: f32,
    sine_sub: f32,
    cutoff: f32,
    resonance: f32,
    filter_env: f32,
    key_track: f32,
    filter_velocity: f32,
    filter_attack: f32,
    filter_decay: f32,
    filter_sustain: f32,
    filter_release: f32,
    filter_lfo: f32,
    lfo_rate: f32,
    attack: f32,
    decay: f32,
    sustain: f32,
    release: f32,
    glide: f32,
    vibrato_rate: f32,
    vibrato: f32,
    mod_depth: f32,
    level: f32,
}

impl Default for Defaults {
    fn default() -> Self {
        Self {
            table: 0.0,
            mode: 0.0,
            position: 0.0,
            wave_env: 0.0,
            wave_lfo: 0.0,
            fm_amount: 0.0,
            fm_ratio: 2.0,
            fm_decay: 1.0,
            fm_feedback: 0.0,
            unison: 1.0,
            detune: 0.0,
            mix: 0.8,
            width: 0.5,
            sine_sub: 0.0,
            cutoff: 20_000.0,
            resonance: 0.0,
            filter_env: 0.0,
            key_track: 0.0,
            filter_velocity: 0.0,
            filter_attack: 0.01,
            filter_decay: 0.5,
            filter_sustain: 1.0,
            filter_release: 0.3,
            filter_lfo: 0.0,
            // Eighth notes.
            lfo_rate: 3.0,
            attack: 0.005,
            decay: 0.3,
            sustain: 0.8,
            release: 0.3,
            glide: 0.0,
            vibrato_rate: 5.5,
            vibrato: 0.0,
            mod_depth: crate::chiptune::DEFAULT_MOD_DEPTH,
            level: -12.0,
        }
    }
}

/// What the stack does with the table.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum Mode {
    /// The table, read at a leaning phase.
    #[default]
    Wavetable,
    /// The table, read several times a cycle and restarted with the note.
    WarpSync,
    /// The table through a sine folder.
    Wavefold,
    /// Two operator pairs side by side.
    Fm2x2,
    /// Four operators in a stack.
    Fm4Op,
}

impl Mode {
    /// Every mode, in parameter order.
    const ALL: [Self; 5] = [
        Self::Wavetable,
        Self::WarpSync,
        Self::Wavefold,
        Self::Fm2x2,
        Self::Fm4Op,
    ];

    fn is_fm(self) -> bool {
        matches!(self, Self::Fm2x2 | Self::Fm4Op)
    }
}

/// The vowels the formant table passes through, dark to bright: three formant frequencies in
/// hertz, for a voice at [`VOWEL_FUNDAMENTAL_HZ`].
const VOWELS: [[f32; 3]; FRAMES] = [
    [320.0, 800.0, 2_300.0],
    [450.0, 850.0, 2_500.0],
    [600.0, 950.0, 2_550.0],
    [800.0, 1_250.0, 2_650.0],
    [700.0, 1_700.0, 2_550.0],
    [460.0, 2_000.0, 2_700.0],
    [380.0, 2_200.0, 2_900.0],
    [290.0, 2_350.0, 3_200.0],
];

/// The note the vowels are spoken at. A table's formants move with the pitch, so this is where
/// they are the vowel's own.
const VOWEL_FUNDAMENTAL_HZ: f32 = 180.0;

/// Level and bandwidth in hertz of each formant.
const FORMANT_SHAPE: [(f32, f32); 3] = [(1.0, 90.0), (0.6, 120.0), (0.4, 190.0)];

/// The partials of each glass frame, as `(harmonic, level)`: a few, far apart, climbing.
const GLASS: [&[(usize, f32)]; FRAMES] = [
    &[(1, 1.0)],
    &[(1, 1.0), (4, 0.3)],
    &[(1, 1.0), (3, 0.25), (8, 0.28)],
    &[(1, 0.9), (5, 0.45), (9, 0.3), (14, 0.15)],
    &[(1, 0.8), (2, 0.2), (7, 0.45), (12, 0.35), (19, 0.2)],
    &[(1, 0.7), (6, 0.45), (11, 0.4), (17, 0.3), (26, 0.2)],
    &[(1, 0.6), (8, 0.45), (13, 0.4), (21, 0.3), (34, 0.2)],
    &[
        (1, 0.5),
        (9, 0.4),
        (16, 0.4),
        (25, 0.35),
        (37, 0.25),
        (52, 0.15),
    ],
];

/// Where the metallic table's comb has its teeth, in cycles per harmonic; the first frame is a
/// sine instead.
const METAL_COMB: [f32; FRAMES] = [0.0, 0.5, 0.38, 0.29, 0.22, 0.17, 0.125, 0.08];

/// Level of `harmonic` in frame `frame` of table `bank`, before the frame is levelled.
///
/// Every harmonic of every frame is a sine at the same phase, so a crossfade between two frames
/// is a crossfade between their spectra: nothing cancels on the way.
fn partial(bank: usize, frame: usize, harmonic: usize) -> f32 {
    let h = harmonic as f32;
    let odd = harmonic % 2 == 1;
    let saw = 1.0 / h;
    let square = if odd { 1.0 / h } else { 0.0 };
    let pulse = |width: f32| (PI * h * width).sin().abs() / h;
    match bank {
        0 => match frame {
            0 if harmonic == 1 => 1.0,
            0 => 0.0,
            1 if odd => 1.0 / (h * h),
            1 => 0.0,
            2 => 1.0 / h.powf(1.6),
            3 => saw,
            4 => 0.5 * (saw + square),
            5 => square,
            6 => pulse(0.25),
            _ => pulse(0.1),
        },
        1 => {
            let hz = h * VOWEL_FUNDAMENTAL_HZ;
            let vowel: f32 = VOWELS[frame]
                .iter()
                .zip(FORMANT_SHAPE)
                .map(|(centre, (level, width))| level / (1.0 + ((hz - centre) / width).powi(2)))
                .sum();
            // The voice's own slope under the formants, and enough of the note to carry a tune.
            vowel / h.sqrt() + 0.45 / (h * h)
        }
        2 => GLASS[frame]
            .iter()
            .find(|(at, _)| *at == harmonic)
            .map_or(0.0, |(_, level)| *level),
        _ if frame == 0 => {
            if harmonic == 1 {
                1.0
            } else {
                0.0
            }
        }
        _ => {
            let comb = (PI * h * METAL_COMB[frame]).sin().powi(2);
            let note = if harmonic == 1 { 0.5 } else { 0.0 };
            comb / h.powf(0.75) + note
        }
    }
}

/// One stored cycle, with its first sample repeated at the end for the interpolation.
type Cycle = [f32; TABLE_SIZE + 1];

/// Every table, frame and copy.
struct WaveBanks {
    cycles: Vec<Cycle>,
}

impl WaveBanks {
    /// The process's one set, computed by whoever asks first. Never called while rendering.
    fn shared() -> &'static Self {
        static BANKS: OnceLock<WaveBanks> = OnceLock::new();
        BANKS.get_or_init(Self::new)
    }

    fn new() -> Self {
        let sine: Vec<f32> = (0..TABLE_SIZE)
            .map(|at| (std::f64::consts::TAU * at as f64 / TABLE_SIZE as f64).sin() as f32)
            .collect();
        let banks = TABLE_CHOICES.len();
        let mut cycles = vec![[0.0; TABLE_SIZE + 1]; banks * FRAMES * MIP_LEVELS];
        for bank in 0..banks {
            for frame in 0..FRAMES {
                let levels: [f32; MAX_HARMONICS] =
                    std::array::from_fn(|index| partial(bank, frame, index + 1));
                let power: f32 = levels.iter().map(|level| level * level * 0.5).sum();
                let gain = FRAME_RMS / power.sqrt().max(1e-6);
                // From the sine up, each copy adding its harmonics to the one before.
                let mut sum = [0.0f32; TABLE_SIZE + 1];
                let mut done = 0;
                for level in (0..MIP_LEVELS).rev() {
                    let top = MAX_HARMONICS >> level;
                    for harmonic in done + 1..=top {
                        let amplitude = levels[harmonic - 1] * gain;
                        if amplitude == 0.0 {
                            continue;
                        }
                        for (at, sample) in sum.iter_mut().take(TABLE_SIZE).enumerate() {
                            *sample += amplitude * sine[(harmonic * at) & (TABLE_SIZE - 1)];
                        }
                    }
                    done = top;
                    sum[TABLE_SIZE] = sum[0];
                    cycles[Self::index(bank, frame, level)] = sum;
                }
            }
        }
        Self { cycles }
    }

    fn index(bank: usize, frame: usize, level: usize) -> usize {
        (bank * FRAMES + frame) * MIP_LEVELS + level
    }

    /// The wave at `position` through `bank`, for a cycle whose fundamental reaches `reach`
    /// times the Nyquist frequency.
    fn reader(&self, bank: usize, position: f32, reach: f32) -> Reader<'_> {
        let (level, thinner) = mip(reach);
        let place = position.clamp(0.0, 1.0) * (FRAMES - 1) as f32;
        let frame = (place as usize).min(FRAMES - 2);
        let later = place - frame as f32;
        let next = (level + 1).min(MIP_LEVELS - 1);
        let bank = bank.min(TABLE_CHOICES.len() - 1);
        let cycle = |frame, level| &self.cycles[Self::index(bank, frame, level)];
        Reader {
            cycles: [
                cycle(frame, level),
                cycle(frame + 1, level),
                cycle(frame, next),
                cycle(frame + 1, next),
            ],
            weights: [
                (1.0 - later) * (1.0 - thinner),
                later * (1.0 - thinner),
                (1.0 - later) * thinner,
                later * thinner,
            ],
        }
    }
}

/// The copy to read when the fundamental sits at `reach` times the Nyquist frequency, and how
/// far to crossfade into the next. The copy's top harmonic never passes the Nyquist frequency.
fn mip(reach: f32) -> (usize, f32) {
    // Octaves by which the richest copy would overshoot, plus one to round up.
    let place = (MAX_HARMONICS as f32 * reach).max(1e-9).log2() + 1.0;
    let place = place.clamp(0.0, MIP_LEVELS as f32);
    let level = place as usize;
    if level >= MIP_LEVELS - 1 {
        return (MIP_LEVELS - 1, 0.0);
    }
    // Hold each copy for two thirds of its octave, so little of the band is given away.
    (level, smoothstep((place - level as f32) * 3.0 - 2.0))
}

/// Four stored cycles — two frames of two copies — and how much of each to read.
#[derive(Clone, Copy)]
struct Reader<'a> {
    cycles: [&'a Cycle; 4],
    weights: [f32; 4],
}

impl Reader<'_> {
    /// The wave at `phase` cycles, wrapped.
    fn read(&self, phase: f32) -> f32 {
        let place = (phase - phase.floor()) * TABLE_SIZE as f32;
        let at = place as usize & (TABLE_SIZE - 1);
        let between = place - place.floor();
        let mut out = 0.0;
        for (cycle, weight) in self.cycles.iter().zip(self.weights) {
            let (a, b) = (cycle[at], cycle[at + 1]);
            out += weight * (a + (b - a) * between);
        }
        out
    }
}

/// A sine at `phase` cycles.
fn sine(phase: f32) -> f32 {
    (phase * TAU).sin()
}

/// Zero below zero, one above one, and level at both ends.
fn smoothstep(x: f32) -> f32 {
    let x = x.clamp(0.0, 1.0);
    x * x * (3.0 - 2.0 * x)
}

/// Level of a note whose fundamental is at `reach` times the Nyquist frequency: whole up to
/// four fifths of it, silent at it.
fn audible(reach: f32) -> f32 {
    1.0 - smoothstep(reach * 5.0 - 4.0)
}

/// `index` radians of phase modulation, held to what fits under the Nyquist frequency when a
/// carrier at `carrier` is modulated by something reaching up to `modulator`, both as fractions
/// of that frequency.
///
/// Sidebands past the first `index + 3` are below what can be heard, so that many have to fit;
/// below an index of a half they fall away sooner, and where only the first fits the modulation
/// is let down to nothing.
fn fitting_index(index: f32, carrier: f32, modulator: f32) -> f32 {
    let room = (1.0 - carrier) / modulator.max(1e-9);
    let most = if room >= 3.0 {
        0.5 + 0.9 * (room - 3.0)
    } else {
        0.125 * (room - 1.0).max(0.0).powi(2)
    };
    index.min(most)
}

/// How far a carrier's sidebands reach under `index` radians of modulation, by Carson's rule.
fn spread(carrier: f32, index: f32, modulator: f32) -> f32 {
    carrier + modulator * (index + index.min(1.0))
}

/// Where a voice's modulation stands on one sample.
#[derive(Clone, Copy, Debug)]
struct Modulation {
    position: f32,
    amount: f32,
    ratio: f32,
    /// The slow and the crisp modulation envelopes.
    body: f32,
    tine: f32,
    velocity: f32,
}

/// The settings a wave is shaped by that do not move with the voice.
#[derive(Clone, Copy, Debug)]
struct Recipe {
    mode: Mode,
    table: usize,
    feedback: f32,
}

/// Everything about one sample of a voice that its unison copies share.
#[derive(Clone, Copy)]
struct Shape<'a> {
    mode: Mode,
    reader: Reader<'a>,
    /// The mode's own control: a lean in cycles, a sync ratio or a fold drive.
    warp: f32,
    /// Phase deviations in cycles. The electric piano pairs use the first two as body and tine;
    /// the stack uses all three from the carrier up.
    indices: [f32; 3],
    feedback: f32,
    tine_level: f32,
}

impl<'a> Shape<'a> {
    /// The shape of a wave whose fundamental is at `reach` times the Nyquist frequency.
    fn new(banks: &'a WaveBanks, recipe: Recipe, modulation: Modulation, reach: f32) -> Self {
        let Modulation {
            position,
            amount,
            ratio,
            velocity,
            ..
        } = modulation;
        let settled = |floor: f32| floor + (1.0 - floor) * modulation.body;
        let mut warp = 0.0;
        let mut indices = [0.0; 3];
        let (mut feedback, mut tine_level) = (0.0, 0.0);
        // How many times its own frequency the wave's fundamental is taken to.
        let stretch: f32;
        if recipe.mode.is_fm() {
            let depth = amount * (SOFT_TOUCH + (1.0 - SOFT_TOUCH) * velocity);
            let operator = reach * ratio;
            // The feedback operator is a saw on its way: let it have harmonics where there is
            // room for them.
            feedback = recipe.feedback
                * MAX_FEEDBACK_CYCLES
                * ((1.0 / operator.max(1e-9) - 1.0) / 8.0).clamp(0.0, 1.0);
            let fed = operator * (1.0 + 4.0 * feedback / MAX_FEEDBACK_CYCLES);
            let body = depth * settled(FM_BODY_FLOOR);
            if recipe.mode == Mode::Fm2x2 {
                let first = fitting_index(BODY_INDEX * body, reach, reach);
                let second = fitting_index(TINE_INDEX * depth * modulation.tine, reach, fed);
                stretch = spread(1.0, first, 1.0);
                indices = [first / TAU, second / TAU, 0.0];
                tine_level =
                    TINE_LEVEL * SINE_PEAK * (2.0 * amount).min(1.0) * velocity * modulation.tine;
            } else {
                // From the top down, each operator's reach the next one's modulator.
                let third = fitting_index(STACK_INDEX[2] * depth * modulation.tine, operator, fed);
                let upper = spread(operator, third, fed);
                let second = fitting_index(STACK_INDEX[1] * body, reach, upper);
                let lower = spread(reach, second, upper);
                let first = fitting_index(STACK_INDEX[0] * body, reach, lower);
                stretch = spread(1.0, first, lower / reach.max(1e-9));
                indices = [first / TAU, second / TAU, third / TAU];
            }
        } else {
            let depth = amount * settled(WAVE_MOD_FLOOR);
            match recipe.mode {
                Mode::WarpSync => {
                    // The crossfade spreads each harmonic over a couple of its neighbours, and
                    // those have to fit as well.
                    let most = (1.0 / reach.max(1e-9) - 3.0).max(1.0);
                    warp = (1.0 + depth * ratio).min(most);
                    stretch = warp + (warp - 1.0).min(1.0);
                }
                Mode::Wavefold => {
                    let drive = FOLD_DRIVE.0 + FOLD_DRIVE.1 * depth;
                    // Folding a sine makes odd harmonics up to about three past its drive.
                    let most = (1.0 / reach.max(1e-9) - 3.0).max(0.1);
                    warp = drive.min(most);
                    stretch = 1.0 + warp;
                }
                _ => {
                    let lean = fitting_index(MAX_LEAN * depth, reach, reach);
                    warp = lean / TAU;
                    stretch = spread(1.0, lean, 1.0);
                }
            }
        }
        Self {
            mode: recipe.mode,
            reader: banks.reader(recipe.table, position, reach * stretch),
            warp,
            indices,
            feedback,
            tine_level,
        }
    }

    /// One sample of `strand` where it stands.
    fn sample(&self, strand: &mut Strand) -> f32 {
        let phase = strand.phase;
        match self.mode {
            Mode::Wavetable if self.warp <= 0.0 => self.reader.read(phase),
            Mode::Wavetable => self.reader.read(phase + self.warp * sine(phase)),
            Mode::WarpSync => {
                let here = self.reader.read(phase * self.warp);
                let fade = smoothstep((phase - (1.0 - SYNC_FADE)) / SYNC_FADE);
                if fade <= 0.0 {
                    return here;
                }
                // Where the next cycle's read already is, on its way up to its start.
                let next = self.reader.read((phase - 1.0) * self.warp);
                here + (next - here) * fade
            }
            Mode::Wavefold => (self.reader.read(phase) * self.warp).sin(),
            Mode::Fm2x2 => {
                let body = self.reader.read(phase + self.indices[0] * sine(phase));
                let striker = self.striker(strand);
                body + self.tine_level * sine(phase + self.indices[1] * striker)
            }
            Mode::Fm4Op => {
                let fourth = self.striker(strand);
                let third = sine(strand.operator + self.indices[2] * fourth);
                let second = sine(phase + self.indices[1] * third);
                self.reader.read(phase + self.indices[0] * second)
            }
        }
    }

    /// The operator that modulates itself. Averaging its last two samples is what keeps the
    /// feedback from hunting at half the sample rate.
    fn striker(&self, strand: &mut Strand) -> f32 {
        let [last, before] = strand.fed;
        let out = sine(strand.operator + self.feedback * 0.5 * (last + before));
        strand.fed = [out, last];
        out
    }
}

/// One unison copy's place in its cycles.
#[derive(Clone, Copy, Debug, Default)]
struct Strand {
    /// The note's own cycle, which the carriers and the operators at the note share.
    phase: f32,
    /// The cycle of the operators at the FM ratio.
    operator: f32,
    /// The last two samples of the operator that feeds itself.
    fed: [f32; 2],
}

impl Strand {
    /// A copy starting `phase` cycles into the wave, its operators that far along with it so
    /// every copy is the same sound shifted in time.
    fn starting(phase: f32, ratio: f32) -> Self {
        let operator = phase * ratio;
        Self {
            phase,
            operator: operator - operator.floor(),
            fed: [0.0; 2],
        }
    }

    fn advance(&mut self, step: f32, ratio: f32) {
        self.phase += step;
        self.phase -= self.phase.floor();
        self.operator += step * ratio;
        self.operator -= self.operator.floor();
    }
}

/// Takes the standing offset off a wave.
#[derive(Clone, Copy, Debug, Default)]
struct DcBlocker {
    input: f32,
    output: f32,
}

impl DcBlocker {
    fn process(&mut self, input: f32, pole: f32) -> f32 {
        self.output = input - self.input + pole * self.output;
        self.input = input;
        self.output
    }
}

/// The controls a voice follows rather than jumps to.
#[derive(Clone, Copy, Debug, Default)]
struct Followed {
    position: f32,
    amount: f32,
    ratio: f32,
    /// Cutoff before any modulation, in octaves over one hertz.
    cutoff: f32,
    velocity: f32,
}

impl Followed {
    fn approach(&mut self, target: &Self, coeff: f32) {
        self.position += (target.position - self.position) * coeff;
        self.amount += (target.amount - self.amount) * coeff;
        self.ratio += (target.ratio - self.ratio) * coeff;
        self.cutoff += (target.cutoff - self.cutoff) * coeff;
        self.velocity += (target.velocity - self.velocity) * coeff;
    }
}

/// One note's oscillators, envelopes and filters.
#[derive(Clone, Debug)]
struct WavetableVoice {
    strands: [Strand; MAX_UNISON],
    sub_phase: f32,
    /// The vibrato, restarted at every note on so a chord wobbles together.
    vibrato: Lfo,
    envelope: Adsr,
    filter_envelope: Adsr,
    /// The modulation's slow and crisp envelopes. A note off leaves them running: a bell keeps
    /// losing its brightness at the same pace after the key is up.
    body_envelope: Adsr,
    tine_envelope: Adsr,
    blockers: [DcBlocker; 2],
    filters: [Filter; 2],
    /// The tempo-synced LFO's place in its cycle, restarted at note on so it lands on the beat.
    wobble_phase: f32,
    followed: Followed,
    pitch: f32,
    frequency: f32,
    velocity: f32,
    /// Where the filter and the wave position were on the last sample, for the display.
    cutoff: f32,
    position: f32,
}

impl WavetableVoice {
    fn new(sample_rate: f32) -> Self {
        let mut envelope = Adsr::new();
        envelope.set_sample_rate(sample_rate);
        let mut vibrato = Lfo::new();
        vibrato.set_sample_rate(sample_rate);
        Self {
            strands: [Strand::default(); MAX_UNISON],
            sub_phase: 0.0,
            vibrato,
            filter_envelope: envelope.clone(),
            body_envelope: envelope.clone(),
            tine_envelope: envelope.clone(),
            envelope,
            blockers: [DcBlocker::default(); 2],
            filters: [Filter::default(); 2],
            wobble_phase: 0.0,
            followed: Followed::default(),
            pitch: 69.0,
            frequency: 440.0,
            velocity: 0.0,
            cutoff: 0.0,
            position: 0.0,
        }
    }

    /// Back to the state a note starts from on a silent voice.
    fn restart(&mut self, followed: Followed) {
        for (strand, phase) in self.strands.iter_mut().zip(START_PHASES) {
            *strand = Strand::starting(phase, followed.ratio);
        }
        // Whatever the last note left running would open this one's filter early.
        for envelope in self.envelopes() {
            envelope.silence();
        }
        self.sub_phase = 0.0;
        self.vibrato.reset();
        self.blockers = [DcBlocker::default(); 2];
        self.filters = [Filter::default(); 2];
        self.followed = followed;
    }

    /// Every envelope of the voice, the amplitude's first.
    fn envelopes(&mut self) -> [&mut Adsr; 4] {
        [
            &mut self.envelope,
            &mut self.filter_envelope,
            &mut self.body_envelope,
            &mut self.tine_envelope,
        ]
    }
}

/// A polyphonic hybrid of a morphing wavetable and four-operator FM: a stack of up to seven
/// detuned copies through a resonant 24 dB low-pass, over a clean sine sub.
///
/// Built once per [`WavetablePatch`]; see the module documentation for the signal path.
#[derive(Clone)]
pub struct Wavetable {
    patch: WavetablePatch,
    params: ParamBank,
    /// Set by `prepare`; without it there are no voices to read it either.
    banks: Option<&'static WaveBanks>,
    voices: Vec<WavetableVoice>,
    allocator: VoiceAllocator,
    sample_rate: f32,

    recipe: Recipe,
    /// What the knobs a voice follows are set to. The velocity is the voice's own.
    knobs: Followed,
    wave_env: f32,
    wave_lfo: f32,
    unison: usize,
    /// Frequency ratio of each copy in the stack, and the highest of them.
    ratios: [f32; MAX_UNISON],
    top_ratio: f32,
    /// Left and right gains of each copy, panning and the mix level folded together.
    gains: [(f32, f32); MAX_UNISON],
    sine_sub: f32,
    resonance: f32,
    /// How far the envelope and the LFO open the filter, in octaves.
    filter_env: f32,
    filter_lfo: f32,
    key_track: f32,
    filter_velocity: f32,
    lfo_beats: f32,
    glide_coeff: f32,
    follow_coeff: f32,
    dc_pole: f32,
    bend: f32,
    modulation: f32,
    channel_volume: f32,
    vibrato_depth: f32,
    output_gain: f32,
    /// The tempo the host last reported.
    bpm: f32,
    last_voice: Option<usize>,
    observer: Observer,
}

impl Wavetable {
    /// Builds the instrument with `patch`'s settings as its defaults.
    pub fn new(patch: WavetablePatch) -> Self {
        let mut synth = Self {
            patch,
            params: ParamBank::new(descriptors(patch)),
            banks: None,
            voices: Vec::new(),
            allocator: VoiceAllocator::new(),
            sample_rate: 48_000.0,
            recipe: Recipe {
                mode: Mode::Wavetable,
                table: 0,
                feedback: 0.0,
            },
            knobs: Followed::default(),
            wave_env: 0.0,
            wave_lfo: 0.0,
            unison: 1,
            ratios: [1.0; MAX_UNISON],
            top_ratio: 1.0,
            gains: [(1.0, 1.0); MAX_UNISON],
            sine_sub: 0.0,
            resonance: 0.0,
            filter_env: 0.0,
            filter_lfo: 0.0,
            key_track: 0.0,
            filter_velocity: 0.0,
            lfo_beats: 0.5,
            glide_coeff: 1.0,
            follow_coeff: 1.0,
            dc_pole: 0.0,
            bend: 0.0,
            modulation: 0.0,
            channel_volume: 1.0,
            vibrato_depth: 0.0,
            output_gain: 1.0,
            bpm: DEFAULT_BPM,
            last_voice: None,
            observer: Observer::default(),
        };
        synth.refresh();
        synth
    }

    /// Which patch this instance was built as.
    pub fn patch(&self) -> WavetablePatch {
        self.patch
    }

    fn refresh(&mut self) {
        let choice = |index, count: usize| {
            (self.params.at(index).round().max(0.0) as usize).min(count.saturating_sub(1))
        };
        self.recipe = Recipe {
            mode: Mode::ALL[choice(P_MODE, Mode::ALL.len())],
            table: choice(P_TABLE, TABLE_CHOICES.len()),
            feedback: self.params.at(P_FM_FEEDBACK),
        };
        self.lfo_beats = LFO_DIVISIONS[choice(P_LFO_RATE, LFO_DIVISIONS.len())].1;
        self.unison = choice(P_UNISON, MAX_UNISON + 1).max(1);
        self.knobs = Followed {
            position: self.params.at(P_POSITION),
            amount: self.params.at(P_FM_AMOUNT),
            ratio: self.params.at(P_FM_RATIO),
            cutoff: self.params.at(P_CUTOFF).log2(),
            velocity: 0.0,
        };
        self.wave_env = self.params.at(P_WAVE_ENV);
        self.wave_lfo = self.params.at(P_WAVE_LFO);
        let layout = unison_layout(
            self.unison,
            self.params.at(P_DETUNE),
            self.params.at(P_MIX),
            self.params.at(P_WIDTH),
        );
        self.ratios = layout.ratios;
        self.gains = layout.gains;
        self.top_ratio = self.ratios[..self.unison]
            .iter()
            .copied()
            .fold(1.0, f32::max);
        self.sine_sub = self.params.at(P_SINE_SUB);
        self.resonance = self.params.at(P_RESONANCE);
        self.filter_env = self.params.at(P_FILTER_ENV) / 12.0;
        self.filter_lfo = self.params.at(P_FILTER_LFO) / 12.0;
        self.key_track = self.params.at(P_KEY_TRACK);
        self.filter_velocity = self.params.at(P_FILTER_VELOCITY);
        self.output_gain = db_to_gain(self.params.at(P_LEVEL));
        self.vibrato_depth =
            self.params.at(P_VIBRATO) + self.params.at(P_MOD_DEPTH) * self.modulation;
        let glide = self.params.at(P_GLIDE);
        self.glide_coeff = if glide <= 0.0 {
            1.0
        } else {
            1.0 - (-SEGMENT_TIME_CONSTANTS / (glide * self.sample_rate).max(1.0)).exp()
        };
        self.follow_coeff = 1.0 - (-1.0 / (SMOOTH_SECONDS * self.sample_rate).max(1.0)).exp();
        self.dc_pole = (-TAU * DC_CORNER_HZ / self.sample_rate).exp();

        let vibrato_rate = self.params.at(P_VIBRATO_RATE);
        let mod_decay = self.params.at(P_FM_DECAY);
        let amp = [P_ATTACK, P_DECAY, P_SUSTAIN, P_RELEASE].map(|id| self.params.at(id));
        let filter = [
            P_FILTER_ATTACK,
            P_FILTER_DECAY,
            P_FILTER_SUSTAIN,
            P_FILTER_RELEASE,
        ]
        .map(|id| self.params.at(id));
        let times = [
            amp,
            filter,
            [MOD_ATTACK_SECONDS, mod_decay, 0.0, mod_decay],
            [
                MOD_ATTACK_SECONDS,
                mod_decay * CRISP_DECAY,
                0.0,
                mod_decay * CRISP_DECAY,
            ],
        ];
        for voice in &mut self.voices {
            for (envelope, [attack, decay, sustain, release]) in
                voice.envelopes().into_iter().zip(times)
            {
                envelope.set_adsr(attack, decay, sustain, release);
            }
            voice.vibrato.set_rate(vibrato_rate);
        }
    }

    /// Where `pitch` puts the controls a voice follows.
    fn targets(&self, pitch: f32, velocity: f32) -> Followed {
        Followed {
            cutoff: self.knobs.cutoff + self.key_track * (pitch - KEY_TRACK_CENTRE) / 12.0,
            velocity,
            ..self.knobs
        }
    }

    /// The frequency a note at `pitch` heads for. Nothing above the Nyquist frequency can be
    /// heard, and stopping there keeps an absurd pitch a number.
    fn target_frequency(&self, pitch: f32) -> f32 {
        pitch_to_hz(pitch + self.bend).min(0.5 * self.sample_rate)
    }

    fn note_on(&mut self, key: u8, pitch: f32, velocity: f32) {
        let velocity = finite_or(velocity, 1.0).clamp(0.0, 1.0);
        let pitch = crate::params::sounding_pitch(key, pitch);
        let Some(assignment) = self.allocator.note_on(key, velocity) else {
            return;
        };
        let target = self.target_frequency(pitch);
        let start = if self.glide_coeff >= 1.0 {
            target
        } else {
            self.last_voice
                .and_then(|index| self.voices.get(index))
                .map_or(target, |voice| voice.frequency)
        };
        let targets = self.targets(pitch, velocity);
        let Some(voice) = self.voices.get_mut(assignment.index) else {
            return;
        };
        if !assignment.stolen {
            voice.restart(targets);
        }
        voice.pitch = pitch;
        voice.velocity = velocity;
        voice.frequency = start;
        voice.wobble_phase = 0.0;
        for envelope in voice.envelopes() {
            envelope.trigger();
        }
        self.last_voice = Some(assignment.index);
    }

    /// Lets a voice go. The modulation envelopes run on by themselves.
    fn release(&mut self, index: usize) {
        if let Some(voice) = self.voices.get_mut(index) {
            voice.envelope.release();
            voice.filter_envelope.release();
        }
    }

    /// The newest notes as one cycle each of what leaves their filter.
    fn publish_motion(&mut self) {
        let Some(banks) = self.banks else {
            return;
        };
        let mut frame = MotionFrame {
            geometry: MotionGeometry::Oscillator,
            active: self.allocator.active_count(),
            expression: self.channel_volume,
            ..MotionFrame::default()
        };
        let voices = &self.voices;
        let selected = recent_voices(&self.allocator, |index| voices[index].envelope.is_active());
        for (observed, index) in frame.voices.iter_mut().zip(selected) {
            let Some(index) = index else {
                break;
            };
            let voice = &self.voices[index];
            let modulation = Modulation {
                position: voice.position,
                amount: voice.followed.amount,
                ratio: voice.followed.ratio,
                body: voice.body_envelope.level(),
                tine: voice.tine_envelope.level(),
                velocity: voice.followed.velocity,
            };
            let naive = shaped_cycle(banks, self.recipe, modulation);
            let mut cycle = [0.0; MOTION_POINTS];
            filter_cycle(
                &naive,
                voice.cutoff / voice.frequency.max(1.0),
                self.resonance,
                &mut cycle,
            );
            harmonics(&cycle, &mut observed.modes);
            let level = voice.envelope.level() * voice.followed.velocity;
            for (point, sample) in observed.points.iter_mut().zip(cycle) {
                *point = sample * level;
            }
            observed.pitch = voice.pitch + self.bend;
            observed.level = level;
            observed.contact = 0.0;
            observed.excitation = voice.cutoff;
            observed.held = self
                .allocator
                .slot(index)
                .is_some_and(|slot| slot.state == VoiceState::Held);
        }
        self.observer.publish(&frame);
    }
}

/// One cycle of a voice's wave with its modulation standing still, for the display.
///
/// Rendered at [`MOTION_POINTS`] samples a cycle by the audio path itself, so it is band-limited
/// to what the display can hold by the same rules.
fn shaped_cycle(banks: &WaveBanks, recipe: Recipe, modulation: Modulation) -> [f32; MOTION_POINTS] {
    let step = 1.0 / MOTION_POINTS as f32;
    let shape = Shape::new(banks, recipe, modulation, 2.0 * step);
    let mut strand = Strand::default();
    std::array::from_fn(|_| {
        let sample = shape.sample(&mut strand);
        strand.advance(step, modulation.ratio);
        sample
    })
}

fn descriptors(patch: WavetablePatch) -> Vec<ParamDescriptor> {
    let d = patch.defaults();
    let choice = |id, key, name, choices: &'static [Cow<'static, str>], default| {
        ParamDescriptor::new(id, key, name, 0.0, (choices.len() - 1) as f32, default)
            .with_choices(choices)
    };
    let seconds = |id, key, name, max: f32, default| {
        ParamDescriptor::new(id, key, name, 0.0, max, default)
            .with_unit(ParamUnit::Seconds)
            .with_curve(ParamValueCurve::Power(3.0))
    };
    let semitones = |id, key, name, max: f32, default| {
        ParamDescriptor::new(id, key, name, 0.0, max, default).with_unit(ParamUnit::Semitones)
    };
    let squared = ParamValueCurve::Power(2.0);
    vec![
        choice(P_TABLE, "table", "Wavetable", TABLE_CHOICES, d.table),
        choice(P_MODE, "mode", "Synth Mode", MODE_CHOICES, d.mode),
        ParamDescriptor::percent(P_POSITION, "position", "Wave Position", d.position),
        ParamDescriptor::new(
            P_WAVE_ENV,
            "wave_env",
            "Wave Envelope",
            -1.0,
            1.0,
            d.wave_env,
        )
        .with_unit(ParamUnit::Percent),
        ParamDescriptor::percent(P_WAVE_LFO, "wave_lfo", "Wave LFO", d.wave_lfo),
        ParamDescriptor::percent(P_FM_AMOUNT, "fm_amount", "FM Depth", d.fm_amount),
        ParamDescriptor::new(P_FM_RATIO, "fm_ratio", "FM Ratio", 0.5, 16.0, d.fm_ratio)
            .with_curve(ParamValueCurve::Logarithmic),
        ParamDescriptor::new(P_FM_DECAY, "fm_decay", "Mod Decay", 0.01, 8.0, d.fm_decay)
            .with_unit(ParamUnit::Seconds)
            .with_curve(ParamValueCurve::Power(3.0)),
        ParamDescriptor::percent(P_FM_FEEDBACK, "fm_feedback", "Feedback", d.fm_feedback),
        ParamDescriptor::new(
            P_UNISON,
            "unison",
            "Unison",
            1.0,
            MAX_UNISON as f32,
            d.unison,
        )
        .with_steps(MAX_UNISON as u32),
        semitones(P_DETUNE, "detune", "Detune", 1.0, d.detune).with_curve(squared),
        ParamDescriptor::percent(P_MIX, "mix", "Mix", d.mix),
        ParamDescriptor::percent(P_WIDTH, "width", "Stereo Width", d.width),
        ParamDescriptor::percent(P_SINE_SUB, "sine_sub", "Sine Sub", d.sine_sub),
        ParamDescriptor::new(P_CUTOFF, "cutoff", "Cutoff", 20.0, 20_000.0, d.cutoff)
            .with_unit(ParamUnit::Hertz)
            .with_curve(ParamValueCurve::Logarithmic),
        ParamDescriptor::percent(P_RESONANCE, "resonance", "Resonance", d.resonance),
        semitones(
            P_FILTER_ENV,
            "filter_env",
            "Filter Envelope",
            72.0,
            d.filter_env,
        ),
        ParamDescriptor::percent(P_KEY_TRACK, "key_track", "Key Tracking", d.key_track),
        ParamDescriptor::percent(
            P_FILTER_VELOCITY,
            "filter_velocity",
            "Velocity to Filter",
            d.filter_velocity,
        ),
        seconds(
            P_FILTER_ATTACK,
            "filter_attack",
            "Filter Attack",
            4.0,
            d.filter_attack,
        ),
        seconds(
            P_FILTER_DECAY,
            "filter_decay",
            "Filter Decay",
            8.0,
            d.filter_decay,
        ),
        ParamDescriptor::percent(
            P_FILTER_SUSTAIN,
            "filter_sustain",
            "Filter Sustain",
            d.filter_sustain,
        ),
        seconds(
            P_FILTER_RELEASE,
            "filter_release",
            "Filter Release",
            8.0,
            d.filter_release,
        ),
        semitones(P_FILTER_LFO, "filter_lfo", "Filter LFO", 72.0, d.filter_lfo),
        choice(
            P_LFO_RATE,
            "lfo_rate",
            "LFO Rate",
            LFO_DIVISION_CHOICES,
            d.lfo_rate,
        ),
        seconds(P_ATTACK, "attack", "Attack", 4.0, d.attack),
        seconds(P_DECAY, "decay", "Decay", 8.0, d.decay),
        ParamDescriptor::percent(P_SUSTAIN, "sustain", "Sustain", d.sustain),
        seconds(P_RELEASE, "release", "Release", 8.0, d.release),
        ParamDescriptor::new(P_GLIDE, "glide", "Glide", 0.0, 1.0, d.glide)
            .with_unit(ParamUnit::Seconds)
            .with_curve(squared),
        ParamDescriptor::new(
            P_VIBRATO_RATE,
            "vibrato_rate",
            "Vibrato Rate",
            0.1,
            12.0,
            d.vibrato_rate,
        )
        .with_unit(ParamUnit::Hertz),
        semitones(P_VIBRATO, "vibrato", "Vibrato", 2.0, d.vibrato).with_curve(squared),
        semitones(P_MOD_DEPTH, "mod_depth", "Mod Depth", 2.0, d.mod_depth).with_curve(squared),
        ParamDescriptor::decibels(P_LEVEL, "level", "Level", -60.0, 6.0, d.level),
    ]
}

impl Parameterized for Wavetable {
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

impl SegmentRenderer for Wavetable {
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
                    self.release(index);
                }
            }
            NoteEvent::AllNotesOff { .. } => {
                for index in self.allocator.release_all() {
                    self.release(index);
                }
            }
            NoteEvent::AllSoundOff { .. } => {
                for index in self.allocator.release_all() {
                    if let Some(voice) = self.voices.get_mut(index) {
                        // The amplitude alone: a modulation cut off short would be heard in
                        // the ramp.
                        voice.envelope.kill();
                    }
                }
                self.last_voice = None;
            }
            NoteEvent::PitchBend { semitones, .. } => {
                self.bend =
                    finite_or(semitones, 0.0).clamp(-MAX_BEND_SEMITONES, MAX_BEND_SEMITONES);
            }
            NoteEvent::Controller { number, value, .. } => {
                if number == 7 {
                    self.channel_volume = finite_or(value, 1.0).clamp(0.0, 1.0).powi(2);
                }
                if number == CC_MODULATION {
                    self.modulation = finite_or(value, 0.0).clamp(0.0, 1.0);
                    self.refresh();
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
        let Some(banks) = self.banks else {
            return;
        };

        let rate = self.sample_rate;
        let nyquist = 0.5 * rate;
        let recipe = self.recipe;
        let unison = self.unison;
        let (ratios, gains, top_ratio) = (self.ratios, self.gains, self.top_ratio);
        let (wave_env, wave_lfo) = (self.wave_env, self.wave_lfo);
        let (filter_env, filter_lfo) = (self.filter_env, self.filter_lfo);
        let filter_velocity = self.filter_velocity;
        let resonant_damping = damping(self.resonance);
        let (floor, ceiling) = cutoff_bounds(rate);
        let sine_sub = self.sine_sub;
        let vibrato_depth = self.vibrato_depth;
        let (glide_coeff, follow_coeff, dc_pole) =
            (self.glide_coeff, self.follow_coeff, self.dc_pole);
        let lfo_step = self.bpm / 60.0 / self.lfo_beats / rate;

        for index in 0..self.voices.len() {
            if !self.voices[index].envelope.is_active() {
                continue;
            }
            let (pitch, velocity) = (self.voices[index].pitch, self.voices[index].velocity);
            let targets = self.targets(pitch, velocity);
            let target_frequency = self.target_frequency(pitch);
            let voice = &mut self.voices[index];

            for frame in 0..left.len() {
                voice.followed.approach(&targets, follow_coeff);
                let followed = voice.followed;
                voice.frequency += (target_frequency - voice.frequency) * glide_coeff;
                let vibrato = voice.vibrato.next();
                let frequency = if vibrato_depth > 0.0 {
                    voice.frequency * (vibrato * vibrato_depth / 12.0).exp2()
                } else {
                    voice.frequency
                };

                // From nothing, up to the depth and back: a note's first wobble starts where
                // the knobs are, on the beat the note was struck.
                let wobble = 0.5 * (1.0 - (voice.wobble_phase * TAU).cos());
                voice.wobble_phase += lfo_step;
                voice.wobble_phase -= voice.wobble_phase.floor();
                let filter_envelope = voice.filter_envelope.process();
                let position = (followed.position + wave_env * filter_envelope + wave_lfo * wobble)
                    .clamp(0.0, 1.0);
                voice.position = position;

                let modulation = Modulation {
                    position,
                    amount: followed.amount,
                    ratio: followed.ratio,
                    body: voice.body_envelope.process(),
                    tine: voice.tine_envelope.process(),
                    velocity: followed.velocity,
                };
                let reach = frequency * top_ratio / nyquist;
                let shape = Shape::new(banks, recipe, modulation, reach);
                let step = frequency / rate;
                let (mut l, mut r) = (0.0f32, 0.0f32);
                for slot in 0..unison {
                    let strand = &mut voice.strands[slot];
                    let sample = shape.sample(strand);
                    strand.advance(step * ratios[slot], followed.ratio);
                    l += sample * gains[slot].0;
                    r += sample * gains[slot].1;
                }

                let touch = 1.0 - filter_velocity + filter_velocity * followed.velocity;
                let opening = filter_env * touch * filter_envelope + filter_lfo * wobble;
                let cutoff = (followed.cutoff + opening).exp2().clamp(floor, ceiling);
                voice.cutoff = cutoff;
                let g = (PI * cutoff / rate).tan();
                let resonant = SvfCoefficients::new(g, resonant_damping);
                let plain = SvfCoefficients::new(g, SQRT_2);
                let level = audible(reach);
                l = voice.blockers[0].process(l * level, dc_pole);
                r = voice.blockers[1].process(r * level, dc_pole);
                l = voice.filters[0].process(l, resonant, plain);
                r = voice.filters[1].process(r, resonant, plain);
                if sine_sub > 0.0 {
                    let sub = sine(voice.sub_phase) * sine_sub;
                    l += sub;
                    r += sub;
                }
                voice.sub_phase += step * 0.5;
                voice.sub_phase -= voice.sub_phase.floor();

                let amp = voice.envelope.process() * followed.velocity;
                match right.as_deref_mut() {
                    Some(right) => {
                        left[frame] += l * amp;
                        right[frame] += r * amp;
                    }
                    None => left[frame] += 0.5 * (l * amp + r * amp),
                }
            }

            let level = voice.envelope.level() * velocity;
            let finished = voice.envelope.is_finished();
            self.allocator.set_level(index, level);
            if finished {
                self.allocator.retire(index);
            }
        }

        let output_gain = self.output_gain * self.channel_volume;
        for sample in left.iter_mut() {
            *sample *= output_gain;
        }
        if let Some(right) = right {
            for sample in right.iter_mut() {
                *sample *= output_gain;
            }
        }
    }
}

impl Instrument for Wavetable {
    fn descriptor(&self) -> PluginDescriptor {
        PluginDescriptor::instrument(
            self.patch.id(),
            self.patch.name(),
            self.patch.description(),
            PluginCategory::Synth,
        )
    }

    fn prepare(&mut self, ctx: &PrepareContext) {
        self.sample_rate = crate::sample_rate_f32(ctx.sample_rate);
        self.banks = Some(WaveBanks::shared());
        self.voices.clear();
        self.voices
            .resize(VOICE_COUNT, WavetableVoice::new(self.sample_rate));
        self.allocator.prepare(VOICE_COUNT);
        self.bend = 0.0;
        self.modulation = 0.0;
        self.channel_volume = 1.0;
        self.last_voice = None;
        self.refresh();
    }

    fn reset(&mut self) {
        for voice in &mut self.voices {
            for envelope in voice.envelopes() {
                envelope.silence();
            }
        }
        self.allocator.clear();
        self.bend = 0.0;
        self.modulation = 0.0;
        self.channel_volume = 1.0;
        self.last_voice = None;
        // The vibrato depth is derived from the wheel, so zeroing the wheel alone would leave
        // the next note wobbling.
        self.refresh();
        self.observer.reset(MotionGeometry::Oscillator);
    }

    fn process(&mut self, events: &[NoteEvent], out: &mut AudioBuffer, ctx: &ProcessContext) {
        let frames = ctx.block_frames.min(out.frame_count());
        let bpm = ctx.bpm as f32;
        self.bpm = if bpm.is_finite() && bpm > 0.0 {
            bpm.min(1_000.0)
        } else {
            DEFAULT_BPM
        };
        render_segments(self, events, out, frames);
        downmix_to_extra_channels(out, 0, frames);
        if self.observer.due(frames, self.sample_rate) {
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::level_reference::{REFERENCE_LUFS, phrase, render};
    use crate::test_support::{
        Rig, count_allocations, goertzel, max_step, peak, peak_db, rms, zero_crossing_hz,
    };
    use auris_dsp::loudness::integrated_lufs;

    const RATE: f64 = 48_000.0;

    fn on(frame: u32, pitch: u8) -> NoteEvent {
        NoteEvent::note_on(frame, pitch, 1.0)
    }

    fn off(frame: u32, pitch: u8) -> NoteEvent {
        NoteEvent::NoteOff { frame, key: pitch }
    }

    fn rig(patch: WavetablePatch) -> Rig {
        Rig::new(Box::new(Wavetable::new(patch)), RATE, 512, 2)
    }

    fn index_of(choices: &[Cow<'static, str>], label: &str) -> f32 {
        choices.iter().position(|choice| choice == label).unwrap() as f32
    }

    /// One copy of `mode` through an open filter with flat envelopes, so a measurement is of the
    /// oscillator and nothing else.
    fn plain_at(rate: f64, mode: &str, settings: &[(&str, f32)]) -> Rig {
        let mut rig = Rig::new(
            Box::new(Wavetable::new(WavetablePatch::Wavetable)),
            rate,
            512,
            2,
        );
        for (key, value) in [
            ("mode", index_of(MODE_CHOICES, mode)),
            ("position", 0.0),
            ("wave_env", 0.0),
            ("wave_lfo", 0.0),
            ("fm_amount", 0.0),
            // Long enough to stand still under a measurement.
            ("fm_decay", 8.0),
            ("unison", 1.0),
            ("detune", 0.0),
            ("cutoff", 20_000.0),
            ("resonance", 0.0),
            ("filter_env", 0.0),
            ("key_track", 0.0),
            ("filter_attack", 0.0),
            ("filter_sustain", 1.0),
            ("attack", 0.0),
            ("sustain", 1.0),
            ("release", 0.02),
            ("level", 0.0),
        ]
        .iter()
        .chain(settings)
        {
            rig.set_param(key, *value);
        }
        rig
    }

    fn plain(mode: &str, settings: &[(&str, f32)]) -> Rig {
        plain_at(RATE, mode, settings)
    }

    /// `samples` under a Hann window, brought back to the level a bare one would read at, so a
    /// loud partial does not leak into the reading of a quiet one.
    fn windowed(samples: &[f32]) -> Vec<f32> {
        let length = samples.len() as f32;
        samples
            .iter()
            .enumerate()
            .map(|(at, sample)| sample * 2.0 * (PI * at as f32 / length).sin().powi(2))
            .collect()
    }

    /// Amplitudes of the first `count` harmonics of the note `pitch`.
    fn spectrum(samples: &[f32], rate: f64, pitch: f32, count: usize) -> Vec<f64> {
        let samples = windowed(samples);
        let note = f64::from(pitch_to_hz(pitch));
        (1..=count)
            .map(|harmonic| goertzel(&samples, rate, note * harmonic as f64))
            .collect()
    }

    /// The centre of a spectrum's power, in harmonics.
    fn centroid(levels: &[f64]) -> f64 {
        let power: f64 = levels.iter().map(|level| level * level).sum();
        let weighted: f64 = levels
            .iter()
            .enumerate()
            .map(|(at, level)| (at + 1) as f64 * level * level)
            .sum();
        weighted / power.max(1e-30)
    }

    #[test]
    fn every_patch_is_its_own_instrument_with_the_same_controls() {
        let shape = |patch| -> Vec<_> {
            Wavetable::new(patch)
                .parameters()
                .iter()
                .map(|p| (p.key.to_string(), p.name.to_string(), p.min, p.max, p.unit))
                .collect()
        };
        let reference = shape(WavetablePatch::Wavetable);
        assert_eq!(reference.len(), 34);
        for (at, a) in reference.iter().enumerate() {
            assert!(
                reference[..at].iter().all(|b| a.0 != b.0 && a.1 != b.1),
                "`{}` is not unique",
                a.1
            );
        }
        for patch in WavetablePatch::ALL {
            let synth = Wavetable::new(patch);
            assert_eq!(synth.patch(), patch);
            assert_eq!(synth.descriptor().id, patch.id());
            assert_eq!(WavetablePatch::from_id(patch.id()), Some(patch));
            assert_eq!(synth.descriptor().category, PluginCategory::Synth);
            assert_eq!(shape(patch), reference, "{patch:?}");
            assert_eq!(patch.is_mono(), patch == WavetablePatch::ModernBass);
            for (index, descriptor) in synth.parameters().iter().enumerate() {
                assert_eq!(descriptor.id.index(), index, "id of `{}`", descriptor.key);
                assert!(
                    (descriptor.min..=descriptor.max).contains(&descriptor.default),
                    "{patch:?} default for {} is out of range",
                    descriptor.key
                );
            }
        }
        assert_eq!(WavetablePatch::from_id("auris.synth.supersaw"), None);
        assert_eq!(MODE_CHOICES.len(), Mode::ALL.len());
    }

    #[test]
    fn any_patch_can_be_turned_into_any_other() {
        for from in WavetablePatch::ALL {
            for to in WavetablePatch::ALL {
                let mut turned = Wavetable::new(from);
                for descriptor in descriptors(to) {
                    turned.set_param(descriptor.id, descriptor.default);
                }
                let mut turned = Rig::new(Box::new(turned), RATE, 512, 2);
                let events = [on(0, 57)];
                assert_eq!(
                    turned.render_stereo(2_048, &events),
                    rig(to).render_stereo(2_048, &events),
                    "{from:?} → {to:?}"
                );
            }
        }
    }

    #[test]
    fn the_note_sounds_at_its_pitch_in_every_mode() {
        for (mode, amount) in [
            ("Wavetable", 0.5),
            ("Warp Sync", 0.0),
            ("Wavefold", 0.0),
            ("FM 2x2", 0.0),
            ("FM 4-Op", 0.0),
        ] {
            let rendered = plain(mode, &[("fm_amount", amount)]).render(24_000, &[on(0, 69)]);
            let measured = zero_crossing_hz(&rendered[2_048..], RATE);
            assert!(
                (measured / 440.0 - 1.0).abs() < 0.001,
                "{mode}: {measured:.2} Hz"
            );
        }
    }

    #[test]
    fn the_stored_copies_hold_the_harmonics_they_claim_and_one_level() {
        let banks = WaveBanks::shared();
        for bank in 0..TABLE_CHOICES.len() {
            for frame in 0..FRAMES {
                let full = &banks.cycles[WaveBanks::index(bank, frame, 0)][..TABLE_SIZE];
                assert!(
                    (rms(full) - FRAME_RMS).abs() < 1e-3,
                    "bank {bank} frame {frame}: {}",
                    rms(full)
                );
                for level in 0..MIP_LEVELS {
                    let cycle = &banks.cycles[WaveBanks::index(bank, frame, level)];
                    assert_eq!(cycle[0], cycle[TABLE_SIZE]);
                    let top = MAX_HARMONICS >> level;
                    for harmonic in [top + 1, top + 2, top * 2, 700] {
                        let above =
                            goertzel(&cycle[..TABLE_SIZE], TABLE_SIZE as f64, harmonic as f64);
                        assert!(
                            above < 1e-5,
                            "bank {bank} frame {frame} copy {level}: {above} at {harmonic}"
                        );
                    }
                    // The note itself is in every copy at one level.
                    let note = goertzel(&cycle[..TABLE_SIZE], TABLE_SIZE as f64, 1.0);
                    let whole = goertzel(full, TABLE_SIZE as f64, 1.0);
                    assert!(note > 0.05 && (note - whole).abs() < 1e-4);
                }
            }
        }
    }

    #[test]
    fn the_copy_read_always_fits_and_never_steps() {
        let mut before: Option<f32> = None;
        for cents in 0..14_000 {
            let reach = 1e-3 * (f64::from(cents) / 1_200.0).exp2() as f32;
            let (level, thinner) = mip(reach);
            if reach <= 1.0 {
                assert!(
                    (MAX_HARMONICS >> level) as f32 * reach <= 1.0001,
                    "copy {level} at {reach}"
                );
            }
            // How far down the copies the read stands, as one number.
            let place = level as f32 + thinner;
            if let Some(before) = before {
                assert!(
                    (0.0..0.01).contains(&(place - before)),
                    "stepped at {reach}"
                );
            }
            before = Some(place);
        }
        assert_eq!(mip(0.0), (0, 0.0));
        assert_eq!(mip(f32::INFINITY), (MIP_LEVELS - 1, 0.0));
    }

    #[test]
    fn moving_the_position_changes_the_harmonics_of_every_table() {
        for (table, name) in TABLE_CHOICES.iter().enumerate() {
            let at = |position: f32| {
                let mut rig = plain(
                    "Wavetable",
                    &[("table", table as f32), ("position", position)],
                );
                let rendered = rig.render(24_000, &[on(0, 45)]);
                (
                    spectrum(&rendered[4_800..], RATE, 45.0, 60),
                    rms(&rendered[4_800..]),
                )
            };
            let frames: Vec<_> = (0..5).map(|step| at(step as f32 / 4.0)).collect();
            for pair in frames.windows(2) {
                let moved: f64 = pair[0]
                    .0
                    .iter()
                    .zip(&pair[1].0)
                    .map(|(a, b)| (a - b).powi(2))
                    .sum::<f64>()
                    .sqrt();
                assert!(moved > 0.08, "{name}: moved by {moved}");
            }
            // It is the tone that moves, not the loudness.
            for (_, level) in &frames {
                assert!((0.35..0.55).contains(level), "{name}: {level}");
            }
            let centres = frames.iter().map(|(levels, _)| centroid(levels));
            let (dark, bright) = centres.fold((f64::MAX, 0.0f64), |(low, high), centre| {
                (low.min(centre), high.max(centre))
            });
            assert!(bright > dark * 1.6, "{name}: {dark} → {bright}");
        }
    }

    #[test]
    fn the_wave_envelope_and_the_wave_lfo_move_the_position() {
        let bright = |rendered: &[f32]| centroid(&spectrum(rendered, RATE, 45.0, 40));
        let mut swept = plain(
            "Wavetable",
            &[
                ("wave_env", 1.0),
                ("filter_decay", 1.0),
                ("filter_sustain", 0.0),
            ],
        );
        let rendered = swept.render(48_000, &[on(0, 45)]);
        let (early, late) = (bright(&rendered[..4_800]), bright(&rendered[40_000..]));
        assert!(early > late * 1.5, "envelope: {early} → {late}");

        // Half notes at 120 BPM: back at the knob every second, furthest half way there.
        let mut wobbling = plain("Wavetable", &[("wave_lfo", 1.0), ("lfo_rate", 1.0)]);
        let rendered = wobbling.render(72_000, &[on(0, 45)]);
        let (open, closed) = (
            bright(&rendered[21_600..26_400]),
            bright(&rendered[45_600..50_400]),
        );
        assert!(open > closed * 1.5, "LFO: {open} at the top, {closed}");
    }

    /// The loudest thing between 100 Hz and the Nyquist frequency that is not a harmonic of the
    /// note, against the loudest harmonic.
    fn inharmonic(rendered: &[f32], rate: f64, pitch: f32) -> (f64, f64) {
        let note = f64::from(pitch_to_hz(pitch));
        let samples = windowed(rendered);
        let width = rate / samples.len() as f64;
        let loudest = (1..)
            .map(|harmonic| f64::from(harmonic) * note)
            .take_while(|hz| *hz < rate * 0.5)
            .map(|hz| goertzel(&samples, rate, hz))
            .fold(0.0, f64::max);
        // Where a harmonic past the Nyquist frequency would fold back to.
        let (mut worst, mut at) = (0.0, 0.0);
        for harmonic in 1..400 {
            let hz = f64::from(harmonic) * note;
            let folded = (hz - (hz / rate).round() * rate).abs();
            let from_harmonic = (folded / note - (folded / note).round()).abs() * note;
            if hz < rate * 0.5 || folded < 100.0 || from_harmonic < 20.0 * width {
                continue;
            }
            let level = goertzel(&samples, rate, folded);
            if level > worst {
                (worst, at) = (level, folded);
            }
        }
        (worst / loudest.max(1e-12), at)
    }

    #[test]
    fn high_notes_do_not_alias_in_any_mode() {
        let mut failures = Vec::new();
        // Every mode at half and at full depth, with a rich table where there is one. A fold of
        // a whole saw and a stack at full tilt are never quite band-limited; what is left has to
        // stay where the note covers it.
        for (mode, amount, ratio, position, ceiling) in [
            ("Wavetable", 0.0, 2.0, 0.43, 1e-3),
            ("Wavetable", 1.0, 2.0, 0.43, 3e-3),
            ("Warp Sync", 0.5, 4.0, 0.43, 6e-3),
            ("Warp Sync", 1.0, 16.0, 0.43, 6e-3),
            ("Wavefold", 0.5, 2.0, 0.43, 6e-3),
            ("Wavefold", 1.0, 2.0, 0.43, 6e-3),
            ("FM 2x2", 0.5, 14.0, 0.0, 6e-3),
            ("FM 2x2", 1.0, 7.0, 0.43, 6e-3),
            ("FM 4-Op", 0.5, 2.0, 0.0, 6e-3),
            ("FM 4-Op", 1.0, 3.0, 0.43, 6e-3),
        ] {
            for pitch in [72u8, 84, 91, 96, 103, 108, 115, 120, 127] {
                let mut rig = plain(
                    mode,
                    &[
                        ("fm_amount", amount),
                        ("fm_ratio", ratio),
                        ("fm_feedback", 0.5),
                        ("position", position),
                    ],
                );
                let rendered = rig.render(28_800, &[on(0, pitch)]);
                assert!(
                    rms(&rendered[4_800..]) > 0.01,
                    "{mode} at {pitch} is silent"
                );
                let (worst, at) = inharmonic(&rendered[4_800..], RATE, f32::from(pitch));
                if worst > ceiling {
                    failures.push(format!("{mode} {amount} at {pitch}: {worst:.5} at {at:.0}"));
                }
            }
        }
        assert!(failures.is_empty(), "{failures:#?}");
    }

    #[test]
    fn a_table_without_copies_would_alias() {
        // What the copies buy: the same saw read whole at the same note.
        let banks = WaveBanks::shared();
        let whole = banks.reader(0, 3.0 / 7.0, 0.0);
        let step = pitch_to_hz(108.0) / RATE as f32;
        let mut phase = 0.0f32;
        let rendered: Vec<f32> = (0..24_000)
            .map(|_| {
                phase = (phase + step).fract();
                whole.read(phase)
            })
            .collect();
        let (worst, _) = inharmonic(&rendered, RATE, 108.0);
        assert!(worst > 0.05, "{worst}");
    }

    #[test]
    fn a_note_above_the_nyquist_frequency_is_silent() {
        // MIDI 127 is 12.5 kHz: past the end of an 8 kHz stream, and two octaves of bend put it
        // past the end of any.
        let rendered =
            plain_at(8_000.0, "Wavetable", &[("sine_sub", 0.0)]).render(4_000, &[on(0, 127)]);
        assert!(peak(&rendered[400..]) < 1e-3, "{}", peak(&rendered[400..]));
        let bend = NoteEvent::PitchBend {
            frame: 0,
            semitones: 24.0,
        };
        let rendered = plain("Wavetable", &[]).render(24_000, &[bend, on(0, 127)]);
        assert!(peak(&rendered[2_400..]) < 1e-3);
    }

    #[test]
    fn the_sync_ratio_moves_a_peak_through_a_steady_pitch() {
        let at = |amount: f32| {
            let mut rig = plain("Warp Sync", &[("fm_amount", amount), ("fm_ratio", 8.0)]);
            let rendered = rig.render(14_400, &[on(0, 45)]);
            let levels = spectrum(&rendered[2_400..], RATE, 45.0, 30);
            let loudest = (0..levels.len())
                .max_by(|a, b| levels[*a].total_cmp(&levels[*b]))
                .unwrap();
            (loudest + 1, max_step(&rendered[2_400..]))
        };
        assert_eq!(at(0.0).0, 1, "no sync leaves the sine");
        let ((low, _), (high, step)) = (at(0.4), at(1.0));
        assert!(low >= 3 && high > low + 2, "peaks at {low} and {high}");
        // A sine nine times as fast steps by nine times as much and no more: no edge.
        let smooth = SINE_PEAK * TAU * 9.5 * 110.0 / RATE as f32;
        assert!(
            step < smooth,
            "stepped by {step}, a smooth wave by {smooth}"
        );
    }

    #[test]
    fn folding_turns_a_sine_into_odd_harmonics() {
        let at = |amount: f32| {
            let mut rig = plain("Wavefold", &[("fm_amount", amount)]);
            let rendered = rig.render(14_400, &[on(0, 57)]);
            spectrum(&rendered[2_400..], RATE, 57.0, 6)
        };
        let (flat, folded) = (at(0.0), at(1.0));
        assert!(flat[2] < flat[0] * 0.05, "{flat:?}");
        assert!(folded[2] > folded[0] * 0.3, "{folded:?}");
        assert!(folded[1] < folded[0] * 0.01, "{folded:?}");
    }

    #[test]
    fn the_two_fm_modes_make_different_sidebands() {
        // Ratio seven, so the pairs' tine stands clear of the body.
        let at = |mode: &str, amount: f32| {
            let mut rig = plain(mode, &[("fm_amount", amount), ("fm_ratio", 7.0)]);
            let rendered = rig.render(9_600, &[on(0, 57)]);
            spectrum(&rendered[960..], RATE, 57.0, 24)
        };
        for mode in ["FM 2x2", "FM 4-Op"] {
            let clean = at(mode, 0.0);
            let bright = at(mode, 0.6);
            assert!(
                clean[1..].iter().all(|level| *level < clean[0] * 1e-3),
                "{mode} is a sine with no depth: {clean:?}"
            );
            let side = bright[1..]
                .iter()
                .map(|level| level * level)
                .sum::<f64>()
                .sqrt();
            assert!(
                side > bright[0] * 0.2,
                "{mode} has no sidebands: {bright:?}"
            );
        }
        let (pairs, stack) = (at("FM 2x2", 0.6), at("FM 4-Op", 0.6));
        // The tine puts its lines either side of the seventh and leaves the fourth and the
        // eleventh hollow; the stack modulates everything by everything and fills them in.
        let tine = pairs[5] + pairs[7];
        let hollow = pairs[10] + pairs[11];
        assert!(tine > hollow * 3.0, "{pairs:?}");
        let power = |levels: &[f64]| levels.iter().map(|level| level * level).sum::<f64>();
        let distance: f64 = pairs
            .iter()
            .zip(&stack)
            .map(|(a, b)| (a / power(&pairs).sqrt() - b / power(&stack).sqrt()).powi(2))
            .sum::<f64>()
            .sqrt();
        assert!(distance > 0.4, "{distance}\n{pairs:?}\n{stack:?}");
        assert!((stack[10] + stack[11]) / power(&stack).sqrt() > hollow / power(&pairs).sqrt());
    }

    #[test]
    fn the_ratio_places_the_tine() {
        let at = |ratio: f32| {
            let mut rig = plain("FM 2x2", &[("fm_amount", 0.6), ("fm_ratio", ratio)]);
            let rendered = rig.render(9_600, &[on(0, 57)]);
            let levels = spectrum(&rendered[960..], RATE, 57.0, 18);
            (levels[5] + levels[7], levels[12] + levels[14])
        };
        let (seven, fourteen) = (at(7.0), at(14.0));
        assert!(seven.0 > fourteen.0 * 4.0, "{seven:?} {fourteen:?}");
        assert!(fourteen.1 > 0.05, "{fourteen:?}");
    }

    #[test]
    fn the_electric_piano_strikes_bright_mellows_and_answers_velocity() {
        let note = |velocity: f32| {
            let mut rig = rig(WavetablePatch::FmEp);
            rig.set_param("unison", 1.0);
            let rendered = rig.render(48_000, &[NoteEvent::note_on(0, 60, velocity)]);
            let at = |range: std::ops::Range<usize>| {
                let levels = spectrum(&rendered[range], RATE, 60.0, 16);
                (levels[12] + levels[14]) / levels[0]
            };
            (at(0..4_800), at(24_000..33_600))
        };
        let ((hard, later), (soft, _)) = (note(1.0), note(0.3));
        assert!(hard > 0.1, "the tine is {hard} of the note");
        assert!(later < hard * 0.1, "{hard} → {later}");
        assert!(soft < hard * 0.35, "soft {soft}, hard {hard}");
    }

    #[test]
    fn feedback_roughens_the_tine() {
        let at = |feedback: f32| {
            let mut rig = plain(
                "FM 2x2",
                &[
                    ("fm_amount", 0.5),
                    ("fm_ratio", 3.0),
                    ("fm_feedback", feedback),
                ],
            );
            let rendered = rig.render(9_600, &[on(0, 45)]);
            let levels = spectrum(&rendered[960..], RATE, 45.0, 40);
            levels[15..].iter().sum::<f64>()
        };
        assert!(at(1.0) > at(0.0) * 1.5, "{} {}", at(0.0), at(1.0));
    }

    #[test]
    fn unison_is_wide_and_its_downmix_is_the_mono_stack() {
        let render = |width: f32, channels: usize| {
            let mut synth = Wavetable::new(WavetablePatch::FutureChord);
            synth.set_param_by_key("width", width);
            let mut rig = Rig::new(Box::new(synth), RATE, 512, channels);
            rig.render_stereo(24_000, &[on(0, 60)])
        };
        let (l, r) = render(1.0, 2);
        let mid: Vec<f32> = l.iter().zip(&r).map(|(l, r)| (l + r) * 0.5).collect();
        let side: Vec<f32> = l.iter().zip(&r).map(|(l, r)| (l - r) * 0.5).collect();
        let ratio = rms(&side[4_800..]) / rms(&mid[4_800..]);
        assert!(ratio > 0.3, "side/mid {ratio:.3}");

        let (narrow_l, narrow_r) = render(0.0, 2);
        assert_eq!(narrow_l, narrow_r);
        let (mono, _) = render(1.0, 1);
        for other in [&narrow_l, &mono] {
            let error: Vec<f32> = mid.iter().zip(other.iter()).map(|(a, b)| a - b).collect();
            assert!(peak(&error) < peak(&mid) * 1e-3, "{}", peak(&error));
        }
        // The rig holds every channel past the second to the downmix.
        render(1.0, 4);

        let (l, r) = rig(WavetablePatch::ModernBass).render_stereo(9_600, &[on(0, 36)]);
        assert_eq!(l, r, "the bass is centred");
    }

    #[test]
    fn the_filter_closes_and_its_envelope_sweeps_it() {
        let saw = |settings: &[(&str, f32)]| {
            let mut rig = plain("Wavetable", settings);
            rig.set_param("position", 3.0 / 7.0);
            rig.render(48_000, &[on(0, 45)])
        };
        let top = |samples: &[f32]| goertzel(&windowed(samples), RATE, 1_760.0);
        let open = saw(&[]);
        let closed = saw(&[("cutoff", 440.0)]);
        // Two octaves over a 24 dB/octave corner.
        let fall = top(&closed[4_800..]) / top(&open[4_800..]);
        assert!((0.002..0.008).contains(&fall), "fell to {fall}");

        let swept = saw(&[
            ("cutoff", 200.0),
            ("filter_env", 60.0),
            ("filter_decay", 0.8),
            ("filter_sustain", 0.0),
        ]);
        assert!(top(&swept[480..5_280]) > 20.0 * top(&swept[40_000..]));
        let ringing = saw(&[("cutoff", 1_760.0), ("resonance", 1.0)]);
        let flat = saw(&[("cutoff", 1_760.0)]);
        assert!(top(&ringing[4_800..]) > 2.5 * top(&flat[4_800..]));
    }

    #[test]
    fn the_sine_sub_sounds_an_octave_down_and_clean() {
        let rendered =
            plain("Wavetable", &[("sine_sub", 0.5), ("cutoff", 20.0)]).render(24_000, &[on(0, 69)]);
        let at = |hz| goertzel(&windowed(&rendered[4_800..]), RATE, hz);
        assert!((at(220.0) - 0.5).abs() < 0.01, "{}", at(220.0));
        assert!(at(660.0) < 1e-3);
    }

    #[test]
    fn glide_starts_the_next_note_at_the_last_one() {
        let mut rig = plain("Wavetable", &[("glide", 0.2)]);
        rig.render(4_800, &[on(0, 57)]);
        let next = rig.render(24_000, &[off(0, 57), on(0, 69)]);
        let early = zero_crossing_hz(&next[..1_200], RATE);
        let settled = zero_crossing_hz(&next[14_400..], RATE);
        assert!(early < 330.0, "glided note started at {early:.1} Hz");
        assert!((settled - 440.0).abs() < 1.0, "{settled}");
    }

    #[test]
    fn turning_a_knob_under_a_held_note_does_not_step() {
        // The wave's own largest step is the yardstick: a jump in position, depth or cutoff
        // landing in one sample would stand many times over it. A filter thrown wide open lets
        // the wave catch up with its own phase, which is quick but not a step.
        for (mode, key, from, to, most) in [
            ("Wavetable", "position", 0.0, 0.2, 1.3),
            ("FM 2x2", "fm_amount", 0.0, 0.3, 1.3),
            ("Wavetable", "cutoff", 200.0, 20_000.0, 2.5),
        ] {
            let mut rig = plain(mode, &[(key, from)]);
            rig.render(4_800, &[on(0, 45)]);
            rig.set_param(key, to);
            let turning = max_step(&rig.render(480, &[]));
            rig.render(4_800, &[]);
            let settled = max_step(&rig.render(4_800, &[]));
            assert!(
                turning < settled * most + 1e-3,
                "{key}: {turning} while turning, {settled} settled"
            );
        }
    }

    #[test]
    fn a_stolen_voice_does_not_click() {
        // Eleven notes on ten voices of sines: the eleventh takes over a sounding one.
        let mut rig = plain("FM 2x2", &[("fm_amount", 0.3), ("attack", 0.005)]);
        let chord: Vec<_> = (0..VOICE_COUNT as u8).map(|i| on(0, 45 + i)).collect();
        let before = max_step(&rig.render(9_600, &chord)[4_800..]);
        let after = max_step(&rig.render(9_600, &[NoteEvent::note_on(100, 48, 0.2)]));
        assert_eq!(rig.instrument.active_voices(), VOICE_COUNT);
        assert!(after < before * 1.4, "{before} → {after}");
    }

    #[test]
    fn a_synced_wave_carries_no_standing_offset() {
        let mut rig = plain("Warp Sync", &[("fm_amount", 0.37), ("fm_ratio", 3.3)]);
        let rendered = rig.render(48_000, &[on(0, 57)]);
        let mean = rendered[24_000..].iter().sum::<f32>() / 24_000.0;
        assert!(mean.abs() < 2e-3, "{mean}");
    }

    #[test]
    fn every_patch_is_held_to_the_reference_loudness() {
        let mut table = String::new();
        let mut failures = 0;
        for patch in WavetablePatch::ALL {
            let mut synth = Wavetable::new(patch);
            let rendered = render(&mut synth, &phrase(patch.id()));
            let lufs = integrated_lufs(&rendered).unwrap();
            let loudest = peak_db(rendered.channel(0)).max(peak_db(rendered.channel(1)));
            table += &format!("{:28} {lufs:7.2} LUFS {loudest:7.2} dBFS\n", patch.id());
            if (lufs - REFERENCE_LUFS).abs() > 0.4 || loudest >= -1.5 {
                failures += 1;
            }
        }
        println!("{table}");
        assert_eq!(failures, 0, "\n{table}");
    }

    #[test]
    fn no_two_patches_sound_alike() {
        // Level in eight octaves over eight slices of a note and its release: how bright, how
        // long and how it moves, all of which tell the patches apart.
        let print = |patch| -> Vec<f64> {
            let rendered = rig(patch).render(57_600, &[on(0, 57), off(38_400, 57)]);
            let mut print = Vec::new();
            for slice in rendered.chunks(7_200) {
                let levels = spectrum(slice, RATE, 57.0, 60);
                for (low, high) in [(1, 1), (2, 2), (3, 4), (5, 8), (9, 16), (17, 32), (33, 60)] {
                    let power: f64 = levels[low - 1..high].iter().map(|l| l * l).sum();
                    print.push((10.0 * power.max(1e-9).log10()).max(-70.0));
                }
            }
            print
        };
        let prints: Vec<_> = WavetablePatch::ALL.map(|p| (p, print(p))).into();
        for (at, (a, first)) in prints.iter().enumerate() {
            for (b, second) in &prints[..at] {
                let apart = (first
                    .iter()
                    .zip(second)
                    .map(|(x, y)| (x - y).powi(2))
                    .sum::<f64>()
                    / first.len() as f64)
                    .sqrt();
                assert!(apart > 4.5, "{a:?} and {b:?} are {apart:.1} dB apart");
            }
        }
    }

    #[test]
    fn every_patch_falls_silent_after_its_release() {
        for patch in WavetablePatch::ALL {
            let mut rig = rig(patch);
            rig.render(24_000, &[on(0, 60), off(20_000, 60)]);
            let tail = rig.render(48_000 * 4, &[]);
            assert!(peak_db(&tail[tail.len() - 4_800..]) < -90.0, "{patch:?}");
            assert_eq!(rig.instrument.active_voices(), 0, "{patch:?}");
        }
    }

    #[test]
    fn the_block_size_does_not_change_a_sample() {
        let events = [
            on(3, 48),
            on(700, 55),
            NoteEvent::PitchBend {
                frame: 1_001,
                semitones: 1.5,
            },
            NoteEvent::Controller {
                frame: 1_777,
                number: CC_MODULATION,
                value: 0.7,
            },
            off(2_500, 48),
            on(2_500, 72),
        ];
        for patch in WavetablePatch::ALL {
            let at = |block| {
                Rig::new(Box::new(Wavetable::new(patch)), RATE, block, 2)
                    .render_stereo(6_000, &events)
            };
            let reference = at(512);
            for block in [1, 37, 6_000] {
                assert!(at(block) == reference, "{patch:?} in blocks of {block}");
            }
        }
    }

    #[test]
    fn nothing_allocates_while_playing_or_being_watched() {
        for patch in WavetablePatch::ALL {
            let mut synth = Wavetable::new(patch);
            synth.prepare(&PrepareContext::new(RATE, 256, 2));
            synth.motion_monitor().unwrap().watch(true);
            let mut buffer = AudioBuffer::stereo(256, RATE);
            let ctx = ProcessContext::realtime(RATE, 256, 0, 120.0, true);
            let modes = descriptors(patch)[P_MODE as usize].clone();
            let allocations = count_allocations(|| {
                for pitch in 30..70 {
                    synth.set_param(modes.id, f32::from(pitch % 5));
                    synth.process(&[on(0, pitch), off(90, pitch - 3)], &mut buffer, &ctx);
                }
                synth.reset();
            });
            assert_eq!(allocations, 0, "{patch:?}");
        }
    }

    #[test]
    fn extremes_stay_finite_and_bounded() {
        let descriptors = descriptors(WavetablePatch::Wavetable);
        let bends = [240.0, -240.0, 24.0, -24.0, f32::NAN, f32::INFINITY];
        for mode in 0..Mode::ALL.len() {
            for travel in [0.0f32, 0.5, 1.0] {
                for rate in [8_000.0, 44_100.0, 96_000.0, 192_000.0, f64::MAX] {
                    let mut synth = Wavetable::new(WavetablePatch::Wavetable);
                    for descriptor in &descriptors {
                        synth.set_param(descriptor.id, descriptor.denormalize(travel));
                    }
                    synth.set_param_by_key("mode", mode as f32);
                    let mut rig = Rig::new(Box::new(synth), rate, 256, 2);
                    let mut events = Vec::new();
                    for (at, pitch) in [0u8, 1, 24, 60, 96, 126, 127].into_iter().enumerate() {
                        let frame = at as u32 * 200;
                        events.push(on(frame, pitch));
                        events.push(NoteEvent::PitchBend {
                            frame: frame + 100,
                            semitones: bends[at % bends.len()],
                        });
                    }
                    for (pitch, velocity) in [
                        (f32::NAN, f32::NAN),
                        (f32::INFINITY, f32::INFINITY),
                        (1e30, 1.0),
                        (-1e30, -1.0),
                    ] {
                        events.push(NoteEvent::NoteOn {
                            frame: 1_500,
                            key: 60,
                            pitch,
                            velocity,
                        });
                    }
                    let rendered = rig.render(3_000, &events);
                    let what = format!("mode {mode}, travel {travel}, {rate} Hz");
                    assert!(rendered.iter().all(|s| s.is_finite()), "{what}");
                    assert!(peak(&rendered) < 64.0, "{what}: {}", peak(&rendered));
                }
            }
        }
    }

    #[test]
    fn a_parameter_that_is_not_a_number_is_the_default() {
        for patch in WavetablePatch::ALL {
            let mut synth = Wavetable::new(patch);
            for value in [f32::NAN, f32::INFINITY, f32::NEG_INFINITY] {
                for descriptor in descriptors(patch) {
                    synth.set_param(descriptor.id, value);
                }
            }
            let mut turned = Rig::new(Box::new(synth), RATE, 512, 2);
            let events = [on(0, 60)];
            assert_eq!(
                turned.render(2_048, &events),
                rig(patch).render(2_048, &events)
            );
        }
    }

    #[test]
    fn reset_silences_and_rewinds() {
        for patch in WavetablePatch::ALL {
            let mut rig = rig(patch);
            let events = [on(0, 60)];
            let first = rig.render(4_096, &events);
            let wheel = NoteEvent::Controller {
                frame: 0,
                number: CC_MODULATION,
                value: 1.0,
            };
            rig.render(512, &[wheel]);
            rig.instrument.reset();
            assert!(rig.render(512, &[]).iter().all(|s| *s == 0.0));
            assert_eq!(rig.instrument.active_voices(), 0);
            assert!(rig.render(4_096, &events) == first, "{patch:?}");
        }
    }

    #[test]
    fn a_watched_voice_publishes_its_filtered_cycle() {
        let watch = |settings: &[(&str, f32)]| {
            let mut rig = plain("Wavetable", settings);
            let monitor = rig.instrument.motion_monitor().unwrap();
            monitor.watch(true);
            rig.render(9_600, &[NoteEvent::note_on(0, 57, 0.8)]);
            monitor.read().expect("a published frame")
        };
        let frame = watch(&[]);
        assert_eq!(frame.geometry, MotionGeometry::Oscillator);
        assert_eq!(frame.active, 1);
        let voice = &frame.voices[0];
        assert!(voice.held && (voice.level - 0.8).abs() < 1e-3);
        assert_eq!(voice.pitch, 57.0);
        assert!((voice.excitation / 20_000.0 - 1.0).abs() < 0.01);
        assert!((peak(&voice.points) - voice.level).abs() < 1e-4);
        // Position zero is a sine.
        assert!(voice.modes[1..].iter().all(|mode| *mode < 0.02));
        // A saw shows its series, and loses it to a filter closed on the note.
        let saw = watch(&[("position", 3.0 / 7.0)]);
        assert!((saw.voices[0].modes[1] - 0.5).abs() < 0.05);
        let dark = watch(&[("position", 3.0 / 7.0), ("cutoff", 220.0)]);
        assert!(dark.voices[0].modes[3] < 0.02);
        // The FM modes show their sidebands too.
        let fm = watch(&[("mode", 3.0), ("fm_amount", 0.6)]);
        assert!(fm.voices[0].modes[1] > 0.15, "{:?}", fm.voices[0].modes);
    }
}
