//! The headless editing session — everything a frontend needs, and nothing a frontend is.
//!
//! [`Session`] owns the document, the plugin registry, the audio engine and the undo history,
//! and exposes one method per user-level command. It has no dependency on any UI toolkit, so
//! the same commands drive the gpui application, the command line tool, and anything else
//! (an MCP server, a script host) that arrives later.
//!
//! # Why this crate exists
//!
//! Keeping the *rendering* backend UI-free is easy; the part that usually leaks is the
//! orchestration around it — building the registry, rebuilding the render graph after an edit,
//! deciding which changes need a whole new graph and which fit in a command, tracking undo,
//! resolving a parameter to the plugin that owns it. That work lives here so a second frontend
//! reuses it instead of reimplementing it slightly differently.
//!
//! # Transactions
//!
//! Every mutator records its own undo step. A GUI drag would then push one step per pointer
//! move, so a gesture wraps itself in a transaction:
//!
//! ```no_run
//! # use auris_session::{Edit, Session, SessionOptions};
//! # use auris_core::time::Ticks;
//! # let mut session = Session::new(SessionOptions::headless())?;
//! # let clip = session.project().tracks.first().unwrap().id;
//! session.begin_transaction(Edit::MoveClip);
//! // ... many mutator calls as the pointer moves ...
//! let changed = session.end_transaction();
//! # Ok::<(), auris_session::SessionError>(())
//! ```
//!
//! One undo step is recorded for the whole gesture, and none at all when the pointer never
//! moved — which is what stops a selection click from quietly pushing real history off the end
//! of the stack. The transaction also batches the graph rebuild: structural edits inside it
//! set a flag and [`Session::end_transaction`] rebuilds once.
//!
//! # Where everything else is
//!
//! The workspace has no root crate, so [`guide`] carries the account of how the twelve of them
//! fit together — it lives here because this is the only crate that depends on every other, and
//! so the only one whose links to them all resolve. Start at [`guide::architecture`].

#![warn(missing_docs)]

pub mod agent_policy;
mod audio_attachment;
pub mod audio_audition;
pub mod audio_inspection;
pub mod audio_metrics;
pub mod choices;
pub mod mix_balance;
pub mod modulation;
pub use audio_attachment::{
    AudioAttachmentCopy, copy_audio_attachment, copy_audio_attachment_in, prepare_audio_attachment,
};
pub mod audio_input;
pub mod conversation_attachments;
pub mod conversations;
pub mod delivery;
pub mod diagnostics;
pub mod execution_trace;
mod export_inspection;
pub mod external_mcp;
pub mod issue_report;
pub mod live_agent;
pub mod midi_chord;
pub mod midi_reference;
pub mod music_reference;
pub mod phase;
pub mod production_record;
pub use export_inspection::{ExportInspection, inspect_export};
pub mod note_pitch;

pub mod drum_maps;
mod drum_worker;
pub mod error;
mod plugin_worker;
mod worker_executable;
pub use drum_maps::{DrumMapBook, DrumMapSoundFont, DrumMapSource, SavedDrumMap};
pub use drum_worker::{handle_drum_probe_worker, run_drum_probe_isolated};
pub use plugin_worker::{
    PluginDiscoveryJob, PluginFormat, PluginProbeJob, PluginProbeResult,
    handle_plugin_discovery_worker,
};
#[cfg(target_os = "android")]
pub use worker_executable::configure_probe_worker;
pub mod diff;
pub mod guide;
pub mod history;
pub mod library;
pub mod lint;
pub mod mixer_graph;
pub mod param;
pub mod performance_presets;
pub mod prism;
pub mod progressions;
pub mod registry;
pub mod render;
pub mod session;
pub mod settings;
pub mod sounds;
#[cfg(any(test, feature = "testkit"))]
pub mod testkit;
pub use sounds::{
    SoundBook, SoundFamily, SoundPreset, SoundPresetEffect, SoundPresetFont,
    factory_sound_families, factory_sounds,
};
pub mod singer_portrait;
pub mod transient_id;
pub mod versions;
pub mod video;
pub use video::{
    BackgroundImage, Ffmpeg, FrameRenderer, NoteColoring, NoteRollStyle, NoteScore, VideoCodec,
    VideoError, VideoJob, VideoSize, VideoSummary, ffmpeg_install_command, ffmpeg_install_page,
};
mod probe_groups;
pub mod speaker_book;
#[cfg(any(test, target_os = "android"))]
pub mod voice_download;
pub mod voice_ranges;
pub mod voice_setup;
pub mod voice_timbres;
pub mod voicevox_engine;

pub use auris_analysis::transcription::{NoteTranscription, TranscribedNote, TranscriptionSource};
mod transcription;
mod transcription_draft;
pub use auris_analysis::audio_chords::KeyCandidate;
pub use auris_analysis::chords::{
    ChordCandidate, ChordOptions, ChordReading, ChordState, SymbolicChordSegment,
};
pub use auris_analysis::hum::TranscribeProfile;
pub use auris_analysis::{AnalysisControl, AnalysisError};
/// Workspace-owned error variants exposed for frontend localisation.
pub use auris_core::CoreError;
/// Mechanical observations exposed through the session boundary.
pub use auris_core::motion::{
    MOTION_BODY, MOTION_MODES, MOTION_PARTIALS, MOTION_POINTS, MOTION_SCOPE, MOTION_VOICES,
    MotionFrame, MotionGeometry, MotionVoice,
};
/// What an effect publishes for a window to draw.
pub use auris_core::resonance::{
    HarmonySpan, RESONANCE_CURVE, RESONANCE_HIGH_HZ, RESONANCE_HISTORY_SECONDS, RESONANCE_LOW_HZ,
    RESONANCE_MODES, RESONANCE_POINTS, RESONANCE_RESPONSE, RESONANCE_STRINGS, RESONANCE_VALUES,
    ResonanceFrame, ResonanceKind, ResonanceString, history_seconds, response_hz,
};
/// A song's genre and usage, re-exported for the presentation crates that word their guidance.
pub use auris_core::style;
/// Synthesiser modulation telemetry exposed through the session boundary.
pub use auris_core::synth_monitor::{
    SYNTH_ENV_COUNT, SYNTH_FILTER_COUNT, SYNTH_LFO_COUNT, SYNTH_MOD_SLOTS, SYNTH_OSC_COUNT,
    SYNTH_RANDOM_COUNT, SYNTH_WAVE_POINTS, SynthFrame,
};
/// PCM-derived drum measurements, exposed without a frontend DSP dependency.
pub use auris_dsp::drum_analysis::{AcousticCharacter, DrumAcoustics, DrumSpectrum};
/// Upper bound on populated groups in a refined library timbre map.
pub use auris_dsp::timbre::MAX_TIMBRE_CLUSTERS;
/// Workspace-owned engine error variants exposed for frontend localisation.
pub use auris_engine::EngineError;
pub use auris_engine::MIDI_OCTAVE_LIMIT;
#[cfg(target_os = "android")]
pub use auris_engine::device::set_android_output_ducked;
/// Completion status and cancellation of a queued or playing output audition.
pub use auris_engine::{OutputPreviewOptions, OutputPreviewStatus};
/// Workspace-owned file error variants exposed for frontend localisation.
pub use auris_io::IoError;
/// The pads of a modelled kit and the keys that play each, for a frontend that draws the kit
/// without naming the synthesiser crate.
pub use auris_synth::{KitPad, kit_pads};
pub use error::SessionError;
mod audition;
pub use audition::{AuditionNote, AuditionSection, AuditionTimeline, AuditionTrack};
pub use history::{BranchSummary, Edit, History};
pub use library::{
    DICTIONARY_DIR_VAR, DICTIONARY_FOLDER, GENERAL_MIDI, JAPANESE_DICTIONARY, LIBRARY_DIR_VAR,
    LIBRARY_FOLDER, ShelfStyle, ShelfVoice, ShippedDictionary, ShippedFont, VOICES_DIR_VAR,
    VOICES_FOLDER, VoiceSourceKind, voice_source_kind,
};
pub use param::ParamTarget;
pub use registry::{DEFAULT_INSTRUMENT, default_registry, plugin_catalogue, registry_with_samples};
pub use render::{
    ExportSummary, RenderJob, StemRenderFailure, StemSummary, stem_files, stem_tracks,
};
pub use session::InstalledPluginFiles;
pub use session::NoteSelectionPreview;
pub use session::SungLine;
pub use session::accompaniment;
pub use session::lyric_harness;
pub use session::source_material;
pub use session::workspace_relative;
pub use session::{
    AccompanyReport, Arm, AudioStatus, AutosaveJob, AutosaveResult, BalanceReport, CEILING_DB,
    Clipboard, CollectAssetsJob, CollectAssetsResult, ComposeBalanceJob, ComposeBalancePhase,
    ComposeBalanceProgress, ComposeBalanceResult, ComposeBalanceStep, CopiedClip, CopiedClipTime,
    CopiedContent, DEFAULT_OCTAVE, DEFAULT_PARTS, DEFAULT_VELOCITY, DiscardRecoveryJob,
    DiskWatchJob, DiskWatchResult, InputChannels, LAYOUT, LIMITER_ALLOWANCE_DB, LoadedFont,
    MIN_PHONEME_SECONDS, MidiExportJob, MidiExportReport, MidiExportResult, MidiImportJob,
    MidiImportResult, MidiReport, MixAnalysis, MusicalTyping, NORMALIZE_LIMITER_ALLOWANCE_DB,
    NormalizeMixReport, NoteRecordMode, OCTAVE_RANGE, OpenProjectJob, OpenProjectResult, Played,
    PluginWindow, Quantize, RECOVERY_DIR_VAR, RecordingReport, RecordingStatus, RecoveryCleanupJob,
    RecoveryJob, RecoveryQuarantineCleanupJob, RecoveryResult, RecoverySnapshot, Release, SaveJob,
    SaveReport, SaveResult, SectionLoudness, Session, SessionOptions, SingPlan,
    SingerFramesExportJob, SingerFramesExportResult, SingerLandingJob, SingerLandingResult,
    SingerTakeState, SingerVoiceInfo, SingerVoiceLoadJob, SingerVoiceLoadResult, StepInputState,
    Struck, SungFrames, TARGET_LUFS, TYPING_BEND, TakeReport, TrackLevel, TrackLoudness,
    TypingRole, VELOCITY_STEP, WHEEL_STEPS, decode_audio, fader_for, faders_lift_db,
    input_level_of, master_gain_db, quantized, read_soundfont, read_soundfont_onto, recovery_dir,
    shadows_musical_typing, take_fingerprint,
};
pub use session::{
    AudioAnalysisJob, AudioChordSummary, AudioTranscriptionReport, ChordAnalysisJob,
    ChordAnalysisReport, ClipHumTranscription, PitchRegisterSummary, TranscribedNoteView,
};
pub use session::{CheckpointJob, CheckpointOperation, CheckpointResult};
pub use session::{ClipEvent, ClipEventKind, EventEdit, EventRef, clip_events};
pub use session::{
    CutReason, LineSource, Moment, Mouth, SongTimeline, TimelineAudio, TimelineBar, TimelineChange,
    TimelineCut, TimelineEnds, TimelineFormat, TimelineHit, TimelineLevels, TimelineLine,
    TimelineLyrics, TimelineMeter, TimelineMouth, TimelineNote, TimelineSection, TimelineSpan,
    TimelineSyllable, TimelineTempo,
};
pub use session::{
    DEFAULT_SAMPLE_ROOT, DetectedPitch, SampleZoneView, detect_pitch, parse_root_note,
};
pub use session::{
    DrumPad, DrumPadEdit, HI_HAT_CHOKE, PAD_MAX_GAIN_DB, PAD_MIN_GAIN_DB, PAD_TUNE_RANGE,
};
pub use session::{ENVELOPE_PITCHES, SoundEnvelope};
pub use session::{RecordQuantize, record_quantized};
pub use session::{StagedVoiceBank, stage_project_voice_bank, voice_folder_notices};
pub use session::{prepare_looping_output_preview, prepare_output_preview};
pub mod workshop;
pub use delivery::{
    DeliveredFile, DeliveryShaping, Normalize, SectionCut, ShapingReport, intro_loop_possible,
    section_files,
};
pub use session::cue::{CueKind, CueReport, CueRequest};
pub use session::sfx_design::{SfxDesign, sfx_categories};
pub use session::{
    AudioTimbreQuery, MAX_QUERY_SECONDS, PatchOrigin, TimbreCluster, TimbreMap, TimbreMapControl,
    TimbreMapJob, TimbrePreviewJob, TimbreSound, TimbreSource,
};
pub use session::{BrokenPluginLink, PluginRelink, PluginRelinkJob, PluginRelinkPlan, PluginSite};
pub use session::{
    DrumKitAnalysis, DrumProbeFont, DrumProbeRequest, DrumProbeSample, DrumScanOptions,
    DrumVoiceAnalysis, probe_drum_request,
};
pub use session::{
    DrumKitAxes, DrumKitCharacter, DrumKitCluster, DrumKitMap, DrumKitPoint, DrumMapJob,
    DrumPreviewJob, DrumPreviewKind, DrumSearchQuery, DrumTargets,
};
pub use session::{InstrumentParamChange, InstrumentParamEdit};
pub use session::{MissingAsset, MissingAssetKind, PreparedAudioSource, prepare_audio_source};
pub use session::{MusicalClipAnalysis, RenderedSpectrogramJob, SpectrogramJob};
pub use session::{
    SongCandidate, SongIdea, SongRequest, SongSinger, SongSinging, SongSourceChoice, WorkshopDraft,
};
pub use session::{SoundFilter, SoundLibraryJob, SoundSearch, SoundSource};
mod sound_character;
mod sound_icons;
pub use session::{TrackConversion, TrackConversionJob};
pub use settings::{
    AgentEndpoint, AgentPreferences, AgentVendor, AudioPreferences, CLI_PATH_SPECS, CONFIG_DIR_VAR,
    CliPathSpec, CliPaths, ExportNormalize, ExportPreferences, ExternalAgentApp, InputCalibration,
    MidiPreferences, PianoRollGrid, ReasoningEffort, Settings, ToolbarEntry, ToolbarItem,
    ToolbarPreferences, TypingCalibration, VelocityCurve, WindowPlacement, config_dir,
};
pub use singer_portrait::{
    SingerPortraitError, SingerPortraitSource, load_singer_icon, load_singer_portrait,
};
pub use sound_character::{
    Bounds, EnvelopeTargets, MeasuredEnvelope, SoundAxes, TimbreCharacter, TimbreTargets,
};
pub use sound_icons::SoundIcon;
pub use transcription::{read_external_transcription_file, read_transcription_file};
pub use transcription_draft::{
    DraftAudioSource, DraftNote, DraftRecognizer, DraftTrack, MultitrackTranscription,
    TranscriptionDraft,
};
pub use voice_setup::{
    DiffSingerSetup, LeapSingerCheck, LeapSingerSetup, VoiceSetupError, VoicevoxCatalog,
    VoicevoxConnection, VoicevoxSetup, VoicevoxSpeakerChoice, VoicevoxStyle,
    check_leapsinger_setup, check_voicevox_connection, fetch_voicevox_catalog,
    read_leapsinger_setup, write_diffsinger_config, write_leapsinger_manifest,
    write_voicevox_connection, write_voicevox_connection_in,
    write_voicevox_connection_in_with_catalog, write_voicevox_connection_with_catalog,
};
pub use voicevox_engine::{
    DEFAULT_VOICEVOX_URL, VoicevoxEngineError, VoicevoxEngineState, VoicevoxEngineStatus,
    VoicevoxPreferences, VoicevoxSupervisor, find_voicevox_engines, install_voicevox_launcher,
};

/// What a `.clap` file says is inside it, for a frontend listing one.
///
/// Re-exported so a frontend can name the type without depending on [`auris_clap`], which it may
/// not do — a frontend depends on this crate and its own toolkit and nothing else.
/// Re-exported so a frontend can render a take on its own thread — the model behind
/// [`Session::voice_model_at`](session::Session::voice_model_at) — without depending on
/// `auris-singer` itself, the same door `ClapPluginInfo` walks through below.
pub use auris_singer::{
    Acceleration, BackendKind, CurveSource, CurveSources, LeapSingerManifest, LeapSingerSpeaker,
    LeapSingerVariant, LyricIssue, SingError, SingingBackend, SingingRender, VoiceCapabilities,
    VoiceModel, VoicePortrait,
};

pub use auris_clap::ClapPluginInfo;
/// What a VST3 bundle says is inside it, for a frontend listing one.
pub use auris_vst3::Vst3PluginInfo;

/// The platform's own handle for a window, and the trait a toolkit hands one out through.
///
/// Re-exported for the same reason: a frontend naming the window its plugin windows should float
/// above must be able to say what kind of thing that is. This is not a UI toolkit — it is the
/// vocabulary two of them use to talk about the same window.
pub use auris_clap::{HasWindowHandle, RawWindowHandle};

/// File extension of a saved project.
pub use auris_io::PROJECT_EXTENSION;

/// Audio file extensions the importer accepts, for a file-picker filter.
pub fn supported_audio_extensions() -> &'static [&'static str] {
    auris_io::supported_extensions()
}

/// SoundFont extensions the importer accepts, for a file-picker filter.
pub fn supported_soundfont_extensions() -> &'static [&'static str] {
    auris_io::soundfont_extensions()
}

pub use auris_io::MAX_SOUNDFONT_FILE_BYTES;

/// Standard MIDI File extensions, for a file-picker filter.
pub fn midi_extensions() -> &'static [&'static str] {
    auris_io::midi_extensions()
}

/// Re-exports of the backend types that appear in [`Session`]'s signatures, so a frontend can
/// depend on this crate alone.
///
/// [`Key`](auris_core::theory::key::Key) is re-exported as `MusicalKey`, because a frontend that
/// glob-imports this module almost certainly also imports `auris_i18n::Key` for its interface
/// text. Both names would compile — an explicit `use` beats a glob — but a reader would have to
/// know that rule to tell which `Key` a line means, and one of the two would be wrong silently.
pub mod prelude {
    pub use crate::session::CommentHost;
    pub use crate::session::PartSource;
    pub use crate::session::{PlaybackReadiness, PlaybackState, SilenceCause, SilentTrack};
    pub use crate::session::{RhythmGrid, RhythmRow};
    pub use crate::session::{TrackConversion, TrackConversionJob};
    pub use crate::{RenderedSpectrogramJob, SpectrogramJob};
    /// General MIDI: the programs a part can ask for, and the kits a drum part can.
    ///
    /// A whole module rather than the type alone, because a picker needs the name table beside
    /// it — a frontend cannot list what it has no list of.
    pub use auris_compose::gm;
    /// Reads a recipe's motif field — `"0 2 4 2"` — so every door refuses the same text.
    pub use auris_compose::parse_motif;
    pub use auris_compose::rhythm::Pattern;
    pub use auris_compose::{Mood, PerformanceStyle, Role, motif_of};
    pub use auris_core::automation::{
        Automation, AutomationCurve, AutomationLane, AutomationPoint,
    };
    pub use auris_core::harmony::{ChordMap, ChordPoint, Harmony, KeyMap, KeyPoint};
    pub use auris_core::param::{
        ParamDescriptor, ParamId, ParamUnit, ParamValueCurve, db_to_gain, gain_to_db,
    };
    pub use auris_core::plugin::{PluginCategory, PluginDescriptor, PluginKind};
    pub use auris_core::theory::chart::{
        CatalogEntry, Chart, ChartMode, ChartOrigin, HarmonicEvent,
    };
    pub use auris_core::theory::chord::{Chord, ChordModifiers, Quality, UpperChord};
    pub use auris_core::theory::key::Key as MusicalKey;
    pub use auris_core::theory::numeral::{Numeral, UpperNumeral};
    pub use auris_core::theory::pitch::{PitchClass, midi_name};
    pub use auris_core::theory::scale::ScaleId;
    pub use auris_core::time::{
        Seconds, SignatureMap, SignaturePoint, SignatureSpan, TICKS_PER_QUARTER, TempoMap,
        TempoPoint, Ticks, TimeSignature,
    };
    pub use auris_core::{
        AudioBuffer, AudioClip, AudioSource, CHORD_VOICES, ClipId, ClipPreset, ClipRecipe, Color,
        ConsonantWidths, Destination, DrumMap, DrumRole, DrumVoiceRecipe, EffectSlot, EffectSlotId,
        FadeCurve, Fall, GhostNotes, GhostPattern, LayerShape, LayerVoice, MAX_LAYER_OFFSET,
        MAX_STRING_MS, MidiClip, MixerStrip, Note, NoteTransform, Output, PluginRegistry,
        PresetRef, Project, STRUM_VALUES, Scoop, SectionMap, SectionPoint, SectionSpan,
        SingerPitch, SingerTrack, SoundFontId, SoundFontRef, SourceId, StrokeDirection,
        Subdivision, Tap, Track, TrackId, TrackKind, Vibrato, default_frame_hop, default_loop_end,
        loop_passes, sounding_length,
    };
    pub use auris_core::{Comment, CommentId, JoinRefusal};
    pub use auris_core::{
        DynamicKind, DynamicLevel, DynamicMark, DynamicMarkId, Dynamics, dynamic_level_at,
    };
    pub use auris_core::{Expression, Interpretation, PitchPerformance, Strum, StrumClock};
    pub use auris_core::{Glissando, GlissandoId, PitchClasses};
    pub use auris_core::{
        PerformanceKind, PerformancePreset, PerformanceSlot, PerformanceSlotId, PresetFamily,
        builtin_performance_presets,
    };
    pub use auris_core::{Tuning, TuningError, TuningPreset};
    /// Offline source analysis, prepared through [`Session::spectrogram_job`].
    pub use auris_dsp::Spectrogram;
    /// What the other effects do at a setting, for a picture of one that nothing is running.
    ///
    /// On the equalizer's reasoning: each of these is the arithmetic the effect itself runs, so a
    /// curve on screen and the sound under it cannot come to disagree. While an effect *is*
    /// running it publishes the same curves in its [`ResonanceFrame`](crate::ResonanceFrame).
    pub use auris_dsp::{
        DistortionMode, GranularMode, TelemetryCurve, TelemetryResponse, cartesian_to_spherical,
        chorus_cycle, chorus_detune_cents, compressor_curve_db, delay_time_ms, distortion_curve,
        echo_taps, filter_response_db, gate_curve_db, grain_pitches, grain_rate, guitar_amp_curve,
        guitar_amp_response_db, limiter_curve_db, pitch_shift_fade, reverb_combs_ms, reverb_decay,
        ring_mod_cycle, ring_mod_sidebands, stereo_matrix, trance_gate_cycle,
    };
    /// The equalizer's band table, the settings a display reads out of one, and the curve those
    /// settings make.
    ///
    /// A frontend that drew the response itself would be a second implementation of the cookbook
    /// filters, and the two would agree until the day one of them was corrected — so the graph on
    /// screen comes from the same crate the audio does. [`EQUALIZER_ID`] is here for the same
    /// reason: an editor has to recognise the one effect that has a curve.
    pub use auris_dsp::{
        EQ_BAND_COUNT, EQ_LAYOUT, EQUALIZER_ID, EqBandKind, EqBandLayout, EqBandSetting,
        eq_response_db,
    };
    /// The same of the effects that ring: how their strings are tuned and their springs laid out.
    pub use auris_synth::{spring_delay, spring_transits, sympathetic_notes, sympathetic_tuning};
    /// What a singer track stores and what its voice model is fed — see [`auris_vocal`] and
    /// the singer commands on [`Session`].
    pub use auris_vocal::{
        SILENCE, SingerFrames, VocalError, ornament_offset, ornament_reach, phoneme_layout,
        split_kana_lyric, split_kana_moras,
    };
    // The curves a clip carries, and how far each may go. A frontend drawing one has to know the
    // range it is drawing against, and may not reach past this crate to find out.
    pub use auris_core::plugin::{CC_MODULATION, CONTROLLER_MAX};
    pub use auris_core::project::{
        BEND_LIMIT, CONTROLLER_LIMIT, CURVE_STEP, ClipCurve, CurvePoint, MixerGraphView,
        MixerNodePosition, TENSION_LIMIT, curve_at,
    };

    /// Every chord progression the composer knows by name.
    pub fn progression_catalog() -> &'static [CatalogEntry] {
        auris_core::theory::chart::CATALOG
    }

    pub use auris_compose::rhythm::Groove;

    /// Every drum groove the composer knows by name.
    ///
    /// A frontend needs this for the same reason it needs [`progression_catalog`]: a
    /// [`ClipRecipe`]'s groove is a name, and a picker cannot offer names it has no list of.
    pub fn groove_catalog() -> &'static [Groove] {
        auris_compose::rhythm::GROOVES
    }
    /// `MeterBank` is here for its ballistics rather than for itself: a frontend reaches the bank
    /// through [`Session::meters`](crate::Session::meters) without naming it, but a meter it fills
    /// from somewhere else — the input peak, which is handed over once and forgotten — has to fall
    /// at the same rate as the ones beside it or it reads as a different instrument.
    pub use auris_engine::{AudioDeviceInfo, MeterBank, OfflineOptions, RenderProgress};
    pub use auris_gpu::WaveformPeaks;
    pub use auris_io::{
        AudioExportFormat, AudioExportSettings, Mp3Bitrate, SoundFontPreset, VorbisQuality,
        WavBitDepth, WavExportSettings,
    };
    pub use auris_sampler::{
        DRUM_SAMPLER_ID, KeyRange, MAX_SAMPLE_ZONES, SAMPLER_ID, SAMPLER_LOOP_KEY, SampleZone,
        VelocityRange,
    };

    pub use crate::{
        Acceleration, AccompanyReport, Arm, AudioPreferences, AutosaveJob, AutosaveResult,
        Clipboard, CollectAssetsJob, CollectAssetsResult, ComposeBalanceJob, ComposeBalancePhase,
        ComposeBalanceProgress, ComposeBalanceResult, ComposeBalanceStep, CopiedClip,
        CopiedContent, DEFAULT_PARTS, DiscardRecoveryJob, DiskWatchJob, DiskWatchResult, Edit,
        ExportNormalize, ExportPreferences, ExportSummary, InputChannels, LoadedFont,
        MidiImportJob, MidiImportResult, MusicalTyping, OpenProjectJob, OpenProjectResult,
        ParamTarget, Quantize, RecordingReport, RecordingStatus, RecoveryCleanupJob, RecoveryJob,
        RecoveryQuarantineCleanupJob, RecoveryResult, RenderJob, SaveJob, SaveReport, SaveResult,
        Session, SessionError, SessionOptions, Settings, SingerLandingJob, SingerLandingResult,
        SingerVoiceLoadJob, SingerVoiceLoadResult, StemRenderFailure, StemSummary, TakeReport,
        decode_audio, input_level_of, read_soundfont, read_soundfont_onto,
    };
}

/// A coherent stereo analysis snapshot.
pub use session::{VisualizerFrame, VisualizerLoudness, VisualizerSpectrum, VisualizerTap};
