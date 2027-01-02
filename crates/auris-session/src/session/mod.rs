//! The editing session: one document, one engine, one command per user action.
//!
//! [`Session`] owns the document, the plugin registry, the audio engine and the undo history, and
//! exposes one method per user-level command. Every frontend drives the application through this
//! module and through nothing else.
//!
//! # Where things are
//!
//! Here: [`Session`] itself, everything it hands back — [`SessionOptions`], [`AudioStatus`],
//! [`SaveReport`], [`MidiReport`] — and the spine the rest of the module leans
//! on. The spine is four groups and nothing more: opening a session, reading the document,
//! recording an undo step, and rebuilding the render graph. Nearly every command in the files
//! beside this one ends by calling into two of them, which is what keeps the document, the
//! history and the audio thread in step without each command remembering to.
//!
//! The rest is a file per thing a user could ask for. `transport` runs the clock and moves the
//! tempo and the meter under it; `harmony` is the key, the chords, the sections, and hearing any
//! of them; `tracks` is what plays and where its audio goes; `clips` is what sits on a track and
//! `generated` is the half of those that write themselves; `notes` is what is inside one;
//! `mixer` is the strip, its parameters and the lanes that drive them; `files` is everything that
//! reaches the disk and `assets` is how a saved document finds the files it only names;
//! `accompany` writes parts around one clip of the document; `clipboard` is cut, copy and paste over both of the
//! things a user can select. `record` and `monitor` are the two halves of the input device — what
//! is kept, and what is merely heard — and share it rather than each opening one. `typing` is the
//! computer keyboard played as an instrument, for a desk with no MIDI keyboard on it.
//!
//! Every one of them is `impl Session`, so no path a caller writes changes. And because they are
//! *children* of this module rather than neighbours of it, they read [`Session`]'s private fields
//! as they always did — the split opened up nothing except a handful of helpers that two files
//! now share.

pub mod accompaniment;
mod accompany;
mod agent_history;
pub mod audio_assets;
pub(crate) mod audio_query;
pub use audio_query::{AudioTimbreQuery, MAX_QUERY_SECONDS};
mod composition_inspection;
mod song_candidates;
pub use song_candidates::{
    SongCandidate, SongIdea, SongRequest, SongSinger, SongSinging, SongSourceChoice, WorkshopDraft,
};
mod batch_editing;
pub use batch_editing::{InstrumentParamChange, InstrumentParamEdit};
pub mod cue;
mod setup_tracks;
pub mod sfx_design;
pub mod sound_design;
pub(crate) mod sound_search;
mod soundfont_removal;
mod sounds;
pub use setup_tracks::{SetupClip, SetupTrack, SetupTrackKind};
pub use sound_search::{SoundFilter, SoundLibraryJob, SoundSearch, SoundSource};
mod analysis;
mod assets;
mod audition;
mod autosave;
mod calibrate;
mod checkpoints;
#[cfg(test)]
mod choir_tests;
mod clip_time;
mod clipboard;
mod clips;
mod comments;
pub use comments::CommentHost;
mod convert;
mod disk_cache;
mod drum_analysis;
mod envelope;
mod event_list;
mod song_sources;
mod song_timeline;
pub use envelope::{ENVELOPE_PITCHES, SoundEnvelope};
pub use event_list::{ClipEvent, ClipEventKind, EventEdit, EventRef, clip_events};
pub mod arrangement_shape;
mod drum_assignments;
mod drum_map;
mod drum_samples;
pub use drum_map::{
    DrumKitAxes, DrumKitCharacter, DrumKitCluster, DrumKitMap, DrumKitPoint, DrumMapJob,
    DrumPreviewJob, DrumPreviewKind, DrumSearchQuery, DrumTargets,
};
mod dynamics;
mod files;
mod generated;
mod glissando;
mod harmony;
mod hosted;
mod layers;
mod levels;
pub mod lyric_accent;
pub mod lyric_harness;
mod lyric_lines;
pub mod lyric_rhythm;
pub(crate) mod lyric_slots;
mod lyrics;
pub mod melody_form;
pub mod melody_shape;
mod midi_input;
mod mixer;
mod monitor;
mod multitrack_transcription;
mod musical_analysis;
mod note_preview;
mod note_take;
pub(crate) mod notes;
mod output_preview;
mod perform;
mod performance_presets;
mod physical_sounds;
pub(crate) mod plugin_discovery;
pub mod plugin_relink;
pub mod plugin_state;
mod plugin_trust;
mod portable_plugin;
mod punch;
mod readiness;
mod recognition;
mod record;
mod resonance;
mod rhythm;
mod samples;
pub mod style_checks;
pub use drum_samples::{
    DrumPad, DrumPadEdit, HI_HAT_CHOKE, PAD_MAX_GAIN_DB, PAD_MIN_GAIN_DB, PAD_TUNE_RANGE,
};
pub use samples::{
    AgentSample, DEFAULT_SAMPLE_ROOT, DetectedPitch, SampleZoneEdit, SampleZoneView, detect_pitch,
    parse_root_note,
};
mod workspace;
pub use workspace::workspace_relative;
#[cfg(test)]
mod shared_font_tests;
mod singer;
mod voice_banks;
pub use voice_banks::{StagedVoiceBank, stage_project_voice_bank, voice_folder_notices};
pub mod source_material;
mod spectrogram;
mod step_input;
mod timbre;
mod tracks;
mod transport;
pub(crate) mod tuning;
mod typing;
mod typing_calibration;
mod visualizer;
mod voice_input;
mod voice_map;
mod vst3;
pub use visualizer::{VisualizerFrame, VisualizerLoudness, VisualizerSpectrum, VisualizerTap};

#[cfg(test)]
mod fixtures;

pub use accompany::{AccompanyReport, DEFAULT_PARTS};
pub use analysis::{MixAnalysis, SectionLoudness, TrackLoudness};
pub use assets::{MissingAsset, MissingAssetKind, PreparedAudioSource, prepare_audio_source};
pub use autosave::{
    AUTOSAVE_INTERVAL, AutosaveJob, AutosaveResult, AutosaveState, DiscardRecoveryJob,
    DiskWatchJob, DiskWatchResult, RECOVERY_DIR_VAR, RecoveryCleanupJob, RecoveryJob,
    RecoveryQuarantineCleanupJob, RecoveryResult, RecoverySnapshot, recovery_dir, should_autosave,
};
pub use checkpoints::{CheckpointJob, CheckpointOperation, CheckpointResult};
pub use clip_time::CopiedClipTime;
pub use clipboard::{Clipboard, CopiedClip, CopiedContent};
pub use convert::{TrackConversion, TrackConversionJob};
pub use drum_analysis::{
    DrumKitAnalysis, DrumProbeFont, DrumProbeRequest, DrumProbeSample, DrumScanOptions,
    DrumVoiceAnalysis, probe_drum_request,
};
pub use files::{
    CollectAssetsJob, CollectAssetsResult, LoadedFont, MidiExportJob, MidiExportReport,
    MidiExportResult, MidiImportJob, MidiImportResult, OpenProjectJob, OpenProjectResult, SaveJob,
    SaveResult, decode_audio, read_soundfont, read_soundfont_onto,
};
pub use hosted::PluginWindow;
pub(crate) use levels::NEW_DOCUMENT_CEILING_DB;
pub use levels::{
    BalanceReport, CEILING_DB, ComposeBalanceJob, ComposeBalancePhase, ComposeBalanceProgress,
    ComposeBalanceResult, ComposeBalanceStep, LIMITER_ALLOWANCE_DB, NORMALIZE_LIMITER_ALLOWANCE_DB,
    NormalizeJob, NormalizeMeasurement, NormalizeMixReport, TARGET_LUFS, TrackLevel, fader_for,
    faders_lift_db, master_gain_db,
};
pub use lyric_lines::SungLine;
pub use lyrics::LyricsMeasure;
pub use monitor::MonitorStatus;
pub use musical_analysis::MusicalClipAnalysis;
pub use note_preview::NoteSelectionPreview;
pub use notes::{Quantize, quantized};
pub use output_preview::{prepare_looping_output_preview, prepare_output_preview};
pub use plugin_discovery::InstalledPluginFiles;
pub(crate) use plugin_discovery::scan_installed_plugin_files;
pub use plugin_relink::{
    BrokenPluginLink, PluginRelink, PluginRelinkJob, PluginRelinkPlan, PluginSite,
};
pub use readiness::{PlaybackReadiness, PlaybackState, SilenceCause, SilentTrack};
pub use recognition::{
    AudioAnalysisJob, AudioChordSummary, AudioTranscriptionReport, ChordAnalysisJob,
    ChordAnalysisReport, ClipHumTranscription, PitchRegisterSummary, TranscribedNoteView,
};
pub use rhythm::{RhythmGrid, RhythmRow};
pub use singer::{
    MIN_PHONEME_SECONDS, PREVIEW_NOTE_SECONDS, PreparedDictionary, SingPlan, SingerFramesExportJob,
    SingerFramesExportResult, SingerLandingJob, SingerLandingResult, SingerTakeState,
    SingerVoiceInfo, SingerVoiceLoadJob, SingerVoiceLoadResult, SungFrames, SungPreviewJob,
    take_fingerprint,
};
pub use song_sources::PartSource;
pub use song_timeline::{
    CutReason, LineSource, Moment, Mouth, SongTimeline, TimelineAudio, TimelineBar, TimelineChange,
    TimelineCut, TimelineEnds, TimelineFormat, TimelineHit, TimelineLevels, TimelineLine,
    TimelineLyrics, TimelineMeter, TimelineMouth, TimelineNote, TimelineSection, TimelineSpan,
    TimelineSyllable, TimelineTempo,
};
pub(crate) use song_timeline::{MARKED_CUT, StagedTimeline};
pub use spectrogram::{RenderedSpectrogramJob, SpectrogramJob};

pub use note_take::{NoteRecordMode, RecordQuantize, record_quantized};
pub use record::{
    Arm, InputChannels, RecordingReport, RecordingStatus, TakeReport, input_level_of,
};
pub use step_input::StepInputState;
pub use timbre::{
    PatchOrigin, TimbreCluster, TimbreMap, TimbreMapControl, TimbreMapJob, TimbrePreviewJob,
    TimbreSound, TimbreSource,
};
pub use tracks::{MAX_TRACK_HEIGHT, MIN_TRACK_HEIGHT};
pub use typing::{
    DEFAULT_OCTAVE, DEFAULT_VELOCITY, LAYOUT, MusicalTyping, OCTAVE_RANGE, Played, Release, Struck,
    TYPING_BEND, TypingRole, VELOCITY_STEP, WHEEL_STEPS, shadows_musical_typing,
};

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

use auris_core::param::ParamDescriptor;
use auris_core::time::Ticks;
use auris_core::{AudioSourceBank, PluginRegistry, Project, SourceId, TrackId};
use auris_engine::{
    AudioDevice, AudioDeviceInfo, AudioSettings, EngineCommand, EngineError, EngineHandle,
    MeterBank, RenderGraph, start_audio,
};
use auris_gpu::{GpuContext, WaveformPeaks};
use auris_io::SoundFont;
use auris_sampler::{SampleBank, SharedSamples, SharedSoundFonts, SoundFontBank};

use crate::error::SessionError;
use crate::history::{Edit, History};
use crate::registry::registry_with_samples;
use crate::render::{RenderJob, bank_at_rate, fill_stretches};
use crate::settings::AudioPreferences;

/// How to start a session.
#[derive(Clone, Debug, PartialEq)]
pub struct SessionOptions {
    /// Start without claiming hardware, while allowing later realtime activation.
    pub audio_suspended: bool,
    /// Open an audio output device. `false` gives a silent engine that still accepts commands,
    /// which is what a CLI or a test wants.
    pub audio: bool,
    /// Try to use the GPU for waveform and loudness analysis.
    pub gpu: bool,
    /// Which device to open and how, loaded from the user's settings.
    pub audio_preferences: AudioPreferences,
    /// Sample rate for a new project.
    pub sample_rate: f64,
    /// Discover automatically installed fonts and optional GM libraries for sound hints.
    ///
    /// `false` in a test, and for one reason: whether the library is installed is a fact about
    /// the machine, and a document that holds a font on a developer's laptop and none on a CI
    /// runner is a document two test runs would disagree about. Native instruments need no files.
    pub shipped_fonts: bool,
    /// Persistent shared SoundFont catalog. `None` keeps imports local to this session.
    ///
    /// Defaults to `soundfonts.json` in the application configuration directory. Headless
    /// tests opt out so they neither read nor change the user's library.
    pub soundfont_library: Option<PathBuf>,
    /// Start every new document with a limiter last on its master.
    ///
    /// On, because a mix with nothing on its master can only be made as loud as its single
    /// loudest moment allows — see `Session::normalize_mix`. Off in [`Self::headless`] for the
    /// reason [`Self::shipped_fonts`] is: a test that builds a document from nothing should get
    /// exactly the document it built, and a tool that wants the application's own new document
    /// asks for it with [`Self::with_master_limiter`].
    pub master_limiter: bool,
    /// Keep a recovery snapshot in private working storage as the document changes.
    ///
    /// On by default, and off for a headless session: a batch tool holds a document for a few
    /// hundred milliseconds and saves it once at the end on purpose, and a background snapshot
    /// in the middle would be work it does not use. See [`should_autosave`] for the policy.
    pub autosave: bool,
    /// Minimum time between recovery snapshots. The desktop uses [`AUTOSAVE_INTERVAL`].
    pub autosave_interval: std::time::Duration,
    /// Persistent recovery registry for frontends that supply their own application storage.
    ///
    /// `None` uses the platform's default recovery directory.
    pub recovery_directory: Option<PathBuf>,
    /// Load the Japanese dictionary the application ships with, when one is installed.
    ///
    /// `false` in a test for [`Self::shipped_fonts`]'s reason: whether the dictionary is
    /// installed is a fact about the machine, and a suite whose accent analysis appears and
    /// disappears with it would disagree with itself between two runners. An explicit folder
    /// handed to [`Session::set_japanese_dictionary`](crate::Session::set_japanese_dictionary)
    /// always wins over the shipped one.
    pub shipped_dictionary: bool,
    /// Preferred compiled Japanese dictionary. A missing or damaged copy falls back to the
    /// installed dictionary when enabled and otherwise leaves kana input available.
    pub japanese_dictionary: Option<PathBuf>,
    /// The user's own plugin folders and files, beside the standard ones for this platform.
    ///
    /// A document's CLAP or VST3 plugin is loaded only from a plugin folder; anything else stays
    /// silent until its folder is listed here. See [`Session::set_plugin_paths`].
    pub plugin_paths: Vec<PathBuf>,
    /// Trusted native CLAP libraries provided by the frontend, including explicit user imports.
    /// Project files do not configure this list. The CLAP ids are used when opening a
    /// project that names another platform's copy of the same plugin.
    pub bundled_clap_files: Vec<PathBuf>,
    /// Trusted Android-native VST3 libraries supplied by the installed application package.
    /// Their class IDs also resolve references to the same plugins on desktop systems.
    pub bundled_vst3_files: Vec<PathBuf>,
    /// The performance presets this installation keeps. `None` keeps saved presets in memory
    /// for the session's lifetime only.
    ///
    /// Defaults to `performance-presets.json` in the application configuration directory.
    /// Headless tests opt out so they neither read nor change the user's presets.
    pub performance_presets: Option<PathBuf>,
    /// The measured singing ranges this installation keeps. `None` keeps measurements in memory
    /// for the session's lifetime only.
    ///
    /// Defaults to `voice_ranges.json` in the application configuration directory. Headless
    /// tests opt out so they neither read nor change the user's measurements.
    pub voice_ranges: Option<PathBuf>,
    /// The measured voice timbres this installation keeps, which the voice map reads. `None`
    /// keeps measurements in memory for the session's lifetime only.
    ///
    /// Defaults to `voice_timbres.json` in the application configuration directory. Headless
    /// tests opt out for the ranges' reason.
    pub voice_timbres: Option<PathBuf>,
}

impl Default for SessionOptions {
    fn default() -> Self {
        Self {
            audio: true,
            audio_suspended: false,
            gpu: true,
            audio_preferences: AudioPreferences::default(),
            sample_rate: 48_000.0,
            shipped_fonts: true,
            soundfont_library: Some(crate::settings::config_dir().join("soundfonts.json")),
            master_limiter: true,
            autosave: true,
            autosave_interval: AUTOSAVE_INTERVAL,
            recovery_directory: None,
            shipped_dictionary: true,
            japanese_dictionary: None,
            plugin_paths: Vec::new(),
            bundled_clap_files: Vec::new(),
            bundled_vst3_files: Vec::new(),
            performance_presets: Some(crate::performance_presets::PerformancePresetBook::path()),
            voice_ranges: Some(crate::voice_ranges::VoiceRangeBook::path()),
            voice_timbres: Some(crate::voice_timbres::VoiceTimbreBook::path()),
        }
    }
}

impl SessionOptions {
    /// No audio device, no GPU and no shipped library — for tests and for anything that wants a
    /// session which behaves identically on every machine.
    ///
    /// Tools can opt into optional GM discovery with [`Self::with_shipped_fonts`].
    pub fn headless() -> Self {
        Self {
            audio: false,
            gpu: false,
            shipped_fonts: false,
            soundfont_library: None,
            performance_presets: None,
            voice_ranges: None,
            voice_timbres: None,
            autosave: false,
            shipped_dictionary: false,
            japanese_dictionary: None,
            master_limiter: false,
            ..Self::default()
        }
    }

    /// Whether to discover optional GM libraries for unsupported sound hints.
    pub fn with_shipped_fonts(mut self, shipped_fonts: bool) -> Self {
        self.shipped_fonts = shipped_fonts;
        self
    }

    /// Uses the persistent application SoundFont catalog, including in a headless frontend.
    pub fn with_soundfont_library(mut self, path: impl Into<PathBuf>) -> Self {
        self.soundfont_library = Some(path.into());
        self
    }

    /// Keeps performance presets in the file at `path`, shared with the window and every other
    /// door, including in a headless frontend.
    pub fn with_performance_presets(mut self, path: impl Into<PathBuf>) -> Self {
        self.performance_presets = Some(path.into());
        self
    }

    /// Keeps measured singing ranges in the file at `path`, shared with the window and every
    /// other door, including in a headless frontend.
    pub fn with_voice_ranges(mut self, path: impl Into<PathBuf>) -> Self {
        self.voice_ranges = Some(path.into());
        self
    }

    /// Keeps measured voice timbres in the file at `path`, shared with the window and every
    /// other door, including in a headless frontend.
    pub fn with_voice_timbres(mut self, path: impl Into<PathBuf>) -> Self {
        self.voice_timbres = Some(path.into());
        self
    }

    /// Whether to load the Japanese dictionary the application ships with.
    pub fn with_shipped_dictionary(mut self, shipped_dictionary: bool) -> Self {
        self.shipped_dictionary = shipped_dictionary;
        self
    }

    /// The user's own plugin folders, beside the standard ones. See [`Self::plugin_paths`].
    pub fn with_plugin_paths(mut self, plugin_paths: Vec<PathBuf>) -> Self {
        self.plugin_paths = plugin_paths;
        self
    }

    /// Whether new documents start with a limiter last on their master.
    pub fn with_master_limiter(mut self, master_limiter: bool) -> Self {
        self.master_limiter = master_limiter;
        self
    }

    /// Sets the sample rate a new project is created at.
    pub fn with_sample_rate(mut self, sample_rate: f64) -> Self {
        self.sample_rate = sample_rate;
        self
    }
}

/// What the audio backend ended up doing.
#[derive(Clone, Debug, PartialEq)]
pub struct AudioStatus {
    /// Backend actually opened, or `None` when running silently.
    pub host: Option<String>,
    /// Hardware buffer size, when the backend can report it. Not round-trip latency.
    pub buffer_frames: Option<u32>,
    /// Device name, or a placeholder when running silently.
    pub device: String,
    /// `true` when a real output stream is open.
    pub running: bool,
    /// Rate the engine renders at, which is the device's rate and not necessarily the project's.
    pub sample_rate: f64,
    /// Output channel count.
    pub channels: usize,
    /// Name of the GPU adapter in use, when there is one.
    pub gpu: Option<String>,
}

/// An open editing session.
///
/// Mutators keep the document, the undo history and the audio thread in step. Structural
/// changes rebuild the render graph; cheap ones send a command instead. Wrap a burst of related
/// edits — a pointer drag, a scripted batch — in [`Session::begin_transaction`] /
/// [`Session::end_transaction`] so they become one undo step and one rebuild.
pub struct Session {
    project: Project,
    /// Decoded audio at the project's own rate, which is what the document and the waveform
    /// drawing are expressed in.
    bank: AudioSourceBank,
    /// The same audio at the rate the render graph is built for.
    ///
    /// The engine renders at whatever rate the output device runs at, and a device is free to
    /// disagree with the project — 44.1 kHz hardware under a 48 kHz project is ordinary. The
    /// graph reads a clip's samples one for one against the timeline, so it needs the sources at
    /// its own rate or every audio clip plays at the wrong speed. Converting once, when the rate
    /// changes, is what keeps that off the rebuild path: resampling a long file is expensive and
    /// a rebuild happens on every structural edit.
    ///
    /// When the two rates agree — the usual case — this shares the same buffers and costs
    /// nothing but the map holding them.
    render_bank: AudioSourceBank,
    /// Rate [`Self::render_bank`] currently holds.
    render_bank_rate: f64,
    /// The SoundFonts behind [`Project::soundfonts`], for the same reason [`Self::bank`] exists:
    /// the document keeps paths, the samples live beside it.
    ///
    /// Shared with the registry, whose sampler factory captured it — which is the only way sample
    /// data reaches an instrument the registry builds.
    fonts: SharedSoundFonts,
    /// [`Self::bank`] again, as the audio sampler reads it.
    ///
    /// Shared with the registry for the reason [`Self::fonts`] is. Not kept in step at every
    /// place the bank changes: [`Self::rebuild_graph`] restates it, because building a graph is
    /// the only moment a sampler looks.
    samples: SharedSamples,
    /// Separates discovery handles belonging to different unsaved sessions.
    sound_scope: String,
    /// The scopes this same document had before a save moved it, oldest first, so a sound
    /// found before the save can still be chosen after it. Emptied when the document is replaced.
    earlier_sound_scopes: Vec<sound_search::DocumentScope>,
    pub(crate) listening: crate::audio_audition::ListeningContext,
    /// Decoded fonts, kept by the path they were read from as well as their document ids.
    ///
    /// [`Self::fonts`] is emptied whenever the document is replaced, because it is keyed by ids
    /// that belong to a document. These are not: the same file is the same samples whichever
    /// project is open. Shared library fonts survive **File → New**; document-only fonts stay
    /// while this document's history may need them. Paths also distinguish two history branches that
    /// reused one id for different fonts.
    font_cache: HashMap<PathBuf, CachedFont>,
    /// Why a SoundFont file could not be read, by the path that was tried.
    ///
    /// A font that fails to load stays in the document as a reference and simply has no sounds,
    /// which on its own reads as "not found". Keeping the reason lets the sound search say
    /// *why* — a missing file, a size refused, a parser error — to whoever asked for it.
    font_errors: HashMap<PathBuf, String>,
    /// Whether this session reads the shipped library at all — see
    /// [`SessionOptions::shipped_fonts`].
    shipped_library: bool,
    /// Persistent catalog shared across documents and application launches.
    soundfont_library: Option<PathBuf>,
    /// Performance presets kept by this installation.
    performance_presets: crate::performance_presets::PresetLibrary,
    /// Measured singing ranges kept by this installation.
    voice_ranges: crate::voice_ranges::VoiceRangeLibrary,
    voice_timbres: crate::voice_timbres::VoiceTimbreLibrary,
    /// Whether a new document starts with a master limiter — see [`SessionOptions::master_limiter`].
    master_limiter: bool,
    registry: Arc<PluginRegistry>,
    device: Option<AudioDevice>,
    engine: EngineHandle,
    /// First resource limit hit by the most recently built live graph, until a frontend takes it.
    graph_resource_error: Option<EngineError>,
    /// Input/output settings that could not be bridged by the bounded software-monitor ring.
    monitor_configuration_error: Option<EngineError>,
    gpu: Option<Arc<GpuContext>>,
    /// What the audio backend was asked for, so a settings panel can show it back.
    audio: AudioPreferences,
    /// Whether this session must never claim a real device, however it is reconfigured.
    headless: bool,
    audio_suspended: bool,
    /// The playhead while no engine can hold it: suspended, or waiting for a lost output.
    suspended_playhead: Ticks,
    /// When to try again for an output that was lost, while none has come back.
    ///
    /// A device that disappears takes the default with it for a moment, and an engine opened in
    /// that moment is a silent one that never plays and never moves its playhead. Without a
    /// retry, unplugging headphones mid-song would leave the window unable to play anything.
    output_retry: Option<std::time::Instant>,
    /// The last movement seen in the output's callback count; see [`watch_callbacks`].
    output_heartbeat: Option<CallbackWatch>,
    /// Set when the output was lost or replaced without anyone asking; see
    /// [`Session::take_output_changed`].
    output_changed: bool,
    /// Reopen attempts that have failed in a row; spaces the next one out and keeps the log quiet.
    output_failures: u32,

    history: History,
    agent_request: Option<agent_history::AgentRequest>,
    agent_request_serial: u64,
    /// Keeps versions in the project's history off this thread; see [`crate::versions`].
    versions: crate::versions::Writer,
    /// A version being heard in place of the song; see [`Self::audition_version`].
    audition: Option<checkpoints::Audition>,
    transaction: Option<Transaction>,
    /// Counts every change to the document: edits, undo, redo, another document entirely.
    ///
    /// For frontends that cache something derived from the document — a repaint loop that asked
    /// an expensive question thirty times a second would otherwise have no cheap way to know the
    /// old answer still stands. Monotonic within a session, meaningless across two.
    revision: u64,
    pub(crate) settled_mix: Option<crate::live_agent::SettledMix>,
    /// The last audio lint an agent asked for, kept so its fixes can be applied by id while
    /// the revision it measured is still the document's.
    pub(crate) lint_audio: Option<crate::lint::AudioLintResult>,
    /// Tracks currently marked as disposable Score-phase guides, whose accompaniment-style lint
    /// warnings (`harsh_interval`, `crowded_onset`, `avoid_note`, `muddy_low_interval`,
    /// `dense_notes`) are downgraded to `Info` until Arrangement replaces them.
    pub(crate) guide_tracks: std::collections::BTreeSet<TrackId>,
    pub(crate) execution_trace: std::cell::RefCell<crate::execution_trace::Recorder>,
    /// What each recently issued agent revision held, so an edit made on an older revision can
    /// still go through when the clips it touches have not changed since.
    pub(crate) issued_revisions:
        std::cell::RefCell<crate::live_agent::note_editing::IssuedRevisions>,
    needs_rebuild: bool,
    /// When a rebuild was put off to wait for a hosted plugin's spare instance to come home.
    ///
    /// See [`Self::rebuild_graph`]; [`Self::poll`] finishes it.
    graph_deferred_since: Option<std::time::Instant>,
    /// How many graphs have been built, for tests that hold a document change to one rebuild.
    #[cfg(test)]
    graph_builds: usize,
    /// Whether the meter has moved since the render graph was built.
    ///
    /// The engine holds a copy of the signature map for one purpose — accenting the metronome's
    /// bar lines — and a meter change is otherwise none of its business. So a change made while
    /// the click is off is remembered here instead of costing a rebuild nobody would hear, and
    /// paid for the moment the click is switched on. See [`Session::set_metronome`].
    meter_is_stale: bool,
    /// The last edit recorded outside a transaction, and when, for [`Session::record_repeating`].
    last_record: Option<(Edit, Instant)>,

    path: Option<PathBuf>,
    /// Private working storage for unsaved assets and the autosave recovery snapshot.
    ///
    /// This stays separate from `path`: generated audio has somewhere to live from the first
    /// edit, while Save and the title bar still know no permanent destination was chosen. A
    /// registered workspace also holds its cross-process recovery lease here.
    work_dir: autosave::SessionWorkspace,
    dirty: bool,
    /// The exact document state most recently read from or written to disk.
    saved_project: Project,
    /// The saved state with subsequently available built-in fonts, for undo's dirty comparison.
    /// The exact disk snapshot stays separate so these additions cannot look like another writer.
    saved_edit_project: Project,
    /// Whether a recovery snapshot is kept as the document changes. See [`should_autosave`].
    autosave: bool,
    autosave_interval: std::time::Duration,
    recovery_directory: Option<PathBuf>,
    /// When the document was last written, by any means. The autosave clock runs from here.
    last_save: Instant,
    /// The file's modification time as of this session's last read or write of it — what
    /// [`Session::externally_modified`] compares against to notice another writer.
    disk_stamp: Option<std::time::SystemTime>,
    /// Hash of the exact file bytes at [`Self::disk_stamp`].
    disk_fingerprint: Option<u64>,

    /// Where a spectrum display reads its samples.
    ///
    /// Owned by the session and handed to each graph rather than created with one, because a
    /// rebuild happens on every structural edit and an open display must not be left reading a
    /// scope that nothing writes to any more.
    scope: Arc<auris_engine::Scope>,
    visualizer_scope: Arc<auris_engine::Scope>,
    /// The live loudness of whatever the visualizer follows, fed every sample its scope publishes.
    visualizer_loudness: visualizer::LoudnessTap,
    motion_monitors: HashMap<TrackId, Arc<auris_core::motion::MotionMonitor>>,
    synth_monitors: HashMap<TrackId, Arc<auris_core::synth_monitor::SynthMonitor>>,
    /// Readers for the effects that are bodies of some kind, by slot; see [`resonance`].
    resonance_monitors:
        HashMap<auris_core::EffectSlotId, Arc<auris_core::resonance::ResonanceMonitor>>,
    /// The effect slot whose resonator a window is drawing.
    resonance_slot: Option<auris_core::EffectSlotId>,
    /// The harmony the engine's effects were last tuned to, when any of them follows it.
    tuned_harmony: Option<auris_core::harmony::Harmony>,
    overview_scopes: HashMap<TrackId, Arc<auris_engine::Scope>>,
    overview_watched: bool,
    signal_meters: Arc<auris_engine::SignalMeters>,
    mixer_signals_watched: bool,
    motion_track: Option<TrackId>,
    synth_track: Option<TrackId>,
    /// Turns the window the engine publishes into a spectrum.
    ///
    /// Here rather than in a frontend because a frontend may not name `auris-dsp` — and because
    /// two of them wanting a spectrum should not each grow their own FFT.
    analyzer: auris_dsp::SpectrumAnalyzer,
    /// The utility visualizer's own transform, longer than the plugin editor's so its lowest
    /// bands have bins to show.
    visualizer_analyzer: auris_dsp::SpectrumAnalyzer,
    visualizer_chroma_analyzer: auris_dsp::SpectrumAnalyzer,

    param_cache: HashMap<String, Arc<Vec<ParamDescriptor>>>,
    /// Which built-in effects listen to a key, by plugin id.
    ///
    /// The only way to ask is to build one, and the frontend asks while it is drawing — every
    /// frame, for every slot on screen. The answer cannot change for a given id, so it is worth
    /// exactly one instantiation each. A hosted plugin is not here: it is asked about by slot,
    /// because two slots can hold the same plugin out of two different files.
    keyed_cache: HashMap<String, bool>,
    waveforms: HashMap<SourceId, Arc<WaveformPeaks>>,

    /// What was last cut or copied.
    ///
    /// Outside the document deliberately, and so outside undo: a clipboard that a document swap
    /// emptied would lose its contents on every Undo, and taking a step back is exactly when
    /// somebody is about to paste. See [`clipboard`].
    clipboard: Clipboard,

    /// The audio tracks a take would be recorded onto, each with the input channels it reads.
    ///
    /// A list because a take can land on several tracks at once, one device channel to each. In
    /// the order they were armed, which is the order the files come out in.
    ///
    /// Not in the document, for the same reason the clipboard is not: arming is how somebody
    /// prepares to play rather than something they wrote, and an Undo that disarmed the track
    /// they were about to record onto would be a surprise with a microphone already live.
    armed: Vec<record::Arm>,
    /// Channels the input device has, remembered from the last time anybody found out.
    ///
    /// Asking means talking to the OS audio server, and a channel picker asks while it draws.
    /// Cleared when the audio settings change, which is the only thing that can make it stale.
    input_channels: Option<usize>,
    /// The count-in last sent to the audio thread, for reading the one running.
    ///
    /// The engine publishes how many frames of it are left and nothing else, which is all the
    /// transport needs and one number short of what a readout does: turning frames back into
    /// "three beats to go" needs the length of a beat, and this side is where that was worked
    /// out. Stale between takes, and harmless — nothing reads it while the count is over.
    counting: Option<auris_engine::CountIn>,
    /// A measurement of the input's latency, while its clicks are playing. See [`calibrate`].
    calibration: Option<calibrate::Calibration>,
    /// How the last measurement came out, until a frontend asks.
    calibration_result: Option<Result<crate::settings::InputCalibration, SessionError>>,
    /// The delay compensation of the last graph handed to the engine, in engine frames.
    ///
    /// The metronome is laid over the mix past the compensation, so its clicks reach the speaker
    /// this much sooner than the music at the same position — which a latency measurement made
    /// with them has to take back off.
    graph_latency: usize,
    /// The input device, open while a take is running or somebody is monitoring.
    ///
    /// One device serving both, because it is one device: a take that closed it on stopping would
    /// take the monitor down with it, and two streams onto one interface is a thing drivers
    /// refuse. See [`monitor`] for what that costs and what it buys.
    input: Option<auris_engine::Capture>,
    /// The take that is running, if one is. See [`record`].
    take: Option<record::Take>,
    /// What the typing keyboard is playing onto a track, while Record is on one that holds notes.
    note_take: Option<note_take::NoteTake>,
    /// The microphone being followed into the note take, while one is. See [`voice_input`].
    voice: Option<voice_input::VoiceTake>,
    /// Whether a note take follows the microphone. See [`voice_input`].
    voice_input: bool,
    /// A tap-along measuring the typing keyboard, while its click plays.
    typing_calibration_run: Option<typing_calibration::TypingCalibrationRun>,
    /// How the last tap-along came out, until a frontend asks.
    typing_calibration_result: Option<Result<crate::settings::TypingCalibration, SessionError>>,
    /// How the last tap-along on a MIDI keyboard came out, until a frontend asks.
    midi_calibration_result: Option<Result<crate::settings::TypingCalibration, SessionError>>,
    /// The Japanese text frontend: the folder the settings name, or the shipped dictionary.
    ///
    /// `None` only where neither exists, and the session sings anyway: kana lyrics go
    /// through the built-in table. Owned here rather than loaded per lyric because opening
    /// the folder parses a compiled dictionary — work worth doing once. See [`singer`].
    japanese: Option<auris_vocal::JapaneseDictionary>,
    /// Whether the shipped dictionary stands in while no folder is named — the option, kept
    /// so that clearing the setting returns to the shipped one instead of to nothing.
    shipped_dictionary: bool,
    /// Earlier saved versions of this song the agent may restore clips from; see
    /// [`source_material`].
    sources: Vec<source_material::SourceProject>,
    pinned_score: Option<source_material::SourceProject>,
    /// Files an agent's render wrote in this session that are not the whole mix: stems, a range
    /// of bars, an analysis signal. A style's loudness is the level of the finished song, so
    /// `verify_render` does not hold one of these to it.
    pub(crate) partial_renders: std::collections::HashSet<std::path::PathBuf>,
    /// The voice models behind singer tracks, by the file each was read from.
    ///
    /// Keyed by path rather than by track or document id, like `font_cache` and for the
    /// same reason: the same file is the same voice whichever project is open, and a model is a
    /// couple of hundred megabytes that takes a third of a second to load — worth doing once a
    /// session, not once a song. Behind `Arc<Mutex<_>>` because a frontend renders takes on a
    /// worker thread while the session keeps answering commands. Immutable metadata sits beside
    /// that handle so selecting a speaker never waits for inference; see [`singer`].
    voices: HashMap<PathBuf, singer::LoadedVoice>,
    /// Per-path worker generations preventing an older cold load from replacing a newer one.
    voice_load_generations: HashMap<PathBuf, u64>,
    /// Where those models run their inference — the settings' choice, applied to every load.
    ///
    /// Kept beside the cache it governs: changing it empties [`Self::voices`], which is what
    /// makes the change take effect at the very next render rather than the next launch.
    acceleration: auris_singer::Acceleration,
    /// The track the live input is being played through, if anybody asked for that. See
    /// [`monitor`].
    monitored: Vec<TrackId>,
    /// The computer keyboard, when it is being played as one. See [`typing`].
    ///
    /// Outside the document for the same reason [`Self::armed`] is: which octave somebody's hands
    /// are on is how they are playing, not something they wrote, and an Undo that moved the
    /// keyboard under them would be a surprise mid-phrase.
    typing: MusicalTyping,
    /// The MIDI keyboards, when they are being listened to. See [`midi_input`].
    midi: midi_input::MidiInput,
    /// Notes written a step at a time, while that is on. See [`step_input`].
    step_input: Option<step_input::StepInput>,
    /// What a note take does with what was already there. See [`note_take`].
    note_record_mode: NoteRecordMode,
    /// How a note take's notes are pulled to the grid, if they are. See [`note_take`].
    record_quantize: Option<RecordQuantize>,

    /// Third-party CLAP plugins the document names.
    ///
    /// Here rather than in the graph because only half of a hosted plugin belongs in a graph:
    /// the half that answers questions has to stay on this thread and outlive any number of
    /// rebuilds. See [`hosted`] for what that costs and how it is paid.
    hosted: hosted::HostedPlugins,
    /// Third-party VST3 instances, parallel to the CLAP host above.
    vst3: vst3::Vst3Plugins,
    /// Where a document's plugins may be loaded from. See [`plugin_trust`].
    plugin_trust: plugin_trust::PluginTrust,
}

/// What a Save As produced.
#[derive(Clone, Debug, PartialEq)]
pub struct SaveReport {
    /// The document that was written.
    pub document: PathBuf,
    /// Referenced assets that could not be copied into the folder.
    ///
    /// The document saved, but its folder is incomplete: these references still point to their
    /// original locations, which may also be missing. Playback or voice synthesis needs those
    /// files. Reported rather than logged because a save that says nothing is a save the user
    /// believes was complete.
    pub uncollected: Vec<PathBuf>,
}

/// What reading a Standard MIDI File produced.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub struct MidiReport {
    /// How many tracks the file turned into.
    pub tracks: usize,
    /// How many notes, across all of them.
    pub notes: usize,
    /// Last note release or performance-curve point, including pedal releases after the notes.
    pub length: Ticks,
}

struct Transaction {
    edit: Edit,
    before: Project,
    /// Whether the document had unsaved changes when the gesture opened.
    ///
    /// Kept so [`Session::revert_transaction`] can put that back too: a drag on a freshly saved
    /// document that is then abandoned has changed nothing, and the window should not claim it
    /// has.
    dirty_before: bool,
}

/// Samples keyed by file, with the lifetime of their owning library.
struct CachedFont {
    samples: Arc<SoundFont>,
    shared: bool,
}

/// Identity of the live song an agent request was approved for.
/// A revision alone can repeat when a new session opens the same file.
#[derive(Clone)]
pub struct AgentDocument {
    owner: std::sync::Weak<PluginRegistry>,
    path: Option<PathBuf>,
    revision: u64,
}

impl AgentDocument {
    /// Check before accepting a tool call or publishing a worker result.
    pub fn matches(&self, session: &Session) -> bool {
        self.owner.ptr_eq(&Arc::downgrade(&session.registry))
            && self.revision == session.revision()
            && self.path.as_deref() == session.path()
    }
}

impl Session {
    /// Bind an agent operation to this session, save location and edit revision.
    pub fn agent_document(&self) -> AgentDocument {
        AgentDocument {
            owner: Arc::downgrade(&self.registry),
            path: self.path().map(Path::to_owned),
            revision: self.revision(),
        }
    }

    /// Process-local identity used to invalidate evidence after reopening a document.
    pub fn document_instance(&self) -> &str {
        &self.sound_scope
    }

    /// The longest count-in that can be asked for, in bars.
    ///
    /// Four, which is a bar more than anybody counts and two more than anybody should have to sit
    /// through twice. The cap is here because the count is time a musician spends waiting: a
    /// setting that allowed sixteen bars would be a setting somebody hit by accident once and
    /// then had to stop and stare at.
    pub const MAX_COUNT_IN_BARS: u32 = 4;

    /// Opens a session.
    ///
    /// Never fails for want of audio hardware: the engine falls back to running silently, so a
    /// machine with no output device still edits and exports.
    pub fn new(options: SessionOptions) -> Result<Self, SessionError> {
        let work_dir = autosave::create_session_workspace(
            options.autosave,
            options.recovery_directory.as_deref(),
        )?;
        let fonts = SoundFontBank::shared();
        let samples = SampleBank::shared();
        let registry = registry_with_samples(Arc::clone(&fonts), Arc::clone(&samples));
        let mut project = Project::new(Project::UNTITLED, options.sample_rate);
        if options.master_limiter {
            levels::install_master_limiter(
                &registry,
                &mut project,
                levels::NEW_DOCUMENT_CEILING_DB,
            );
        }
        let mut audio = options.audio_preferences.clone();
        if audio.uses_asio() {
            audio.input_device = audio.device.clone();
        }

        let settings = AudioSettings {
            host: audio.host.clone(),
            device: audio.device.clone(),
            sample_rate: audio.sample_rate.or_else(|| {
                // A headless engine has no device to ask, so it needs to be told a rate.
                (!options.audio).then_some(options.sample_rate.round().max(1.0) as u32)
            }),
            block_frames: Some(audio.block_frames.max(16)),
            ..AudioSettings::default()
        };
        let (device, engine) = if options.audio && !options.audio_suspended {
            start_audio(&settings)?
        } else {
            // `start_audio` opens the default device, which a headless tool must not do — it
            // would claim the hardware and spin an audio thread for nothing.
            auris_engine::start_silent(&settings)
        };

        let gpu = if options.gpu {
            GpuContext::new().map(Arc::new)
        } else {
            None
        };

        let render_bank_rate = engine.sample_rate();
        let mut session = Self {
            saved_project: project.clone(),
            saved_edit_project: project.clone(),
            project,
            bank: AudioSourceBank::new(),
            render_bank: AudioSourceBank::new(),
            render_bank_rate,
            fonts,
            samples,
            font_cache: HashMap::new(),
            font_errors: HashMap::new(),
            shipped_library: options.shipped_fonts,
            soundfont_library: options.soundfont_library,
            performance_presets: crate::performance_presets::PresetLibrary::new(
                options.performance_presets,
            ),
            voice_ranges: crate::voice_ranges::VoiceRangeLibrary::new(options.voice_ranges),
            voice_timbres: crate::voice_timbres::VoiceTimbreLibrary::new(options.voice_timbres),
            master_limiter: options.master_limiter,
            registry,
            device: Some(device),
            engine,
            graph_resource_error: None,
            monitor_configuration_error: None,
            gpu,
            audio,
            headless: !options.audio,
            audio_suspended: options.audio_suspended,
            suspended_playhead: Ticks::ZERO,
            output_retry: None,
            output_heartbeat: None,
            output_changed: false,
            output_failures: 0,
            history: History::default(),
            agent_request: None,
            agent_request_serial: 0,
            versions: Default::default(),
            audition: None,
            transaction: None,
            revision: 0,
            settled_mix: None,
            lint_audio: None,
            guide_tracks: Default::default(),
            execution_trace: Default::default(),
            issued_revisions: Default::default(),
            listening: Default::default(),
            needs_rebuild: false,
            graph_deferred_since: None,
            #[cfg(test)]
            graph_builds: 0,
            meter_is_stale: false,
            last_record: None,
            path: None,
            work_dir,
            dirty: false,
            autosave: options.autosave,
            autosave_interval: options.autosave_interval,
            recovery_directory: options.recovery_directory,
            last_save: Instant::now(),
            disk_stamp: None,
            disk_fingerprint: None,
            scope: Arc::new(auris_engine::Scope::new()),
            visualizer_scope: Arc::new(auris_engine::Scope::with_history(
                visualizer::VISUALIZER_HISTORY,
            )),
            visualizer_loudness: visualizer::LoudnessTap::default(),
            motion_monitors: HashMap::new(),
            synth_monitors: HashMap::new(),
            resonance_monitors: HashMap::new(),
            resonance_slot: None,
            tuned_harmony: None,
            overview_scopes: HashMap::new(),
            overview_watched: false,
            signal_meters: Arc::new(auris_engine::SignalMeters::default()),
            mixer_signals_watched: false,
            motion_track: None,
            synth_track: None,
            analyzer: auris_dsp::SpectrumAnalyzer::new(auris_engine::SCOPE_WINDOW),
            visualizer_analyzer: auris_dsp::SpectrumAnalyzer::new(visualizer::VISUALIZER_FFT),
            visualizer_chroma_analyzer: auris_dsp::SpectrumAnalyzer::new(
                visualizer::VISUALIZER_CHROMA_FFT,
            ),
            param_cache: HashMap::new(),
            keyed_cache: HashMap::new(),
            waveforms: HashMap::new(),
            clipboard: Clipboard::default(),
            armed: Vec::new(),
            input_channels: None,
            counting: None,
            calibration: None,
            note_take: None,
            voice: None,
            voice_input: false,
            typing_calibration_run: None,
            typing_calibration_result: None,
            midi_calibration_result: None,
            calibration_result: None,
            graph_latency: 0,
            input: None,
            monitored: Vec::new(),
            typing: MusicalTyping::default(),
            midi: midi_input::MidiInput::default(),
            step_input: None,
            note_record_mode: NoteRecordMode::default(),
            record_quantize: None,
            take: None,
            japanese: None,
            shipped_dictionary: options.shipped_dictionary,
            sources: Vec::new(),
            pinned_score: None,
            partial_renders: std::collections::HashSet::new(),
            voices: HashMap::new(),
            voice_load_generations: HashMap::new(),
            acceleration: auris_singer::Acceleration::default(),
            sound_scope: crate::transient_id::transient_id("session"),
            earlier_sound_scopes: Vec::new(),
            hosted: hosted::HostedPlugins::default(),
            vst3: vst3::Vst3Plugins::default(),
            plugin_trust: plugin_trust::PluginTrust::new(&options.plugin_paths),
        };
        session.hosted.load_bundled(&options.bundled_clap_files);
        session.vst3.load_bundled(&options.bundled_vst3_files);
        session.install_library_fonts();
        if let Some(path) = options.japanese_dictionary
            && let Err(error) = session.set_japanese_dictionary(Some(&path))
        {
            log::warn!("Could not load the preferred Japanese dictionary: {error}");
        }
        session.install_shipped_dictionary();
        session.rebuild_graph();
        Ok(session)
    }

    /// The rate the engine is running at.
    ///
    /// A filter's response depends on it — the cookbook designs against the sample rate, and the
    /// top of the spectrum is where the difference between 44.1 and 48 kHz shows — so a display
    /// drawing an equalizer's curve has to draw it at the rate the audio is actually made at.
    pub fn sample_rate(&self) -> f64 {
        self.engine.sample_rate()
    }

    /// What the audio backend ended up doing, for a status line.
    pub fn audio_status(&self) -> AudioStatus {
        AudioStatus {
            host: self
                .device
                .as_ref()
                .and_then(|d| d.host().map(str::to_owned)),
            buffer_frames: self.device.as_ref().and_then(|d| d.buffer_frames()),
            device: self
                .device
                .as_ref()
                .map_or_else(|| "none".to_string(), |d| d.name().to_string()),
            running: self.engine.is_running(),
            sample_rate: self.engine.sample_rate(),
            channels: self.engine.channel_count(),
            gpu: self
                .gpu
                .as_ref()
                .map(|context| format!("{} ({})", context.adapter_name(), context.backend())),
        }
    }

    /// Every output device the host can see, and what each can do.
    ///
    /// Queried when a settings panel opens. ASIO returns the snapshot taken before opening
    /// output: an active driver prevents enumeration of the other drivers.
    pub fn output_devices(&self) -> Vec<AudioDeviceInfo> {
        if let Some(device) = &self.device
            && device.host() == Some("ASIO")
        {
            return device.cached_outputs().to_vec();
        }
        auris_engine::output_devices_for_host(self.audio.host.as_deref())
    }

    /// Audio backends compiled for and available on this platform.
    pub fn audio_hosts() -> Vec<String> {
        auris_engine::audio_hosts()
    }

    /// The audio preferences this session was opened with.
    pub fn audio_preferences(&self) -> &AudioPreferences {
        &self.audio
    }

    /// Reopens the audio output with new preferences.
    ///
    /// The old device is dropped first: two streams on the same hardware is at best a glitch
    /// and at worst a refusal to open. Transport position is deliberately *not* carried over —
    /// the new device starts from where the playhead was, but stopped, because a device swap
    /// mid-playback produces a discontinuity nobody wants to hear.
    ///
    /// Refused outright during a take. A take is stamped with the engine frame it began on, and
    /// the engine that counted those frames is exactly what this replaces — so the clip would be
    /// placed by dividing a count taken from one clock by the rate of another, and land somewhere
    /// on the timeline that has nothing to do with where it was played. `restart_input` declines
    /// to swap the microphone mid-take for its own reasons, which left the take running against a
    /// stale engine either way; this is the enforcement its doc comment already assumed.
    pub fn set_audio_preferences(
        &mut self,
        mut preferences: AudioPreferences,
    ) -> Result<(), SessionError> {
        if self.take.is_some() {
            return Err(SessionError::RecordingInProgress);
        }
        // A measurement is against the devices being replaced, and would be kept for them.
        self.cancel_input_calibration();
        self.cancel_typing_calibration();
        if preferences.uses_asio() {
            preferences.input_device = preferences.device.clone();
        }
        let input_changed = self.audio.input_device != preferences.input_device;
        if !output_changed(&self.audio, &preferences) {
            self.audio = preferences;
            // Only the input moved, so the output is left alone — but a monitor that is running is
            // running through the *old* microphone and would go on doing so.
            if input_changed {
                self.restart_input();
                if self.monitoring() {
                    self.rebuild_graph();
                }
            }
            return Ok(());
        }
        self.audio = preferences;
        self.reopen_output(false)
    }

    /// Replaces the output device and engine with fresh ones opened from [`Self::audio_preferences`].
    ///
    /// The transport comes back stopped at the same musical position, and an open input is
    /// reopened against the new engine's clock. A `quiet` reopen is one of a series of retries
    /// that has already said the device is unavailable, and does not say it again.
    fn reopen_output(&mut self, quiet: bool) -> Result<(), SessionError> {
        // Musical position survives a device-rate change and a suspended engine alike.
        let playhead = self.playhead();
        // What a stream that never starts falls back to: its own playhead never leaves zero.
        self.suspended_playhead = playhead;
        self.output_retry = None;
        self.output_heartbeat = None;
        let settings = AudioSettings {
            host: self.audio.host.clone(),
            device: self.audio.device.clone(),
            sample_rate: self.audio.sample_rate,
            block_frames: Some(self.audio.block_frames.max(16)),
            ..AudioSettings::default()
        };

        // Release both directions before loading a different ASIO driver.
        let had_input = self.input.take().is_some();
        self.input_channels = None;
        self.device = None;
        let (device, engine) = if self.headless || self.audio_suspended {
            auris_engine::start_silent(&settings)
        } else if quiet {
            auris_engine::try_start_audio(&settings).unwrap_or_else(|error| {
                log::debug!("the audio output is still unavailable: {error}");
                auris_engine::start_silent(&settings)
            })
        } else {
            start_audio(&settings).map_err(|error| SessionError::AudioRestart(error.to_string()))?
        };

        self.device = Some(device);
        self.engine = engine;

        // The capture reads the *engine's* playhead atomic to stamp where a take begins, and this
        // is a different engine. An input left open across the swap would be stamping takes
        // against a clock nothing moves any more.
        if had_input && !self.monitored.is_empty() {
            if let Err(error) = self.open_input() {
                log::warn!("could not reopen the input device: {error}");
                self.monitored.clear();
            } else if let Some(error) = self
                .input
                .as_ref()
                .and_then(auris_engine::Capture::monitor_error)
            {
                log::warn!("could not restore input monitoring: {error}");
                self.monitor_configuration_error = Some(error);
                self.monitored.clear();
                self.close_input_if_idle();
            } else {
                self.monitor_configuration_error = None;
                self.publish_monitors();
            }
        }
        // The new engine starts with no graph, no loop and a playhead at zero.
        self.rebuild_graph();
        self.publish_loop();
        self.seek(playhead);
        Ok(())
    }

    /// Opens a new output in place of one that was lost or never opened, and keeps trying.
    ///
    /// The stream died under a session that wants sound — on Windows, switching or disabling the
    /// default output device does this. Only the audio thread writes the transport flag, so
    /// without a new engine the window would read "playing" forever while every Stop sent to it
    /// was discarded unheard. Read from the device rather than from the backend's notice, which
    /// is taken once: a take that postpones the reopen must not cancel it.
    ///
    /// A stream can also be lost without dying. Disabling a Bluetooth headset mid-song leaves the
    /// default pointing at it for a moment, a stream opened in that moment starts without error,
    /// and then the device that would call it is gone — nothing ever reports it. Its callback
    /// count standing still is the only sign, so that counts as lost too.
    ///
    /// And an open can simply fail — a machine just woken from sleep may refuse for a moment —
    /// leaving a silent engine that never plays. Whichever way a session that should have sound
    /// ends up without it, it tries again, further apart each time.
    fn recover_lost_output(&mut self, now: std::time::Instant) {
        let (real, running) = self.device.as_ref().map_or((false, false), |device| {
            (device.sample_format().is_some(), device.is_running())
        });
        if real && running {
            let (stalled, watch) =
                watch_callbacks(self.output_heartbeat, self.engine.callback_count(), now);
            self.output_heartbeat = Some(watch);
            if !stalled {
                self.output_retry = None;
                self.output_failures = 0;
                return;
            }
        } else {
            self.output_heartbeat = None;
        }
        if self.output_retry.is_none() {
            if real {
                log::warn!(
                    "the audio output {}",
                    if running {
                        "stopped asking for audio"
                    } else {
                        "stream died"
                    }
                );
                // A dead engine's playhead still reads where it stopped, and nothing will after
                // this. One that never ran never moved, and the position it was opened at is kept
                // already.
                if self.engine.callback_count() > 0 {
                    self.suspended_playhead = self.playhead();
                }
                self.output_retry = Some(now);
                self.output_changed = true;
            } else if !self.headless && !self.audio_suspended {
                // Silent although it should not be: whatever opened this engine already said why.
                // The position it was opened at is in `suspended_playhead`, which every path to
                // here leaves there.
                self.output_failures = self.output_failures.max(1);
                self.output_retry = Some(now + output_retry_delay(self.output_failures));
            } else {
                return;
            }
        }
        let Some(due) = self.output_retry else {
            return;
        };
        if now < due
            || !reopens_lost_output(self.headless, self.audio_suspended, self.take.is_some())
        {
            return;
        }
        let quiet = self.output_failures > 0;
        if !quiet {
            log::warn!("the audio output was lost; reopening it");
        }
        let playhead = self.playhead();
        if let Err(error) = self.reopen_output(quiet) {
            log::error!("could not reopen the audio output: {error}");
        }
        if self.device.as_ref().is_some_and(AudioDevice::is_running) {
            if quiet {
                log::info!("the audio output is back");
            }
            self.output_failures = 0;
            self.output_changed = true;
        } else {
            self.output_failures += 1;
            self.suspended_playhead = playhead;
            self.output_retry = Some(now + output_retry_delay(self.output_failures));
        }
    }

    /// Whether the output was lost or reopened by [`Self::poll`] since the last call.
    ///
    /// A frontend that shows which device is playing reads this to know its line has gone stale:
    /// nothing else tells it, because nobody asked for the change.
    pub fn take_output_changed(&mut self) -> bool {
        std::mem::take(&mut self.output_changed)
    }

    /// Whether this document currently leaves realtime hardware to another session.
    pub fn audio_suspended(&self) -> bool {
        self.audio_suspended
    }

    /// Releases or reacquires realtime hardware without replacing the document or its history.
    ///
    /// The caller must suspend the previous owner before activating another session. Recording
    /// prevents a transfer. Headless sessions remain headless even when activated.
    pub fn set_audio_suspended(&mut self, suspended: bool) -> Result<(), SessionError> {
        if self.audio_suspended == suspended {
            return Ok(());
        }
        if self.is_recording() {
            return Err(SessionError::RecordingInProgress);
        }
        let position = self.playhead();
        self.stop();
        self.release_typed_notes();
        self.stop_monitoring();
        self.input = None;
        self.input_channels = None;
        self.device = None;
        // Leave a usable silent engine on failure, never a handle to a retired device.
        let settings = AudioSettings {
            host: self.audio.host.clone(),
            device: self.audio.device.clone(),
            sample_rate: self
                .audio
                .sample_rate
                .or(Some(self.engine.sample_rate() as u32)),
            block_frames: Some(self.audio.block_frames.max(16)),
            ..AudioSettings::default()
        };
        let (device, engine) = auris_engine::start_silent(&settings);
        self.device = Some(device);
        self.engine = engine;
        self.audio_suspended = true;
        let result = if !suspended && !self.headless {
            start_audio(&settings)
                .map(|(device, engine)| {
                    self.device = Some(device);
                    self.engine = engine;
                })
                .map_err(|error| SessionError::AudioRestart(error.to_string()))
        } else {
            Ok(())
        };
        if result.is_ok() {
            self.audio_suspended = suspended;
        }
        self.rebuild_graph();
        self.publish_loop();
        self.seek(position);
        result
    }

    /// Housekeeping a frontend should call periodically — once per rendered frame is plenty.
    ///
    /// Frees graphs the audio thread has retired, drains the command queue when running silently
    /// where nothing else would, and rebuilds the graph when a parameter has moved a plugin's
    /// latency out from under the delay compensation.
    pub fn poll(&mut self) {
        self.engine.collect_garbage();
        let output_notices = self.engine.take_stream_notices();
        if output_notices.recoverable {
            log::warn!("the audio output backend reported a recoverable stream notice");
        }
        if output_notices.fatal {
            log::error!("the audio output backend reported a fatal stream error");
        }
        if let Some(input) = self.input.as_ref() {
            let input_notices = input.take_stream_notices();
            if input_notices.recoverable {
                log::warn!("the audio input backend reported a recoverable stream notice");
            }
            if input_notices.fatal {
                log::error!("the audio input backend reported a fatal stream error");
            }
        }
        if let Some(device) = &mut self.device
            && !device.is_running()
        {
            device.discard_pending();
        }
        self.recover_lost_output(std::time::Instant::now());
        self.service_calibration();
        self.service_typing_calibration();
        self.service_midi(std::time::Instant::now());
        self.service_voice();
        // Writing a parameter is the one edit that reaches a plugin without rebuilding, so it is
        // also the one that can leave the tracks compensated for the wrong number of frames.
        // Rebuilding re-measures every chain and re-sizes the delay lines to match — and going
        // through `invalidate_graph` is what keeps a drag on such a control to one rebuild at the
        // end of the gesture instead of one per pointer move.
        if self.engine.latency_is_stale() {
            self.invalidate_graph();
        }
        self.retune_resonators();
        // A hosted plugin keeps no clock of its own and its window does not repaint without one.
        // This is also where a window the user closed is noticed, and where a plugin that changed
        // itself — a preset loaded in its own window — puts the unsaved mark back on the title
        // bar and invalidates answers rendered from its old sound. All three are things the
        // plugin says by setting a flag and nothing else. Service both formats on every tick.
        let hosted_changed = self.hosted.service();
        let (vst3_changed, rebuild_vst3) = self.vst3.service(&mut self.project);
        if hosted_changed || vst3_changed {
            self.dirty = true;
            self.revision = self.revision.wrapping_add(1);
        }
        if rebuild_vst3 {
            self.invalidate_graph();
        }
        // Hearing a version lasts until the song changes: an edit nobody can hear is worse than
        // an audition that ends by itself.
        if self
            .audition
            .as_ref()
            .is_some_and(|audition| audition.revision != self.revision)
        {
            self.end_audition();
        }
        if self.graph_deferred_since.is_some() {
            self.rebuild_graph();
        }
    }

    /// The document.
    pub fn project(&self) -> &Project {
        &self.project
    }

    /// Everything the registry knows how to build.
    pub fn registry(&self) -> &Arc<PluginRegistry> {
        &self.registry
    }

    /// Decoded audio for the project's sources.
    pub fn bank(&self) -> &AudioSourceBank {
        &self.bank
    }

    /// The audio engine's UI-side handle.
    pub fn engine(&self) -> &EngineHandle {
        &self.engine
    }

    /// Fills `bands` with the spectrum of whatever strip is being watched, in dBFS.
    ///
    /// Bands rather than bins, spaced by octave between `low_hz` and `high_hz`, because that is
    /// what a display can show and what a musician reads. Silence when nothing is being watched
    /// or the window was written through mid-copy — the next call is one repaint away and will
    /// find a settled one, which is cheaper than making the audio thread wait.
    pub fn spectrum(&mut self, low_hz: f64, high_hz: f64, bands: &mut [f32]) {
        bands.fill(auris_dsp::SILENCE_DB);
        let mut samples = vec![0.0f32; self.analyzer.size()];
        let mut right = vec![0.0; samples.len()];
        if !self.scope.read_stereo(&mut samples, &mut right) {
            return;
        }
        visualizer::stereo_spectrum(
            &mut self.analyzer,
            &samples,
            &right,
            self.scope.sample_rate(),
            visualizer::SpectrumRequest {
                low_hz,
                high_hz,
                mode: VisualizerSpectrum::Average,
                interpolate_narrow_bands: false,
            },
            bands,
        );
    }

    /// Level a band with nothing in it reports, so a display knows where its floor is.
    pub fn spectrum_silence() -> f32 {
        auris_dsp::SILENCE_DB
    }

    /// Which strip the scope should follow, given what a frontend currently has open.
    ///
    /// Here rather than in the frontend because it is the mapping from *a plugin's place in the
    /// document* to *a position in the render graph*, and positions in the graph are this layer's
    /// business: a frontend that worked it out itself would be reading the track order to do it.
    pub fn watch_strip(&self, track: Option<TrackId>) {
        let source = match track {
            None => auris_engine::ScopeSource::Master,
            Some(id) => match self.project.track_index(id) {
                Some(index) => auris_engine::ScopeSource::Track(index),
                None => auris_engine::ScopeSource::Off,
            },
        };
        self.scope.watch(source);
    }

    /// Stops the analysis, for when nothing is looking at it.
    pub fn stop_watching(&self) {
        self.scope.watch(auris_engine::ScopeSource::Off);
    }

    /// Selects the instrument editor's mechanical observation independently of the overview.
    /// Invalid or nonphysical tracks clear the editor request rather than retaining a source.
    pub fn watch_instrument_motion(&mut self, track: Option<TrackId>) {
        self.motion_track = track;
        self.refresh_motion_watches();
    }

    fn refresh_motion_watches(&self) {
        for (id, monitor) in &self.motion_monitors {
            monitor.watch(self.overview_watched || Some(*id) == self.motion_track);
        }
    }

    /// Whether a live track instrument exposes mechanical state.
    pub fn has_instrument_motion(&self, track: TrackId) -> bool {
        self.motion_monitors.contains_key(&track)
    }

    /// Reads the audio-owned model's coherent frame without waiting for the producer.
    pub fn instrument_motion(&self, track: TrackId) -> Option<crate::MotionFrame> {
        self.motion_monitors.get(&track)?.read()
    }

    /// Selects the track whose synthesiser modulation telemetry is being watched.
    pub fn watch_synth_telemetry(&mut self, track: Option<TrackId>) {
        self.synth_track = track;
        self.refresh_synth_watches();
    }

    fn refresh_synth_watches(&self) {
        for (id, monitor) in &self.synth_monitors {
            monitor.watch(Some(*id) == self.synth_track);
        }
    }

    /// Whether a live track instrument exposes synthesiser modulation telemetry.
    pub fn has_synth_telemetry(&self, track: TrackId) -> bool {
        self.synth_monitors.contains_key(&track)
    }

    /// Reads the latest lock-free synthesiser telemetry frame, if watched and available.
    pub fn synth_telemetry(&self, track: TrackId) -> Option<crate::SynthFrame> {
        self.synth_monitors.get(&track)?.read()
    }

    /// Lock-free level meters.
    pub fn meters(&self) -> &MeterBank {
        self.engine.meters()
    }

    /// Where the document was last saved or loaded from.
    pub fn path(&self) -> Option<&Path> {
        self.path.as_deref()
    }

    /// What the document is called wherever a person sees it or a file dialog suggests a name.
    ///
    /// The saved file's name first, because that is what the person chose last and what the
    /// window has been showing them since. Before the first save it is the document's own name —
    /// which the agent gives a song it writes, so the first Save As offers that title rather than
    /// [`Project::UNTITLED`].
    pub fn document_title(&self) -> String {
        self.path
            .as_deref()
            .and_then(Path::file_stem)
            .map(|stem| stem.to_string_lossy().into_owned())
            .unwrap_or_else(|| match self.project.name.trim() {
                "" => Project::UNTITLED.to_owned(),
                name => name.to_owned(),
            })
    }

    /// Whether the document still carries the placeholder name it was created with, and no file.
    ///
    /// A frontend shows the placeholder in its reader's language; the stored word is English
    /// because a document is not written in any one interface language.
    pub fn is_untitled(&self) -> bool {
        self.path.is_none() && matches!(self.project.name.trim(), "" | Project::UNTITLED)
    }

    /// `true` when there are unsaved changes.
    pub fn is_dirty(&self) -> bool {
        self.dirty
    }

    /// A number that moves on edits, undo, redo, another document or hosted sound-state changes.
    ///
    /// For caching answers derived from the document and its hosted sounds: a frontend that
    /// repaints on a timer compares this against the value it computed under, and only a change
    /// makes it ask an expensive question again. Monotonic within a session, meaningless across two.
    pub fn revision(&self) -> u64 {
        self.revision
    }

    /// First bounded-resource failure in the most recently built live render graph.
    ///
    /// Playback remains safe because the affected track is silent. A frontend can inspect this
    /// before deciding when and how to present the failure.
    pub fn graph_resource_error(&self) -> Option<&EngineError> {
        self.graph_resource_error.as_ref()
    }

    /// Takes the pending bounded-resource failure from the live render graph.
    ///
    /// This is a one-shot notification for frontends. A later rebuild records its own result,
    /// clearing a stale failure when the project is once again renderable within the limits.
    pub fn take_graph_resource_error(&mut self) -> Option<EngineError> {
        self.graph_resource_error.take()
    }

    /// Takes a pending software-monitor configuration failure.
    ///
    /// Recording stays available and the incompatible monitor is switched off. This one-shot
    /// notification lets a frontend explain that automatic change outside the audio callbacks.
    pub fn take_monitor_configuration_error(&mut self) -> Option<EngineError> {
        self.monitor_configuration_error.take()
    }

    /// Waveform peaks for an imported source, once it has been analysed.
    pub fn waveform(&self, source: SourceId) -> Option<&Arc<WaveformPeaks>> {
        self.waveforms.get(&source)
    }

    /// A `Send` snapshot that can be rendered on another thread.
    ///
    /// Takes `&mut self` for one reason: a hosted plugin has to be *built here*, on this thread,
    /// because the half that can build one may not leave it. An export that did not do this would
    /// bounce the mix minus every plugin the user loaded.
    pub fn render_job(&mut self) -> RenderJob {
        self.job_for(self.project.clone())
    }

    /// [`Self::render_job`] for a render at `rate` rather than the project's.
    ///
    /// The rate has to be known here, not only in the render's options, because this is where
    /// hosted plugins are activated and activation is the only time a plugin hears its rate. A
    /// job from [`Self::render_job`] refuses another rate instead of playing out of tune.
    pub fn render_job_at(&mut self, rate: Option<f64>) -> RenderJob {
        self.job_for_at(self.project.clone(), rate)
    }

    /// A job that renders `project` rather than the document, with this session's sounds.
    ///
    /// What the balance pass measures is a *variation* on the open document — one track soloed,
    /// or the same piece with different faders — and it must be rendered through the same bank,
    /// the same registry and the same hosted plugins as the real thing, or the measurement would
    /// be of something else.
    pub(crate) fn job_for(&mut self, project: Project) -> RenderJob {
        self.job_for_at(project, None)
    }

    /// [`Self::job_for`] with its hosted plugins activated at `rate`.
    pub(crate) fn job_for_at(&mut self, project: Project, rate: Option<f64>) -> RenderJob {
        // The export's own instances, at the render's rate rather than the device's. A plugin
        // that is already rendering keeps doing so: `place` hands out a second instance and takes
        // the first back when the export drops it.
        let rate = rate.unwrap_or(self.project.sample_rate);
        self.take_back_graphs();
        let prepare = auris_core::plugin::PrepareContext::new(
            rate,
            self.engine.max_block(),
            auris_engine::RENDER_CHANNELS,
        );
        let trust = &mut self.plugin_trust;
        let mut placed = self.hosted.place(&project, &prepare, trust);
        placed.extend(self.vst3.place(&project, &prepare, trust, true));
        let mut instruments = self.hosted.place_instruments(&project, &prepare, trust);
        instruments.extend(self.vst3.place_instruments(&project, &prepare, trust, true));
        RenderJob::new(
            project,
            self.bank.clone(),
            Arc::clone(&self.registry),
            placed,
            instruments,
        )
        .with_hosted_rate(rate)
    }

    /// Starts a gesture. Mutations until [`Self::end_transaction`] become one undo step.
    ///
    /// Nesting is not supported; a second call finishes the first before starting the next,
    /// which preserves an interrupted gesture as its own undoable, rendered edit.
    pub fn begin_transaction(&mut self, edit: Edit) {
        if self.transaction.is_some() {
            self.end_transaction();
        }
        self.transaction = Some(Transaction {
            edit,
            before: self.project.clone(),
            dirty_before: self.dirty,
        });
    }

    /// Ends a gesture, returning whether it changed anything.
    ///
    /// A transaction that made no difference records no undo step and triggers no rebuild — so
    /// a click that only selected something cannot push real history off the end of the stack.
    pub fn end_transaction(&mut self) -> bool {
        let Some(mut transaction) = self.transaction.take() else {
            return false;
        };
        if transaction.before == self.project {
            self.needs_rebuild = false;
            self.dirty = transaction.dirty_before;
            return false;
        }
        let edit = if matches!(
            transaction.edit,
            Edit::MoveMixerNodes | Edit::ArrangeMixerNodes
        ) && !self.only_mixer_layout_changed(&mut transaction.before)
        {
            // A scripted batch may include audible edits under a layout gesture's label.
            Edit::ExternalChanges
        } else {
            transaction.edit
        };
        self.history.push(edit, &transaction.before);
        // A finished gesture breaks a run of repeats, the same way any ordinary edit does. Without
        // this a drag would leave `last_record` set to the edit it made, and a nudge of the same
        // kind a moment later would fold into the step the drag had already pushed — one Undo
        // taking back both.
        self.last_record = None;
        self.dirty = true;
        if std::mem::take(&mut self.needs_rebuild) {
            self.rebuild_graph();
        }
        true
    }

    /// Abandons a gesture without recording it. The document keeps whatever it currently holds.
    pub fn cancel_transaction(&mut self) {
        self.transaction = None;
        if std::mem::take(&mut self.needs_rebuild) {
            self.rebuild_graph();
        }
    }

    /// Abandons a gesture and puts the document back the way it was when it opened.
    ///
    /// What Escape means during a drag: the clip goes back where it was picked up from, and
    /// nothing lands on the undo stack. [`Self::cancel_transaction`] keeps the half-finished
    /// result instead, for a host that has already told the user the edit took.
    ///
    /// Returns whether anything was put back.
    pub fn revert_transaction(&mut self) -> bool {
        let Some(mut transaction) = self.transaction.take() else {
            return false;
        };
        if transaction.before == self.project {
            // Nothing moved, so there is nothing to restore — but a mutation that cancelled
            // itself out may still have marked the graph stale.
            if std::mem::take(&mut self.needs_rebuild) {
                self.rebuild_graph();
            }
            return false;
        }
        if matches!(
            transaction.edit,
            Edit::MoveMixerNodes | Edit::ArrangeMixerNodes
        ) && !self.needs_rebuild
            && self.only_mixer_layout_changed(&mut transaction.before)
        {
            self.restore_history_project(transaction.edit, transaction.before);
        } else {
            self.replace_project(transaction.before);
        }
        self.dirty = transaction.dirty_before;
        true
    }

    /// Steps back one edit, returning what it reversed.
    ///
    /// Nothing while a gesture is open — see [`Self::can_undo`], which is the same rule stated as
    /// a question.
    pub fn undo(&mut self) -> Option<Edit> {
        self.trace_edit_boundary("undo");
        if self.transaction.is_some() {
            return None;
        }
        let edit = self.history.undo_edit()?;
        if matches!(
            edit,
            Edit::Compose | Edit::ApplySoundPreset | Edit::SetPluginState
        ) {
            self.collect_hosted_state().ok()?;
        }
        let project = self.history.undo(&self.project)?;
        if matches!(
            edit,
            Edit::Compose | Edit::ApplySoundPreset | Edit::SetPluginState
        ) {
            // Either snapshot can reuse track and plugin ids while holding different native
            // patches. Fresh slots restore the history snapshot rather than the outgoing sound.
            self.hosted.clear();
            self.vst3.clear();
        }
        self.restore_history_project(edit, project);
        self.dirty = self.project != self.saved_edit_project;
        Some(edit)
    }

    /// Steps forward one edit, returning what it reapplied.
    ///
    /// Nothing while a gesture is open, for the reasons under [`Self::can_undo`].
    pub fn redo(&mut self) -> Option<Edit> {
        self.trace_edit_boundary("redo");
        if self.transaction.is_some() {
            return None;
        }
        let edit = self.history.redo_edit()?;
        if matches!(
            edit,
            Edit::Compose | Edit::ApplySoundPreset | Edit::SetPluginState
        ) {
            self.collect_hosted_state().ok()?;
        }
        let project = self.history.redo(&self.project)?;
        if matches!(
            edit,
            Edit::Compose | Edit::ApplySoundPreset | Edit::SetPluginState
        ) {
            self.hosted.clear();
            self.vst3.clear();
        }
        self.restore_history_project(edit, project);
        self.dirty = self.project != self.saved_edit_project;
        Some(edit)
    }

    /// `true` when there is something to undo.
    ///
    /// Never during a gesture. A pointer that is still down owns the document: the mutations it
    /// has made so far are deliberately not on the history yet, and stepping through history from
    /// underneath it goes wrong in three ways at once. `replace_project` would drop the open
    /// transaction on the floor — not commit it, not revert it, drop it, so Escape could no longer
    /// put the clip back where it was picked up from. The drag would still be physically running,
    /// so every further pointer move would land its own history entry instead of joining the one
    /// step the gesture was meant to be, and enough of them evict unrelated work from the other
    /// end of a stack that holds sixty-four. And the close at mouse-up would find nothing to close
    /// and quietly do nothing.
    ///
    /// So the answer is no, and the gesture finishes first. It is one entry on the stack a moment
    /// later, and undoing it then does what pressing undo during it looked like it would.
    pub fn can_undo(&self) -> bool {
        self.transaction.is_none() && self.history.can_undo()
    }

    fn only_mixer_layout_changed(&self, before: &mut Project) -> bool {
        let nodes = std::mem::replace(
            &mut before.mixer_graph_view.nodes,
            self.project.mixer_graph_view.nodes.clone(),
        );
        let layout_only = *before == self.project;
        before.mixer_graph_view.nodes = nodes;
        layout_only
    }

    pub(super) fn restore_history_project(&mut self, edit: Edit, project: Project) {
        if matches!(edit, Edit::MoveMixerNodes | Edit::ArrangeMixerNodes) {
            // Save may since have stamped the build or collected assets. A layout edit must
            // retain those changes as well as live plugin state, rather than adopting its file.
            self.project.mixer_graph_view.nodes = project.mixer_graph_view.nodes;
            self.last_record = None;
            self.revision = self.revision.wrapping_add(1);
            return;
        }
        if edit == Edit::ExternalChanges {
            self.replace_external_project(project);
        } else {
            self.replace_project(project);
        }
    }

    /// The branches Undo walked back from and a later edit left behind, newest first.
    pub fn undo_branches(&self) -> Vec<crate::BranchSummary> {
        self.history.branches()
    }

    /// Returns the document to the far end of a kept branch, as one undoable edit.
    ///
    /// `false` when no branch has that id, or while a gesture is open, for the reasons under
    /// [`Self::can_undo`]. The branch stays kept: undoing the return, or an agent's return being
    /// withdrawn, must not lose it. The state being left is an ordinary undo step, and the redo
    /// stack a new edit discards becomes a branch of its own, so nothing on either side is lost.
    pub fn restore_undo_branch(&mut self, id: u64) -> bool {
        self.trace_edit_boundary("restore_undo_branch");
        if self.transaction.is_some() {
            return false;
        }
        let Some(project) = self.history.branch_tip(id).cloned() else {
            return false;
        };
        // The step being recorded must hold the plugins' live state, as Undo's does.
        if self.collect_hosted_state().is_err() {
            return false;
        }
        self.record(Edit::RestoreBranch);
        // Either side may reuse a slot id for a different native patch; fresh slots restore the
        // branch's own, as Undo does after a compose.
        self.hosted.clear();
        self.vst3.clear();
        self.replace_project(project);
        self.dirty = self.project != self.saved_edit_project;
        true
    }

    /// `true` when there is something to redo, and no gesture is open. See [`Self::can_undo`].
    pub fn can_redo(&self) -> bool {
        self.transaction.is_none() && self.history.can_redo()
    }

    /// Drops the undo history and marks the document as unmodified.
    ///
    /// For scaffolding a host writes itself — a demo project, a template — which should not be
    /// undoable and should not make a freshly opened document look edited.
    pub fn forget_history(&mut self) {
        if self.transaction.is_some() {
            return;
        }
        self.history.clear();
        self.last_record = None;
        self.dirty = false;
        self.saved_project = self.project.clone();
        self.saved_edit_project = self.project.clone();
    }

    /// Records an undo step for the edit about to be made.
    ///
    /// Inside a transaction this does nothing: the snapshot was taken when the transaction
    /// opened, and one gesture is one step.
    ///
    /// Validate *before* calling this. Pushing a step clears the redo stack and marks the
    /// document dirty, so a command that records first and refuses after has already cost the
    /// user both — a phantom step that undoes nothing, and a redo branch that is simply gone.
    /// The document's lint suppressions, recorded as one undoable edit. They change nothing that
    /// plays, so the graph is left alone.
    /// The chord timeline, for an edit made directly on it, recorded as one chord edit.
    pub(crate) fn edit_chords(&mut self) -> &mut auris_core::harmony::ChordMap {
        self.record(Edit::SetChord);
        &mut self.project.harmony.chords
    }

    pub(crate) fn edit_suppressions(&mut self) -> &mut Vec<auris_core::project::LintSuppression> {
        self.record(Edit::LintSuppression);
        &mut self.project.lint_suppressions
    }

    fn record(&mut self, edit: Edit) {
        self.trace_edit_boundary(&format!("{edit:?}"));
        if self.transaction.is_none() {
            self.history.push(edit, &self.project);
        }
        // Any ordinary edit breaks a run of repeats: a tempo nudge, a note, another tempo nudge
        // must be three steps, or undoing the second nudge would take the note with it.
        self.last_record = None;
        self.dirty = true;
        self.revision = self.revision.wrapping_add(1);
    }

    /// How long a repeated edit keeps folding into the step before it.
    ///
    /// Long enough to cover the gap between two notches of a wheel a user is still turning,
    /// short enough that coming back to the same control a moment later is a step of its own.
    const COALESCE: Duration = Duration::from_millis(600);

    /// Records an edit that arrives as a stream of small steps — a wheel notch, a held arrow key
    /// — folding it into the previous step when it is the same edit made a moment ago.
    ///
    /// A gesture with a beginning and an end wants [`Self::begin_transaction`] instead. This is
    /// for the ones that have neither: without it a flick of the wheel over the tempo readout
    /// pushes one undo step per event and shoves the real history off the end of the stack.
    fn record_repeating(&mut self, edit: Edit) {
        self.record_repeating_at(edit, Instant::now());
    }

    /// [`Self::record_repeating`] against a clock a test can hold still.
    fn record_repeating_at(&mut self, edit: Edit, now: Instant) {
        let folds = self
            .last_record
            .is_some_and(|(last, at)| last == edit && now.duration_since(at) < Self::COALESCE);
        if folds {
            self.trace_edit_boundary(&format!("{edit:?}"));
            self.dirty = true;
            self.revision = self.revision.wrapping_add(1);
        } else {
            self.record(edit);
        }
        self.last_record = Some((edit, now));
    }

    /// Marks the render graph as stale, rebuilding immediately outside a transaction.
    fn invalidate_graph(&mut self) {
        if self.transaction.is_some() {
            self.needs_rebuild = true;
        } else {
            self.rebuild_graph();
        }
    }

    /// Rebuilds the render graph and hands it to the audio thread — or, when that would load a
    /// hosted plugin again only because the audio thread has not yet handed the previous graph
    /// back, leaves it to [`Self::poll`] a tick later.
    ///
    /// The wait is a callback or two; loading the plugin is hundreds of milliseconds on the
    /// thread that draws the window, once per edit, which froze it while an agent edited a song
    /// that played through Surge XT. Edits made in the meantime are folded into the one rebuild.
    /// Only a running audio thread brings graphs home, so without one nothing is put off, and a
    /// thread that has stopped answering is waited for no longer than
    /// `GRAPH_HANDOVER_PATIENCE`.
    pub fn rebuild_graph(&mut self) {
        self.take_back_graphs();
        let waiting = self
            .graph_deferred_since
            .is_none_or(|since| since.elapsed() < GRAPH_HANDOVER_PATIENCE);
        if waiting
            && self
                .device
                .as_ref()
                .is_some_and(|device| device.is_running())
            && self.hosted.handover_pending()
        {
            self.graph_deferred_since
                .get_or_insert_with(std::time::Instant::now);
            return;
        }
        self.graph_deferred_since = None;
        self.build_graph();
    }

    /// Builds the render graph and hands it to the audio thread, now.
    fn build_graph(&mut self) {
        #[cfg(test)]
        {
            self.graph_builds += 1;
        }
        // Whatever the meter now is, this is the copy the engine will be holding.
        self.meter_is_stale = false;
        let rate = self.engine.sample_rate();
        // Only ever true just after the output device changed, which is also the only time
        // resampling every source is worth what it costs.
        if self.render_bank_rate != rate {
            self.render_bank = bank_at_rate(&self.bank, rate);
            self.render_bank_rate = rate;
        }
        // A version being heard is played in the song's place until the song changes.
        if self
            .audition
            .as_ref()
            .is_some_and(|audition| audition.revision != self.revision)
        {
            self.audition = None;
        }
        // Every rebuild, not only after a rate change: what a clip's stretch is depends on the
        // tempo and on the clip, and both of those are edits that land here.
        let sounding = match &self.audition {
            Some(audition) => &*audition.project,
            None => &self.project,
        };
        fill_stretches(sounding, &mut self.render_bank);
        // The audio sampler reads the project-rate copy and resamples as it plays, so a change of
        // device rate costs it nothing.
        self.samples.replace_all(self.bank.iter());
        // Whatever the audio thread has handed back is dropped before the hosted plugins are
        // asked for their effects, so an instance whose graph has already been retired is reused
        // rather than replaced. Without this every rebuild would find its plugin still busy and
        // build a second one. See [`hosted`].
        self.take_back_graphs();
        let prepare = auris_core::plugin::PrepareContext::new(
            rate,
            self.engine.max_block(),
            auris_engine::RENDER_CHANNELS,
        );
        let project = match &self.audition {
            Some(audition) => &*audition.project,
            None => &self.project,
        };
        let trust = &mut self.plugin_trust;
        let mut placed = self.hosted.place(project, &prepare, trust);
        placed.extend(self.vst3.place(project, &prepare, trust, false));
        let mut instruments = self.hosted.place_instruments(project, &prepare, trust);
        instruments.extend(self.vst3.place_instruments(project, &prepare, trust, false));

        let mut graph = RenderGraph::build_with(
            project,
            &self.render_bank,
            &self.registry,
            &mut placed,
            &mut instruments,
            self.engine.max_block(),
            rate,
        );
        self.graph_resource_error = graph.take_resource_error();
        self.signal_meters.watch(false);
        self.signal_meters = graph.signal_meters();
        self.signal_meters.watch(self.mixer_signals_watched);
        for monitor in self.motion_monitors.values() {
            monitor.watch(false);
        }
        self.motion_monitors = graph
            .tracks()
            .iter()
            .filter_map(|track| Some((track.id, track.motion_monitor()?)))
            .collect();
        self.refresh_motion_watches();
        for monitor in self.synth_monitors.values() {
            monitor.watch(false);
        }
        self.synth_monitors = graph
            .tracks()
            .iter()
            .filter_map(|track| Some((track.id, track.synth_monitor()?)))
            .collect();
        self.refresh_synth_watches();
        self.collect_resonance_monitors(&graph);
        // Fresh readers prevent a replaced instrument from inheriting the previous signal.
        for scope in self.overview_scopes.values() {
            scope.watch(auris_engine::ScopeSource::Off);
        }
        self.overview_scopes = graph
            .tracks_mut()
            .iter_mut()
            .enumerate()
            .map(|(index, track)| {
                let scope = Arc::new(auris_engine::Scope::new());
                if self.overview_watched {
                    scope.watch(auris_engine::ScopeSource::Track(index));
                }
                track.set_overview_scope(Arc::clone(&scope));
                (track.id, scope)
            })
            .collect();
        graph.set_scope(Arc::clone(&self.scope));
        graph.set_visualizer_scope(Arc::clone(&self.visualizer_scope));
        // Re-attached rather than remembered by the graph, for the same reason the scope is: this
        // runs on every structural edit, and a monitor that did not survive one would go quiet the
        // moment somebody added a track while playing.
        graph.set_monitors(&self.monitor_taps());
        self.graph_latency = graph.latency_frames();
        if let Err(error) = self.engine.set_graph(graph) {
            log::warn!("could not update the render graph: {error}");
        }
    }

    /// Drops every graph the engine is finished with, so their hosted plugins come home.
    ///
    /// With an audio thread that means the graphs it has handed back. Without one — a headless
    /// session, a suspended one, or a device that has died — nothing ever takes a graph off the
    /// queue, so the graphs sent there are the finished ones and are dropped here instead. That
    /// cannot wait for [`Self::poll`]: a headless frontend may never call it, and every graph left
    /// queued keeps each hosted plugin's rendering half out, so the next rebuild would have to
    /// instantiate the plugin again. An agent adding clips to a song with four Surge XT tracks
    /// paid more than a second per edit for that and piled up instances until the process
    /// crashed (#147).
    fn take_back_graphs(&mut self) {
        self.engine.collect_garbage();
        if let Some(device) = &mut self.device
            && !device.is_running()
        {
            device.discard_pending();
        }
    }

    fn send(&self, command: EngineCommand) {
        if let Err(error) = self.engine.send(command) {
            log::debug!("engine command dropped: {error}");
        }
    }

    /// Replaces the whole document, keeping the engine in step.
    fn replace_project(&mut self, project: Project) {
        self.trace_edit_boundary("replace_project");
        self.adopt_project(project);
        self.rebuild_graph();
        // The loop lives in the audio thread's transport and only `SetLoop` moves it, so a
        // document swap that does not republish leaves playback wrapping the old range.
        self.publish_loop();
    }

    /// [`Self::replace_project`] for a document that also takes this installation's SoundFonts,
    /// rebuilt once with them in.
    fn replace_project_with_library(&mut self, project: Project) {
        self.trace_edit_boundary("replace_project");
        self.adopt_project(project);
        self.install_library_fonts();
        self.rebuild_graph();
        self.publish_loop();
    }

    /// Replaces the document *without* telling the engine, for a caller that has more to do first.
    ///
    /// [`Self::open`] is the one: its document names files that have not been read yet, and a
    /// graph built over those would be a graph of silent tracks — logged, one warning per track,
    /// about assets that are about to arrive — and then thrown away and built again. Every other
    /// caller wants [`Self::replace_project`].
    fn adopt_project(&mut self, project: Project) {
        // The hosted slots are deliberately *not* cleared here. Undo, redo, a cancelled drag and
        // a compose all arrive as a variant of the same document, whose slot ids still name the
        // same plugins — keeping the instances is what lets a preset loaded inside a plugin
        // survive an unrelated undo, and what keeps that undo from paying an instantiation. It
        // is `Session::open`, where a *different* document takes over and could reuse an id for
        // a different plugin, that clears them.
        self.project = project;
        self.restore_cached_fonts();
        self.armed
            .retain(|arm| self.project.track(arm.track).is_some());
        let monitors_before = self.monitored.len();
        self.monitored
            .retain(|track| self.project.track(*track).is_some());
        if self.monitored.len() != monitors_before {
            self.publish_monitors();
            self.close_input_if_idle();
        }
        self.transaction = None;
        self.needs_rebuild = false;
        self.last_record = None;
        self.revision = self.revision.wrapping_add(1);
    }
}

/// Whether a change of preferences means the output stream has to be torn down and reopened.
///
/// The input device is not the output stream's business. It is opened per take and read when one
/// starts, so changing it costs nothing that is already running — and restarting for it would
/// mean the settings window silenced the song to change a microphone.
fn output_changed(before: &AudioPreferences, after: &AudioPreferences) -> bool {
    before.host != after.host
        || before.device != after.device
        || before.sample_rate != after.sample_rate
        || before.block_frames != after.block_frames
}

/// How long the output may go without asking for audio before it is taken as lost.
///
/// A callback comes every few milliseconds on any device, so this is two hundred of them at the
/// least, and short enough that a person pressing Play again is not left waiting.
const OUTPUT_STALL: std::time::Duration = std::time::Duration::from_secs(2);

/// How long a rebuild waits for the audio thread to hand back a hosted plugin's spare instance.
///
/// A callback comes every few milliseconds, so a running output answers well within this; one
/// that does not has stalled, and the rebuild then loads another instance as it did before
/// waiting existed rather than leave an edit unheard.
const GRAPH_HANDOVER_PATIENCE: std::time::Duration = std::time::Duration::from_millis(250);

/// A gap between polls longer than this means the watch was not watching — the machine slept,
/// or the window thread was busy — and the stillness seen across it proves nothing.
const OUTPUT_POLL_GAP: std::time::Duration = std::time::Duration::from_secs(1);

/// The output's callback count as last seen, and since when it has stood still.
#[derive(Clone, Copy, Debug)]
struct CallbackWatch {
    callbacks: u64,
    since: std::time::Instant,
    polled: std::time::Instant,
}

/// Advances the watch on the output's callbacks, and says whether they have stopped.
fn watch_callbacks(
    watch: Option<CallbackWatch>,
    callbacks: u64,
    now: std::time::Instant,
) -> (bool, CallbackWatch) {
    match watch {
        Some(watch)
            if watch.callbacks == callbacks
                && now.saturating_duration_since(watch.polled) <= OUTPUT_POLL_GAP =>
        {
            let stalled = now.saturating_duration_since(watch.since) >= OUTPUT_STALL;
            (
                stalled,
                CallbackWatch {
                    polled: now,
                    ..watch
                },
            )
        }
        _ => (
            false,
            CallbackWatch {
                callbacks,
                since: now,
                polled: now,
            },
        ),
    }
}

/// How long to wait before the next attempt to reopen an output, after `failures` in a row.
///
/// One second, doubling to half a minute: soon enough to catch a device that was only busy for
/// a moment, and rare enough that a machine with no output at all, or an ASIO driver that will
/// not load, is not asked again every second for as long as the window stays open.
fn output_retry_delay(failures: u32) -> std::time::Duration {
    let seconds = 1u64 << failures.saturating_sub(1).min(5);
    std::time::Duration::from_secs(seconds.min(30))
}

/// Whether a session may open a new output in place of one it lost.
///
/// Not for a headless session, which never had a device, nor a suspended one, which has handed
/// the hardware to another window. Not during a take either: the take is stamped against the
/// engine that is about to be replaced, which is why [`Session::set_audio_preferences`] refuses
/// the same swap. The input goes on being written, and the output comes back once the take ends.
fn reopens_lost_output(headless: bool, suspended: bool, recording: bool) -> bool {
    !headless && !suspended && !recording
}

impl Drop for Session {
    /// Closes a take that is still being written.
    ///
    /// The last line of defence rather than the usual route: a frontend stops the take itself
    /// before it asks about unsaved work, because a stopped take becomes a clip and a clip is
    /// something the ordinary question already covers. This catches the paths that never get
    /// there — a window closed by the system, a panic unwinding out of the interface — where the
    /// alternative is a file on disk whose header never learned how long it is. See
    /// `Session::abandon_take`.
    fn drop(&mut self) {
        self.abandon_take();
    }
}

impl std::fmt::Debug for Session {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Session")
            .field("project", &self.project.name)
            .field("tracks", &self.project.tracks.len())
            .field("dirty", &self.dirty)
            .field("path", &self.path)
            .finish()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::param::ParamTarget;
    use crate::session::fixtures::session;
    use auris_core::param::ParamId;
    use auris_core::{ClipId, EffectSlotId, Note};

    #[test]
    fn the_playhead_is_kept_while_a_lost_output_is_waited_for() {
        let mut session = session();
        let bar = Ticks::from_beats(4.0);
        // A silent engine has no playhead to keep; this is the state a reopen that found no
        // device leaves behind.
        session.seek(bar);
        assert_eq!(session.playhead(), Ticks::ZERO);
        session.output_retry = Some(std::time::Instant::now());
        session.seek(bar);
        assert_eq!(session.playhead(), bar);
        // A headless session never reopens, so the wait and the position both survive the poll.
        session.poll();
        assert!(session.output_retry.is_some());
        assert_eq!(session.playhead(), bar);
    }

    #[test]
    fn an_output_that_stops_calling_back_is_noticed_but_a_sleep_is_not() {
        use std::time::{Duration, Instant};
        let start = Instant::now();
        let tick = |ms: u64| start + Duration::from_millis(ms);
        // Polled every 33 ms with the count standing still: lost once two seconds have passed.
        let mut watch = None;
        let mut first_stalled = None;
        for poll in 0..100 {
            let (stalled, next) = watch_callbacks(watch, 7, tick(poll * 33));
            watch = Some(next);
            if stalled && first_stalled.is_none() {
                first_stalled = Some(poll * 33);
            }
        }
        let at = first_stalled.unwrap();
        assert!((2000..2040).contains(&at), "noticed at {at} ms");
        // A count that moves is never lost, however long it is watched.
        let mut watch = None;
        for poll in 0..100 {
            let (stalled, next) = watch_callbacks(watch, poll, tick(poll * 33));
            assert!(!stalled);
            watch = Some(next);
        }
        // Ten seconds between two polls is the machine asleep, not the device gone.
        let (_, watch) = watch_callbacks(None, 7, tick(0));
        let (stalled, watch) = watch_callbacks(Some(watch), 7, tick(10_000));
        assert!(!stalled);
        let (stalled, _) = watch_callbacks(Some(watch), 7, tick(10_033));
        assert!(!stalled);
    }

    #[test]
    fn reopen_attempts_spread_out_to_half_a_minute() {
        let delays: Vec<_> = (1..=8)
            .map(|failures| output_retry_delay(failures).as_secs())
            .collect();
        assert_eq!(delays, [1, 2, 4, 8, 16, 30, 30, 30]);
    }

    #[test]
    fn only_a_session_that_owns_live_hardware_reopens_a_lost_output() {
        assert!(reopens_lost_output(false, false, false));
        assert!(!reopens_lost_output(true, false, false));
        assert!(!reopens_lost_output(false, true, false));
        assert!(!reopens_lost_output(false, false, true));
    }

    #[test]
    fn every_physical_model_has_a_body_to_watch() {
        let mut session = session();
        for id in [
            "auris.physical.clarinet",
            "auris.physical.tin_whistle",
            "auris.physical.brass",
            "auris.physical.choir",
            "auris.physical.hammered_dulcimer",
            // Not physical, but observed the same way: their oscillators' waveforms.
            "auris.synth.chiptune",
            "auris.synth.fm2",
            "auris.synth.supersaw",
            "auris.synth.pluck",
        ] {
            let track = session.add_instrument_track("Model", id).unwrap();
            assert!(session.has_instrument_motion(track), "{id}");
            // A touch outside the timeline edits nothing.
            let before = session.project().clone();
            session.touch_instrument(track, 60, 0.3, 0.8);
            session.touch_instrument(track, 60, f32::NAN, 0.8);
            session.note_off(track, 60);
            assert_eq!(session.project(), &before);
        }
    }

    #[test]
    fn mechanical_readers_follow_tracks_and_disable_retired_graphs() {
        let mut session = session();
        let violin = session
            .add_instrument_track("Violin", "auris.physical.violin")
            .unwrap();
        let guitar = session
            .add_instrument_track("Guitar", "auris.physical.guitar")
            .unwrap();
        let retired = Arc::clone(&session.motion_monitors[&violin]);
        session.watch_instrument_motion(Some(violin));
        assert!(retired.is_watched());
        assert!(!session.motion_monitors[&guitar].is_watched());
        session.rebuild_graph();
        assert!(!retired.is_watched());
        assert!(!Arc::ptr_eq(&retired, &session.motion_monitors[&violin]));
        session.watch_instrument_motion(Some(guitar));
        assert!(session.motion_monitors[&guitar].is_watched());
        session.remove_track(guitar).unwrap();
        assert!(session.instrument_motion(guitar).is_none());
        session.watch_instrument_motion(Some(TrackId(u64::MAX)));
        assert!(
            session
                .motion_monitors
                .values()
                .all(|monitor| !monitor.is_watched())
        );
        let noise = session
            .add_instrument_track("Noise", "auris.synth.noisedrum")
            .unwrap();
        assert!(!session.has_instrument_motion(noise));
        let drums = session.add_default_drum_track("Kit").unwrap();
        assert!(session.has_instrument_motion(drums));
        session.watch_instrument_motion(Some(drums));
        assert!(session.motion_monitors[&drums].is_watched());
        session
            .set_track_instrument(drums, "auris.synth.noisedrum")
            .unwrap();
        assert!(!session.has_instrument_motion(drums));
    }

    #[test]
    fn asio_preferences_share_the_output_device_and_reopen_the_engine() {
        let mut session = session();
        session
            .set_audio_preferences(AudioPreferences {
                host: Some("ASIO".to_owned()),
                device: Some("Interface".to_owned()),
                input_device: Some("Other microphone".to_owned()),
                sample_rate: Some(96_000),
                ..AudioPreferences::default()
            })
            .unwrap();
        assert_eq!(
            session.audio_preferences().input_device.as_deref(),
            Some("Interface")
        );
        assert_eq!(session.sample_rate(), 96_000.0);
        // A headless engine must never claim that its internal block is a hardware buffer.
        assert_eq!(session.audio_status().buffer_frames, None);
        assert_eq!(session.audio_status().host, None);
    }

    #[test]
    fn choosing_a_microphone_does_not_reopen_the_speakers() {
        // The settings window applies the whole preferences object for any change in it, so
        // without this a user picking an input device would have the song stop, the graph rebuild
        // and the playhead jump — for a device the output stream has never heard of.
        let base = AudioPreferences::default();
        let mut input = base.clone();
        input.input_device = Some("Scarlett 2i2".to_string());
        assert!(!output_changed(&base, &input));

        for changed in [
            AudioPreferences {
                host: Some("ASIO".to_string()),
                ..input.clone()
            },
            AudioPreferences {
                device: Some("Speakers".to_string()),
                ..input.clone()
            },
            AudioPreferences {
                sample_rate: Some(96_000),
                ..input.clone()
            },
            AudioPreferences {
                block_frames: 128,
                ..input.clone()
            },
        ] {
            assert!(
                output_changed(&input, &changed),
                "{changed:?} should have reopened the output"
            );
        }
    }

    /// A moment `ms` after whichever `Instant` it is added to.
    fn tick(ms: u64) -> Duration {
        Duration::from_millis(ms)
    }

    #[test]
    fn a_refused_edit_leaves_no_step_and_no_dirt_behind_anywhere() {
        // Every mutator that once recorded before validating, exercised with ids nothing owns.
        // What this pins: a record clears the redo stack and marks the document dirty, so a
        // command that refuses must refuse *before* it records — the same invariant the
        // preset and instrument commands already keep.
        let mut session = session();
        let track = session.add_default_instrument_track("Lead").unwrap();
        session.forget_history();
        let ghost = ClipId(9_999);
        let slot = EffectSlotId(9_999);

        assert!(session.move_clip(ghost, Ticks::ZERO).is_err());
        assert!(session.resize_clip(ghost, Ticks(960)).is_err());
        assert!(
            session
                .add_note(ghost, Note::new(60, Ticks::ZERO, Ticks(960)))
                .is_err()
        );
        assert!(
            session
                .move_notes(ghost, &[(0, Ticks::ZERO, 60)], Ticks::ZERO, 0)
                .is_err()
        );
        assert!(session.resize_note(ghost, 0, Ticks(960)).is_err());
        session
            .move_clips(&[(ghost, Ticks::ZERO)], Ticks(960))
            .unwrap();
        session.remove_effect(slot);
        session.set_effect_enabled(Some(track), slot, false);
        session.move_effect(Some(track), slot, 1);
        session.set_param(ParamTarget::TrackGain(TrackId(9_999)), -3.0);

        assert!(!session.can_undo(), "a refused edit left a step behind");
        assert!(
            !session.is_dirty(),
            "a refused edit marked the document dirty"
        );

        // And the redo branch survives a stale gesture, which is where the cost actually
        // landed: the piano roll can hold a clip id that undo just removed.
        session
            .add_midi_clip(track, "A", Ticks::ZERO, Ticks::from_beats(4.0))
            .unwrap();
        session.undo();
        assert!(session.can_redo());
        assert!(session.move_clip(ghost, Ticks::ZERO).is_err());
        assert!(
            session.can_redo(),
            "a refused edit destroyed the redo stack"
        );
    }

    #[test]
    fn a_clamped_or_identical_edit_leaves_no_step_and_no_dirt() {
        let mut session = session();
        let track = session.add_default_instrument_track("Lead").unwrap();
        let clip = session
            .add_midi_clip(track, "Riff", Ticks::ZERO, Ticks::QUARTER)
            .unwrap();
        session
            .add_note(clip, Note::new(0, Ticks::ZERO, Ticks::QUARTER))
            .unwrap();
        session.forget_history();

        session
            .move_clips(&[(clip, Ticks::ZERO)], -Ticks::QUARTER)
            .unwrap();
        session
            .move_notes(clip, &[(0, Ticks::ZERO, 0)], -Ticks::QUARTER, -100)
            .unwrap();
        session.rename_clip(clip, "Riff").unwrap();
        session.set_track_mute(track, false).unwrap();
        session.set_track_solo(track, false).unwrap();
        session.clear_harmony(Ticks::ZERO, Ticks::ZERO);

        assert!(!session.can_undo());
        assert!(!session.is_dirty());
    }

    #[test]
    fn a_headless_session_opens_without_audio() {
        let session = session();
        let status = session.audio_status();
        assert!(!status.running);
        assert!(!session.is_playing());
        assert!(session.project().tracks.is_empty());
    }

    #[test]
    fn audio_handoff_preserves_document_history_and_headless_contract() {
        let mut session = session();
        session.add_audio_track("Keep me");
        let before = session.project().clone();
        let revision = session.revision();
        session.set_audio_suspended(true).unwrap();
        assert!(session.audio_suspended());
        session.seek(Ticks(1920));
        assert_eq!(session.playhead(), Ticks(1920));
        session
            .set_audio_preferences(AudioPreferences::default())
            .unwrap();
        assert!(session.audio_suspended());
        assert_eq!(session.playhead(), Ticks(1920));
        session.set_audio_suspended(false).unwrap();
        assert!(!session.audio_status().running);
        assert_eq!(session.project(), &before);
        assert_eq!(session.revision(), revision);
        assert!(session.undo().is_some());
        assert!(session.project().tracks.is_empty());
    }

    #[test]
    fn suspended_sessions_cannot_open_an_input() {
        let mut session = session();
        let track = session.add_audio_track("Input");
        session.set_audio_suspended(true).unwrap();
        assert!(session.set_track_monitoring(track, true).is_err());
        assert!(session.start_recording(Some(track)).is_err());
        assert!(!session.monitoring());
        assert!(!session.is_recording());
    }

    #[test]
    fn a_transaction_that_changes_nothing_records_no_undo_step() {
        let mut session = session();
        session.add_default_instrument_track("Lead").unwrap();
        let steps_before = session.can_undo();

        session.begin_transaction(Edit::MoveClip);
        let changed = session.end_transaction();

        assert!(!changed);
        assert_eq!(session.can_undo(), steps_before);
        // The no-op transaction must not have discarded anything either.
        assert!(session.undo().is_some());
    }

    #[test]
    fn history_cannot_be_forgotten_halfway_through_a_transaction() {
        let mut session = session();
        session.add_default_instrument_track("Lead").unwrap();
        session.begin_transaction(Edit::MoveClip);
        session.forget_history();

        assert!(!session.can_undo(), "the open transaction hides history");
        session.end_transaction();
        assert!(
            session.can_undo(),
            "forget_history must not erase an open edit"
        );
    }

    #[test]
    fn a_transaction_that_moves_back_to_its_origin_restores_the_saved_state() {
        let mut session = session();
        let track = session.add_default_instrument_track("Lead").unwrap();
        let clip = session
            .add_midi_clip(track, "Riff", Ticks::ZERO, Ticks::QUARTER)
            .unwrap();
        session.forget_history();

        session.begin_transaction(Edit::MoveClip);
        session.move_clip(clip, Ticks::QUARTER).unwrap();
        session.move_clip(clip, Ticks::ZERO).unwrap();

        assert!(!session.end_transaction());
        assert!(!session.is_dirty());
        assert!(!session.can_undo());
    }

    #[test]
    fn a_transaction_collapses_many_edits_into_one_undo_step() {
        let mut session = session();
        let track = session.add_default_instrument_track("Lead").unwrap();
        let clip = session
            .add_midi_clip(track, "Riff", Ticks::ZERO, Ticks::from_beats(4.0))
            .unwrap();

        session.begin_transaction(Edit::MoveClip);
        for beat in 1..=8 {
            session
                .move_clip(clip, Ticks::from_beats(beat as f64))
                .unwrap();
        }
        assert!(session.end_transaction());

        assert_eq!(
            session.midi_clip(clip).unwrap().start,
            Ticks::from_beats(8.0)
        );
        session.undo().unwrap();
        // One step takes the clip all the way back, not one beat back.
        assert_eq!(session.midi_clip(clip).unwrap().start, Ticks::ZERO);
    }

    #[test]
    fn starting_a_second_transaction_finishes_the_interrupted_edit() {
        let mut session = session();
        session.forget_history();

        session.begin_transaction(Edit::AddInstrumentTrack);
        session.add_default_instrument_track("Lead").unwrap();
        session.begin_transaction(Edit::MoveClip);

        assert_eq!(session.project().tracks.len(), 1);
        assert!(
            !session.end_transaction(),
            "the second gesture changed nothing"
        );
        assert_eq!(session.undo(), Some(Edit::AddInstrumentTrack));
        assert!(session.project().tracks.is_empty());
    }

    #[test]
    fn undo_and_redo_walk_the_document() {
        let mut session = session();
        session.add_default_instrument_track("One").unwrap();
        session.add_default_instrument_track("Two").unwrap();
        assert_eq!(session.project().tracks.len(), 2);

        assert_eq!(session.undo(), Some(Edit::AddInstrumentTrack));
        assert_eq!(session.project().tracks.len(), 1);
        assert_eq!(session.redo(), Some(Edit::AddInstrumentTrack));
        assert_eq!(session.project().tracks.len(), 2);
    }

    #[test]
    fn undo_back_to_the_saved_document_clears_dirty() {
        let mut session = session();
        session.add_default_instrument_track("Saved").unwrap();
        session.forget_history();
        session.add_default_instrument_track("Later").unwrap();
        assert!(session.is_dirty());

        session.undo();
        assert!(!session.is_dirty());
        session.redo();
        assert!(session.is_dirty());
    }

    #[test]
    fn an_abandoned_gesture_puts_the_document_back_and_leaves_no_trace() {
        // Escape during a drag. The clip goes back where it was picked up from, the undo stack
        // is untouched, and a document that was saved a moment ago is still saved.
        let mut session = session();
        let track = session.add_default_instrument_track("Lead").unwrap();
        let clip = session
            .add_midi_clip(track, "Riff", Ticks::ZERO, Ticks::QUARTER)
            .unwrap();
        session.forget_history();
        let steps = session.history.can_undo();

        session.begin_transaction(Edit::MoveClip);
        session
            .move_clips(&[(clip, Ticks::ZERO)], Ticks::QUARTER)
            .unwrap();
        assert_ne!(session.midi_clip(clip).unwrap().start, Ticks::ZERO);

        assert!(session.revert_transaction());
        assert_eq!(session.midi_clip(clip).unwrap().start, Ticks::ZERO);
        assert_eq!(session.history.can_undo(), steps);
        assert!(!session.is_dirty(), "an abandoned gesture edited nothing");
    }

    #[test]
    fn a_gesture_that_moved_nothing_is_not_worth_reverting() {
        let mut session = session();
        session.add_default_instrument_track("Lead").unwrap();
        session.begin_transaction(Edit::MoveClip);
        assert!(!session.revert_transaction());
        assert!(
            session.transaction.is_none(),
            "the gesture is over either way"
        );
    }

    #[test]
    fn a_parameter_changed_without_a_drag_can_still_be_undone() {
        // A menu choice, a toggle or the wheel reaches `set_param` with no gesture around it.
        // Unrecorded, Undo took back whatever the user did *before* touching the knob instead.
        let mut session = session();
        let track = session.add_default_instrument_track("Lead").unwrap();
        let target = ParamTarget::Instrument {
            track,
            param: ParamId(0),
        };
        let descriptor = session.descriptor_for(target).unwrap();
        let before = session.param_value(target, &descriptor);
        let after = descriptor.clamp(descriptor.max);
        assert_ne!(before, after, "the test needs a parameter it can move");

        session.set_param(target, after);
        assert_eq!(session.undo(), Some(Edit::AdjustParameter(target)));
        assert_eq!(session.param_value(target, &descriptor), before);
    }

    #[test]
    fn notches_on_two_different_controls_are_two_undo_steps() {
        // Coalescing compares edits, and `AdjustParameter` used to carry no target — so a
        // cutoff notch and a fader notch within the window folded into one step, and undo
        // silently took back the first alongside the second.
        let mut session = session();
        let track = session.add_default_instrument_track("Lead").unwrap();
        let cutoff = ParamTarget::Instrument {
            track,
            param: ParamId(0),
        };
        let fader = ParamTarget::TrackGain(track);
        session.forget_history();

        let start = Instant::now();
        session.record_repeating_at(Edit::AdjustParameter(cutoff), start);
        session.record_repeating_at(Edit::AdjustParameter(fader), start + tick(50));
        assert_eq!(session.undo(), Some(Edit::AdjustParameter(fader)));
        assert_eq!(
            session.undo(),
            Some(Edit::AdjustParameter(cutoff)),
            "two controls inside the window folded into one step"
        );
    }

    #[test]
    fn a_stream_of_notches_is_one_undo_step_and_a_later_one_is_its_own() {
        let mut session = session();
        session.add_default_instrument_track("Lead").unwrap();
        session.forget_history();

        let start = Instant::now();
        for notch in 1..=8i32 {
            session.record_repeating_at(
                Edit::ChangeTempo(Ticks::ZERO),
                start + tick(notch as u64 * 50),
            );
            session.project.set_bpm(120.0 + f64::from(notch));
        }
        assert_eq!(session.undo(), Some(Edit::ChangeTempo(Ticks::ZERO)));
        assert_eq!(session.project().bpm(), 120.0);
        assert!(!session.can_undo(), "eight notches were one step");

        // Coming back to the control after the window has closed is a step of its own.
        session.redo();
        session.record_repeating_at(Edit::ChangeTempo(Ticks::ZERO), start + tick(5_000));
        session.project.set_bpm(140.0);
        assert_eq!(session.undo(), Some(Edit::ChangeTempo(Ticks::ZERO)));
        assert_eq!(session.project().bpm(), 128.0);
    }

    #[test]
    fn a_run_of_nudges_is_one_step_and_the_drag_before_it_is_another() {
        // A held arrow key arrives as one call per repeat. Without folding, a second of it is
        // thirty steps out of a stack that holds sixty-four, and the afternoon's real history is
        // pushed off the end by a key nobody meant to lean on.
        let mut session = session();
        let track = session.add_default_instrument_track("Lead").unwrap();
        let clip = session
            .add_midi_clip(track, "Nudged", Ticks::ZERO, Ticks(1920))
            .unwrap();

        // A drag first, which is what makes the second half of this test worth writing.
        session.begin_transaction(Edit::MoveClip);
        session
            .move_clips(&[(clip, Ticks::ZERO)], Ticks(480))
            .unwrap();
        assert!(session.end_transaction());
        session.forget_history();
        session.begin_transaction(Edit::MoveClip);
        session
            .move_clips(&[(clip, Ticks(480))], Ticks(480))
            .unwrap();
        assert!(session.end_transaction());

        // Then a run of nudges, close together, all of them one step.
        for _ in 0..6 {
            let at = session.clip_start(clip).unwrap();
            session.move_clips(&[(clip, at)], Ticks(240)).unwrap();
        }
        assert_eq!(session.clip_start(clip), Some(Ticks(960 + 6 * 240)));

        // One Undo takes the whole run back to where the drag left it — and the drag is still
        // there underneath, rather than having been folded in with it.
        assert_eq!(session.undo(), Some(Edit::MoveClip));
        assert_eq!(
            session.clip_start(clip),
            Some(Ticks(960)),
            "the nudges were one step"
        );
        assert_eq!(session.undo(), Some(Edit::MoveClip));
        assert_eq!(
            session.clip_start(clip),
            Some(Ticks(480)),
            "and the drag was its own"
        );
    }

    #[test]
    fn an_edit_in_between_keeps_two_repeats_apart() {
        // Nudge, write a note, nudge again. Folding the second nudge into the first would make
        // one Undo take the note with it.
        let mut session = session();
        let track = session.add_default_instrument_track("Lead").unwrap();
        session.forget_history();

        let start = Instant::now();
        session.record_repeating_at(Edit::ChangeTempo(Ticks::ZERO), start);
        session.project.set_bpm(130.0);
        session
            .add_midi_clip(track, "Riff", Ticks::ZERO, Ticks::QUARTER)
            .unwrap();
        session.record_repeating_at(Edit::ChangeTempo(Ticks::ZERO), start + tick(20));
        session.project.set_bpm(140.0);

        assert_eq!(session.undo(), Some(Edit::ChangeTempo(Ticks::ZERO)));
        assert_eq!(session.project().bpm(), 130.0);
        assert_eq!(session.undo(), Some(Edit::AddClip));
        assert_eq!(session.undo(), Some(Edit::ChangeTempo(Ticks::ZERO)));
        assert_eq!(session.project().bpm(), 120.0);
    }

    #[test]
    fn a_split_in_between_keeps_two_repeats_apart() {
        // `split_clip` pushes its own history entry rather than going through `record`, so it was
        // the one edit that did not close the coalescing window: the nudge after the split folded
        // into the one before it, and a single Undo took the split and the second nudge together.
        let mut session = session();
        let track = session.add_default_instrument_track("Lead").unwrap();
        let clip = session
            .add_midi_clip(track, "Riff", Ticks::ZERO, Ticks::from_beats(4.0))
            .unwrap();
        session.forget_history();

        let start = Instant::now();
        session.record_repeating_at(Edit::ChangeTempo(Ticks::ZERO), start);
        session.project.set_bpm(130.0);
        session
            .split_clip(clip, Ticks::from_beats(2.0))
            .expect("splits");
        session.record_repeating_at(Edit::ChangeTempo(Ticks::ZERO), start + tick(20));
        session.project.set_bpm(140.0);

        assert_eq!(session.undo(), Some(Edit::ChangeTempo(Ticks::ZERO)));
        assert_eq!(
            session.project().bpm(),
            130.0,
            "the nudge after the split came back on its own"
        );
        assert_eq!(session.undo(), Some(Edit::SplitClip));
        assert_eq!(session.undo(), Some(Edit::ChangeTempo(Ticks::ZERO)));
        assert_eq!(session.project().bpm(), 120.0);
    }

    #[test]
    fn a_render_job_is_independent_of_later_edits() {
        let mut session = session();
        let track = session.add_default_instrument_track("Lead").unwrap();
        let clip = session
            .add_midi_clip(track, "Riff", Ticks::ZERO, Ticks::from_beats(4.0))
            .unwrap();
        session
            .add_note(clip, Note::new(60, Ticks::ZERO, Ticks::QUARTER))
            .unwrap();

        let mut job = session.render_job();
        session.remove_track(track).unwrap();

        // The job kept its own copy, so the render still contains the note.
        let rendered = job
            .render(
                &auris_engine::OfflineOptions::whole_project(),
                &mut auris_engine::RenderProgress::default(),
            )
            .unwrap();
        assert!(rendered.peak() > 0.01);
        assert!(session.project().tracks.is_empty());
    }
}
