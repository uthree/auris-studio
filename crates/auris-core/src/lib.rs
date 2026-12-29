//! Core types shared by every part of Auris Studio.
//!
//! This crate deliberately has no audio-backend, GPU or UI dependencies. It defines:
//!
//! * [`buffer::AudioBuffer`] — the planar sample container passed through the whole engine.
//! * [`time`] — musical/wall-clock time conversions driven by a [`time::TempoMap`].
//! * [`param`] — a plugin parameter description model.
//! * [`plugin`] — the [`plugin::Instrument`] and [`plugin::Effect`] traits that make the
//!   application extensible with new sound sources and processors.
//! * [`registry::PluginRegistry`] — the runtime lookup table those plugins register into.
//! * [`project`] — the serialisable document model (tracks, clips, notes, mixer state).
//! * [`asset`] — how that document refers to the files it is too small to contain.
//! * [`theory`] — keys, scales, chords and roman numerals: music as it would be true without a
//!   computer.
//! * [`harmony`] — that theory laid out over the timeline, the way [`time::TempoMap`] lays out
//!   tempo.
//! * [`structure`] — the song's sections laid out the same way: イントロ, Aメロ, サビ, and where
//!   each begins.
//! * [`tuning`] — which frequency each key sounds, so a note's key can stand for a step of any
//!   scale rather than an equal-tempered semitone.
//!
//! The last three are here rather than in the composer because the document holds a key, a chord
//! progression and a structure of its own, and the document model may not depend on anything
//! above it.

#![warn(missing_docs)]

pub mod asset;
pub mod automation;
pub mod buffer;
pub mod error;
pub mod harmony;
pub mod lyrics;
pub mod motion;
pub mod param;
pub mod plugin;
pub mod project;
pub mod registry;
pub mod resonance;
pub mod rng;
pub mod structure;
pub mod style;
pub mod synth_monitor;
pub mod synthesis;
pub mod theory;
pub mod time;
pub mod tuning;

pub use asset::AssetPath;
pub use automation::{Automation, AutomationCurve, AutomationLane, AutomationPoint};
pub use buffer::AudioBuffer;
pub use error::{CoreError, Result};
pub use harmony::{ChordMap, ChordPoint, Harmony, KeyMap, KeyPoint};
pub use lyrics::{LyricLine, LyricMap, LyricSpan};
pub use param::{ParamDescriptor, ParamId, ParamTarget, ParamUnit, ParamValueCurve};
pub use plugin::{
    CC_BRIGHTNESS, CC_EXPRESSION, CC_MODULATION, CONTROLLER_MAX, Effect, Instrument, NoteEvent,
    Parameterized, PluginCategory, PluginDescriptor, PluginKind, PluginState, PrepareContext,
    ProcessContext, RuntimePatch, TailContext,
};
pub use project::{
    ArpPattern, ArpReset, Arpeggiate, AudioClip, AudioSource, AudioSourceBank, AudioTrack,
    CHORD_VOICES, Carry, ClipId, ClipPreset, ClipRecipe, Color, Comment, CommentId, Comments,
    ConsonantLevels, ConsonantWidths, DEFAULT_CHORD_CENTRE, Destination, DrumMap, DrumRole,
    DrumVoiceRecipe, DynamicKind, DynamicLevel, DynamicMark, DynamicMarkId, Dynamics, EffectSlot,
    EffectSlotId, Excerpt, ExcerptAssets, Expression, FadeCurve, Fall, GhostNotes, GhostPattern,
    Glissando, GlissandoId, HARMONIZE_INTERVALS, Harmonize, HarmonizeMode, InstrumentTrack,
    Interpretation, JoinRefusal, LayerShape, LayerVoice, MAX_EXCERPT_TRACKS, MAX_LAYER_OFFSET,
    MAX_STRING_MS, MidiClip, MixerStrip, NoAssets, Note, NoteRepeat, NoteSource, NoteTransform,
    Output, PerformanceContext, PerformanceKind, PerformancePreset, PerformanceSlot,
    PerformanceSlotId, PerformanceStyle, PitchClasses, PitchPerformance, PlaceOptions, PlacedTrack,
    Placement, PlayedClips, PresetFamily, PresetRef, Project, RepeatCurve, RepeatMinLength,
    STRUM_VALUES, Scoop, SingerPitch, SingerTake, SingerTrack, SingerVoice, SkippedPart,
    SoundFontId, SoundFontRef, SourceId, StepRate, StrokeDirection, Strum, StrumClock, Subdivision,
    Tap, Track, TrackId, TrackKind, Vibrato, active_transforms, builtin_performance_preset,
    builtin_performance_presets, default_frame_hop, default_loop_end, dynamic_level_at,
    loop_passes, migrate_transforms_json, notes_digest, notes_trimmed_from_front, performed,
    performed_note_slots, performed_notes, slots_from_transforms, sounding_length, strum_ticks,
    swing_position,
};
pub use registry::{PluginPack, PluginRegistry};
pub use structure::{SectionMap, SectionPoint, SectionSpan};
pub use time::{
    Samples, Seconds, SignatureMap, SignaturePoint, SignatureSpan, TICKS_PER_QUARTER, TempoMap,
    Ticks, TimeSignature,
};
pub use tuning::{Tuning, TuningError, TuningPreset};

/// Convenience import for code that implements plugins.
pub mod prelude {
    pub use crate::buffer::AudioBuffer;
    pub use crate::param::{ParamDescriptor, ParamId, ParamUnit, ParamValueCurve};
    pub use crate::plugin::{
        CC_BRIGHTNESS, CC_EXPRESSION, CC_MODULATION, CONTROLLER_MAX, Effect, Instrument, NoteEvent,
        Parameterized, PluginCategory, PluginDescriptor, PluginKind, PluginState, PrepareContext,
        ProcessContext, RuntimePatch, TailContext,
    };
    pub use crate::registry::PluginRegistry;
}
