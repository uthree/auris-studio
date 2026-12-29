//! Clips: a block of notes, a reference to a decoded file, and the bank the samples live in.
//!
//! Both kinds in one file, deliberately. Every exhaustive match over
//! [`TrackKind`](super::TrackKind) answers for a MIDI clip and an audio clip in the same body —
//! duplicating one, removing one, finding the track one sits on — and [`Project::split_clip`] is
//! a single function with an arm for each. A file per kind would leave every one of those
//! importing the other half back, which is a boundary nothing respects.
//!
//! [`AudioSourceBank`] is the other end of the indirection an [`AudioClip`] is: the clip names a
//! file by [`SourceId`], the bank holds the decoded samples, and that is what keeps a document
//! small enough to clone for undo.

use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use crate::asset::AssetPath;
use crate::buffer::AudioBuffer;
use crate::error::{CoreError, Result};
use crate::time::{SignatureMap, TempoMap, Ticks};

use super::curve::{ClipCurve, CurvePoint, curve_at, curve_events};
use super::ornament::{Fall, Scoop, Vibrato};
use super::recipe::ClipRecipe;
use super::track::TrackKind;
use super::{ClipId, Project, SourceId, TrackId};

/// A single note inside a [`MidiClip`].
///
/// `start` is relative to the clip's start, so moving a clip does not touch its notes.
///
/// On a singer track a note also carries what is sung: `lyric` is the text a person typed and
/// `phonemes` is what the voice model is given. Both live on the note rather than in a lane
/// beside it because they belong to the note the way its pitch does — a note dragged elsewhere
/// takes its word along, and notes have no ids for a lane to name them by. On any other track
/// both are empty and neither is written into the file.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Note {
    /// The independent drum writer this note belongs to, for scoped kit performance.
    ///
    /// It identifies a musical part rather than a MIDI pitch, so two voices may intentionally
    /// trigger the same sound while retaining different timing. Empty on ordinary notes.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub drum_voice: String,
    /// MIDI note number, 0..=127.
    pub pitch: u8,
    /// Attack strength, 0.0..=1.0.
    pub velocity: f32,
    /// Offset from the clip start.
    pub start: Ticks,
    /// How long the note is held.
    pub length: Ticks,
    /// The text sung on this note, as the person wrote it.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub lyric: String,
    /// The IPA phonemes the note is sung as, in order.
    ///
    /// Stored rather than derived at the moment of use, because deriving needs a
    /// grapheme-to-phoneme step that may consult a dictionary the machine opening the document
    /// does not have — and because a person corrects these by hand, which only a stored list can
    /// remember. The command that sets a lyric writes both fields; one that edits phonemes writes
    /// this one alone.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub phonemes: Vec<String>,
    /// Seconds each phoneme is pinned to, parallel to [`Self::phonemes`]; 0 lets the timing
    /// rule decide.
    ///
    /// A hand adjustment of where one syllable is cut, so it rides the note the way the
    /// phonemes themselves do. Rewriting the lyric or the phonemes clears it — a pin on a
    /// phoneme that no longer exists would land on whichever one took its place.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub phoneme_seconds: Vec<f64>,
    /// A rise into the note from below its pitch, when a singer sings it — しゃくり.
    ///
    /// The three ornaments ride the note the way the lyric does, and unlike
    /// [`Self::phoneme_seconds`] they survive the lyric being rewritten: they belong to the
    /// pitch, not to any phoneme. On other track kinds they are ignored and never written.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub scoop: Option<Scoop>,
    /// A drop away at the note's end — フォール.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fall: Option<Fall>,
    /// A periodic sway around the note's pitch once it has settled.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub vibrato: Option<Vibrato>,
}

impl Note {
    /// A note with a default velocity and nothing sung on it.
    pub fn new(pitch: u8, start: Ticks, length: Ticks) -> Self {
        Self {
            drum_voice: String::new(),
            pitch,
            velocity: 0.8,
            start,
            length,
            lyric: String::new(),
            phonemes: Vec::new(),
            phoneme_seconds: Vec::new(),
            scoop: None,
            fall: None,
            vibrato: None,
        }
    }

    /// Position just past the end of the note.
    pub fn end(&self) -> Ticks {
        self.start + self.length
    }

    /// `true` when `tick` falls inside the note.
    pub fn contains(&self, tick: Ticks) -> bool {
        tick >= self.start && tick < self.end()
    }
}

/// Every pass a looped clip makes: where each begins, and how much of it sounds.
///
/// `content` is how long one pass is — a MIDI clip's length, an audio clip's trim measured in
/// ticks — and `loop_end` the field of that name on either kind. Offsets are from the clip's own
/// start; a `span` shorter than `content` is the last pass, cut off wherever the loop ends.
///
/// **A clip that does not repeat is one pass**, so the renderer, the exporter and the arrangement
/// all walk this without ever asking whether looping is on. That is the whole point of the shape:
/// a loop is a length rather than a count, which is what makes dragging its edge continuous, and
/// there is exactly one place that turns that length into passes.
///
/// A `content` of zero or less would divide by nothing, and yields a single degenerate pass
/// rather than looping forever.
pub fn loop_passes(content: Ticks, loop_end: Ticks) -> impl Iterator<Item = (Ticks, Ticks)> {
    let (span, total, passes) = loop_geometry(content, loop_end);
    let passes = usize::try_from(passes)
        .unwrap_or(usize::MAX)
        .min(MAX_LOOP_PASSES);
    (0..passes).map(move |pass| {
        // `pass` is below the exact ceiling division of `total / span`, so this product is
        // mathematically below `total` and therefore representable as an i64. Keep the checked
        // operation at the hostile-input boundary so that invariant cannot become a panic if the
        // iterator changes later.
        let offset = span.checked_mul(pass as i64).unwrap_or(i64::MAX);
        (Ticks(offset), Ticks(span.min(total - offset)))
    })
}

fn loop_geometry(content: Ticks, loop_end: Ticks) -> (i64, i64, u64) {
    let span = content.raw().max(1);
    let total = loop_end.raw().max(span);
    let passes = (total as u64).div_ceil(span as u64);
    (span, total, passes)
}

/// Safety ceiling for a loop length read from an untrusted project file.
const MAX_LOOP_PASSES: usize = 16_384;

/// Greatest number of performed note instances one clip may create while flattening its loop.
///
/// Half a million instances already become up to one million NoteOn/NoteOff events before any
/// controller data. That is far beyond a dense, long-form musical part, while keeping the graph's
/// preparation allocation to tens rather than hundreds of megabytes.
const MAX_LOOP_NOTE_INSTANCES: usize = 500_000;

/// Validates and returns the number of passes needed to play a clip's loop.
///
/// Callers that expand [`loop_passes`] must check this first when the clip may have come from an
/// untrusted document or a public editing API. The iterator itself remains capped as a final
/// memory-safety backstop, while this function turns that cap into an actionable error instead of
/// silently shortening playback.
pub fn validated_loop_pass_count(clip: ClipId, content: Ticks, loop_end: Ticks) -> Result<usize> {
    let (_, _, passes) = loop_geometry(content, loop_end);
    if passes > MAX_LOOP_PASSES as u64 {
        return Err(CoreError::LoopPassLimit {
            clip: clip.0,
            passes,
            limit: MAX_LOOP_PASSES,
        });
    }
    Ok(passes as usize)
}

fn stage_note_bound(notes: u128, transform: &super::NoteTransform, length: Ticks) -> u128 {
    match transform {
        super::NoteTransform::Ghost { settings }
            if (settings.density.is_nan() || settings.density > 0.0)
                && (settings.velocity.is_nan() || settings.velocity > 0.0) =>
        {
            // Ghosts visit a sixteenth-note grid. At any candidate the preceding chord can
            // contain every current note; one extra slot covers an off-grid clip origin.
            let step = (Ticks::QUARTER.raw() / 4) as u128;
            let slots = (length.raw().max(0) as u128).div_ceil(step) + 1;
            notes.saturating_mul(slots.saturating_add(1))
        }
        super::NoteTransform::Harmonize { settings } if settings.keep_original => {
            notes.saturating_mul(2)
        }
        super::NoteTransform::Arpeggiate { settings } => {
            if notes == 0 {
                return 0;
            }
            let step = settings.rate.ticks().raw().max(1) as u128;
            (length.raw().max(0) as u128).div_ceil(step).max(1)
        }
        super::NoteTransform::NoteRepeat { settings } => {
            let step = settings.rate.ticks().raw().max(1) as u128;
            let slots = (length.raw().max(0) as u128).div_ceil(step).max(1);
            notes.saturating_mul(slots)
        }
        _ => notes,
    }
}

fn performed_note_bound(
    voices: &mut BTreeMap<String, u128>,
    transforms: &[super::NoteTransform],
    length: Ticks,
) -> u128 {
    for transform in transforms {
        if let super::NoteTransform::ForDrumVoice { voice, transforms } = transform {
            let active = voices.get(voice).copied().unwrap_or(0);
            if active > 0 {
                let mut scoped = BTreeMap::from([(voice.clone(), active)]);
                let bounded = performed_note_bound(&mut scoped, transforms, length);
                voices.insert(voice.clone(), bounded);
            }
        } else {
            for count in voices.values_mut() {
                *count = stage_note_bound(*count, transform, length);
            }
        }
    }
    voices.values().copied().fold(0, u128::saturating_add)
}

/// How far a clip reaches on the timeline, repeats included.
///
/// Never shorter than the content itself: a `loop_end` inside the clip means it does not repeat,
/// which is how every document written before the field existed reads.
pub fn sounding_length(content: Ticks, loop_end: Ticks) -> Ticks {
    loop_end.max(content)
}

/// Where turning a loop on should reach out to, for a clip of `content` starting at `start`.
///
/// Out to the next clip on the same lane, so switching looping on fills the gap somebody left in
/// front of the phrase — which is what the command is nearly always for, and what Logic's own
/// Loop does. Where that gap is not a whole number of passes the last one is cut, because the
/// alternative is stopping short of the neighbour and leaving a silence nobody asked for.
///
/// With no neighbour there is no gap to read, and one extra pass is the honest default: it is
/// visibly a loop, it can be dragged from, and it invents no length the user did not choose.
/// Same answer when the neighbour is too close to fit anything — a loop shorter than the clip is
/// not a loop.
pub fn default_loop_end(start: Ticks, content: Ticks, next: Option<Ticks>) -> Ticks {
    let content = Ticks(content.raw().max(1));
    let twice = Ticks(content.raw().saturating_mul(2));
    match next {
        Some(next) if next - start > content => next - start,
        _ => twice,
    }
}

/// A block of notes placed on an instrument track.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct MidiClip {
    /// Unique within the project.
    pub id: ClipId,
    /// Label shown on the clip.
    pub name: String,
    /// Position on the timeline.
    pub start: Ticks,
    /// Length on the timeline. Notes past this point are not played.
    pub length: Ticks,
    /// Notes, in no particular order.
    pub notes: Vec<Note>,
    /// Whether the clip is skipped during playback.
    #[serde(default)]
    pub muted: bool,
    /// How the clip was written, when it was written rather than played.
    ///
    /// Added the way [`Self::muted`] was — an optional field with a default — so a document from
    /// before this existed opens unchanged, and so a clip somebody played by hand is stored
    /// without a word about a composer that had nothing to do with it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub recipe: Option<ClipRecipe>,
    /// The pitch bend written across the clip, in time order.
    ///
    /// On the *clip* rather than in [`Project::automation`], for two reasons. A bend is not a
    /// plugin parameter — it is a message every instrument answers, which is why
    /// [`NoteEvent::PitchBend`](crate::NoteEvent::PitchBend) has always existed — and it belongs
    /// to the phrase: a clip dragged four bars later takes its bends with it, which a lane over
    /// the timeline could not do.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub bend: Vec<CurvePoint>,
    /// The vocal tension written across the clip, in time order (-3 to +3, 0 is neutral).
    ///
    /// Lives beside the bend so moving, copying, looping and splitting a sung clip carry its
    /// tension contour along. Non-singing tracks ignore it.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub tension: Vec<CurvePoint>,
    /// The controllers written across the clip, by MIDI controller number, each in time order.
    ///
    /// Beside the bend and for the same reasons: a controller is a message an instrument answers
    /// rather than a parameter of any one of them, and it belongs to the phrase — a clip dragged
    /// four bars later takes its wheel movements with it.
    ///
    /// A map rather than a field per controller, because there are a hundred and twenty-eight of
    /// them and no reason for this crate to have an opinion about which ones a piece uses. Sorted
    /// by number so that a saved file, a MIDI export and a stack of lanes all come out in the
    /// same order, and empty vectors are never kept — see [`Self::forget_empty_curves`].
    #[serde(
        default,
        skip_serializing_if = "BTreeMap::is_empty",
        deserialize_with = "deserialize_controllers"
    )]
    pub controllers: BTreeMap<u8, Vec<CurvePoint>>,
    /// Whether the length above was chosen by hand rather than grown to fit the notes.
    ///
    /// Once it has been, [`Self::fit_length_to_notes`] leaves it alone. Without this a clip
    /// dragged shorter to hide its tail grew straight back on the next note edit, and the
    /// material the user had just trimmed away started sounding again — data resurrecting
    /// itself, with nothing on screen to explain it.
    #[serde(default)]
    pub length_is_explicit: bool,
    /// How far the clip's content keeps repeating, measured from the clip's own start.
    ///
    /// See [`loop_passes`], which is the one reading of this field and the only thing that
    /// should ever divide it up.
    #[serde(default)]
    pub loop_end: Ticks,
    /// How the notes are performed, without the notes themselves changing.
    ///
    /// Stored as an ordered chain of [`PerformanceSlot`](super::PerformanceSlot)s, mirroring a
    /// mixer strip's effect chain so each stage carries a clip-local id and a bypass switch.
    /// Enabled slots are applied in order by [`Self::sounding_notes`], so playback and export hear
    /// the stack while the piano roll keeps showing the text as written. An empty stack is the
    /// identity, and is what every clip carried before this field existed.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub transforms: Vec<super::PerformanceSlot>,
    /// Runs written as lines rather than as notes, in no particular order.
    ///
    /// Text, like the notes beside them: a glissando moves, copies and splits with the clip.
    /// What it strikes is never stored — [`Self::source_notes`] produces it beside the written
    /// notes, so the performance stack, playback and export hear it while the piano roll keeps
    /// one line. See [`Glissando`](super::Glissando).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub glissandi: Vec<super::Glissando>,
    /// Notes for the reader pinned inside the clip, in clip time; nothing plays them.
    ///
    /// On the clip for the reason the bend is: a comment about these notes moves, copies and
    /// splits with them. See [`Comment`](super::Comment).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub comments: Vec<super::Comment>,
    /// Score dynamic markings (`pp`..`ff`, `sfz`, `fp`, hairpins) pinned in clip time.
    ///
    /// Stored as text beside the notes and glissandi so moving, copying, looping, splitting and
    /// joining the clip carry them along. Performed non-destructively by an enabled
    /// [`NoteTransform::Dynamics`](super::NoteTransform::Dynamics) stage.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub dynamics: Vec<super::DynamicMark>,
}

// JSON object keys are strings. TrackKind's internally tagged deserializer buffers them,
// bypassing serde_json's special integer-key reader even though a standalone MidiClip works.
fn deserialize_controllers<'de, D: serde::Deserializer<'de>>(
    deserializer: D,
) -> Result<BTreeMap<u8, Vec<CurvePoint>>, D::Error> {
    BTreeMap::<String, Vec<CurvePoint>>::deserialize(deserializer)?
        .into_iter()
        .map(|(key, points)| {
            let number = key.parse::<u8>().map_err(serde::de::Error::custom)?;
            if number > 127 || key != number.to_string() {
                return Err(serde::de::Error::custom(
                    "controller keys must be MIDI numbers 0..127",
                ));
            }
            Ok((number, points))
        })
        .collect()
}

impl MidiClip {
    /// An empty clip.
    pub fn new(id: ClipId, name: impl Into<String>, start: Ticks, length: Ticks) -> Self {
        Self {
            id,
            name: name.into(),
            start,
            length,
            notes: Vec::new(),
            muted: false,
            recipe: None,
            bend: Vec::new(),
            tension: Vec::new(),
            controllers: BTreeMap::new(),
            // A new clip's length is a default, not a decision, so notes written past it still
            // grow it. Dragging its edge is what makes it a decision.
            length_is_explicit: false,
            loop_end: Ticks::ZERO,
            transforms: Vec::new(),
            glissandi: Vec::new(),
            comments: Vec::new(),
            dynamics: Vec::new(),
        }
    }

    /// Next unused clip-local [`DynamicMarkId`](super::DynamicMarkId).
    pub fn next_dynamic_mark_id(&self) -> super::DynamicMarkId {
        super::DynamicMarkId(self.dynamics.iter().map(|m| m.id.0).max().unwrap_or(0) + 1)
    }

    /// Conservative number of notes flattening this clip's loop may perform.
    ///
    /// The check includes note-adding performance stages and fails before any pass is copied.
    /// This is the boundary used when loading a project and preparing a render graph, so a small
    /// document cannot turn into an unbounded event allocation merely by carrying a large loop.
    pub fn looped_note_instances(&self) -> Result<usize> {
        self.looped_note_instances_at(self.loop_end)
    }

    /// Conservative performed-note count if this clip ended its loop at `loop_end`.
    ///
    /// Editors use this before committing a loop-edge drag so the document never enters a state
    /// that the loader must reject on its next open.
    pub fn looped_note_instances_at(&self, loop_end: Ticks) -> Result<usize> {
        let passes = validated_loop_pass_count(self.id, self.length, loop_end)?;
        let mut voices = BTreeMap::new();
        for note in self.playable_notes() {
            *voices.entry(note.drum_voice).or_insert(0) += 1;
        }
        let struck: u128 = self
            .glissandi
            .iter()
            .map(super::Glissando::note_bound)
            .sum();
        if struck > 0 {
            let written: &mut u128 = voices.entry(String::new()).or_insert(0);
            *written = (*written).saturating_add(struck);
        }
        let active = self.active_transforms();
        let notes_per_pass = performed_note_bound(&mut voices, &active, self.length);
        let instances = notes_per_pass.saturating_mul(passes as u128);
        if instances > MAX_LOOP_NOTE_INSTANCES as u128 {
            return Err(CoreError::LoopNoteLimit {
                clip: self.id.0,
                notes_per_pass,
                passes,
                instances,
                limit: MAX_LOOP_NOTE_INSTANCES,
            });
        }
        Ok(instances as usize)
    }

    /// `true` when the clip was written by the composer rather than played.
    pub fn is_generated(&self) -> bool {
        self.recipe.is_some()
    }

    /// The notes this clip actually plays, each trimmed to the clip's length.
    ///
    /// A clip is a window onto its notes rather than a container of them: one starting at or past
    /// the end never sounds, and one running past the end is cut off there. Dragging an edge in is
    /// how a clip comes to hold notes it does not play, and dragging it back out brings them back.
    ///
    /// Both the renderer and the MIDI writer ask this, which is why it is here rather than in
    /// either of them. "Which notes are heard" is one rule, and a second copy of it is a file that
    /// exports something other than what plays.
    ///
    /// Positions stay relative to the clip. The caller knows whether it wants them on the
    /// timeline, and only it knows what to add.
    pub fn playable_notes(&self) -> impl Iterator<Item = Note> + '_ {
        self.playable_notes_with_indices().map(|(_, note)| note)
    }

    /// Playable notes with their original editable indices, including after clipping.
    pub fn playable_notes_with_indices(&self) -> impl Iterator<Item = (usize, Note)> + '_ {
        self.notes
            .iter()
            .enumerate()
            .filter(move |(_, note)| note.start >= Ticks::ZERO && note.start < self.length)
            .map(move |(index, note)| {
                (
                    index,
                    Note {
                        length: note.end().min(self.length) - note.start,
                        ..note.clone()
                    },
                )
            })
    }

    /// The notes the clip's glissandi strike, each trimmed to the clip's length the way
    /// [`Self::playable_notes`] trims a written one.
    pub fn glissando_notes(&self) -> impl Iterator<Item = Note> + '_ {
        self.glissandi
            .iter()
            .flat_map(super::Glissando::notes)
            .filter(move |note| note.start >= Ticks::ZERO && note.start < self.length)
            .map(move |note| Note {
                length: note.end().min(self.length) - note.start,
                ..note
            })
    }

    /// What the performance stack is given: the playable written notes, then the notes the
    /// glissandi strike.
    ///
    /// In that order, because freezing reads the first slots back as the written notes they
    /// came from. Every reader that asks what the clip *plays* starts here; one that asks what
    /// was *written* — a linter, an analysis — reads [`Self::playable_notes`] instead.
    pub fn source_notes(&self) -> Vec<Note> {
        self.playable_notes()
            .chain(self.glissando_notes())
            .collect()
    }

    /// Position just past the end of the clip's own content, repeats not counted.
    pub fn end(&self) -> Ticks {
        self.start + self.length
    }

    /// `true` when the content repeats past the clip's own end.
    pub fn is_looped(&self) -> bool {
        self.loop_end > self.length
    }

    /// How far the clip reaches on the timeline, repeats included.
    pub fn sounding_length(&self) -> Ticks {
        sounding_length(self.length, self.loop_end)
    }

    /// Position just past the last repeat.
    pub fn sounding_end(&self) -> Ticks {
        self.start + self.sounding_length()
    }

    /// Every note the clip plays, repeats included, each measured from the clip's own start.
    ///
    /// [`Self::playable_notes`] performed through [`Self::transforms`] and laid down once per
    /// pass, which is the whole of what looping means for a block of notes. The renderer and the
    /// MIDI writer both ask this rather than repeating the arithmetic, for the reason they both
    /// ask `playable_notes`: two readings of "what does this clip play" is a file that exports
    /// something other than what you can hear.
    ///
    /// `bpm` is the tempo in force at the clip, because a humanisation dial is a number of
    /// milliseconds and nothing can turn milliseconds into ticks without it — the same reading
    /// the composer takes, one value for the clip rather than one per note. Transforms run on
    /// the pass's own copy of the notes, so a looped clip's humanisation is drawn afresh for
    /// every repeat instead of repeating its own accidents.
    ///
    /// A pass the loop cuts through keeps the notes that have begun by then and cuts them at the
    /// end, exactly as the clip's own length cuts the pass before it.
    pub fn sounding_notes(&self, bpm: f64) -> impl Iterator<Item = Note> + '_ {
        self.sounding_notes_with_meter(bpm, SignatureMap::default())
    }

    /// Allocates the next clip-local performance slot id.
    pub fn next_performance_slot_id(&self) -> super::PerformanceSlotId {
        let highest = self.transforms.iter().map(|s| s.id.0).max().unwrap_or(0);
        super::PerformanceSlotId(highest + 1)
    }

    /// Active (enabled) transforms in chain order.
    pub fn active_transforms(&self) -> Vec<super::NoteTransform> {
        super::active_transforms(&self.transforms)
    }

    /// Replaces the performance chain with enabled slots wrapping `transforms`.
    pub fn set_transforms(&mut self, transforms: impl IntoIterator<Item = super::NoteTransform>) {
        self.transforms = super::slots_from_transforms(transforms);
    }

    /// Appends an enabled performance slot and returns its clip-local id.
    pub fn push_transform(&mut self, transform: super::NoteTransform) -> super::PerformanceSlotId {
        let id = self.next_performance_slot_id();
        self.transforms
            .push(super::PerformanceSlot::new(id, transform));
        id
    }

    /// Looks up one performance slot by its clip-local id.
    pub fn performance_slot(
        &self,
        id: super::PerformanceSlotId,
    ) -> Option<&super::PerformanceSlot> {
        self.transforms.iter().find(|slot| slot.id == id)
    }

    /// Mutably looks up one performance slot by its clip-local id.
    pub fn performance_slot_mut(
        &mut self,
        id: super::PerformanceSlotId,
    ) -> Option<&mut super::PerformanceSlot> {
        self.transforms.iter_mut().find(|slot| slot.id == id)
    }

    /// The performed notes using the project's meter for brush placement.
    ///
    /// Callers with access to the project's [`Harmony`](crate::harmony::Harmony) should prefer
    /// [`Self::sounding_notes_with_harmony`] so harmonic stages such as `Harmonize` follow the
    /// song's key and chord progression. [`Self::sounding_notes`] assumes 4/4 and no harmony.
    pub fn sounding_notes_with_meter(
        &self,
        bpm: f64,
        signatures: SignatureMap,
    ) -> impl Iterator<Item = Note> + '_ {
        self.sounding_notes_with_harmony(bpm, signatures, None)
    }

    /// The performed notes using the project's meter and optional harmony timeline.
    ///
    /// Playback, export, and preview use this entry point. Both maps are owned by the iterator
    /// so callers need not extend temporary lifetimes.
    pub fn sounding_notes_with_harmony(
        &self,
        bpm: f64,
        signatures: SignatureMap,
        harmony: Option<crate::harmony::Harmony>,
    ) -> impl Iterator<Item = Note> + '_ {
        let active = self.active_transforms();
        loop_passes(self.length, self.loop_end)
            .enumerate()
            .flat_map(move |(pass, (offset, span))| {
                super::performed_notes(
                    self.source_notes(),
                    &active,
                    super::PerformanceContext {
                        bpm,
                        pass: pass as u64,
                        start: self.start + offset,
                        length: self.length,
                        signatures: &signatures,
                        dynamics: &self.dynamics,
                        harmony: harmony.as_ref(),
                    },
                )
                .into_iter()
                .filter(move |note| note.start < span)
                .map(move |note| Note {
                    start: note.start + offset,
                    length: note.length.min(span - note.start),
                    ..note
                })
            })
    }

    /// One of the clip's curves. A controller nothing was written on reads as no points at all.
    pub fn curve(&self, which: ClipCurve) -> &[CurvePoint] {
        match which {
            ClipCurve::Bend => &self.bend,
            ClipCurve::Tension => &self.tension,
            ClipCurve::Controller(number) => self
                .controllers
                .get(&number)
                .map(Vec::as_slice)
                .unwrap_or_default(),
        }
    }

    /// One of the clip's curves, to be edited.
    ///
    /// Asking for a controller the clip has never carried **creates** it, because that is what
    /// drawing the first point on a fresh lane is. Whatever is left empty afterwards is dropped by
    /// [`Self::forget_empty_curves`], which every editing command calls when it is done.
    pub fn curve_mut(&mut self, which: ClipCurve) -> &mut Vec<CurvePoint> {
        match which {
            ClipCurve::Bend => &mut self.bend,
            ClipCurve::Tension => &mut self.tension,
            ClipCurve::Controller(number) => self.controllers.entry(number).or_default(),
        }
    }

    /// Every curve the clip actually carries: bend, tension, and controllers in number order.
    ///
    /// What a scheduler, a MIDI writer and a stack of lanes all iterate. A clip that has never
    /// been bent lists no bend: the curves a clip *could* hold are a hundred and thirty, and
    /// walking those to find the two that exist would put the emptiness in every loop.
    pub fn curves(&self) -> impl Iterator<Item = ClipCurve> + '_ {
        let bend = (!self.bend.is_empty()).then_some(ClipCurve::Bend);
        let tension = (!self.tension.is_empty()).then_some(ClipCurve::Tension);
        bend.into_iter().chain(tension).chain(
            self.controllers
                .iter()
                .filter(|(_, points)| !points.is_empty())
                .map(|(number, _)| ClipCurve::Controller(*number)),
        )
    }

    /// Drops any controller lane whose last point has been removed.
    ///
    /// A lane holding no points is not a lane the user has: it would be saved into the file, sent
    /// to a MIDI export as a controller nothing writes, and drawn as a strip nobody asked for.
    /// The bend is a field rather than an entry, so emptying it is already the whole of removing
    /// it — this is only about the map.
    pub fn forget_empty_curves(&mut self) {
        self.controllers.retain(|_, points| !points.is_empty());
    }

    /// What a curve reads at `at`, measured from the clip's own start.
    pub fn curve_at(&self, which: ClipCurve, at: Ticks) -> f32 {
        curve_at(self.curve(which), at)
    }

    /// A curve sampled into the events an instrument reads, from the clip's own start.
    pub fn curve_events(&self, which: ClipCurve, step: Ticks) -> Vec<(Ticks, f32)> {
        curve_events(self.curve(which), self.length, step)
    }

    /// A curve sampled across every pass the clip makes, repeats included.
    ///
    /// The curves repeat because they belong to the phrase rather than to the timeline — the same
    /// reason they are stored on the clip at all. A wheel opened across a bar opens again on the
    /// bar's repeat, which is what a person who drew it and then dragged the loop out meant.
    pub fn sounding_curve_events(&self, which: ClipCurve, step: Ticks) -> Vec<(Ticks, f32)> {
        let mut out = Vec::new();
        for (offset, span) in loop_passes(self.length, self.loop_end) {
            let mut pass = curve_events(self.curve(which), span, step);
            let rest = released_value(which);
            if rest != 0.0 && !pass.is_empty() {
                pass.retain(|(at, _)| *at < span);
                pass.push((span, rest));
                out.extend(pass.into_iter().map(|(at, value)| (at + offset, value)));
                continue;
            }
            // A pass the loop cuts through has to let go of whatever it was holding, for the
            // reason `curve_events` releases a whole one: a curve is channel state, and the
            // release it writes is aimed at the clip's length rather than at this cut.
            if pass.last().is_some_and(|(_, value)| *value != 0.0) {
                pass.push((span, 0.0));
            }
            out.extend(pass.into_iter().map(|(at, value)| (at + offset, value)));
        }
        out
    }

    /// Grows the clip so that every note fits inside it, rounded up to `grid`.
    pub fn fit_length_to_notes(&mut self, grid: Ticks) {
        if self.length_is_explicit {
            return;
        }
        let needed = self
            .notes
            .iter()
            .map(Note::end)
            .chain(self.glissandi.iter().map(super::Glissando::end))
            .max()
            .unwrap_or(Ticks::ZERO);
        if needed > self.length {
            // Spell the ceiling division without `needed + grid - 1`: a malformed project can
            // carry an enormous note, and rounding its end must not overflow the whole session.
            let grid = grid.0.max(1);
            let blocks = needed.0 / grid + i64::from(needed.0 % grid != 0);
            self.length = Ticks(blocks.saturating_mul(grid));
        }
    }

    /// Lowest and highest pitch present, for auto-scrolling the piano roll.
    pub fn pitch_range(&self) -> Option<(u8, u8)> {
        let lines = self.glissandi.iter().filter_map(|line| {
            let (low, high) = line.pitch_range()?;
            Some((low.floor() as u8, high.ceil() as u8))
        });
        self.notes
            .iter()
            .map(|note| (note.pitch, note.pitch))
            .chain(lines)
            .reduce(|range, next| (range.0.min(next.0), range.1.max(next.1)))
    }
}

/// A reference to decoded audio placed on an audio track.
///
/// Trimming is expressed in *source frames* rather than ticks because the underlying file has a
/// fixed sample rate: a tempo change must move the clip, not resample it.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct AudioClip {
    /// Unique within the project.
    pub id: ClipId,
    /// Label shown on the clip.
    pub name: String,
    /// Position on the timeline.
    pub start: Ticks,
    /// Which imported file this clip plays.
    pub source: SourceId,
    /// First source frame to play.
    pub offset_frames: u64,
    /// How many source frames to play.
    pub length_frames: u64,
    /// Clip-level trim, in decibels.
    #[serde(default)]
    pub gain_db: f32,
    /// Fade-in length in frames.
    #[serde(default)]
    pub fade_in_frames: u64,
    /// Fade-out length in frames.
    #[serde(default)]
    pub fade_out_frames: u64,
    /// The shape of the fade-in.
    #[serde(default)]
    pub fade_in_curve: FadeCurve,
    /// The shape of the fade-out.
    ///
    /// One each rather than one for the clip, because the two edges are doing different jobs. A
    /// clip can begin out of a crossfade with the take before it and end in silence at the close
    /// of the song, and the shape that is right for a join is the wrong one for an ending.
    #[serde(default)]
    pub fade_out_curve: FadeCurve,
    /// Whether the clip is skipped during playback.
    #[serde(default)]
    pub muted: bool,
    /// The tempo the recording was made at, in bpm, where it is known.
    ///
    /// Nothing can be inferred from a file: a bar of audio is a stretch of samples, and how many
    /// beats somebody played in it is not written anywhere in it. So this is *told* — stamped on a
    /// take by the recorder, which knows what the transport was doing, and typed in by hand for a
    /// loop that arrived from somewhere else.
    ///
    /// Without it a clip cannot follow the tempo, and [`Self::follows_tempo`] does nothing: half
    /// of "make this fit" is knowing what it currently is.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source_bpm: Option<f64>,
    /// Whether the audio is stretched so that it keeps its place in the bars.
    ///
    /// Off by default, and deliberately: a recording of somebody talking, a sound effect, or a
    /// take that is the reference everything else is played against are all things that must not
    /// move when the tempo does. What is stretched is a decision about *this material*, which is
    /// why it is a property of the clip rather than a preference or a mode.
    #[serde(default)]
    pub follows_tempo: bool,
    /// The tick whose tempo the stretch is worked out against, where that is not the clip's own
    /// start.
    ///
    /// Normally nothing: a clip is stretched to the tempo where it sits, and [`Self::start`] says
    /// where that is. It is set when a clip is *divided* rather than placed — by a split, or by a
    /// trim that walks the front edge forward — because those move the start without moving the
    /// audio. A cut is not something anybody expects to hear, and re-reading the tempo at the new
    /// start is audible whenever the cut falls the far side of a tempo change: the piece after it
    /// would carry on at a different speed than the piece before, which is the same material
    /// played two ways with a seam down the middle.
    ///
    /// Cleared again by a move, and that is the distinction the whole field draws. Dividing a clip
    /// keeps the sound and changes where the boundary is; moving one asks for it somewhere else,
    /// and somewhere else is allowed to be a different tempo. That is what following the tempo
    /// means — see [`Self::anchored_at`], which is what everything reads instead of this.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tempo_anchor: Option<Ticks>,
    /// How far the clip's content keeps repeating, measured from the clip's own start.
    ///
    /// In *ticks* while the trim beside it is in source frames, and deliberately: a repeat lands
    /// on the musical grid, so a loop that survives a tempo change is measured the way the grid
    /// is. What that means for the clip's own length is [`Project::audio_clip_length_ticks`],
    /// which is the number this is divided up against — see [`loop_passes`].
    #[serde(default)]
    pub loop_end: Ticks,
}

impl AudioClip {
    /// A clip playing a whole source from the beginning.
    pub fn new(id: ClipId, name: impl Into<String>, start: Ticks, source: &AudioSource) -> Self {
        Self {
            id,
            name: name.into(),
            start,
            source: source.id,
            offset_frames: 0,
            length_frames: source.frame_count,
            gain_db: 0.0,
            fade_in_frames: 0,
            fade_out_frames: 0,
            fade_in_curve: FadeCurve::Linear,
            fade_out_curve: FadeCurve::Linear,
            muted: false,
            source_bpm: None,
            follows_tempo: false,
            tempo_anchor: None,
            loop_end: Ticks::ZERO,
        }
    }

    /// How far the audio is stretched when the piece is running at `bpm`.
    ///
    /// One for a clip that does not follow the tempo, or does not know what its own was. Above one
    /// makes it longer: a loop recorded at 120 in a piece now running at 90 has to last a third
    /// again as long to cover the same four bars, and `120 / 90` is exactly that.
    ///
    /// Rounded to a thousandth, which is the whole reason this is one function rather than an
    /// expression at each call site. The stretched audio is *cached* under this number, so the
    /// figure the cache was filled with and the figure the renderer looks it up by have to be the
    /// same bits — and a millisecond in a thousand is finer than the ear or the arithmetic.
    pub fn stretch_at(&self, bpm: f64) -> f64 {
        let Some(source) = self.source_bpm else {
            return 1.0;
        };
        if !self.follows_tempo || !source.is_finite() || source <= 0.0 {
            return 1.0;
        }
        if !bpm.is_finite() || bpm <= 0.0 {
            return 1.0;
        }
        quantised_stretch(source / bpm)
    }

    /// Whether the clip is really following the tempo, rather than merely switched to.
    ///
    /// Following needs both halves: the switch, and a tempo to work the stretch out from. A clip
    /// with one and not the other plays exactly as it was recorded, so anything *showing* the
    /// state — a badge on the clip's face — asks this rather than the flag, and says nothing where
    /// nothing is happening.
    pub fn is_following(&self) -> bool {
        self.follows_tempo && self.source_bpm.is_some()
    }

    /// The tick whose tempo this clip is stretched against.
    ///
    /// Its own start, unless it was divided out of a longer clip that began somewhere else — see
    /// [`Self::tempo_anchor`]. Everything that wants the tempo a clip obeys asks this, so that a
    /// cut and a move can differ in exactly one place instead of at every call site.
    pub fn anchored_at(&self) -> Ticks {
        self.tempo_anchor.unwrap_or(self.start)
    }

    /// How far the audio is stretched under `tempo_map`, at the tempo the clip is anchored to.
    ///
    /// **The** reading of a clip's stretch, and the reason it is a method rather than two lines at
    /// each call site: the session stretches the audio and the renderer looks it up, and they have
    /// to agree about which tempo point a clip obeys, exactly, or the renderer finds nothing.
    ///
    /// One tempo per clip, so one clip is one stretch. A tempo change under a long clip therefore
    /// does not bend it — the audio goes on at the speed it began at and lands late. Following a
    /// curve would mean re-stretching continuously, which is a thing to build when somebody wants
    /// it rather than a thing to half-do now.
    pub fn stretch_in(&self, tempo_map: &TempoMap) -> f64 {
        self.stretch_at(tempo_map.bpm_at(self.anchored_at()))
    }

    /// How many frames of *output* one pass of the clip takes at `bpm`.
    ///
    /// The trim is counted in the frames of the file, and a stretched clip plays more of them (or
    /// fewer) than it holds. Everything that asks how long a clip is — the lane that draws it, the
    /// renderer that plays it, the loop that repeats it — asks this rather than the field, so that
    /// what is drawn and what is heard cannot disagree.
    pub fn played_frames(&self, bpm: f64) -> u64 {
        (self.length_frames as f64 * self.stretch_at(bpm)).round() as u64
    }

    /// How many frames of *output* one pass of the clip takes under `tempo_map`.
    ///
    /// [`Self::played_frames`] with the tempo already looked up, and the form to reach for: taking
    /// the bpm at the clip's `start` instead is a second reading of which tempo a clip obeys, and
    /// the two disagree the moment a clip is anchored somewhere else by a split.
    pub fn played_frames_in(&self, tempo_map: &TempoMap) -> u64 {
        (self.length_frames as f64 * self.stretch_in(tempo_map)).round() as u64
    }

    /// Gain multiplier for a frame `position` into the clip, including both fades.
    pub fn fade_gain_at(&self, position: u64) -> f32 {
        let mut gain = 1.0f32;
        if self.fade_in_frames > 0 && position < self.fade_in_frames {
            gain *= self
                .fade_in_curve
                .gain_in(position as f32 / self.fade_in_frames as f32);
        }
        // Project files and external callers can construct clips without going through the
        // session mutator that keeps the two fades disjoint. Enforce that invariant where the
        // curves are evaluated so crossed fades never multiply into an unintended dip.
        let fade_out_frames = self
            .fade_out_frames
            .min(self.length_frames.saturating_sub(self.fade_in_frames));
        if fade_out_frames > 0 {
            let fade_start = self.length_frames.saturating_sub(fade_out_frames);
            if position >= fade_start {
                let into_fade = position - fade_start;
                gain *= self
                    .fade_out_curve
                    .gain_out(into_fade as f32 / fade_out_frames as f32);
            }
        }
        gain
    }
}

/// The shape one of a clip's fades takes between silence and unity.
///
/// Two shapes, because the two jobs a fade does want different curves and no single one is right
/// for both.
///
/// A fade **to or from silence** wants the amplitude to move in a straight line: there is nothing
/// on the other side of it, so what matters is that the ramp is smooth, and a straight one is what
/// a drawn fade looks like it should be.
///
/// A **crossfade** wants constant *power*. Two straight ramps crossing each other sum to about
/// three decibels less in the middle than at either end, whenever the two pieces of audio are not
/// the same performance — which is a dip audible as a hole in the join. A quarter of a sine on the
/// way in against a quarter of a cosine on the way out squares up to exactly one at every point of
/// the crossing, so nothing dips.
///
/// The one place the second is wrong is the very case the first is for: an equal-power fade from
/// silence starts *steeply*, which on a fade-in from nothing is heard as arriving early.
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FadeCurve {
    /// A straight line in amplitude. What a fade to or from silence wants, and the default.
    #[default]
    Linear,
    /// A quarter of a sine, so that two of them crossing sum to constant power.
    EqualPower,
}

impl FadeCurve {
    /// The gain `fraction` of the way *into* a fade: 0.0 is silence, 1.0 is unity.
    pub fn gain_in(self, fraction: f32) -> f32 {
        let fraction = fraction.clamp(0.0, 1.0);
        match self {
            Self::Linear => fraction,
            Self::EqualPower => (fraction * std::f32::consts::FRAC_PI_2).sin(),
        }
    }

    /// The gain `fraction` of the way *through* a fade out: 0.0 is unity, 1.0 is silence.
    ///
    /// The same curve read backwards, which is what makes a pair of them meet: the sine that
    /// takes one clip up is the cosine that takes the other down.
    pub fn gain_out(self, fraction: f32) -> f32 {
        self.gain_in(1.0 - fraction.clamp(0.0, 1.0))
    }
}

/// Two clips crossing, and what the pair of them add up to.
#[cfg(test)]
mod fade_tests {
    use super::*;

    /// A clip 100 frames long with a fade of `fade` frames on the named edge.
    fn faded(fade_in: u64, fade_out: u64, curve: FadeCurve) -> AudioClip {
        AudioClip {
            id: ClipId(1),
            name: "Clip".to_string(),
            start: Ticks::ZERO,
            source: crate::project::SourceId(1),
            offset_frames: 0,
            length_frames: 100,
            gain_db: 0.0,
            fade_in_frames: fade_in,
            fade_out_frames: fade_out,
            fade_in_curve: curve,
            fade_out_curve: curve,
            muted: false,
            source_bpm: None,
            follows_tempo: false,
            tempo_anchor: None,
            loop_end: Ticks::ZERO,
        }
    }

    #[test]
    fn a_linear_fade_is_a_straight_line_in_amplitude() {
        let clip = faded(40, 40, FadeCurve::Linear);
        assert_eq!(clip.fade_gain_at(0), 0.0);
        assert!((clip.fade_gain_at(20) - 0.5).abs() < 1e-6);
        assert_eq!(clip.fade_gain_at(40), 1.0);
        // And down again over the last forty.
        assert_eq!(clip.fade_gain_at(60), 1.0);
        assert!((clip.fade_gain_at(80) - 0.5).abs() < 1e-6);
    }

    #[test]
    fn two_equal_power_fades_crossing_hold_their_power() {
        // The whole reason the shape exists. One clip fading out over its last forty frames while
        // another fades in over its first forty: at every point of the crossing the two gains
        // must square up to one, or the join has a hole in it.
        let out = faded(0, 40, FadeCurve::EqualPower);
        let into = faded(40, 0, FadeCurve::EqualPower);
        for step in 0..=40u64 {
            let leaving = out.fade_gain_at(60 + step);
            let arriving = into.fade_gain_at(step);
            let power = leaving * leaving + arriving * arriving;
            assert!(
                (power - 1.0).abs() < 1e-5,
                "the join dips to {power} of its power {step} frames in"
            );
        }
    }

    #[test]
    fn two_linear_fades_crossing_are_the_dip_the_other_curve_exists_for() {
        // Stated as a test because it is the reason there are two shapes, and because a change
        // that quietly made the linear curve equal-power would otherwise pass everything.
        let out = faded(0, 40, FadeCurve::Linear);
        let into = faded(40, 0, FadeCurve::Linear);
        let middle = out.fade_gain_at(80) * out.fade_gain_at(80) + {
            let arriving = into.fade_gain_at(20);
            arriving * arriving
        };
        assert!(
            (middle - 0.5).abs() < 1e-5,
            "half the power is what two straight ramps meet at, and this was {middle}"
        );
    }

    #[test]
    fn a_clip_with_no_fades_is_left_alone() {
        let clip = faded(0, 0, FadeCurve::EqualPower);
        assert_eq!(clip.fade_gain_at(0), 1.0);
        assert_eq!(clip.fade_gain_at(99), 1.0);
    }

    #[test]
    fn overlapping_fades_are_clamped_before_they_are_evaluated() {
        let clip = faded(80, 80, FadeCurve::Linear);

        assert!((clip.fade_gain_at(50) - 0.625).abs() < 1e-6);
        assert_eq!(clip.fade_gain_at(80), 1.0);
        assert!((clip.fade_gain_at(90) - 0.5).abs() < 1e-6);
    }
}

/// The shortest a clip may be stretched to: a quarter of its recorded length.
///
/// Past about half, a time stretcher is repeating so little of the material that the seams are
/// what is heard. The limit is here rather than in the stretcher because it is the *document's*
/// business too: how long a clip is drawn, and how long it sounds, both follow from this number,
/// and a limit only the DSP knew about would draw a clip four times longer than it plays.
pub const MIN_STRETCH: f64 = 0.25;

/// The longest a clip may be stretched to: four times its recorded length.
pub const MAX_STRETCH: f64 = 4.0;

/// `ratio` clamped to what a clip may ask for and rounded to a thousandth.
///
/// The rounding is what makes a stretched buffer cacheable: two calls that mean the same stretch
/// have to produce the same `f64`, bit for bit, or the cache misses every time the tempo is read
/// from a slightly different place.
pub fn quantised_stretch(ratio: f64) -> f64 {
    if !ratio.is_finite() {
        return 1.0;
    }
    (ratio.clamp(MIN_STRETCH, MAX_STRETCH) * 1_000.0).round() / 1_000.0
}

/// The key a stretched copy of a source is kept under.
///
/// A thousandth of the ratio, as a whole number, so that a map can be keyed by it —
/// [`UNSTRETCHED`] is a clip playing at the speed it was recorded at.
pub fn stretch_key(ratio: f64) -> u32 {
    (quantised_stretch(ratio) * 1_000.0).round() as u32
}

/// The key of audio nobody has stretched.
pub const UNSTRETCHED: u32 = 1_000;

/// Metadata about an imported audio file, stored in the project.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct AudioSource {
    /// Unique within the project.
    pub id: SourceId,
    /// Display name, usually the file stem.
    pub name: String,
    /// Where the file is, so a project can be re-opened later.
    ///
    /// Normally [`AssetPath::Inside`] once the project has been saved: imported audio belongs to
    /// one song, so it is copied into the project folder and travels with it.
    pub path: AssetPath,
    /// Length of the decoded audio.
    pub frame_count: u64,
    /// Sample rate of the decoded audio; equals the project rate after import resampling.
    pub sample_rate: f64,
    /// Channel count of the decoded audio.
    pub channel_count: usize,
    /// Size of the file in bytes, or 0 when it was recorded before this field existed.
    ///
    /// Not for reading the file — for recognising it, exactly as
    /// [`SoundFontRef::byte_size`](super::SoundFontRef::byte_size) does for a font. When the
    /// stored path stops being true the file name alone is a weak match, and this is what
    /// separates the sample that moved from a different one someone happened to give the same
    /// name. [`Self::frame_count`] cannot stand in: it counts frames *after* import resampling,
    /// so it describes what was decoded rather than what is on disk.
    #[serde(default)]
    pub byte_size: u64,
    /// Source paths/URLs, byte hashes and attributed license/creator claims.
    /// Descriptive metadata, not verified rights or executable instructions.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub provenance: BTreeMap<String, String>,
}

/// Decoded audio for every [`AudioSource`], kept out of the serialised project.
///
/// Buffers are shared by `Arc`, so handing the render graph a clip costs a refcount bump rather
/// than a copy of the samples.
#[derive(Clone, Debug, Default)]
pub struct AudioSourceBank {
    buffers: BTreeMap<SourceId, Arc<AudioBuffer>>,
    /// Stretched copies, by source and by [`stretch_key`].
    ///
    /// Beside the sources rather than inside them because a stretch belongs to a *clip*: one file
    /// can back a loop that follows the tempo and a sound effect that does not, and the two need
    /// different audio from the same source. Filled by whoever can run a time stretcher — this
    /// crate cannot, and the renderer must not — and read by the graph, which is why it is here
    /// and not in either of them.
    stretched: BTreeMap<(SourceId, u32), Arc<AudioBuffer>>,
}

impl AudioSourceBank {
    /// An empty bank.
    pub fn new() -> Self {
        Self::default()
    }

    /// Stores decoded audio for a source.
    pub fn insert(&mut self, id: SourceId, buffer: Arc<AudioBuffer>) {
        self.buffers.insert(id, buffer);
    }

    /// Looks up decoded audio.
    pub fn get(&self, id: SourceId) -> Option<&Arc<AudioBuffer>> {
        self.buffers.get(&id)
    }

    /// Drops decoded audio for a source, and every stretched copy of it.
    pub fn remove(&mut self, id: SourceId) {
        self.buffers.remove(&id);
        self.stretched.retain(|(source, _), _| *source != id);
    }

    /// Stores a stretched copy of a source.
    ///
    /// `key` comes from [`stretch_key`], and [`UNSTRETCHED`] is not stored: that is the source
    /// itself, and a second copy of it would be a megabyte a minute for nothing.
    pub fn insert_stretched(&mut self, id: SourceId, key: u32, buffer: Arc<AudioBuffer>) {
        if key != UNSTRETCHED {
            self.stretched.insert((id, key), buffer);
        }
    }

    /// Looks up a stretched copy, or the source itself at [`UNSTRETCHED`].
    pub fn stretched(&self, id: SourceId, key: u32) -> Option<&Arc<AudioBuffer>> {
        match key {
            UNSTRETCHED => self.get(id),
            _ => self.stretched.get(&(id, key)),
        }
    }

    /// Every stretched copy the bank holds, by source and key.
    pub fn stretches(&self) -> impl Iterator<Item = (SourceId, u32)> + '_ {
        self.stretched.keys().copied()
    }

    /// Drops every stretched copy `keep` does not name.
    ///
    /// What stops the cache growing without end: a tempo dragged from 90 to 140 makes a stretched
    /// copy at every value it passed through, and only the last of them is being played.
    pub fn retain_stretched(&mut self, keep: &dyn Fn(SourceId, u32) -> bool) {
        self.stretched
            .retain(|(source, key), _| keep(*source, *key));
    }

    /// Every loaded source and its audio, in id order.
    pub fn iter(&self) -> impl Iterator<Item = (SourceId, &Arc<AudioBuffer>)> {
        self.buffers.iter().map(|(id, buffer)| (*id, buffer))
    }

    /// Number of loaded sources.
    pub fn len(&self) -> usize {
        self.buffers.len()
    }

    /// `true` when nothing is loaded.
    pub fn is_empty(&self) -> bool {
        self.buffers.is_empty()
    }

    /// Drops everything not referenced by `keep`.
    pub fn retain(&mut self, keep: impl Fn(SourceId) -> bool) {
        self.buffers.retain(|id, _| keep(*id));
    }
}

impl Project {
    /// Validates every clip loop before a reader expands it into notes or audio windows.
    ///
    /// This is deliberately a per-clip document invariant. A large project may contain many
    /// individually safe clips; complete-graph memory budgets belong at the renderer that owns
    /// that allocation, not at the project-file boundary.
    pub fn validate_loop_expansion(&self) -> Result<()> {
        for track in &self.tracks {
            for clip in track.kind.note_clips().into_iter().flatten() {
                clip.looped_note_instances()?;
            }
            if let Some(audio) = track.kind.as_audio() {
                for clip in &audio.clips {
                    validated_loop_pass_count(
                        clip.id,
                        self.audio_clip_length_ticks(clip),
                        clip.loop_end,
                    )?;
                }
            }
        }
        Ok(())
    }

    /// Validates one clip as if it used the proposed `loop_end`.
    ///
    /// A command calls this before recording or mutating a loop edge. Complete-graph resource
    /// budgets are enforced when a render graph is built, so duplicating a safe clip remains a
    /// valid document edit even in a very large arrangement.
    pub fn validate_clip_loop(&self, clip: ClipId, loop_end: Ticks) -> Result<()> {
        for track in &self.tracks {
            if let Some(clips) = track.kind.note_clips()
                && let Some(candidate) = clips.iter().find(|candidate| candidate.id == clip)
            {
                candidate.looped_note_instances_at(loop_end)?;
                return Ok(());
            }
            if let Some(audio) = track.kind.as_audio()
                && let Some(candidate) = audio.clips.iter().find(|candidate| candidate.id == clip)
            {
                validated_loop_pass_count(
                    candidate.id,
                    self.audio_clip_length_ticks(candidate),
                    loop_end,
                )?;
                return Ok(());
            }
        }
        Ok(())
    }

    /// Copies a clip onto its own track, placed immediately after the original.
    ///
    /// Butting the copy up against the original is what makes repeated duplication lay out a
    /// loop, which is the reason the command exists. Past the *repeats* when the original has
    /// any: landing on top of them would bury material that is already sounding there.
    pub fn duplicate_clip(&mut self, id: ClipId) -> Option<ClipId> {
        let new_id = ClipId(self.allocate_id());
        for track in &mut self.tracks {
            match &mut track.kind {
                TrackKind::Instrument(_) | TrackKind::Drum(_) | TrackKind::Singer(_) => {
                    let clips = track.kind.note_clips_mut().expect("the arm holds notes");
                    if let Some(source) = clips.iter().find(|clip| clip.id == id) {
                        let mut copy = source.clone();
                        copy.id = new_id;
                        copy.start = source.sounding_end();
                        clips.push(copy);
                        return Some(new_id);
                    }
                }
                TrackKind::Audio(inner) => {
                    if let Some(index) = inner.clips.iter().position(|clip| clip.id == id) {
                        // The length of an audio clip in ticks depends on the tempo map, which
                        // this loop is holding a mutable borrow across — so measure it up front.
                        let source = inner.clips[index].clone();
                        let start = source.start;
                        let length = audio_clip_ticks(&self.tempo_map, self.sample_rate, &source);
                        let mut copy = source;
                        copy.id = new_id;
                        copy.start = start + sounding_length(length, copy.loop_end);
                        // A copy is placed, not divided: it follows the tempo where it lands, even
                        // if the clip it came from was anchored elsewhere by a split.
                        copy.tempo_anchor = None;
                        inner.clips.push(copy);
                        return Some(new_id);
                    }
                }
                TrackKind::Bus => {}
            }
        }
        // Nothing was inserted, so the reserved id is simply never used; ids are only required
        // to be unique, not contiguous.
        None
    }

    /// Splits a clip in two at a timeline position, returning the new right-hand piece.
    ///
    /// Returns `None` when `at` is not strictly inside the clip: a split at either edge would
    /// produce an empty piece, which is a worse outcome than doing nothing. "Inside" means the
    /// clip's own content, so a looped clip can only be cut in its first pass — the repeats are
    /// not material sitting on the timeline, they are the same bar said again.
    ///
    /// Both pieces come out unlooped. The repeats were repeats of a block that no longer exists,
    /// and carrying the length over would have each half saying the whole phrase again.
    pub fn split_clip(&mut self, id: ClipId, at: Ticks) -> Option<ClipId> {
        // Both branches take an owned copy before touching the id allocator: holding a borrow
        // of the original clip across `allocate_id` would borrow `self` twice.
        if let Some((track_id, clip)) = self
            .midi_clip(id)
            .map(|(track, clip)| (track, clip.clone()))
        {
            if at <= clip.start || at >= clip.end() {
                return None;
            }
            let offset = at - clip.start;
            let mut right = clip.clone();
            right.id = ClipId(self.allocate_id());
            right.start = at;
            right.length = clip.end() - at;
            right.notes = split_notes_right(&clip.notes, offset);
            if let Some(recipe) = &mut right.recipe {
                recipe.trim_drum_accents(offset);
            }
            right.bend = split_curve_right(&clip.bend, offset, ClipCurve::Bend);
            right.tension = split_curve_right(&clip.tension, offset, ClipCurve::Tension);
            for (number, points) in &mut right.controllers {
                *points = split_curve_right(points, offset, ClipCurve::Controller(*number));
            }
            right.forget_empty_curves();
            right.loop_end = Ticks::ZERO;
            // A glissando the cut passes through is cut with it; each half strikes its own keys.
            right.glissandi = clip
                .glissandi
                .iter()
                .filter_map(|line| line.after(offset))
                .collect();
            // Each comment goes with the notes it sits among.
            right.comments.retain(|comment| comment.at >= offset);
            for comment in &mut right.comments {
                comment.at -= offset;
            }
            // Dynamic markings split across the cut; a hairpin crossing the cut carries its
            // resolved level into the right half so playback across the boundary stays continuous.
            right.dynamics = clip
                .dynamics
                .iter()
                .filter_map(|mark| mark.after(offset))
                .collect();
            if !clip.dynamics.is_empty()
                && !right.dynamics.iter().any(|m| {
                    m.at == Ticks::ZERO
                        && matches!(
                            m.kind,
                            super::DynamicKind::Level { .. } | super::DynamicKind::FortePiano
                        )
                })
            {
                let id = right.next_dynamic_mark_id();
                let level = super::dynamic_level_at(&clip.dynamics, offset);
                right.dynamics.insert(
                    0,
                    super::DynamicMark::new(id, Ticks::ZERO, super::DynamicKind::Level { level }),
                );
            }

            let new_id = right.id;
            let left = self.midi_clip_mut(id)?;
            left.notes = split_notes_left(&clip.notes, offset);
            if let Some(recipe) = &mut left.recipe {
                for voice in &mut recipe.drum_voices {
                    voice.fixed_notes = split_notes_left(&voice.fixed_notes, offset);
                }
            }
            left.bend = split_curve_left(&clip.bend, offset, ClipCurve::Bend);
            left.tension = split_curve_left(&clip.tension, offset, ClipCurve::Tension);
            for (number, points) in &mut left.controllers {
                *points = split_curve_left(points, offset, ClipCurve::Controller(*number));
            }
            left.forget_empty_curves();
            left.length = offset;
            left.loop_end = Ticks::ZERO;
            left.comments.retain(|comment| comment.at < offset);
            left.glissandi = clip
                .glissandi
                .iter()
                .filter_map(|line| line.before(offset))
                .collect();
            left.dynamics = clip
                .dynamics
                .iter()
                .filter_map(|mark| mark.before(offset))
                .collect();
            self.track_mut(track_id)?.kind.note_clips_mut()?.push(right);
            return Some(new_id);
        }

        let (track_id, clip) = self.tracks.iter().find_map(|track| {
            track
                .kind
                .as_audio()?
                .clips
                .iter()
                .find(|clip| clip.id == id)
                .map(|clip| (track.id, clip.clone()))
        })?;
        let end = clip.start + self.audio_clip_length_ticks(&clip);
        if at <= clip.start || at >= end || clip.length_frames < 2 {
            return None;
        }
        // Trimming is expressed in source frames, so the split point goes back through the tempo
        // map rather than being stored as a tick — and back through the stretch as well. A cut two
        // seconds into a clip playing at half speed falls one second into the *material*, and
        // dividing by anything else would leave the two halves overlapping or a gap between them.
        let seconds =
            self.tempo_map.ticks_to_seconds(at).0 - self.tempo_map.ticks_to_seconds(clip.start).0;
        let stretch = clip.stretch_in(&self.tempo_map);
        let frames = ((seconds * self.sample_rate / stretch).round() as u64)
            .clamp(1, clip.length_frames - 1);

        let mut right = clip.clone();
        right.id = ClipId(self.allocate_id());
        right.start = at;
        // The half that moves keeps the tempo the whole clip was stretched against. Without this
        // it would re-read the tempo at its new start, and a cut placed the far side of a tempo
        // change would come back at a different speed than the half in front of it — the audio
        // altered by an edit whose entire meaning is where the boundary goes.
        right.tempo_anchor = Some(clip.anchored_at());
        right.offset_frames = clip.offset_frames.saturating_add(frames);
        right.length_frames = clip.length_frames - frames;
        // Each fade belongs to the edge it was drawn on: the left piece keeps the fade-in, the
        // right piece keeps the fade-out, and neither inherits a fade at the cut — a fade there
        // would be an artefact the user never asked for.
        right.fade_in_frames = 0;
        right.fade_out_frames = clip.fade_out_frames.min(right.length_frames);
        right.loop_end = Ticks::ZERO;

        let new_id = right.id;
        let left = self.audio_clip_mut(id)?;
        left.length_frames = frames;
        left.loop_end = Ticks::ZERO;
        left.fade_out_frames = 0;
        left.fade_in_frames = left.fade_in_frames.min(frames);
        self.track_mut(track_id)?
            .kind
            .as_audio_mut()?
            .clips
            .push(right);
        Some(new_id)
    }

    /// Joins MIDI clips on one track into a single clip, returning its id.
    ///
    /// The earliest clip survives — its id, its name and its performance stack — and spans from
    /// the first clip's start to the furthest sounding end. Every note that was *heard* lands
    /// where it was heard: each clip contributes the notes inside its own window, a looped clip
    /// contributes every pass it played, and a gap between clips becomes rest inside the joined
    /// one. Notes a window was hiding stay hidden by being left out, because the joined window
    /// would otherwise uncover them.
    ///
    /// The curves are joined the same way, and read at every tick what the pieces read there. A
    /// curve is straight lines between its points, so a piece's last value is pinned on the tick
    /// before the piece ends and let go of where it ends, which is what the clip boundary used to
    /// do; without the pin a bend left up, or a wheel set once and never moved, would slide all
    /// the way to wherever the next piece begins. A piece laid over another takes the curve for
    /// as long as it lasts and hands it back.
    ///
    /// The joined clip carries no recipe, being text nobody composed in one piece, and loops no
    /// further than its own end. `None` when fewer than two distinct MIDI clips are named or they
    /// are not all on one track; whether the pieces *should* be joined — matching performance,
    /// matching mute — is the caller's question, and [`Self::midi_join_refusal`] is its answer.
    pub fn join_midi_clips(&mut self, ids: &[ClipId]) -> Option<ClipId> {
        let mut pieces = self.midi_join_pieces(ids)?;
        pieces.sort_by_key(|clip| (clip.start, clip.id.0));
        let first = pieces.first()?.clone();
        let start = first.start;
        let end = pieces.iter().map(MidiClip::sounding_end).max()?;
        let mut joined = MidiClip {
            notes: Vec::new(),
            bend: Vec::new(),
            tension: Vec::new(),
            controllers: BTreeMap::new(),
            glissandi: Vec::new(),
            comments: Vec::new(),
            dynamics: Vec::new(),
            recipe: None,
            length: end - start,
            length_is_explicit: true,
            loop_end: Ticks::ZERO,
            ..first.clone()
        };
        let curves: BTreeSet<ClipCurve> = pieces.iter().flat_map(MidiClip::curves).collect();
        for piece in &pieces {
            let shift = piece.start - start;
            for (pass, (offset, span)) in loop_passes(piece.length, piece.loop_end).enumerate() {
                let at = shift + offset;
                joined
                    .notes
                    .extend(
                        piece
                            .playable_notes()
                            .filter(|note| note.start < span)
                            .map(|note| Note {
                                start: note.start + at,
                                length: note.length.min(span - note.start),
                                ..note
                            }),
                    );
                for which in &curves {
                    lay_curve_pass(
                        joined.curve_mut(*which),
                        piece.curve(*which),
                        at,
                        span,
                        released_value(*which),
                    );
                }
                // A glissando is heard on every pass, so it is laid once per pass, cut where the
                // pass is, and numbered afresh in the joined clip.
                for line in &piece.glissandi {
                    let Some(heard) = line.before(span).and_then(|line| line.after(Ticks::ZERO))
                    else {
                        continue;
                    };
                    let mut laid = heard.shifted(at);
                    laid.id.0 = joined
                        .glissandi
                        .iter()
                        .map(|held| held.id.0)
                        .max()
                        .unwrap_or(0)
                        + 1;
                    joined.glissandi.push(laid);
                }
                for mark in &piece.dynamics {
                    let Some(heard) = mark.before(span).and_then(|m| m.after(Ticks::ZERO)) else {
                        continue;
                    };
                    let mut laid = heard.shifted(at);
                    laid.id = joined.next_dynamic_mark_id();
                    joined.dynamics.push(laid);
                }
                // A comment is about the text, so it is pinned once rather than once per repeat.
                // Ids are unique only within a clip, so one the joined clip already holds is
                // renumbered rather than left to collide.
                if pass == 0 {
                    for comment in &piece.comments {
                        let mut comment = comment.clone();
                        comment.at += shift;
                        if joined.comments.iter().any(|held| held.id == comment.id) {
                            let top = joined.comments.iter().map(|held| held.id.0).max();
                            comment.id.0 = top.unwrap_or(0) + 1;
                        }
                        joined.comments.push(comment);
                    }
                }
            }
        }
        joined.notes.sort_by_key(|note| (note.start, note.pitch));
        for which in &curves {
            joined.curve_mut(*which).sort_by_key(|point| point.at);
        }
        joined.forget_empty_curves();

        let track = self.track_of_clip(first.id)?;
        let clips = self.track_mut(track)?.kind.note_clips_mut()?;
        clips.retain(|clip| clip.id == first.id || !pieces.iter().any(|p| p.id == clip.id));
        let slot = clips.iter_mut().find(|clip| clip.id == first.id)?;
        *slot = joined;
        Some(first.id)
    }

    /// Why the named clips should not be joined, or `None` when they can be.
    ///
    /// Asked before [`Self::join_midi_clips`], so that a menu can leave the row out and a command
    /// can say what is wrong rather than doing something the user did not mean. A joined clip has
    /// one performance stack and one mute switch, and joining pieces that disagree on either
    /// would change what plays — which a command about *where clip boundaries are* has no
    /// business doing.
    pub fn midi_join_refusal(&self, ids: &[ClipId]) -> Option<JoinRefusal> {
        if ids.iter().any(|id| self.audio_clip(*id).is_some()) {
            return Some(JoinRefusal::Audio);
        }
        let Some(pieces) = self.midi_join_pieces(ids) else {
            let tracks: BTreeSet<_> = ids
                .iter()
                .filter_map(|id| self.track_of_clip(*id))
                .collect();
            return Some(match tracks.len() > 1 {
                true => JoinRefusal::DifferentTracks,
                false => JoinRefusal::TooFew,
            });
        };
        let first = &pieces[0];
        if pieces.iter().any(|clip| clip.muted != first.muted) {
            return Some(JoinRefusal::MixedMute);
        }
        if pieces.iter().any(|clip| {
            clip.transforms.len() != first.transforms.len()
                || clip
                    .transforms
                    .iter()
                    .zip(&first.transforms)
                    .any(|(a, b)| a.enabled != b.enabled || a.transform != b.transform)
        }) {
            return Some(JoinRefusal::DifferentTransforms);
        }
        None
    }

    /// The distinct MIDI clips named, cloned, when there are two or more and they share a track.
    fn midi_join_pieces(&self, ids: &[ClipId]) -> Option<Vec<MidiClip>> {
        let unique: BTreeSet<ClipId> = ids.iter().copied().collect();
        if unique.len() < 2 {
            return None;
        }
        let mut track = None;
        let mut pieces = Vec::with_capacity(unique.len());
        for id in unique {
            let (owner, clip) = self.midi_clip(id)?;
            if track.is_some_and(|track| track != owner) {
                return None;
            }
            track = Some(owner);
            pieces.push(clip.clone());
        }
        Some(pieces)
    }

    /// Length of an audio clip on the musical timeline, repeats not counted.
    ///
    /// A clip's trim is in source frames, so its length in ticks depends on where it sits: the
    /// same number of frames spans fewer ticks in a faster passage. A clip that *follows* the
    /// tempo spans the same ticks wherever it sits, which is what following means, and the stretch
    /// is where that comes from.
    pub fn audio_clip_length_ticks(&self, clip: &AudioClip) -> Ticks {
        audio_clip_ticks(&self.tempo_map, self.sample_rate, clip)
    }

    /// How far an audio clip reaches on the timeline, repeats included.
    pub fn audio_clip_sounding_ticks(&self, clip: &AudioClip) -> Ticks {
        sounding_length(self.audio_clip_length_ticks(clip), clip.loop_end)
    }

    /// Adds a MIDI clip to a track that holds notes — an instrument track or a singer track.
    pub fn add_midi_clip(
        &mut self,
        track_id: TrackId,
        name: impl Into<String>,
        start: Ticks,
        length: Ticks,
    ) -> Option<ClipId> {
        let id = ClipId(self.allocate_id());
        let name = name.into();
        let track = self.track_mut(track_id)?;
        let clips = track.kind.note_clips_mut()?;
        clips.push(MidiClip::new(id, name, start, length));
        Some(id)
    }

    /// Adds an audio clip referencing an already-registered source.
    pub fn add_audio_clip(
        &mut self,
        track_id: TrackId,
        source_id: SourceId,
        start: Ticks,
    ) -> Option<ClipId> {
        let source = self.audio_sources.get(&source_id)?.clone();
        let id = ClipId(self.allocate_id());
        let track = self.track_mut(track_id)?;
        let audio = track.kind.as_audio_mut()?;
        audio
            .clips
            .push(AudioClip::new(id, source.name.clone(), start, &source));
        Some(id)
    }

    /// Registers imported file metadata and returns its new id.
    ///
    /// Everything asked for here describes the *decoded* audio, which is what a caller holding a
    /// buffer has. [`AudioSource::byte_size`] describes the file instead, so it is left at 0 —
    /// which reads as "no fingerprint" — for whoever has the file on disk to fill in: importing,
    /// collecting into the project folder and finding a file that moved all write it.
    pub fn add_audio_source(
        &mut self,
        name: impl Into<String>,
        path: AssetPath,
        frame_count: u64,
        sample_rate: f64,
        channel_count: usize,
    ) -> SourceId {
        let id = SourceId(self.allocate_id());
        self.audio_sources.insert(
            id,
            AudioSource {
                id,
                name: name.into(),
                path,
                frame_count,
                sample_rate,
                channel_count,
                byte_size: 0,
                provenance: BTreeMap::new(),
            },
        );
        id
    }

    /// A MIDI clip anywhere in the project.
    pub fn midi_clip(&self, clip_id: ClipId) -> Option<(TrackId, &MidiClip)> {
        self.tracks.iter().find_map(|track| {
            track
                .kind
                .note_clips()?
                .iter()
                .find(|clip| clip.id == clip_id)
                .map(|clip| (track.id, clip))
        })
    }

    /// A MIDI clip anywhere in the project, mutably.
    pub fn midi_clip_mut(&mut self, clip_id: ClipId) -> Option<&mut MidiClip> {
        self.tracks.iter_mut().find_map(|track| {
            track
                .kind
                .note_clips_mut()?
                .iter_mut()
                .find(|clip| clip.id == clip_id)
        })
    }

    /// Restores the chronological curve order required by interpolation and scheduling.
    ///
    /// Editing commands keep this invariant themselves; this repair is for hand-written or
    /// malformed project files and belongs beside the other post-deserialization repairs.
    pub fn repair_curve_order(&mut self) -> bool {
        let mut repaired = false;
        for track in &mut self.tracks {
            let Some(clips) = track.kind.note_clips_mut() else {
                continue;
            };
            for clip in clips {
                if clip.bend.windows(2).any(|pair| pair[0].at > pair[1].at) {
                    clip.bend.sort_by_key(|point| point.at);
                    repaired = true;
                }
                if clip.tension.windows(2).any(|pair| pair[0].at > pair[1].at) {
                    clip.tension.sort_by_key(|point| point.at);
                    repaired = true;
                }
                for points in clip.controllers.values_mut() {
                    if points.windows(2).any(|pair| pair[0].at > pair[1].at) {
                        points.sort_by_key(|point| point.at);
                        repaired = true;
                    }
                }
            }
        }
        repaired
    }

    /// An audio clip anywhere in the project.
    pub fn audio_clip(&self, clip_id: ClipId) -> Option<&AudioClip> {
        self.tracks.iter().find_map(|track| {
            track
                .kind
                .as_audio()?
                .clips
                .iter()
                .find(|clip| clip.id == clip_id)
        })
    }

    /// An audio clip anywhere in the project, mutably.
    pub fn audio_clip_mut(&mut self, clip_id: ClipId) -> Option<&mut AudioClip> {
        self.tracks.iter_mut().find_map(|track| {
            track
                .kind
                .as_audio_mut()?
                .clips
                .iter_mut()
                .find(|clip| clip.id == clip_id)
        })
    }

    /// Removes a clip of either kind, returning `true` when it existed.
    pub fn remove_clip(&mut self, clip_id: ClipId) -> bool {
        for track in &mut self.tracks {
            if let Some(clips) = track.kind.note_clips_mut() {
                let before = clips.len();
                clips.retain(|clip| clip.id != clip_id);
                if clips.len() != before {
                    return true;
                }
            }
            if let Some(inner) = track.kind.as_audio_mut() {
                let before = inner.clips.len();
                inner.clips.retain(|clip| clip.id != clip_id);
                if inner.clips.len() != before {
                    return true;
                }
            }
        }
        false
    }

    /// Which track a clip of either kind sits on.
    pub fn track_of_clip(&self, clip_id: ClipId) -> Option<TrackId> {
        self.tracks
            .iter()
            .find(|track| {
                let in_notes = track
                    .kind
                    .note_clips()
                    .is_some_and(|clips| clips.iter().any(|clip| clip.id == clip_id));
                let in_audio = track
                    .kind
                    .as_audio()
                    .is_some_and(|inner| inner.clips.iter().any(|clip| clip.id == clip_id));
                in_notes || in_audio
            })
            .map(|track| track.id)
    }

    /// Moves a clip onto another track, keeping its position and its id.
    ///
    /// Only between tracks of the same kind: a block of notes has no meaning on an audio track
    /// and a reference to a decoded file has none on an instrument track. Returns `false` when
    /// the clip or the track does not exist, or when the two do not match — the caller is
    /// expected to have checked, and a silent no-op is better than a half-moved document.
    ///
    /// Moving a clip to the track it is already on succeeds and changes nothing, which is what
    /// lets a pointer drag call this on every move without special-casing the common one.
    pub fn move_clip_to_track(&mut self, clip_id: ClipId, track_id: TrackId) -> bool {
        let Some(source) = self.track_of_clip(clip_id) else {
            return false;
        };
        if source == track_id {
            return self.track(track_id).is_some();
        }
        let Some(destination) = self.track_index(track_id) else {
            return false;
        };
        let Some(origin) = self.track_index(source) else {
            return false;
        };

        // A bus holds no clips, so it is neither a source nor a destination for one. Asked here
        // rather than left to the arms below, where "not an instrument" would have counted a bus
        // as an audio track: the clip would have been taken off its own track and then found
        // nowhere to land.
        if self.tracks[origin].kind.is_bus() || self.tracks[destination].kind.is_bus() {
            return false;
        }
        if self.tracks[origin].kind.is_drum() != self.tracks[destination].kind.is_drum() {
            return false;
        }

        // Taken out only once the destination is known to accept it, so a refused move leaves the
        // document exactly as it was rather than losing the clip. "Holds notes" rather than "is
        // an instrument track" on both sides, so a melody moves freely between an instrument
        // track and a singer track: the notes are the same material, and any lyrics on them
        // simply travel along.
        match (
            self.tracks[origin].kind.holds_notes(),
            self.tracks[destination].kind.holds_notes(),
        ) {
            (true, true) => {
                let Some(clips) = self.tracks[origin].kind.note_clips_mut() else {
                    return false;
                };
                let Some(at) = clips.iter().position(|clip| clip.id == clip_id) else {
                    return false;
                };
                let clip = clips.remove(at);
                if let Some(clips) = self.tracks[destination].kind.note_clips_mut() {
                    clips.push(clip);
                    clips.sort_by_key(|clip| clip.start);
                }
                true
            }
            (false, false) => {
                let Some(inner) = self.tracks[origin].kind.as_audio_mut() else {
                    return false;
                };
                let Some(at) = inner.clips.iter().position(|clip| clip.id == clip_id) else {
                    return false;
                };
                let clip = inner.clips.remove(at);
                if let Some(inner) = self.tracks[destination].kind.as_audio_mut() {
                    inner.clips.push(clip);
                    inner.clips.sort_by_key(|clip| clip.start);
                }
                true
            }
            _ => false,
        }
    }
}

/// How long `clip` is on the timeline, one pass, stretch included.
///
/// The one reading of an audio clip's length. It is not the stored frame count: a clip that
/// follows the tempo plays more of them or fewer, and a lane that measured the field while the
/// renderer measured the stretch would draw a clip that ends somewhere it does not.
pub(super) fn audio_clip_ticks(tempo_map: &TempoMap, sample_rate: f64, clip: &AudioClip) -> Ticks {
    let played = clip.played_frames_in(tempo_map);
    audio_length_ticks(tempo_map, sample_rate, clip.start, played)
}

/// Length of `length_frames` frames of output, placed at `start`, measured in ticks.
pub(super) fn audio_length_ticks(
    tempo_map: &TempoMap,
    sample_rate: f64,
    start: Ticks,
    length_frames: u64,
) -> Ticks {
    let rate = sample_rate.max(1.0);
    let start_seconds = tempo_map.ticks_to_seconds(start).0;
    let end_seconds = start_seconds + length_frames as f64 / rate;
    tempo_map.seconds_to_ticks(crate::time::Seconds(end_seconds)) - start
}
/// Why a set of clips cannot become one, as [`Project::midi_join_refusal`] answers it.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum JoinRefusal {
    /// Fewer than two clips were named, or some of them do not exist.
    TooFew,
    /// An audio clip was among them. Joining audio means writing a new file, which a document
    /// edit does not do.
    Audio,
    /// They are not all on one track.
    DifferentTracks,
    /// Some are muted and some are not, so the joined clip could not play what they played.
    MixedMute,
    /// Their performance stacks differ, and a clip has only one.
    DifferentTransforms,
}

/// What a curve reads where nothing has been written: what [`MidiClip::sounding_curve_events`]
/// lets go to at a clip's end. The channel volume rests at full rather than at silence, and
/// brightness at the middle, where a sound plays as it was recorded.
/// The value a clip releases this MIDI curve to when its phrase ends.
pub fn released_value(which: ClipCurve) -> f32 {
    match which {
        ClipCurve::Controller(7) => 1.0,
        ClipCurve::BRIGHTNESS => 0.5,
        _ => 0.0,
    }
}

/// Lays one pass of a piece's curve into the lane of the clip it is being joined into.
///
/// `at` is where the pass begins in the joined clip and `span` how long it lasts. What the lane
/// reads afterwards is what was heard: `points` from `at` to the end of the pass, `released` from
/// there on, and whatever the lane already held everywhere else. A pass that wrote nothing sends
/// nothing, so it leaves the lane as it found it, and an earlier piece it lies over is heard
/// through it.
///
/// The lane stays in time order, which is what lets the next pass read it with [`curve_at`].
fn lay_curve_pass(
    lane: &mut Vec<CurvePoint>,
    points: &[CurvePoint],
    at: Ticks,
    span: Ticks,
    released: f32,
) {
    if points.is_empty() {
        // The first thing a lane holds is held backwards to the clip's start, so a silent piece
        // in front of a written one has to say that it rested.
        if lane.is_empty() {
            lane.push(CurvePoint {
                at,
                value: released,
            });
        }
        return;
    }
    let end = at + span;
    let tick = Ticks(1);
    let before = std::mem::take(lane);
    // A piece this one lies over, and that outlasts it, takes the curve back where this one ends.
    let resumed = before
        .iter()
        .any(|point| point.at >= end)
        .then(|| curve_at(&before, end));
    lane.extend(before.iter().copied().filter(|point| point.at < at));
    let opening = CurvePoint {
        at,
        value: curve_at(points, Ticks::ZERO),
    };
    let held = CurvePoint {
        at: at - tick,
        value: curve_at(&before, at - tick),
    };
    pin_curve(lane, held, opening);
    lane.push(opening);
    lane.extend(
        points
            .iter()
            .filter(|point| point.at > Ticks::ZERO && point.at < span)
            .map(|point| CurvePoint {
                at: point.at + at,
                ..*point
            }),
    );
    let closing = CurvePoint {
        at: end,
        value: resumed.unwrap_or(released),
    };
    let held = CurvePoint {
        at: end - tick,
        value: curve_at(points, span - tick),
    };
    pin_curve(lane, held, closing);
    // A lane already resting where it would be let go to needs no point to say so.
    if resumed.is_some() || lane.last().is_some_and(|last| last.value != closing.value) {
        lane.push(closing);
    }
    lane.extend(before.into_iter().filter(|point| point.at > end));
}

/// Adds `held` to a lane about to continue with `next`, unless the straight line from the lane's
/// last point to `next` passes through it already.
///
/// What keeps a value where it was until the tick before something else takes over: without the
/// point the two would be joined by a slope nobody drew.
fn pin_curve(lane: &mut Vec<CurvePoint>, held: CurvePoint, next: CurvePoint) {
    let Some(last) = lane.last().copied() else {
        return;
    };
    if held.at <= last.at {
        return;
    }
    if (curve_at(&[last, next], held.at) - held.value).abs() > 1.0e-6 {
        lane.push(held);
    }
}

/// The notes left of a split at `offset`, clip-relative.
///
/// A note straddling the cut is truncated rather than dropped: the split is a timeline edit,
/// and losing the sounding half of a held note is not what anyone means by it.
fn split_notes_left(notes: &[Note], offset: Ticks) -> Vec<Note> {
    notes
        .iter()
        .filter(|note| note.start < offset)
        .map(|note| Note {
            length: (offset - note.start).min(note.length),
            ..note.clone()
        })
        .collect()
}

/// The curve before a split, still relative to the left clip's unchanged start.
///
/// The points before the cut, and the curve's value *at* the cut when it was still going
/// somewhere: a slope that crosses the cut is kept up to it, where the points alone would
/// leave the left piece flat from the last one it kept. A curve that only begins after the cut
/// was held backwards over the left piece at its first value, and still is.
fn split_curve_left(points: &[CurvePoint], offset: Ticks, which: ClipCurve) -> Vec<CurvePoint> {
    let mut left: Vec<CurvePoint> = points
        .iter()
        .copied()
        .filter(|point| point.at < offset)
        .collect();
    let goes_on = points.iter().any(|point| point.at >= offset);
    if left.is_empty() {
        let held = curve_at(points, Ticks::ZERO);
        if goes_on && held != released_value(which) {
            left.push(CurvePoint {
                at: Ticks::ZERO,
                value: held,
            });
        }
    } else if goes_on {
        left.push(CurvePoint {
            at: offset,
            value: curve_at(points, offset),
        });
    }
    left
}

/// The curve at and after a split, rebased onto the right clip's new start.
///
/// The points from the cut on, opened with the value the curve had reached there when anything
/// was drawn before it: the right piece begins where the whole clip was, on a slope or on a
/// value set once and held, where the points alone would start it flat at its first point or
/// with nothing at all.
fn split_curve_right(points: &[CurvePoint], offset: Ticks, which: ClipCurve) -> Vec<CurvePoint> {
    let mut right: Vec<CurvePoint> = points
        .iter()
        .copied()
        .filter(|point| point.at >= offset)
        .map(|point| CurvePoint {
            at: point.at - offset,
            ..point
        })
        .collect();
    let drawn_before = points.iter().any(|point| point.at < offset);
    let opens_at_the_cut = right.first().is_some_and(|point| point.at == Ticks::ZERO);
    if drawn_before && !opens_at_the_cut {
        let reached = curve_at(points, offset);
        if !right.is_empty() || reached != released_value(which) {
            right.insert(
                0,
                CurvePoint {
                    at: Ticks::ZERO,
                    value: reached,
                },
            );
        }
    }
    right
}

/// The notes of a clip whose front has been trimmed by `by`, rebased onto the new start.
///
/// The same rule a split's right half follows, and the same function would do — this one exists
/// so the name says what the caller means. A note the trim runs through keeps its sounding half
/// rather than vanishing, and one entirely before the new start is gone: that is what trimming
/// the front of a region is, and undo is what puts it back.
pub fn notes_trimmed_from_front(notes: &[Note], by: Ticks) -> Vec<Note> {
    split_notes_right(notes, by)
}

/// One number naming exactly these notes, for telling a text apart from an edit of it.
///
/// What a [`ClipRecipe`](super::ClipRecipe) stores as its
/// [`text_digest`](super::ClipRecipe::text_digest): the composer digests what it wrote, and a
/// clip whose notes no longer answer with the same number has been edited by hand since — which
/// is worth a warning before a regenerate replaces the edits. FNV-1a over every field of every
/// note, order-sensitive, exact: velocities go in as their bit patterns, because an edit undone
/// restores exactly the bits it moved and must read as no edit at all.
///
/// Never zero. Zero is the value a file from before this field reads as, and it means "nobody
/// digested this text", not "this text digests to nothing".
pub fn notes_digest(notes: &[Note]) -> u64 {
    const OFFSET: u64 = 0xcbf2_9ce4_8422_2325;
    const PRIME: u64 = 0x0000_0100_0000_01b3;
    let mut digest = OFFSET;
    let mut mix = |value: u64| {
        digest ^= value;
        digest = digest.wrapping_mul(PRIME);
    };
    for note in notes {
        mix(u64::from(note.pitch));
        mix(u64::from(note.velocity.to_bits()));
        mix(note.start.raw() as u64);
        mix(note.length.raw() as u64);
        // Length-prefixed, so a lyric ending where the next begins cannot alias a shifted pair.
        mix(note.lyric.len() as u64);
        for byte in note.lyric.bytes() {
            mix(u64::from(byte));
        }
        mix(note.phonemes.len() as u64);
        for phoneme in &note.phonemes {
            mix(phoneme.len() as u64);
            for byte in phoneme.bytes() {
                mix(u64::from(byte));
            }
        }
        mix(note.phoneme_seconds.len() as u64);
        for seconds in &note.phoneme_seconds {
            mix(seconds.to_bits());
        }
        match note.scoop {
            Some(scoop) => {
                mix(1);
                mix(u64::from(scoop.depth.to_bits()));
                mix(scoop.seconds.to_bits());
            }
            None => mix(0),
        }
        match note.fall {
            Some(fall) => {
                mix(1);
                mix(u64::from(fall.depth.to_bits()));
                mix(fall.seconds.to_bits());
            }
            None => mix(0),
        }
        match note.vibrato {
            Some(vibrato) => {
                mix(1);
                mix(u64::from(vibrato.depth.to_bits()));
                mix(u64::from(vibrato.rate.to_bits()));
                mix(vibrato.delay.to_bits());
                mix(vibrato.fade_in.to_bits());
            }
            None => mix(0),
        }
        // Keep pre-kit digests unchanged for ordinary notes in existing projects.
        if !note.drum_voice.is_empty() {
            mix(0x6472_756d);
            mix(note.drum_voice.len() as u64);
            for byte in note.drum_voice.bytes() {
                mix(u64::from(byte));
            }
        }
    }
    digest.max(1)
}

/// The notes right of a split at `offset`, rebased so they are relative to the new clip.
fn split_notes_right(notes: &[Note], offset: Ticks) -> Vec<Note> {
    notes
        .iter()
        .filter(|note| note.end() > offset)
        .map(|note| {
            let start = note.start.max(offset);
            Note {
                start: start - offset,
                length: note.end() - start,
                ..note.clone()
            }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::project::fixtures::demo_project;
    use crate::time::TICKS_PER_QUARTER;

    #[test]
    fn controller_curves_round_trip_inside_every_tagged_note_track() {
        let mut project = Project::new("Controllers", 48_000.0);
        for track in [
            project.add_instrument_track("Lead", "lead"),
            project.add_drum_track("Kit", "kit"),
            project.add_singer_track("Voice", "voice"),
        ] {
            let clip = project
                .add_midi_clip(track, "Curves", Ticks::ZERO, Ticks::QUARTER)
                .unwrap();
            let clip = project.midi_clip_mut(clip).unwrap();
            for controller in [0, 64, 127] {
                clip.controllers.insert(
                    controller,
                    vec![CurvePoint {
                        at: Ticks(13),
                        value: 0.73125,
                    }],
                );
            }
            let text = serde_json::to_string(clip).unwrap();
            assert_eq!(serde_json::from_str::<MidiClip>(&text).unwrap(), *clip);
        }
        let text = serde_json::to_string(&project).unwrap();
        assert_eq!(serde_json::from_str::<Project>(&text).unwrap(), project);
        let value = serde_json::to_value(&project).unwrap();
        assert_eq!(serde_json::from_value::<Project>(value).unwrap(), project);
    }

    #[test]
    fn curve_order_from_an_untrusted_document_is_repaired() {
        let mut project = Project::new("curves", 48_000.0);
        let track = project.add_instrument_track("Lead", "auris.synth.chiptune");
        let clip = project
            .add_midi_clip(track, "bend", Ticks::ZERO, Ticks::QUARTER)
            .unwrap();
        let midi = project.midi_clip_mut(clip).unwrap();
        midi.bend = vec![
            CurvePoint {
                at: Ticks(960),
                value: 2.0,
            },
            CurvePoint {
                at: Ticks(480),
                value: 0.0,
            },
        ];

        assert!(project.repair_curve_order());
        let midi = project.midi_clip(clip).unwrap().1;
        assert_eq!(midi.bend[0].at, Ticks(480));
        assert!((midi.curve_at(ClipCurve::Bend, Ticks(700)) - 0.916_666_7).abs() < 1e-5);
        assert!(!project.repair_curve_order());
    }

    #[test]
    fn splitting_a_corrupt_audio_offset_saturates_instead_of_wrapping() {
        let mut project = Project::new("split", 48_000.0);
        // Below the supported range on purpose: one frame per tick keeps the split arithmetic
        // readable, and nothing here builds a graph.
        project.sample_rate = 960.0;
        let track = project.add_audio_track("Audio");
        let source =
            project.add_audio_source("tone", AssetPath::external("tone.wav"), 100, 960.0, 1);
        let clip = project.add_audio_clip(track, source, Ticks::ZERO).unwrap();
        project.audio_clip_mut(clip).unwrap().offset_frames = u64::MAX - 10;

        let right = project.split_clip(clip, Ticks(100)).unwrap();

        assert_eq!(project.audio_clip(right).unwrap().offset_frames, u64::MAX);
    }

    #[test]
    fn the_note_digest_includes_phoneme_timing_and_every_ornament() {
        let note = Note::new(60, Ticks::ZERO, Ticks::QUARTER);
        let baseline = notes_digest(std::slice::from_ref(&note));

        let variants = [
            Note {
                phoneme_seconds: vec![0.1],
                ..note.clone()
            },
            Note {
                scoop: Some(Scoop::default()),
                ..note.clone()
            },
            Note {
                fall: Some(Fall::default()),
                ..note.clone()
            },
            Note {
                vibrato: Some(Vibrato::default()),
                ..note
            },
        ];

        for changed in variants {
            assert_ne!(notes_digest(&[changed]), baseline);
        }
    }

    #[test]
    fn a_clip_that_follows_the_tempo_keeps_its_bars_and_one_that_does_not_keeps_its_seconds() {
        // Four seconds of audio recorded at 120, in a project running at 120: two bars either
        // way. At 60 those two bars are eight seconds long, and following the tempo is exactly
        // the claim that the clip still covers them.
        let mut project = Project::new("stretch", 48_000.0);
        project.tempo_map = TempoMap::constant(120.0);
        let track = project.add_audio_track("Audio");
        let source = project.add_audio_source(
            "loop",
            AssetPath::inside("Audio/loop.wav"),
            192_000,
            48_000.0,
            2,
        );
        let clip = project
            .add_audio_clip(track, source, Ticks::ZERO)
            .expect("a clip");
        let at_120 = project.audio_clip_length_ticks(project.audio_clip(clip).expect("the clip"));

        let audio = project.audio_clip_mut(clip).expect("the clip");
        audio.source_bpm = Some(120.0);
        audio.follows_tempo = true;
        project.tempo_map = TempoMap::constant(60.0);

        let audio = project.audio_clip(clip).expect("the clip");
        assert_eq!(audio.stretch_in(&project.tempo_map), 2.0, "half the tempo");
        assert_eq!(audio.played_frames(60.0), 384_000, "twice the frames");
        assert_eq!(
            project.audio_clip_length_ticks(audio),
            at_120,
            "the clip should still cover the same two bars"
        );

        // The same clip with the switch off keeps its seconds instead, and therefore covers half
        // as many bars as it used to.
        project
            .audio_clip_mut(clip)
            .expect("the clip")
            .follows_tempo = false;
        let audio = project.audio_clip(clip).expect("the clip");
        assert_eq!(audio.stretch_in(&project.tempo_map), 1.0);
        assert_eq!(
            project.audio_clip_length_ticks(audio),
            Ticks(at_120.raw() / 2),
            "unstretched audio covers fewer bars at half the tempo"
        );

        // And a clip that has never been told its own tempo cannot follow one, whatever the
        // switch says: there is nothing to work a stretch out from.
        let audio = project.audio_clip_mut(clip).expect("the clip");
        audio.follows_tempo = true;
        audio.source_bpm = None;
        let audio = project.audio_clip(clip).expect("the clip");
        assert_eq!(audio.stretch_in(&project.tempo_map), 1.0);
    }

    #[test]
    fn a_stretch_is_rounded_so_that_the_copy_it_names_can_be_found_again() {
        // The stretched audio is cached under this number. Two readings of the same stretch have
        // to produce the same bits or the renderer looks up a copy nobody made.
        assert_eq!(quantised_stretch(1.0 / 3.0), 0.333);
        assert_eq!(stretch_key(1.0 / 3.0), 333);
        assert_eq!(stretch_key(1.0), UNSTRETCHED);
        // Out of range is clamped rather than obeyed: the buffer is allocated from it.
        assert_eq!(quantised_stretch(100.0), MAX_STRETCH);
        assert_eq!(quantised_stretch(0.0), MIN_STRETCH);
        assert_eq!(quantised_stretch(f64::NAN), 1.0);
    }

    #[test]
    fn the_bank_keeps_a_stretched_copy_beside_the_source_and_drops_it_with_it() {
        let mut bank = AudioSourceBank::new();
        let source = SourceId(1);
        bank.insert(source, Arc::new(AudioBuffer::new(2, 100, 48_000.0)));
        bank.insert_stretched(source, 1_500, Arc::new(AudioBuffer::new(2, 150, 48_000.0)));

        assert_eq!(
            bank.stretched(source, 1_500).map(|b| b.frame_count()),
            Some(150)
        );
        // The source itself is what "not stretched" means, rather than a second copy of it.
        assert_eq!(
            bank.stretched(source, UNSTRETCHED).map(|b| b.frame_count()),
            Some(100)
        );
        bank.insert_stretched(
            source,
            UNSTRETCHED,
            Arc::new(AudioBuffer::new(2, 7, 48_000.0)),
        );
        assert_eq!(bank.stretches().count(), 1, "the source was copied");

        bank.retain_stretched(&|_, key| key == 1_500);
        assert!(bank.stretched(source, 1_500).is_some());
        bank.remove(source);
        assert!(
            bank.stretched(source, 1_500).is_none(),
            "a stretched copy outlived the audio it was made from"
        );
    }

    #[test]
    fn a_clip_lists_the_curves_it_has_and_forgets_the_ones_it_is_left_with() {
        let mut clip = MidiClip::new(ClipId(1), "part", Ticks::ZERO, Ticks(TICKS_PER_QUARTER));
        assert_eq!(clip.curves().count(), 0, "a fresh clip carries none");

        // Drawing the first point on a lane is what creates it.
        let point = CurvePoint {
            at: Ticks::ZERO,
            value: 0.5,
        };
        clip.curve_mut(ClipCurve::Controller(11)).push(point);
        clip.curve_mut(ClipCurve::MODULATION).push(point);
        clip.curve_mut(ClipCurve::Bend).push(point);
        assert_eq!(
            clip.curves().collect::<Vec<_>>(),
            vec![
                ClipCurve::Bend,
                ClipCurve::Controller(1),
                ClipCurve::Controller(11)
            ],
            "the bend first, then the controllers in number order"
        );
        assert_eq!(clip.curve(ClipCurve::Controller(11)), &[point]);
        // One nobody has drawn on reads as empty rather than as anything at all.
        assert!(clip.curve(ClipCurve::Controller(64)).is_empty());

        // Asking about a lane must not leave it behind — a strip of nothing would be saved into
        // the file and written back out to a MIDI export as a controller that says nothing.
        assert!(
            !clip.controllers.contains_key(&64),
            "reading a curve created it"
        );
        clip.curve_mut(ClipCurve::Controller(11)).clear();
        clip.forget_empty_curves();
        assert_eq!(
            clip.curves().collect::<Vec<_>>(),
            vec![ClipCurve::Bend, ClipCurve::Controller(1)],
            "an emptied lane is gone"
        );
    }

    #[test]
    fn a_clip_moves_to_another_track_of_its_own_kind() {
        let mut project = demo_project();
        let clip = project.tracks[0].kind.as_instrument().unwrap().clips[0].id;
        let source = project.tracks[0].id;
        let destination = project.add_instrument_track("Second", "auris.synth.pulse");

        assert!(project.move_clip_to_track(clip, destination));
        assert_eq!(project.track_of_clip(clip), Some(destination));
        assert!(
            project
                .track(source)
                .unwrap()
                .kind
                .as_instrument()
                .unwrap()
                .clips
                .is_empty(),
            "the clip is still on the track it left"
        );
        // Its id, position and contents survive: this is a move, not a copy and a delete.
        let moved = project.midi_clip(clip).unwrap().1;
        assert_eq!(moved.start, Ticks::ZERO);
        assert_eq!(moved.notes.len(), 2);
    }

    #[test]
    fn a_clip_cannot_move_to_a_track_of_the_other_kind() {
        // A block of notes has no meaning on an audio track. Refusing has to leave the document
        // exactly as it was rather than losing the clip on the way across.
        let mut project = demo_project();
        let clip = project.tracks[0].kind.as_instrument().unwrap().clips[0].id;
        let audio = project.add_audio_track("Sample");
        let before = project.clone();

        assert!(!project.move_clip_to_track(clip, audio));
        assert_eq!(project, before, "a refused move changed the document");
    }

    #[test]
    fn moving_a_clip_to_the_track_it_is_on_succeeds_and_changes_nothing() {
        // A pointer drag asks for this on most of its moves, so it must not be an error.
        let mut project = demo_project();
        let clip = project.tracks[0].kind.as_instrument().unwrap().clips[0].id;
        let track = project.tracks[0].id;
        let before = project.clone();

        assert!(project.move_clip_to_track(clip, track));
        assert_eq!(project, before);
    }

    #[test]
    fn moving_a_clip_that_does_not_exist_is_refused() {
        let mut project = demo_project();
        let track = project.tracks[0].id;
        assert!(!project.move_clip_to_track(ClipId(9_999), track));
        assert!(!project.move_clip_to_track(ClipId(9_999), TrackId(9_999)));
    }

    #[test]
    fn a_moved_clip_lands_in_timeline_order() {
        // The lanes are drawn from the clip list in order, so an arrival at the end of it would
        // paint over whatever it overlaps rather than under.
        let mut project = demo_project();
        let first = project.tracks[0].kind.as_instrument().unwrap().clips[0].id;
        let destination = project.add_instrument_track("Second", "auris.synth.pulse");
        project
            .add_midi_clip(destination, "Later", Ticks::from_beats(8.0), Ticks::QUARTER)
            .unwrap();

        assert!(project.move_clip_to_track(first, destination));
        let starts: Vec<Ticks> = project
            .track(destination)
            .unwrap()
            .kind
            .as_instrument()
            .unwrap()
            .clips
            .iter()
            .map(|clip| clip.start)
            .collect();
        assert_eq!(starts, vec![Ticks::ZERO, Ticks::from_beats(8.0)]);
    }

    #[test]
    fn a_clip_cannot_be_moved_onto_a_bus() {
        // A bus holds no clips. Refusing has to happen before the clip leaves its own track:
        // "not an instrument track" once counted a bus as an audio track, and the clip was taken
        // off one track and then found nowhere to land.
        let mut project = Project::new("Bus", 48_000.0);
        let audio = project.add_audio_track("Sample");
        let source =
            project.add_audio_source("s", AssetPath::inside("Audio/s.wav"), 1_000, 48_000.0, 1);
        let clip = project.add_audio_clip(audio, source, Ticks::ZERO).unwrap();
        let bus = project.add_bus_track("Bus");

        assert!(!project.move_clip_to_track(clip, bus));
        assert_eq!(project.track_of_clip(clip), Some(audio));
    }

    #[test]
    fn a_clip_that_does_not_repeat_is_exactly_one_pass() {
        // The property the whole feature rests on: every reader walks `loop_passes` without
        // asking whether looping is on, so the unlooped case has to come out unchanged.
        let bar = Ticks::from_beats(4.0);
        assert_eq!(
            loop_passes(bar, Ticks::ZERO).collect::<Vec<_>>(),
            vec![(Ticks::ZERO, bar)]
        );
        // A loop end inside the clip is not a loop, and neither is one exactly on its end.
        assert_eq!(loop_passes(bar, Ticks::QUARTER).count(), 1);
        assert_eq!(loop_passes(bar, bar).count(), 1);
        // A length of nothing would divide by nothing. A tick per pass, not an endless one.
        assert_eq!(loop_passes(Ticks::ZERO, Ticks(3)).count(), 3);
        assert_eq!(loop_passes(Ticks::ZERO, Ticks::ZERO).count(), 1);
    }

    #[test]
    fn a_corrupt_loop_end_cannot_build_an_unbounded_schedule() {
        assert_eq!(
            loop_passes(Ticks(1), Ticks(i64::MAX)).count(),
            MAX_LOOP_PASSES
        );
    }

    #[test]
    fn discovering_the_end_of_a_huge_partial_loop_does_not_overflow() {
        let content = Ticks(i64::MAX / 2 + 1);
        assert_eq!(
            loop_passes(content, Ticks(i64::MAX)).collect::<Vec<_>>(),
            vec![
                (Ticks::ZERO, content),
                (content, Ticks(i64::MAX - content.raw())),
            ]
        );
    }

    #[test]
    fn repeated_notes_over_the_expansion_budget_are_rejected_before_iteration() {
        let mut clip = MidiClip::new(ClipId(7), "hostile", Ticks::ZERO, Ticks(1));
        clip.notes = (0..1_000)
            .map(|_| Note::new(60, Ticks::ZERO, Ticks(1)))
            .collect();
        clip.loop_end = Ticks(501);

        let error = clip
            .looped_note_instances()
            .expect_err("501,000 note instances must exceed the schedule budget");
        assert!(error.to_string().contains("reduce its notes or repeats"));
    }

    #[test]
    fn independent_drum_voice_transforms_are_not_multiplied_into_each_other() {
        let length = Ticks::from_beats(4.0);
        let mut clip = MidiClip::new(ClipId(8), "kit", Ticks::ZERO, length);
        for index in 0..100 {
            let mut note = Note::new(36 + index % 2, Ticks::ZERO, Ticks::QUARTER);
            note.drum_voice = if index % 2 == 0 { "kick" } else { "snare" }.into();
            clip.notes.push(note);
        }
        clip.set_transforms(["kick", "snare"].into_iter().map(|voice| {
            crate::NoteTransform::ForDrumVoice {
                voice: voice.into(),
                transforms: vec![crate::NoteTransform::Ghost {
                    settings: crate::GhostNotes {
                        density: 1.0,
                        velocity: 0.3,
                        pattern: crate::GhostPattern::Sixteenths,
                        preserve_rests: false,
                        ..crate::GhostNotes::default()
                    },
                }],
            }
        }));
        clip.loop_end = length * 20;

        assert!(clip.looped_note_instances().is_ok());
    }

    #[test]
    fn individually_safe_clips_remain_a_valid_large_project_together() {
        let mut project = Project::new("aggregate", 48_000.0);
        let track = project.add_instrument_track("Dense", "x");
        for index in 0..6 {
            let id = project
                .add_midi_clip(track, format!("part {index}"), Ticks(index), Ticks(1))
                .expect("instrument tracks accept MIDI clips");
            let clip = project.midi_clip_mut(id).expect("the new clip exists");
            clip.notes = (0..1_000)
                .map(|_| Note::new(60, Ticks::ZERO, Ticks(1)))
                .collect();
            clip.loop_end = Ticks(400);
            assert_eq!(clip.looped_note_instances().unwrap(), 400_000);
        }

        assert!(project.validate_loop_expansion().is_ok());
    }

    #[test]
    fn individually_safe_audio_loops_remain_a_valid_large_project_together() {
        let mut project = Project::new("aggregate audio", 48_000.0);
        let track = project.add_audio_track("Loops");
        let source = project.add_audio_source(
            "one frame",
            AssetPath::inside("Audio/one.wav"),
            1,
            48_000.0,
            2,
        );
        for _ in 0..7 {
            let id = project
                .add_audio_clip(track, source, Ticks::ZERO)
                .expect("audio tracks accept audio clips");
            project.audio_clip_mut(id).unwrap().loop_end = Ticks(MAX_LOOP_PASSES as i64);
        }

        assert!(project.validate_loop_expansion().is_ok());
    }

    #[test]
    fn the_last_pass_is_cut_wherever_the_loop_ends() {
        // A loop is a length rather than a count, which is what makes dragging its edge
        // continuous — so two and a half passes is a real answer, not a rounding error.
        let bar = Ticks::from_beats(4.0);
        let passes: Vec<_> = loop_passes(bar, bar * 2 + Ticks::from_beats(2.0)).collect();
        assert_eq!(
            passes,
            vec![
                (Ticks::ZERO, bar),
                (bar, bar),
                (bar * 2, Ticks::from_beats(2.0)),
            ]
        );
        assert_eq!(sounding_length(bar, bar * 3), bar * 3);
        assert_eq!(
            sounding_length(bar, Ticks::ZERO),
            bar,
            "not shorter than it"
        );
    }

    #[test]
    fn a_looped_clip_says_its_notes_again_and_cuts_the_half_pass() {
        let mut clip = MidiClip::new(
            ClipId(1),
            "riff",
            Ticks::from_beats(8.0),
            Ticks::QUARTER * 2,
        );
        clip.notes.push(Note::new(60, Ticks::ZERO, Ticks::QUARTER));
        clip.notes
            .push(Note::new(64, Ticks::QUARTER, Ticks::QUARTER));
        // Two and a half passes: five notes, the last of which is the first note of pass three.
        clip.loop_end = Ticks::QUARTER * 5;

        assert!(clip.is_looped());
        assert_eq!(clip.sounding_length(), Ticks::QUARTER * 5);
        assert_eq!(
            clip.sounding_end(),
            Ticks::from_beats(8.0) + Ticks::QUARTER * 5
        );
        let sounding: Vec<(u8, Ticks)> = clip
            .sounding_notes(120.0)
            .map(|note| (note.pitch, note.start))
            .collect();
        assert_eq!(
            sounding,
            vec![
                (60, Ticks::ZERO),
                (64, Ticks::QUARTER),
                (60, Ticks::QUARTER * 2),
                (64, Ticks::QUARTER * 3),
                (60, Ticks::QUARTER * 4),
            ]
        );
        // Positions stay relative to the clip, as `playable_notes` leaves them: only the caller
        // knows whether it wants them on the timeline.
        assert!(
            sounding
                .iter()
                .all(|(_, start)| *start < Ticks::QUARTER * 5)
        );

        // And with looping off it is exactly `playable_notes` again.
        clip.loop_end = Ticks::ZERO;
        assert_eq!(
            clip.sounding_notes(120.0).collect::<Vec<_>>(),
            clip.playable_notes().collect::<Vec<_>>()
        );
    }

    #[test]
    fn a_note_the_loop_cuts_through_is_shortened_rather_than_dropped() {
        // The rule the clip's own length already follows for its last note, applied to the cut
        // the loop makes. A held note vanishing at the loop end would be a hole in the sound.
        let mut clip = MidiClip::new(ClipId(1), "held", Ticks::ZERO, Ticks::QUARTER * 4);
        clip.notes
            .push(Note::new(60, Ticks::ZERO, Ticks::QUARTER * 4));
        clip.loop_end = Ticks::QUARTER * 6;

        let lengths: Vec<Ticks> = clip.sounding_notes(120.0).map(|note| note.length).collect();
        assert_eq!(lengths, vec![Ticks::QUARTER * 4, Ticks::QUARTER * 2]);
    }

    #[test]
    fn a_transform_is_heard_but_never_written() {
        // The whole point of the stack: playback and export move, the text does not.
        let mut clip = MidiClip::new(ClipId(1), "swung", Ticks::ZERO, Ticks::QUARTER * 4);
        clip.notes.push(Note::new(60, Ticks(480), Ticks(240)));
        clip.push_transform(crate::NoteTransform::Swing {
            percent: 67,
            subdivision: crate::Subdivision::Eighth,
        });
        let heard: Vec<Ticks> = clip.sounding_notes(120.0).map(|note| note.start).collect();
        assert_eq!(heard, vec![Ticks(643)]);
        assert_eq!(clip.notes[0].start, Ticks(480), "the text moved");
    }

    #[test]
    fn a_looped_clip_wobbles_differently_on_every_pass() {
        // What baking a humanisation can never do: the same bar, repeated, is loose in a new
        // way each time around because the pass is part of the stream's name.
        let bar = Ticks::from_beats(4.0);
        let mut clip = MidiClip::new(ClipId(1), "loose", Ticks::ZERO, bar);
        clip.notes.push(Note::new(60, Ticks(480), Ticks(240)));
        clip.loop_end = bar * 4;
        clip.push_transform(crate::NoteTransform::Expression {
            settings: crate::Expression {
                timing: 1.0,
                velocity: 1.0,
                seed: 5,
                ..crate::Expression::default()
            },
        });
        let mut in_pass: Vec<Ticks> = clip
            .sounding_notes(120.0)
            .enumerate()
            .map(|(pass, note)| note.start - bar * pass as i64)
            .collect();
        assert_eq!(in_pass.len(), 4);
        in_pass.sort();
        in_pass.dedup();
        assert!(in_pass.len() > 1, "every pass repeated the same accident");
    }

    #[test]
    fn turning_a_loop_on_reaches_the_next_clip_or_doubles() {
        let bar = Ticks::from_beats(4.0);
        // Out to the neighbour, filling the gap in front of the phrase.
        assert_eq!(default_loop_end(bar, bar, Some(bar * 5)), bar * 4);
        // Nothing in front: one extra pass, which invents no length nobody chose.
        assert_eq!(default_loop_end(bar, bar, None), bar * 2);
        // A neighbour too close to fit a pass is no gap at all — a loop shorter than the clip
        // is not a loop, and would read as a trim.
        assert_eq!(default_loop_end(bar, bar, Some(bar * 2)), bar * 2);
        assert_eq!(default_loop_end(bar, bar, Some(bar)), bar * 2);
    }

    #[test]
    fn splitting_a_looped_clip_leaves_neither_half_looped() {
        let mut project = demo_project();
        let clip = project.tracks[0].kind.as_instrument().unwrap().clips[0].id;
        project.midi_clip_mut(clip).unwrap().loop_end = Ticks::from_beats(16.0);

        let right = project.split_clip(clip, Ticks::from_beats(2.0)).unwrap();
        assert!(!project.midi_clip(clip).unwrap().1.is_looped());
        assert!(!project.midi_clip(right).unwrap().1.is_looped());
    }

    #[test]
    fn a_duplicate_lands_past_the_repeats_rather_than_on_them() {
        let mut project = demo_project();
        let original = project.tracks[0].kind.as_instrument().unwrap().clips[0].id;
        project.midi_clip_mut(original).unwrap().loop_end = Ticks::from_beats(16.0);
        let start = project.midi_clip(original).unwrap().1.start;

        let copy = project.duplicate_clip(original).unwrap();
        assert_eq!(
            project.midi_clip(copy).unwrap().1.start,
            start + Ticks::from_beats(16.0)
        );
    }

    #[test]
    fn clip_length_grows_to_fit_notes() {
        let mut clip = MidiClip::new(ClipId(1), "c", Ticks::ZERO, Ticks::QUARTER);
        clip.notes
            .push(Note::new(60, Ticks::ZERO, Ticks::from_beats(3.5)));
        clip.fit_length_to_notes(Ticks(TICKS_PER_QUARTER));
        assert_eq!(clip.length, Ticks::from_beats(4.0));
    }

    #[test]
    fn fitting_an_enormous_note_length_does_not_overflow() {
        let mut clip = MidiClip::new(ClipId(1), "c", Ticks::ZERO, Ticks::QUARTER);
        clip.notes.push(Note::new(60, Ticks::ZERO, Ticks(i64::MAX)));
        clip.fit_length_to_notes(Ticks(TICKS_PER_QUARTER));
        assert_eq!(clip.length, Ticks(i64::MAX));
    }

    #[test]
    fn audio_clip_fades_reach_zero_at_the_edges() {
        let source = AudioSource {
            id: SourceId(1),
            name: "s".into(),
            path: AssetPath::inside("Audio/s.wav"),
            frame_count: 1000,
            sample_rate: 48_000.0,
            channel_count: 2,
            byte_size: 0,
            provenance: BTreeMap::new(),
        };
        let mut clip = AudioClip::new(ClipId(2), "c", Ticks::ZERO, &source);
        clip.fade_in_frames = 100;
        clip.fade_out_frames = 100;
        assert_eq!(clip.fade_gain_at(0), 0.0);
        assert!((clip.fade_gain_at(50) - 0.5).abs() < 1e-6);
        assert_eq!(clip.fade_gain_at(500), 1.0);
        assert!(clip.fade_gain_at(999) < 0.02);
    }

    #[test]
    fn a_duplicated_clip_lands_immediately_after_the_original() {
        let mut project = demo_project();
        let original = project.tracks[0].kind.as_instrument().unwrap().clips[0].clone();

        let copy = project.duplicate_clip(original.id).unwrap();
        let (_, copy) = project.midi_clip(copy).unwrap();
        assert_eq!(copy.start, original.end());
        assert_eq!(copy.length, original.length);
        assert_eq!(copy.notes, original.notes);
        assert_ne!(copy.id, original.id);
    }

    #[test]
    fn splitting_a_midi_clip_divides_its_notes_and_truncates_the_straddler() {
        let mut project = Project::new("Demo", 48_000.0);
        let track = project.add_instrument_track("Lead", "x");
        let clip = project
            .add_midi_clip(track, "Riff", Ticks::QUARTER, Ticks::from_beats(4.0))
            .unwrap();
        let notes = &mut project.midi_clip_mut(clip).unwrap().notes;
        notes.push(Note::new(60, Ticks::ZERO, Ticks::QUARTER)); // wholly left
        notes.push(Note::new(62, Ticks::QUARTER, Ticks::from_beats(2.0))); // straddles
        notes.push(Note::new(64, Ticks::from_beats(3.0), Ticks::QUARTER)); // wholly right

        // Two beats into a clip that starts one beat in.
        let right = project
            .split_clip(clip, Ticks::QUARTER + Ticks::from_beats(2.0))
            .unwrap();

        let (_, left) = project.midi_clip(clip).unwrap();
        assert_eq!(left.start, Ticks::QUARTER);
        assert_eq!(left.length, Ticks::from_beats(2.0));
        assert_eq!(left.notes.len(), 2);
        assert_eq!(left.notes[1].pitch, 62);
        assert_eq!(
            left.notes[1].end(),
            Ticks::from_beats(2.0),
            "the straddling note is cut at the split, not left hanging past the clip"
        );

        let (_, right) = project.midi_clip(right).unwrap();
        assert_eq!(right.start, Ticks::QUARTER + Ticks::from_beats(2.0));
        assert_eq!(right.length, Ticks::from_beats(2.0));
        assert_eq!(right.notes.len(), 2);
        assert_eq!(right.notes[0].pitch, 62);
        assert_eq!(right.notes[0].start, Ticks::ZERO, "notes are rebased");
        assert_eq!(right.notes[0].length, Ticks::QUARTER);
        assert_eq!(right.notes[1].start, Ticks::QUARTER);
    }

    #[test]
    fn splitting_a_midi_clip_divides_and_rebases_all_of_its_curves() {
        let mut project = Project::new("Demo", 48_000.0);
        let track = project.add_instrument_track("Lead", "x");
        let clip = project
            .add_midi_clip(track, "Riff", Ticks::ZERO, Ticks(1_600))
            .unwrap();
        let original = project.midi_clip_mut(clip).unwrap();
        original.bend = vec![
            CurvePoint {
                at: Ticks(200),
                value: -2.0,
            },
            CurvePoint {
                at: Ticks(1_200),
                value: 3.0,
            },
        ];
        original.controllers.insert(
            11,
            vec![
                CurvePoint {
                    at: Ticks(400),
                    value: 0.25,
                },
                CurvePoint {
                    at: Ticks(800),
                    value: 0.75,
                },
            ],
        );

        let right = project.split_clip(clip, Ticks(800)).unwrap();
        let (_, left) = project.midi_clip(clip).unwrap();
        // The slope the cut goes through is kept up to the cut, at the value it had reached.
        assert_eq!(
            left.bend,
            [
                CurvePoint {
                    at: Ticks(200),
                    value: -2.0
                },
                CurvePoint {
                    at: Ticks(800),
                    value: 1.0
                }
            ]
        );
        assert_eq!(
            left.controllers[&11],
            [
                CurvePoint {
                    at: Ticks(400),
                    value: 0.25
                },
                CurvePoint {
                    at: Ticks(800),
                    value: 0.75
                }
            ]
        );

        let (_, right) = project.midi_clip(right).unwrap();
        assert_eq!(
            right.bend,
            [
                CurvePoint {
                    at: Ticks::ZERO,
                    value: 1.0
                },
                CurvePoint {
                    at: Ticks(400),
                    value: 3.0
                }
            ],
            "right-hand points are relative to the new clip start, and open where the slope was"
        );
        assert_eq!(
            right.controllers[&11],
            [CurvePoint {
                at: Ticks::ZERO,
                value: 0.75
            }],
            "a point on the cut starts the right-hand curve"
        );
    }

    #[test]
    fn a_split_outside_the_clip_changes_nothing() {
        let mut project = demo_project();
        let clip = project.tracks[0].kind.as_instrument().unwrap().clips[0].id;
        let before = project.clone();

        assert!(project.split_clip(clip, Ticks::ZERO).is_none());
        assert!(project.split_clip(clip, Ticks::from_beats(4.0)).is_none());
        assert!(project.split_clip(clip, Ticks::from_beats(99.0)).is_none());
        assert_eq!(project.tracks, before.tracks);
    }

    #[test]
    fn splitting_an_audio_clip_divides_its_frames_without_losing_any() {
        let mut project = Project::new("Demo", 48_000.0);
        let track = project.add_audio_track("Audio");
        let source =
            project.add_audio_source("s", AssetPath::inside("Audio/s.wav"), 96_000, 48_000.0, 2);
        let clip = project.add_audio_clip(track, source, Ticks::ZERO).unwrap();
        project.audio_clip_mut(clip).unwrap().fade_in_frames = 480;
        project.audio_clip_mut(clip).unwrap().fade_out_frames = 480;

        // 96 000 frames at 48 kHz is two seconds; at 120 BPM that is one bar.
        let right = project.split_clip(clip, Ticks::from_beats(2.0)).unwrap();

        let left = project.audio_clip_mut(clip).unwrap().clone();
        let right = project.audio_clip_mut(right).unwrap().clone();
        assert_eq!(left.offset_frames, 0);
        assert_eq!(left.length_frames + right.length_frames, 96_000);
        assert_eq!(right.offset_frames, left.length_frames, "no frames skipped");
        assert_eq!(right.start, Ticks::from_beats(2.0));
        assert_eq!(left.fade_in_frames, 480, "the fade-in stays on the left");
        assert_eq!(left.fade_out_frames, 0, "no fade is invented at the cut");
        assert_eq!(right.fade_in_frames, 0);
        assert_eq!(right.fade_out_frames, 480);
    }

    /// A project running at 120 for its first bar and 60 after it, with one four-second take at
    /// the top that carries on across the change.
    fn across_a_tempo_change() -> (Project, ClipId, Ticks) {
        use crate::time::{TempoMap, TempoPoint};

        let bar = Ticks::from_beats(4.0);
        let mut project = Project::new("Seam", 48_000.0);
        project.tempo_map = TempoMap::from_points(vec![
            TempoPoint {
                tick: Ticks::ZERO,
                bpm: 120.0,
                ramp: false,
            },
            TempoPoint {
                tick: bar,
                bpm: 60.0,
                ramp: false,
            },
        ])
        .expect("two points in order");
        let track = project.add_audio_track("Take");
        let source = project.add_audio_source(
            "take",
            AssetPath::external("/audio/take.wav"),
            192_000,
            48_000.0,
            1,
        );
        let clip = project
            .add_audio_clip(track, source, Ticks::ZERO)
            .expect("the track was just added");
        let audio = project.audio_clip_mut(clip).expect("just added");
        audio.source_bpm = Some(120.0);
        audio.follows_tempo = true;
        (project, clip, bar)
    }

    #[test]
    fn cutting_a_following_clip_past_a_tempo_change_does_not_change_what_is_heard() {
        // The clip is anchored at bar one, where the piece runs at the tempo it was recorded at,
        // so it plays unstretched all the way across the change beneath it. That is the model —
        // one clip, one stretch — and a cut is not a request to renegotiate it. Before this, the
        // right-hand piece read the tempo at its own new start, found 60, and came back at half
        // speed: the same take playing two ways with a join down the middle.
        let (mut project, clip, bar) = across_a_tempo_change();
        let whole = project.audio_clip(clip).expect("present").clone();
        let ends_at = whole.start + project.audio_clip_length_ticks(&whole);
        assert_eq!(whole.stretch_in(&project.tempo_map), 1.0);

        let right_id = project
            .split_clip(clip, bar + Ticks::QUARTER)
            .expect("a cut inside the clip");
        let left = project.audio_clip(clip).expect("present").clone();
        let right = project.audio_clip(right_id).expect("present").clone();

        assert_eq!(left.stretch_in(&project.tempo_map), 1.0);
        assert_eq!(
            right.stretch_in(&project.tempo_map),
            1.0,
            "the half that moved re-read the tempo at its new start"
        );
        assert_eq!(right.anchored_at(), whole.anchored_at());
        assert_eq!(
            left.length_frames + right.length_frames,
            whole.length_frames,
            "the cut lost or duplicated material"
        );
        assert_eq!(
            right.start + project.audio_clip_length_ticks(&right),
            ends_at,
            "the audio ends somewhere else than it did before the cut"
        );
    }

    #[test]
    fn a_clip_moved_after_a_cut_follows_the_tempo_it_is_moved_into() {
        // The other half of the rule. An anchor survives a division, because a division is about
        // where the boundary is; it does not survive a move, because moving a following clip into
        // another tempo is a request to fit it there — which is the whole of what following means.
        let (mut project, clip, bar) = across_a_tempo_change();
        let right_id = project
            .split_clip(clip, bar + Ticks::QUARTER)
            .expect("a cut inside the clip");
        assert_eq!(
            project.audio_clip(right_id).unwrap().anchored_at(),
            Ticks::ZERO
        );

        // `Session::move_clip` is what clears it; done here by hand, since this crate has no
        // session to ask.
        let moved = project.audio_clip_mut(right_id).expect("present");
        moved.start = bar + Ticks::from_beats(4.0);
        moved.tempo_anchor = None;
        let moved = project.audio_clip(right_id).expect("present");
        assert_eq!(
            moved.stretch_in(&project.tempo_map),
            2.0,
            "a clip recorded at 120 and moved into a 60 bpm bar has to last twice as long"
        );
    }

    /// Two clips on one lane with a gap between them, the second with a note its window hides.
    fn side_by_side() -> (Project, TrackId, ClipId, ClipId) {
        let mut project = Project::new("Demo", 48_000.0);
        let track = project.add_instrument_track("Lead", "x");
        let bar = Ticks::from_beats(4.0);
        let left = project.add_midi_clip(track, "A", bar, bar).unwrap();
        let right = project.add_midi_clip(track, "B", bar * 3, bar).unwrap();
        let notes = &mut project.midi_clip_mut(left).unwrap().notes;
        notes.push(Note::new(60, Ticks::ZERO, Ticks::QUARTER));
        // Held past the window: heard only up to the clip's end.
        notes.push(Note::new(
            62,
            Ticks::from_beats(3.0),
            Ticks::from_beats(2.0),
        ));
        let notes = &mut project.midi_clip_mut(right).unwrap().notes;
        notes.push(Note::new(64, Ticks::QUARTER, Ticks::QUARTER));
        // Past the window, never heard.
        notes.push(Note::new(65, Ticks::from_beats(5.0), Ticks::QUARTER));
        (project, track, left, right)
    }

    fn timeline_notes(project: &Project, clip: ClipId) -> Vec<(u8, Ticks, Ticks)> {
        let (_, clip) = project.midi_clip(clip).unwrap();
        let mut notes: Vec<_> = clip
            .sounding_notes(120.0)
            .map(|note| (note.pitch, clip.start + note.start, note.length))
            .collect();
        notes.sort_by_key(|(pitch, start, _)| (*start, *pitch));
        notes
    }

    #[test]
    fn joining_keeps_every_heard_note_where_it_was_heard_and_the_gap_as_rest() {
        let (mut project, track, left, right) = side_by_side();
        let mut heard = timeline_notes(&project, left);
        heard.extend(timeline_notes(&project, right));

        let joined = project.join_midi_clips(&[right, left]).unwrap();

        assert_eq!(joined, left, "the earliest clip survives");
        assert!(project.midi_clip(right).is_none(), "the other is gone");
        assert_eq!(
            project
                .track(track)
                .unwrap()
                .kind
                .note_clips()
                .unwrap()
                .len(),
            1
        );
        let (_, clip) = project.midi_clip(joined).unwrap();
        let bar = Ticks::from_beats(4.0);
        assert_eq!((clip.start, clip.length), (bar, bar * 3));
        assert!(clip.length_is_explicit);
        assert_eq!(clip.name, "A");
        assert_eq!(timeline_notes(&project, joined), heard);
        assert_eq!(
            clip.notes
                .iter()
                .find(|note| note.pitch == 62)
                .unwrap()
                .length,
            Ticks::QUARTER,
            "a note the window cut is stored as it was heard, not uncovered by the wider window"
        );
        assert!(
            clip.notes.iter().all(|note| note.pitch != 65),
            "a note nobody could hear stays unheard"
        );
    }

    #[test]
    fn a_split_leaves_every_curve_reading_what_it_read() {
        let mut project = Project::new("Demo", 48_000.0);
        let track = project.add_instrument_track("Lead", "x");
        let bar = Ticks::from_beats(4.0);
        let clip = project.add_midi_clip(track, "A", bar, bar).unwrap();
        let point = |beats: f64, value: f32| CurvePoint {
            at: Ticks::from_beats(beats),
            value,
        };
        let curves = [
            // A slope the cut goes through.
            (
                ClipCurve::Bend,
                vec![point(0.0, 0.0), point(3.0, 1.5), point(4.0, 0.0)],
            ),
            // Set once and held to the end.
            (ClipCurve::Controller(11), vec![point(0.0, 0.8)]),
            // Drawn only after the cut, and so held backwards over the left piece.
            (
                ClipCurve::Controller(1),
                vec![point(3.0, 0.5), point(3.5, 1.0)],
            ),
            // A point exactly on the cut.
            (
                ClipCurve::Controller(74),
                vec![point(1.0, 0.2), point(2.0, 0.9), point(3.0, 0.1)],
            ),
            // At rest throughout: nothing to carry over.
            (ClipCurve::Controller(64), vec![point(1.0, 0.0)]),
        ];
        for (which, points) in &curves {
            *project.midi_clip_mut(clip).unwrap().curve_mut(*which) = points.clone();
        }
        let cut = Ticks::from_beats(2.0);

        let right = project.split_clip(clip, bar + cut).unwrap();

        let left = project.midi_clip(clip).unwrap().1;
        let right = project.midi_clip(right).unwrap().1;
        for (which, points) in &curves {
            for tick in 0..bar.raw() {
                let at = Ticks(tick);
                let read = match at < cut {
                    true => left.curve_at(*which, at),
                    false => right.curve_at(*which, at - cut),
                };
                assert!(
                    (read - curve_at(points, at)).abs() < 1.0e-4,
                    "{which:?} at {tick}: {read}"
                );
            }
        }
        assert!(right.curve(ClipCurve::Controller(64)).is_empty());
    }

    #[test]
    fn a_split_joined_back_plays_what_it_played_before() {
        let mut project = demo_project();
        let clip = project.tracks[0].kind.as_instrument().unwrap().clips[0].id;
        let before = timeline_notes(&project, clip);
        let (_, whole) = project.midi_clip(clip).unwrap();
        let at = whole.start + Ticks(whole.length.raw() / 2);
        let right = project.split_clip(clip, at).unwrap();

        let joined = project.join_midi_clips(&[clip, right]).unwrap();

        let after = timeline_notes(&project, joined);
        let starts = |notes: &[(u8, Ticks, Ticks)]| {
            notes
                .iter()
                .map(|(pitch, start, _)| (*pitch, *start))
                .collect::<Vec<_>>()
        };
        assert_eq!(starts(&after), starts(&before));
    }

    #[test]
    fn a_looped_piece_is_written_out_pass_by_pass() {
        let (mut project, _, left, right) = side_by_side();
        let bar = Ticks::from_beats(4.0);
        // The first clip repeats out to the second, filling the gap.
        project.midi_clip_mut(left).unwrap().loop_end = bar * 2;
        let mut heard = timeline_notes(&project, left);
        heard.extend(timeline_notes(&project, right));

        let joined = project.join_midi_clips(&[left, right]).unwrap();

        let (_, clip) = project.midi_clip(joined).unwrap();
        assert!(!clip.is_looped());
        assert_eq!(timeline_notes(&project, joined), heard);
        assert_eq!(clip.notes.iter().filter(|note| note.pitch == 60).count(), 2);
    }

    #[test]
    fn a_bend_left_up_in_one_piece_is_let_go_where_the_next_begins() {
        let (mut project, _, left, right) = side_by_side();
        project.midi_clip_mut(left).unwrap().bend = vec![
            CurvePoint {
                at: Ticks::ZERO,
                value: 0.0,
            },
            CurvePoint {
                at: Ticks::from_beats(2.0),
                value: 2.0,
            },
        ];
        project.midi_clip_mut(right).unwrap().controllers.insert(
            7,
            vec![CurvePoint {
                at: Ticks::QUARTER,
                value: 0.5,
            }],
        );

        let joined = project.join_midi_clips(&[left, right]).unwrap();

        let (_, clip) = project.midi_clip(joined).unwrap();
        let second = Ticks::from_beats(8.0);
        assert_eq!(clip.curve_at(ClipCurve::Bend, Ticks::from_beats(2.0)), 2.0);
        assert_eq!(clip.curve_at(ClipCurve::Bend, second), 0.0);
        assert_eq!(clip.curve_at(ClipCurve::Bend, second + Ticks::QUARTER), 0.0);
        // The volume opens on what the second piece began on, and rests at full in the first.
        assert_eq!(clip.curve_at(ClipCurve::Controller(7), Ticks::ZERO), 1.0);
        assert_eq!(clip.curve_at(ClipCurve::Controller(7), second), 0.5);
        assert_eq!(
            clip.curve_at(ClipCurve::Controller(7), second + Ticks::QUARTER),
            0.5
        );
    }

    /// What pieces that do not overlap let an instrument hear of one curve at `at`, a tick of
    /// the joined clip: the piece that covers the tick, and the rest value after a piece ends.
    fn heard_curve(pieces: &[&MidiClip], which: ClipCurve, origin: Ticks, at: Ticks) -> f32 {
        let released = released_value(which);
        let mut value = released;
        for piece in pieces {
            let local = origin + at - piece.start;
            if local >= Ticks::ZERO && !piece.curve(which).is_empty() {
                value = match local < piece.length {
                    true => curve_at(piece.curve(which), local),
                    false => released,
                };
            }
        }
        value
    }

    #[test]
    fn a_joined_curve_reads_at_every_tick_what_the_pieces_read() {
        let (mut project, _, left, right) = side_by_side();
        let flat = |value| {
            vec![CurvePoint {
                at: Ticks::ZERO,
                value,
            }]
        };
        {
            let clip = project.midi_clip_mut(left).unwrap();
            // Bent up by the middle of the clip and held there to its end.
            clip.bend = vec![
                CurvePoint {
                    at: Ticks::ZERO,
                    value: 0.0,
                },
                CurvePoint {
                    at: Ticks::from_beats(2.0),
                    value: 2.0,
                },
            ];
            // Set once and never moved.
            clip.controllers.insert(11, flat(0.8));
            clip.controllers.insert(7, flat(0.6));
        }
        {
            let clip = project.midi_clip_mut(right).unwrap();
            clip.controllers.insert(11, flat(0.4));
            // Drawn towards a point the window hides.
            clip.controllers.insert(
                1,
                vec![
                    CurvePoint {
                        at: Ticks::QUARTER,
                        value: 0.2,
                    },
                    CurvePoint {
                        at: Ticks::from_beats(6.0),
                        value: 1.0,
                    },
                ],
            );
        }
        let pieces = [
            project.midi_clip(left).unwrap().1.clone(),
            project.midi_clip(right).unwrap().1.clone(),
        ];
        let pieces: Vec<&MidiClip> = pieces.iter().collect();

        let joined = project.join_midi_clips(&[left, right]).unwrap();

        let (_, clip) = project.midi_clip(joined).unwrap();
        for which in [
            ClipCurve::Bend,
            ClipCurve::Controller(1),
            ClipCurve::Controller(7),
            ClipCurve::Controller(11),
        ] {
            for tick in 0..clip.length.raw() {
                let at = Ticks(tick);
                let heard = heard_curve(&pieces, which, clip.start, at);
                let read = clip.curve_at(which, at);
                assert!(
                    (heard - read).abs() < 1.0e-4,
                    "{which:?} at {tick}: heard {heard}, joined reads {read}"
                );
            }
        }
    }

    #[test]
    fn a_split_joined_back_draws_every_curve_it_drew_before() {
        let (mut project, _, left, _) = side_by_side();
        let point = |beats: f64, value: f32| CurvePoint {
            at: Ticks::from_beats(beats),
            value,
        };
        let curves = [
            // A slope the cut goes through, coming back down to rest at the clip's end.
            (
                ClipCurve::Bend,
                vec![point(0.0, 0.0), point(3.0, 1.5), point(4.0, 0.0)],
            ),
            // Set once and held.
            (ClipCurve::Controller(11), vec![point(0.0, 0.8)]),
            // Drawn only after the cut.
            (
                ClipCurve::Controller(1),
                vec![point(3.0, 0.5), point(3.5, 1.0)],
            ),
        ];
        for (which, points) in &curves {
            *project.midi_clip_mut(left).unwrap().curve_mut(*which) = points.clone();
        }
        let whole = project.midi_clip(left).unwrap().1.clone();
        let right = project
            .split_clip(left, whole.start + Ticks::from_beats(2.0))
            .unwrap();

        let joined = project.join_midi_clips(&[left, right]).unwrap();

        let (_, clip) = project.midi_clip(joined).unwrap();
        assert_eq!(clip.length, whole.length);
        for (which, _) in &curves {
            for tick in 0..clip.length.raw() {
                let at = Ticks(tick);
                let read = clip.curve_at(*which, at);
                let drawn = whole.curve_at(*which, at);
                assert!(
                    (read - drawn).abs() < 1.0e-4,
                    "{which:?} at {tick}: {read}, drew {drawn}"
                );
            }
        }
    }

    #[test]
    fn a_piece_laid_over_another_hands_the_curve_back_where_it_ends() {
        let mut project = Project::new("Demo", 48_000.0);
        let track = project.add_instrument_track("Lead", "x");
        let bar = Ticks::from_beats(4.0);
        let under = project
            .add_midi_clip(track, "A", Ticks::ZERO, bar * 2)
            .unwrap();
        let half = Ticks::from_beats(2.0);
        let over = project.add_midi_clip(track, "B", half, half).unwrap();
        let slope = vec![
            CurvePoint {
                at: Ticks::ZERO,
                value: 0.0,
            },
            CurvePoint {
                at: bar * 2,
                value: 2.0,
            },
        ];
        project.midi_clip_mut(under).unwrap().bend = slope.clone();
        project.midi_clip_mut(over).unwrap().bend = vec![CurvePoint {
            at: Ticks::ZERO,
            value: -1.0,
        }];
        // A piece that wrote no wheel leaves the one under it alone.
        project
            .midi_clip_mut(under)
            .unwrap()
            .controllers
            .insert(1, slope.clone());

        let joined = project.join_midi_clips(&[under, over]).unwrap();

        let (_, clip) = project.midi_clip(joined).unwrap();
        for tick in 0..clip.length.raw() {
            let at = Ticks(tick);
            let under_it = curve_at(&slope, at);
            let covered = at >= half && at < bar;
            let bend = clip.curve_at(ClipCurve::Bend, at);
            let wanted = if covered { -1.0 } else { under_it };
            assert!((bend - wanted).abs() < 1.0e-4, "bend at {tick}: {bend}");
            let wheel = clip.curve_at(ClipCurve::Controller(1), at);
            assert!(
                (wheel - under_it).abs() < 1.0e-4,
                "wheel at {tick}: {wheel}"
            );
        }
    }

    #[test]
    fn comments_come_along_and_never_share_an_id() {
        let (mut project, _, left, right) = side_by_side();
        for (clip, text) in [(left, "first"), (right, "second")] {
            project
                .midi_clip_mut(clip)
                .unwrap()
                .comments
                .push(super::super::Comment {
                    id: super::super::CommentId(1),
                    at: Ticks::QUARTER,
                    pitch: None,
                    text: text.into(),
                });
        }

        let joined = project.join_midi_clips(&[left, right]).unwrap();

        let (_, clip) = project.midi_clip(joined).unwrap();
        let mut comments: Vec<_> = clip
            .comments
            .iter()
            .map(|comment| (comment.id.0, comment.at, comment.text.as_str()))
            .collect();
        comments.sort();
        assert_eq!(
            comments,
            [
                (1, Ticks::QUARTER, "first"),
                (2, Ticks::from_beats(9.0), "second")
            ]
        );
    }

    #[test]
    fn pieces_that_would_play_differently_as_one_are_refused() {
        let (mut project, _, left, right) = side_by_side();
        assert_eq!(project.midi_join_refusal(&[left, right]), None);
        assert_eq!(
            project.midi_join_refusal(&[left]),
            Some(JoinRefusal::TooFew)
        );
        assert_eq!(
            project.midi_join_refusal(&[left, left]),
            Some(JoinRefusal::TooFew)
        );

        project.midi_clip_mut(right).unwrap().muted = true;
        assert_eq!(
            project.midi_join_refusal(&[left, right]),
            Some(JoinRefusal::MixedMute)
        );
        project.midi_clip_mut(right).unwrap().muted = false;

        project
            .midi_clip_mut(right)
            .unwrap()
            .set_transforms([super::super::NoteTransform::Gate { amount: 0.5 }]);
        assert_eq!(
            project.midi_join_refusal(&[left, right]),
            Some(JoinRefusal::DifferentTransforms)
        );

        let other = project.add_instrument_track("Bass", "x");
        let elsewhere = project
            .add_midi_clip(other, "C", Ticks::ZERO, Ticks::QUARTER)
            .unwrap();
        assert_eq!(
            project.midi_join_refusal(&[left, elsewhere]),
            Some(JoinRefusal::DifferentTracks)
        );
        assert!(project.join_midi_clips(&[left, elsewhere]).is_none());
    }
}
