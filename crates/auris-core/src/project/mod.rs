//! The serialisable document model.
//!
//! A [`Project`] holds everything the user edits: tempo, tracks, clips, notes and mixer state.
//! It contains no audio samples and no plugin instances — only ids and parameter values — which
//! keeps it cheap to clone for undo and trivially serialisable to JSON.
//!
//! Two indirections make that work:
//!
//! * A track names its instrument by plugin id plus a
//!   [`PluginState`](crate::plugin::PluginState); the engine asks the
//!   [`PluginRegistry`](crate::registry::PluginRegistry) to build the real object.
//! * An audio clip names its samples by [`SourceId`]; the decoded audio lives in a separate
//!   runtime [`AudioSourceBank`], so the project stays small and a file imported once can back
//!   any number of clips.
//!
//! # Where things are
//!
//! Here: the ids everything else spends, the fonts a document names, and [`Project`] itself —
//! the struct, its [`FORMAT_VERSION`](Project::FORMAT_VERSION), and the methods that are about
//! the whole document rather than any one part of it.
//!
//! The rest is a file per thing a document is made of. `clip` holds **both** clip kinds
//! together: every exhaustive match over [`TrackKind`] answers for a block of notes and a
//! reference to a file in the same body, and a boundary between the two would leave each side
//! importing the other back. `track` is what a clip sits on, `routing` is the mixer strip and
//! where what leaves it goes, `recipe` is how a written clip was written, `curve` is the
//! bend and the wheel drawn across one, and `ornament` is the scoop, fall and vibrato a sung
//! note carries. Every one of them is private and re-exported, so
//! `auris_core::project::MidiClip` is the path it always was.
//!
//! A method lives with the type it is about rather than here: `add_midi_clip` is in `clip`,
//! `remove_track` in `track`, `solo_resolution` in `routing`. They are all still `impl Project`,
//! so nothing a caller writes changes.

mod arpeggiate;
mod clip;
mod comment;
pub use arpeggiate::{ArpPattern, ArpReset, Arpeggiate, StepRate};
pub use comment::{Comment, CommentId, Comments};
mod curve;
/// Stored drum sound assignments, separate from acoustic measurements.
pub mod drum;
mod dynamics;
pub use dynamics::{
    DynamicKind, DynamicLevel, DynamicMark, DynamicMarkId, Dynamics, dynamic_level_at,
};
mod excerpt;
pub use excerpt::{
    Carry, Excerpt, ExcerptAssets, MAX_EXCERPT_TRACKS, NoAssets, PlaceOptions, PlacedTrack,
    Placement, SkippedPart,
};
mod expression;
mod ghost;
mod glissando;
mod harmonize;
mod interpretation;
mod layer;
mod lint_suppression;
pub use expression::Expression;
pub use harmonize::{HARMONIZE_INTERVALS, Harmonize, HarmonizeMode};
pub use interpretation::Interpretation;
pub use lint_suppression::{LintScope, LintSuppression};
mod repeat;
pub use repeat::{NoteRepeat, RepeatCurve, RepeatMinLength};
mod strum;
pub use strum::{MAX_STRING_MS, Strum, StrumClock};
mod ornament;
mod performance;
mod performance_preset;
mod performance_slot;
mod pitch_performance;
pub use ghost::{GhostNotes, GhostPattern};
pub use glissando::{Glissando, GlissandoId, PitchClasses};
pub use pitch_performance::PitchPerformance;
mod mixer_view;
mod recipe;
mod routing;
pub use layer::{LayerShape, LayerVoice, MAX_LAYER_OFFSET, NoteSource, PlayedClips};
pub use mixer_view::{MixerGraphView, MixerNodePosition};
mod track;
mod transform;

#[cfg(test)]
mod fixtures;

pub use clip::{
    AudioClip, AudioSource, AudioSourceBank, FadeCurve, JoinRefusal, MAX_STRETCH, MIN_STRETCH,
    MidiClip, Note, UNSTRETCHED, default_loop_end, loop_passes, notes_digest,
    notes_trimmed_from_front, quantised_stretch, released_value, sounding_length, stretch_key,
    validated_loop_pass_count,
};
pub use curve::{
    BEND_LIMIT, CONTROLLER_LIMIT, CURVE_STEP, ClipCurve, CurvePoint, TENSION_LIMIT, curve_at,
    curve_events,
};
pub use drum::{DrumLane, DrumMap, DrumRole};
pub use ornament::{Fall, Scoop, Vibrato};
pub use performance::{PerformanceContext, performed_note_slots, performed_notes};
pub use performance_preset::{
    PerformancePreset, PresetFamily, builtin_performance_preset, builtin_performance_presets,
};
pub use performance_slot::{
    PerformanceKind, PerformanceSlot, PerformanceSlotId, active_transforms, slots_from_transforms,
};
pub use recipe::{
    CHORD_VOICES, ClipPreset, ClipRecipe, DEFAULT_CHORD_CENTRE, DrumVoiceRecipe, PerformanceStyle,
    STRUM_VALUES, Subdivision, strum_ticks,
};
pub use routing::{Destination, EffectSlot, MixerStrip, Output, Tap};
pub use track::{
    AudioTrack, Color, ConsonantLevels, ConsonantWidths, InstrumentTrack, SingerPitch, SingerTake,
    SingerTrack, SingerVoice, Track, TrackKind, default_frame_hop,
};
pub use transform::{
    NoteTransform, StrokeDirection, migrate_transforms_json, performed, swing_position,
};

use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

use crate::asset::AssetPath;
use crate::error::{CoreError, Result};
use crate::harmony::Harmony;
use crate::time::{SignatureMap, TempoMap, Ticks};

/// Identifies a track within a project.
#[derive(
    Copy, Clone, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize,
)]
#[serde(transparent)]
pub struct TrackId(pub u64);

/// Identifies a clip within a project.
#[derive(
    Copy, Clone, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize,
)]
#[serde(transparent)]
pub struct ClipId(pub u64);

/// Identifies an imported audio file within a project.
#[derive(
    Copy, Clone, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize,
)]
#[serde(transparent)]
pub struct SourceId(pub u64);

/// Identifies one slot in an effect chain.
#[derive(
    Copy, Clone, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize,
)]
#[serde(transparent)]
pub struct EffectSlotId(pub u64);

/// Identifies an imported SoundFont within a project.
#[derive(
    Copy, Clone, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize,
)]
#[serde(transparent)]
pub struct SoundFontId(pub u64);

/// Metadata about an imported SoundFont, stored in the project.
///
/// The samples are not here, for the same reason a decoded audio file is not: a font runs to
/// hundreds of megabytes and a document has to stay small enough to read, to diff and to keep in
/// an undo history. What is stored is what finds the file again.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct SoundFontRef {
    /// Unique within the project.
    pub id: SoundFontId,
    /// Display name, from the font itself where it has a usable one.
    pub name: String,
    /// Where the file is, so a project can be re-opened later.
    ///
    /// Normally [`AssetPath::External`]: a font is a library shared by every project that uses
    /// it, and copying a hundred and fifty megabytes into each one would be a poor trade for a
    /// shorter path.
    pub path: AssetPath,
    /// Size of the file in bytes, or 0 when it was recorded before this field existed.
    ///
    /// Not for reading the file — for recognising it. When the stored path stops being true, the
    /// file name alone is a weak match, and this is what separates the font that moved from a
    /// different font someone happened to give the same name.
    #[serde(default)]
    pub byte_size: u64,
}

/// Which sound of a font a track plays.
///
/// Bank and patch rather than a position in the preset list, because that pair is what identifies
/// a sound across reloads — a position would move the moment anyone edited the file, and a
/// project saved last week would come back playing a different instrument.
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct PresetRef {
    /// Which font, by its id in this project.
    pub font: SoundFontId,
    /// MIDI bank, 0 for the standard set and 128 for percussion.
    pub bank: i32,
    /// MIDI program number within that bank.
    pub patch: i32,
}

/// The whole document.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Project {
    /// Format version, bumped when the schema changes incompatibly.
    pub format_version: u32,
    /// The build that last saved this file, as its version string.
    ///
    /// Informational, never gating: the format version above decides whether a file can be
    /// *read*, and this is what lets the door note that the *performer* has changed — a document
    /// saved under another build regenerates in the current composer's style, not the one it was
    /// written in. Stamped by the save path beside the format version; empty until first saved.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub saved_by: String,
    /// Document name.
    pub name: String,
    /// Rate everything renders at.
    pub sample_rate: f64,
    /// Tempo over the timeline.
    pub tempo_map: TempoMap,
    /// The bar/beat grid, over the timeline.
    ///
    /// A map rather than one signature, and beside the tempo map for the same reason the harmony
    /// is: it changes as the song goes on, and at any one moment every track obeys the same one.
    /// Unlike the tempo it reaches nothing that is heard — a meter is notation, and moving the
    /// bar lines moves no note.
    pub signatures: SignatureMap,
    /// The key and the chords, over the timeline.
    ///
    /// Beside the tempo map rather than inside a track, because it is the same kind of thing: it
    /// changes as the song goes on, and at any one moment every track obeys the same one.
    pub harmony: Harmony,
    /// The song's structure over the timeline: イントロ, Aメロ, サビ, each in force until the
    /// next. Beside the harmony because it is the same kind of thing — and the composer reads
    /// it as a hint, so that material generated inside two stretches with the same label is
    /// recognisably the same material.
    pub sections: crate::structure::SectionMap,
    /// The song's words over the timeline: the line being sung at each moment.
    ///
    /// Beside the sections rather than on a singer clip, because it belongs to the song: a
    /// video caption, a lyric sheet and the agent planning the next verse ask what is sung
    /// *here*, whichever clip holds the notes. The words on the notes are what is sung; this is
    /// what is read. A new field, so a file from before it opens with none written.
    #[serde(default, skip_serializing_if = "crate::lyrics::LyricMap::is_empty")]
    pub lyrics: crate::lyrics::LyricMap,
    /// Parameter values that move along the timeline, one lane per automated parameter.
    ///
    /// The fifth timeline map, and the only one that is a collection: there is a curve per
    /// parameter rather than one per project. A parameter with no lane here is not automated at
    /// all and keeps the static value on its strip or in its plugin state, which is what lets a
    /// mix be automated one control at a time.
    pub automation: crate::automation::Automation,
    /// Tracks, top to bottom.
    pub tracks: Vec<Track>,
    /// Master bus strip.
    pub master: MixerStrip,
    /// Utility gain owned by mix normalization. Older readers play the ordinary insert
    /// unchanged. Only the identity needed to reuse it on the next edit is optional.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub normalization_slot: Option<EffectSlotId>,
    /// Mixer graph node positions and camera, restored independently of the audio graph.
    #[serde(default)]
    pub mixer_graph_view: MixerGraphView,
    /// Imported file metadata by id.
    pub audio_sources: BTreeMap<SourceId, AudioSource>,
    /// Imported SoundFont metadata by id.
    pub soundfonts: BTreeMap<SoundFontId, SoundFontRef>,
    /// Loop region, when looping is enabled.
    pub loop_region: Option<(Ticks, Ticks)>,
    /// Whether playback loops over [`Self::loop_region`].
    pub loop_enabled: bool,
    /// Punch region: the stretch of the timeline a take is allowed to keep.
    ///
    /// Its own range rather than the loop's, though the two are usually set to the same bars.
    /// They answer different questions — the loop says what is *played again* and the punch says
    /// what is *written down* — and a musician looping four bars while punching the third of them
    /// is doing the ordinary thing, not an exotic one.
    pub punch_region: Option<(Ticks, Ticks)>,
    /// Whether a take is trimmed to [`Self::punch_region`].
    ///
    /// A property of the document for the same reason the loop is: the bar that needs fixing is a
    /// fact about the song, and it is still the bar that needs fixing tomorrow.
    pub punch_enabled: bool,
    /// Whether a click is heard on every beat while the transport rolls.
    ///
    /// A property of the document rather than of the application, for the same reason the loop
    /// region is one: whether a piece wants counting in is a fact about the piece. A song written
    /// in 7/8 is one somebody comes back to wanting the click, and one they exported last week is
    /// one they do not — and neither of those is a preference that should follow them into the
    /// next project they open.
    ///
    /// The click is never rendered offline and never passes through the master strip, so this
    /// changes nothing about what an export contains — the engine's `metronome` module is where
    /// that is arranged, and this crate may not name it.
    pub metronome: bool,
    /// How many bars are counted in front of a take, or zero for none.
    ///
    /// Bars rather than beats, because that is how a count-in is asked for — "give me two" — and
    /// because how many beats those are is a question the meter answers. A piece in 7/8 counted
    /// in two bars gets fourteen beats without anybody having to work that out.
    ///
    /// A property of the document for the same reason the click is: a piece somebody comes back
    /// to wanting counting in is one they wanted counting in last week, and a preference that
    /// followed them into the next project would be wrong there as often as it was right.
    pub count_in_bars: u32,
    /// Editing grid size, in ticks.
    pub grid: Ticks,
    /// Original creative request and chosen direction, retained as reference for later edits.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub creation_brief: Option<String>,
    /// Declared external transcription JSON, keyed by its first imported clip.
    /// Claims are retained for audit and do not certify a recognizer or its accuracy.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub transcription_provenance: BTreeMap<ClipId, String>,
    /// Music-linter findings this song has chosen to ignore.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub lint_suppressions: Vec<LintSuppression>,
    /// The song's genre and usage, which the guidance and the checks follow.
    ///
    /// Beside the brief because it is the same kind of fact: what the song is meant to be. A new
    /// field, so a file from before it opens undecided, and is read exactly as it was.
    #[serde(default, skip_serializing_if = "crate::style::Style::is_unset")]
    pub style: crate::style::Style,
    /// Which frequency each key sounds, on every pitched track.
    ///
    /// One per document rather than one per track, because the key and the chords above are
    /// written in one pitch system and every track that plays them has to agree on what a key
    /// is. A drum track is never retuned: its keys name sounds, not pitches. Unwritten while it
    /// is the standard tuning, so a document that never chose one reads exactly as before.
    #[serde(default, skip_serializing_if = "crate::tuning::Tuning::is_standard")]
    pub tuning: crate::tuning::Tuning,
    next_id: u64,
}

fn default_grid() -> Ticks {
    Ticks(crate::time::TICKS_PER_QUARTER / 4)
}

impl Default for Project {
    fn default() -> Self {
        Self::new(Self::UNTITLED, 48_000.0)
    }
}

impl Project {
    /// Schema version written into saved files and required when opening them.
    /// Version 48 adds altered, extended, omitted-tone, quartal, and polychord notation to stored
    /// harmony, and fixes secondary-dominant slash basses and bare thirteenth numeral extensions.
    /// Version 47 replaces the harmonic `Pedal` performance stage with `Legato` (note-length
    /// extension without generating CC64); an older build cannot deserialise
    /// [`NoteTransform::Legato`].
    /// Version 46 adds the `Harmonize`, `Arpeggiate`, and `NoteRepeat` performance stages;
    /// an older build cannot deserialise those [`NoteTransform`] variants.
    /// Version 45 adds the clips a generated part makes room for, the figure it plays, and
    /// trailing break beats ([`ClipRecipe::foreground_clips`], [`ClipRecipe::figure`],
    /// [`ClipRecipe::break_beats`]), plus new built-in groove names; an older build would drop
    /// those dials and play an unknown groove as another one.
    /// Version 44 adds clip-local score dynamic markings ([`DynamicMark`]) and the
    /// [`NoteTransform::Dynamics`] performance stage (plus [`Interpretation::register`] pitch
    /// tilt); an older build would ignore the markings and play the clip flat.
    /// Version 43 wraps each clip performance transform in a [`PerformanceSlot`] carrying a
    /// clip-local id and bypass switch so score processors share the same chain mechanics as
    /// audio effects.
    /// Version 42 simplifies clip performance transforms (merging humanize/lean into expression,
    /// brush into ghost, stroke into strum, contour/voicing/articulate into interpretation, and
    /// sustain into pedal; dropping octaves, slide, mute, groove, transpose and volume contour).
    /// Version 41 adds glissandi, runs written on a clip as a line; an older build would drop
    /// the line and play the clip without its runs.
    /// Version 40 merges the SoundFont player and the audio sampler into one sampler, whose
    /// envelope controls add to the sound's own; an older build would find no instrument by
    /// that id and play the track silent.
    /// Version 39 adds the score-reading contour, voicing, articulation and harmonic pedal
    /// transforms, and tempo changes that glide to the next one.
    /// Version 38 adds the document's tuning; an older build would play a retuned song in
    /// equal temperament without a word.
    /// Version 37 moves comments pinned to an effect onto its strip, since effects are no longer
    /// mixer graph nodes of their own.
    /// Version 36 folds sends into outputs, which now carry a level and a tap point of their own.
    /// Version 35 stores the audio sampler's samples as a map of zones rather than one sample.
    /// Version 34 adds the sustain transform, which holds every release on like a pedal.
    /// Version 33 adds layers: instrument tracks that follow another track's notes.
    /// Version 32 stores zero or more track outputs; older files' single outputs load as one route.
    /// Version 31 adds power, added-tone, 6/9 and thirteenth chord qualities to stored harmony.
    /// Version 30 adds eleventh chord qualities to stored harmony.
    /// Version 29 adds ordered, named manual drum lanes beside generation-role assignments.
    pub const FORMAT_VERSION: u32 = 48;

    /// The name a document carries until somebody — a person or the agent — gives it one.
    pub const UNTITLED: &'static str = "Untitled";

    /// The lowest sample rate a document may carry, in hertz.
    pub const MIN_SAMPLE_RATE: f64 = 8_000.0;
    /// The highest sample rate a document may carry, in hertz.
    ///
    /// Every rate-dependent allocation in the graph — delay lines, look-ahead, pre-delay —
    /// scales with this number, so it is the one bound that keeps their sizes finite. 768 kHz
    /// is the highest rate an audio interface offers.
    pub const MAX_SAMPLE_RATE: f64 = 768_000.0;

    /// Whether `rate` lies in [`Self::MIN_SAMPLE_RATE`]`..=`[`Self::MAX_SAMPLE_RATE`]. `NaN` does
    /// not.
    pub fn is_supported_sample_rate(rate: f64) -> bool {
        (Self::MIN_SAMPLE_RATE..=Self::MAX_SAMPLE_RATE).contains(&rate)
    }

    /// Refuses a document whose stored rate is not [supported](Self::is_supported_sample_rate).
    ///
    /// A file is the other way in: [`Self::new`] corrects a bad rate, but a stored or imported
    /// document reaches the graph without passing through it, and preparing a graph at
    /// `1e300` Hz asks every delay line for more memory than exists.
    pub fn validate_sample_rate(&self) -> Result<()> {
        if Self::is_supported_sample_rate(self.sample_rate) {
            Ok(())
        } else {
            Err(CoreError::UnsupportedSampleRate {
                rate: self.sample_rate,
                min: Self::MIN_SAMPLE_RATE,
                max: Self::MAX_SAMPLE_RATE,
            })
        }
    }

    /// An empty project.
    ///
    /// A `sample_rate` that is not [supported](Self::is_supported_sample_rate) becomes 48 kHz:
    /// every duration in the project divides by this field, storing `inf` or `NaN` would
    /// serialise as JSON `null` — a document that can never be opened again — and an enormous
    /// finite one would size every delay line in the graph past what memory holds.
    pub fn new(name: impl Into<String>, sample_rate: f64) -> Self {
        let sample_rate = if Self::is_supported_sample_rate(sample_rate) {
            sample_rate
        } else {
            48_000.0
        };
        Self {
            format_version: Self::FORMAT_VERSION,
            saved_by: String::new(),
            name: name.into(),
            sample_rate,
            tempo_map: TempoMap::constant(120.0),
            signatures: SignatureMap::default(),
            harmony: Harmony::default(),
            sections: crate::structure::SectionMap::default(),
            lyrics: crate::lyrics::LyricMap::default(),
            automation: crate::automation::Automation::new(),
            tracks: Vec::new(),
            master: MixerStrip::default(),
            normalization_slot: None,
            mixer_graph_view: MixerGraphView::default(),
            audio_sources: BTreeMap::new(),
            soundfonts: BTreeMap::new(),
            loop_region: None,
            loop_enabled: false,
            punch_region: None,
            punch_enabled: false,
            metronome: false,
            count_in_bars: 0,
            grid: default_grid(),
            creation_brief: None,
            transcription_provenance: BTreeMap::new(),
            lint_suppressions: Vec::new(),
            style: crate::style::Style::default(),
            tuning: crate::tuning::Tuning::standard(),
            next_id: 1,
        }
    }

    fn allocate_id(&mut self) -> u64 {
        let id = self.next_id;
        self.next_id = self
            .next_id
            .checked_add(1)
            .expect("the project id space is exhausted");
        id
    }

    /// Project tempo at the timeline start.
    pub fn bpm(&self) -> f64 {
        self.tempo_map.initial_bpm()
    }

    /// Sets the project tempo at the timeline start.
    pub fn set_bpm(&mut self, bpm: f64) {
        self.tempo_map.set_initial_bpm(bpm);
    }

    /// The font already referring to `file`, resolved against the folder holding the document.
    ///
    /// Resolution rather than string comparison, because the same file can be named two ways:
    /// `Audio/GM.sf2` inside a collected project and an absolute path to the same bytes. Only
    /// this can tell that they are one font.
    pub fn soundfont_at(&self, project_folder: Option<&Path>, file: &Path) -> Option<SoundFontId> {
        self.soundfonts
            .values()
            .find(|font| font.path.resolve(project_folder).as_deref() == Some(file))
            .map(|font| font.id)
    }

    /// Registers an imported SoundFont and returns its new id.
    ///
    /// A font already referred to the same way is returned rather than added again: importing the
    /// same file twice is something a person does by accident, and the cost of not noticing is a
    /// second copy of a very large object in memory. That check is on the stored reference, so
    /// callers that can resolve paths should ask [`Self::soundfont_at`] first.
    pub fn add_soundfont(
        &mut self,
        name: impl Into<String>,
        path: AssetPath,
        byte_size: u64,
    ) -> SoundFontId {
        if let Some(existing) = self
            .soundfonts
            .values()
            .find(|font| font.path == path)
            .map(|font| font.id)
        {
            return existing;
        }
        let id = SoundFontId(self.allocate_id());
        self.soundfonts.insert(
            id,
            SoundFontRef {
                id,
                name: name.into(),
                path,
                byte_size,
            },
        );
        id
    }

    /// Position just past the last clip in the project.
    pub fn end_tick(&self) -> Ticks {
        self.tracks
            .iter()
            .map(|track| track.end_tick(&self.tempo_map, self.sample_rate))
            .max()
            .unwrap_or(Ticks::ZERO)
    }

    /// Total length in seconds, ignoring effect tails.
    pub fn duration_seconds(&self) -> f64 {
        self.tempo_map.ticks_to_seconds(self.end_tick()).0
    }

    /// Reserves an id from the project's counter, for callers that build objects themselves.
    pub fn next_clip_id(&mut self) -> ClipId {
        ClipId(self.allocate_id())
    }

    /// Reserves an effect slot id.
    pub fn next_effect_slot_id(&mut self) -> EffectSlotId {
        EffectSlotId(self.allocate_id())
    }

    /// Returns an object id that is duplicated or inconsistent in this document.
    ///
    /// Every track, clip, audio source, SoundFont and effect slot shares one id namespace.
    /// A loader must reject a document for which this returns `Some`: lookup normally selects one
    /// matching object while deletion can select every match, so accepting a duplicate would make
    /// the meaning of a later edit depend on which command performs it.
    pub fn conflicting_object_id(&self) -> Option<u64> {
        for (id, source) in &self.audio_sources {
            if *id != source.id {
                return Some(id.0);
            }
        }
        for (id, font) in &self.soundfonts {
            if *id != font.id {
                return Some(id.0);
            }
        }

        let mut used = BTreeSet::new();
        let mut conflict = None;
        self.for_each_object_id(|id| {
            if conflict.is_none() && !used.insert(id) {
                conflict = Some(id);
            }
        });
        conflict
    }

    /// Repairs a project loaded from disk: makes sure the id counter is past every id in use,
    /// so ids handed out later cannot collide with existing ones.
    ///
    /// Returns false when an object already owns [`u64::MAX`], because no counter value can sit
    /// past it. A loader must reject that document rather than wrap the counter and hand out an id
    /// which may already belong to another object.
    pub fn repair_id_counter(&mut self) -> bool {
        let mut highest = 0u64;
        self.for_each_object_id(|id| highest = highest.max(id));
        let Some(after_highest) = highest.checked_add(1) else {
            return false;
        };
        self.next_id = self.next_id.max(after_highest);
        self.next_id < u64::MAX
    }

    fn for_each_object_id(&self, mut visit: impl FnMut(u64)) {
        for track in &self.tracks {
            visit(track.id.0);
            for slot in &track.mixer.effects {
                visit(slot.id.0);
            }
            for clip in track.kind.note_clips().into_iter().flatten() {
                visit(clip.id.0);
            }
            if let Some(inner) = track.kind.as_audio() {
                for clip in &inner.clips {
                    visit(clip.id.0);
                }
            }
        }
        for slot in &self.master.effects {
            visit(slot.id.0);
        }
        for id in self.audio_sources.keys() {
            visit(id.0);
        }
        for id in self.soundfonts.keys() {
            visit(id.0);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::project::fixtures::demo_project;

    #[test]
    fn a_rate_that_is_not_a_rate_becomes_the_default() {
        // Every duration in a project divides by this field, and a non-finite value would
        // serialise as JSON null — a document that can never be opened again.
        for bad in [0.0, -44_100.0, f64::NAN, f64::INFINITY, 1e300, 1.0, 1e7] {
            let project = Project::new("Bad", bad);
            assert_eq!(project.sample_rate, 48_000.0, "for {bad}");
        }
        assert_eq!(Project::new("Good", 44_100.0).sample_rate, 44_100.0);
        assert_eq!(Project::new("Low", 8_000.0).sample_rate, 8_000.0);
        assert_eq!(Project::new("High", 768_000.0).sample_rate, 768_000.0);
    }

    #[test]
    fn a_stored_rate_outside_the_range_is_refused() {
        let mut project = Project::new("Stored", 48_000.0);
        assert!(project.validate_sample_rate().is_ok());
        for bad in [1e300, 0.5, f64::NAN, 768_001.0, 7_999.0] {
            project.sample_rate = bad;
            assert!(
                matches!(
                    project.validate_sample_rate(),
                    Err(CoreError::UnsupportedSampleRate { .. })
                ),
                "for {bad}"
            );
        }
    }

    #[test]
    fn importing_the_same_font_twice_returns_the_first_one() {
        // A font is hundreds of megabytes. Noticing the repeat is the difference between one copy
        // in memory and two, and importing the same file twice is an ordinary slip.
        let mut project = Project::new("Fonts", 48_000.0);
        let first = project.add_soundfont("Grand", AssetPath::external("/fonts/grand.sf2"), 64);
        let again =
            project.add_soundfont("Grand Piano", AssetPath::external("/fonts/grand.sf2"), 64);
        assert_eq!(first, again);
        assert_eq!(project.soundfonts.len(), 1);
        // And the first name wins, rather than the entry being rewritten under whoever holds it.
        assert_eq!(project.soundfonts[&first].name, "Grand");

        let other = project.add_soundfont("Strings", AssetPath::external("/fonts/strings.sf2"), 64);
        assert_ne!(first, other);
        assert_eq!(project.soundfonts.len(), 2);
    }

    #[test]
    fn a_font_id_never_collides_with_anything_else() {
        // Every id in the document comes from one counter, and `repair_ids` has to sweep the new
        // map too or a project that is reopened will hand out an id that is already taken.
        let mut project = Project::new("Fonts", 48_000.0);
        let font = project.add_soundfont("Grand", AssetPath::external("/fonts/grand.sf2"), 64);
        let track = project.add_instrument_track("Lead", "x");
        assert_ne!(font.0, track.0);

        let mut reopened = project.clone();
        reopened.next_id = 0;
        assert!(reopened.repair_id_counter());
        assert!(reopened.next_id > font.0, "an id could be handed out twice");
    }

    #[test]
    fn a_project_carries_its_harmony_through_a_save_and_a_load() {
        use crate::theory::key::Key;
        use crate::theory::numeral::Numeral;

        let mut project = Project::new("Song", 48_000.0);
        project
            .harmony
            .keys
            .set_initial(Key::parse("F# minor").unwrap());
        project
            .harmony
            .keys
            .set_point(Ticks(3840 * 8), Key::parse("A major").unwrap());
        project
            .harmony
            .chords
            .set_point(Ticks::ZERO, Some(Numeral::parse("i").unwrap()));
        project
            .harmony
            .chords
            .set_point(Ticks(3840), Some(Numeral::parse("bVI").unwrap()));

        let json = serde_json::to_string(&project).unwrap();
        let reloaded: Project = serde_json::from_str(&json).unwrap();
        assert_eq!(reloaded.harmony, project.harmony);
        assert_eq!(
            reloaded.harmony.key_at(Ticks(3840 * 8)).to_text(),
            "A major"
        );
        assert_eq!(
            reloaded.harmony.chord_at(Ticks(3840)).unwrap().to_string(),
            "D",
            "bVI of F# minor"
        );
    }

    #[test]
    fn a_font_named_two_ways_is_still_one_font() {
        // `Audio/GM.sf2` in a collected project and an absolute path to the same bytes are the
        // same font, and only resolving both can see it.
        let folder = Path::new("/songs/first");
        let mut project = Project::new("Fonts", 48_000.0);
        let collected = project.add_soundfont("GM", AssetPath::inside("Audio/GM.sf2"), 64);

        assert_eq!(
            project.soundfont_at(Some(folder), Path::new("/songs/first/Audio/GM.sf2")),
            Some(collected)
        );
        assert_eq!(
            project.soundfont_at(Some(folder), Path::new("/libraries/GM.sf2")),
            None,
            "a different file with the same name is a different font"
        );
    }

    #[test]
    fn ids_are_unique_across_object_kinds() {
        let mut project = Project::new("Demo", 48_000.0);
        let track_a = project.add_instrument_track("A", "x");
        let track_b = project.add_audio_track("B");
        let clip = project
            .add_midi_clip(track_a, "c", Ticks::ZERO, Ticks::QUARTER)
            .unwrap();
        let effect = project.add_effect(Some(track_b), "auris.fx.gain").unwrap();
        assert_ne!(track_a.0, track_b.0);
        assert_ne!(clip.0, effect.0);
        assert_ne!(track_a.0, clip.0);
    }

    #[test]
    fn project_round_trips_through_json() {
        let project = demo_project();
        let json = serde_json::to_string(&project).unwrap();
        let restored: Project = serde_json::from_str(&json).unwrap();
        assert_eq!(project, restored);
    }

    #[test]
    fn repair_id_counter_avoids_collisions_after_load() {
        let project = demo_project();
        let json = serde_json::to_string(&project).unwrap();
        let mut restored: Project = serde_json::from_str(&json).unwrap();
        assert!(restored.repair_id_counter());

        let existing: Vec<u64> = restored.tracks.iter().map(|t| t.id.0).collect();
        let fresh = restored.add_audio_track("New");
        assert!(!existing.contains(&fresh.0));
    }

    #[test]
    fn repair_id_counter_refuses_an_exhausted_id_space() {
        let mut project = Project::new("Exhausted", 48_000.0);
        let track = project.add_audio_track("Last");
        project.tracks[0].id = TrackId(u64::MAX);

        assert!(!project.repair_id_counter());
        assert_ne!(track, project.tracks[0].id);
    }
}
