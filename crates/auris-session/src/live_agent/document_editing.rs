//! Stable-ID arrangement and controller editing for every agent transport.

use crate::{Edit, Session, prelude::*};
use serde::{Deserialize, Serialize};

/// One operation on a MIDI or audio clip.
#[derive(Debug, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum ClipOperation {
    /// Move selected non-overlapping notes onto a matching independent instrument
    /// track for pitch and CC expression. Returns the new track and clip IDs.
    IsolateVoice {
        /// Storage indices from read_notes.
        indices: Vec<usize>,
        /// Revision from read_notes.
        expected_revision: String,
    },
    /// Move a clip without altering its contents.
    Move {
        /// Absolute timeline tick.
        start_tick: i64,
        /// Optional destination track ID; omit to keep the track.
        track: Option<u64>,
    },
    /// Copy a clip, preserving the source, curves, performance and recipe.
    Copy {
        /// Absolute destination tick.
        start_tick: i64,
        /// Destination track ID.
        track: u64,
        /// Optional semitone shift; a nonzero shift freezes only the copy's recipe.
        transpose: Option<i32>,
    },
    /// Split at an absolute tick inside the clip, returning the right-hand clip ID.
    Split {
        /// Absolute timeline tick inside the clip.
        at_tick: i64,
    },
    /// Change only the clip's playback window; stored notes and recipes are preserved.
    Resize {
        /// Absolute exclusive end tick.
        end_tick: i64,
    },
    /// Repeat the clip's content out to an absolute end tick, the way a looped region does in a
    /// DAW. The stored notes or audio stay one pass; every repeat plays them again, and editing
    /// that pass changes every repeat. A partial last pass is cut off at end_tick.
    Loop {
        /// Absolute exclusive end of the repeats. Omit to loop up to the next clip on the track,
        /// or one extra pass when there is none. A value at or before the clip's own end turns
        /// looping off.
        end_tick: Option<i64>,
    },
    /// Stop the clip repeating; its content is unchanged.
    Unloop,
    /// Delete the clip.
    Remove,
    /// Remove a generation recipe while retaining the stored score.
    FreezeRecipe,
    /// Bake non-destructive performance into the stored score and curves.
    BakePerformance,
    /// Rename the clip.
    Rename {
        /// Nonempty intended name, at most 256 bytes.
        name: String,
    },
    /// Change the clip's mute switch.
    Mute {
        /// True silences the clip.
        muted: bool,
    },
    /// Change only supplied audio-clip settings. Fades are expressed in source frames.
    Audio {
        /// Gain, -60..24 dB.
        gain_db: Option<f32>,
        /// Optional recording tempo, in native BPM units.
        source_bpm: Option<f64>,
        /// Explicitly forget the recording tempo; do not combine with source_bpm.
        #[serde(default)]
        clear_source_bpm: bool,
        /// Whether the clip follows project tempo.
        follows_tempo: Option<bool>,
        /// Fade-in source frames; omitted preserves the existing value.
        fade_in_frames: Option<u64>,
        /// Fade-out source frames; omitted preserves the existing value.
        fade_out_frames: Option<u64>,
    },
    /// Crossfade this audio clip with an overlapping audio clip on the same track.
    Crossfade {
        /// Stable other audio clip ID.
        other: u64,
    },
    /// Join this MIDI clip with other MIDI clips on the same track into one clip, returning the
    /// joined clip ID (the earliest clip's). Every note keeps its timeline position, gaps become
    /// rest, loops are written out and curves and comments carry over; a recipe does not. All
    /// pieces must share mute state and note transforms.
    Join {
        /// Stable IDs of the other clips to join with this one, in any order.
        others: Vec<u64>,
    },
}

impl ClipOperation {
    /// Whether ordinary agent mode requires confirmation for content removal or baking.
    pub fn requires_confirmation(&self) -> bool {
        matches!(
            self,
            Self::Remove | Self::BakePerformance | Self::FreezeRecipe
        )
    }
}

/// A MIDI controller, pitch-bend, or vocal-tension lane, authored independently of performance stages.
#[derive(Debug, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum CurveTarget {
    /// Pitch bend, measured in semitones.
    Bend,
    /// Vocal tension for singing synthesis, -3..3 (0 is neutral).
    Tension,
    /// Normalized MIDI controller, 0..1. Sustain is controller 64.
    Controller {
        /// MIDI controller number, 0..127.
        number: u8,
    },
}

impl CurveTarget {
    fn curve(&self) -> Result<auris_core::project::ClipCurve, String> {
        match self {
            Self::Bend => Ok(auris_core::project::ClipCurve::Bend),
            Self::Tension => Ok(auris_core::project::ClipCurve::Tension),
            Self::Controller { number } if *number <= 127 => {
                Ok(auris_core::project::ClipCurve::Controller(*number))
            }
            _ => Err("Controller number must be 0..127".into()),
        }
    }
}

/// The lanes a clip actually carries, in the shape [`CurveTarget`] takes.
///
/// A clip could hold a hundred and thirty lanes and normally holds one or two. Without this,
/// the only way to answer "which controllers does this clip use" through the tools was to read all
/// of them: a real trial spent 258 of its 357 calls sweeping every controller number twice, to find
/// the single modulation lane that existed. Every read says what is there, so one call answers it.
pub(super) fn authored_curves(clip: &auris_core::project::MidiClip) -> Vec<serde_json::Value> {
    clip.curves()
        .map(|curve| {
            let points = clip.curve(curve).len();
            match curve {
                auris_core::project::ClipCurve::Controller(number) => {
                    serde_json::json!({"kind":"controller","number":number,"points":points})
                }
                auris_core::project::ClipCurve::Bend => {
                    serde_json::json!({"kind":"bend","points":points})
                }
                auris_core::project::ClipCurve::Tension => {
                    serde_json::json!({"kind":"tension","points":points})
                }
            }
        })
        .collect()
}

/// One exact authored curve point.
#[derive(Debug, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct CurveValue {
    /// Clip-relative nonnegative tick.
    pub at_tick: i64,
    /// Semitones for bend; normalized 0..1 for controllers.
    pub value: f32,
}

mod patterns;
pub use patterns::Pattern;

/// Read or atomically modify one authored clip curve.
#[derive(Debug, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum CurveOperation {
    /// Sample a ramp, periodic wave or seeded walk on an unoccupied span.
    Generate {
        /// Tick window and native value endpoints.
        shape: super::curve_generator::Generator,
    },
    /// Read up to 128 points.
    Read {
        /// Zero-based point offset.
        #[serde(default)]
        offset: usize,
    },
    /// List local and built-in pattern summaries.
    ListPatterns,
    /// Keep a new cross-project pattern without overwriting existing names.
    SavePattern {
        /// Unique name up to 64 characters.
        name: String,
        /// Shape for this lane and optional CC lanes.
        pattern: Pattern,
    },
    /// Stamp a pattern into note windows in one undo step.
    ApplyPattern {
        /// Saved or built-in name.
        name: String,
        /// Storage indices from read_notes. Omit for all notes.
        notes: Option<Vec<usize>>,
        /// Minimum note length filter in ticks.
        min_ticks: Option<i64>,
        /// Primary value multiplier. Negative inverts bend.
        depth: Option<f32>,
        /// Fraction of note duration in (0,1].
        duration: Option<f32>,
        /// Permit channel-wide changes during chords.
        #[serde(default)]
        allow_chords: bool,
    },
    /// Merge supplied positions, preserving other points.
    Merge {
        /// At most 4096 unique positions.
        points: Vec<CurveValue>,
    },
    /// Replace the lane's complete authored sequence.
    Replace {
        /// At most 4096 unique positions; [] clears the lane.
        points: Vec<CurveValue>,
    },
    /// Remove all authored points from this lane.
    Clear,
}

impl CurveOperation {
    /// Whether this operation only reads the document.
    pub fn is_read_only(&self) -> bool {
        matches!(self, Self::Read { .. } | Self::ListPatterns)
    }
}

/// Positioned tempo and meter changes; existing note positions are preserved.
#[derive(Debug, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum TimelineOperation {
    /// Read both maps and their native limits.
    Read,
    /// Write a tempo change at an absolute tick.
    SetTempo {
        /// Absolute nonnegative timeline tick.
        at_tick: i64,
        /// Tempo within the native tempo-map bounds.
        bpm: f64,
        /// true: glide from this tempo to the next tempo point, linearly over the ticks
        /// between them — a ritardando or accelerando is two points, the first gliding.
        /// false: hold until the next point. Omit to keep what an existing point does.
        #[serde(default)]
        ramp: Option<bool>,
    },
    /// Remove an explicit tempo point; the initial tempo is retained.
    RemoveTempo {
        /// Absolute nonnegative timeline tick.
        at_tick: i64,
    },
    /// Write a meter change at an absolute tick.
    SetMeter {
        /// Absolute nonnegative timeline tick.
        at_tick: i64,
        /// Beats per bar, 1..32.
        numerator: u32,
        /// Power-of-two beat denominator, 1..32.
        denominator: u32,
    },
    /// Remove an explicit meter point; the initial meter is retained.
    RemoveMeter {
        /// Absolute nonnegative timeline tick.
        at_tick: i64,
    },
    /// Set genre/usage, plus optional initial bpm and meter at tick 0.
    SetStyle {
        /// Music genre; omit if none fits.
        #[serde(default)]
        genre: Option<auris_core::style::Genre>,
        /// Usage: song, loop_bgm, or cue.
        #[serde(default)]
        usage: Option<auris_core::style::Usage>,
        /// Initial BPM at tick 0.
        #[serde(default)]
        bpm: Option<f64>,
        /// Initial meter numerator.
        #[serde(default)]
        numerator: Option<u32>,
        /// Initial meter denominator (power of two).
        #[serde(default)]
        denominator: Option<u32>,
    },
}

impl TimelineOperation {
    /// Whether the operation only reads the document.
    pub fn is_read_only(&self) -> bool {
        matches!(self, Self::Read)
    }
}

impl Session {
    /// Read or edit positioned tempo and meter changes using exact absolute ticks.
    pub fn agent_edit_timeline(&mut self, operation: TimelineOperation) -> Result<String, String> {
        let valid_tick = |at| {
            if (0..=Ticks::QUARTER.raw() * 1_000_000).contains(&at) {
                Ok(Ticks(at))
            } else {
                Err("at_tick is outside the supported timeline".to_string())
            }
        };
        match operation {
            TimelineOperation::Read => {}
            TimelineOperation::SetTempo { at_tick, bpm, ramp } => {
                if !(TempoMap::MIN_BPM..=TempoMap::MAX_BPM).contains(&bpm) {
                    return Err("bpm outside native tempo-map limits".into());
                }
                self.set_tempo_point_gliding(valid_tick(at_tick)?, bpm, ramp);
            }
            TimelineOperation::RemoveTempo { at_tick } => {
                self.remove_tempo_point(valid_tick(at_tick)?)
            }
            TimelineOperation::SetMeter {
                at_tick,
                numerator,
                denominator,
            } => {
                if !(1..=32).contains(&numerator)
                    || !(1..=32).contains(&denominator)
                    || !denominator.is_power_of_two()
                {
                    return Err(
                        "Meter requires numerator 1..32 and power-of-two denominator 1..32".into(),
                    );
                }
                self.set_signature_point(
                    valid_tick(at_tick)?,
                    TimeSignature::new(numerator, denominator),
                );
            }
            TimelineOperation::RemoveMeter { at_tick } => {
                self.remove_signature_point(valid_tick(at_tick)?)
            }
            TimelineOperation::SetStyle {
                genre,
                usage,
                bpm,
                numerator,
                denominator,
            } => {
                if let Some(bpm) = bpm
                    && !(TempoMap::MIN_BPM..=TempoMap::MAX_BPM).contains(&bpm)
                {
                    return Err("bpm outside native tempo-map limits".into());
                }
                let meter = match (numerator, denominator) {
                    (Some(num), Some(den)) => {
                        if !(1..=32).contains(&num)
                            || !(1..=32).contains(&den)
                            || !den.is_power_of_two()
                        {
                            return Err(
                                "Meter requires numerator 1..32 and power-of-two denominator 1..32"
                                    .into(),
                            );
                        }
                        Some(TimeSignature::new(num, den))
                    }
                    (None, None) => None,
                    _ => return Err("Provide numerator and denominator together".into()),
                };
                if bpm.is_some() || meter.is_some() {
                    self.begin_transaction(Edit::ExternalChanges);
                    self.set_style(auris_core::style::Style { genre, usage });
                    if let Some(bpm) = bpm {
                        self.set_tempo_point_gliding(Ticks::ZERO, bpm, None);
                    }
                    if let Some(sig) = meter {
                        self.set_signature_point(Ticks::ZERO, sig);
                    }
                    self.end_transaction();
                } else {
                    self.set_style(auris_core::style::Style { genre, usage });
                }
            }
        }
        Ok(serde_json::json!({"style":self.project().style,"tempo_map":self.project().tempo_map,"signatures":self.project().signatures,"min_bpm":TempoMap::MIN_BPM,"max_bpm":TempoMap::MAX_BPM,"revision":self.agent_document_revision()?}).to_string())
    }
    /// Apply an arrangement operation as one atomic Undo step.
    pub fn agent_edit_clip(
        &mut self,
        clip: u64,
        operation: ClipOperation,
    ) -> Result<String, String> {
        self.begin_transaction(Edit::ExternalChanges);
        match self.agent_edit_clip_inner(clip, operation) {
            Ok(value) => {
                self.end_transaction();
                Ok(value.to_string())
            }
            Err(error) => {
                self.revert_transaction();
                Err(error)
            }
        }
    }

    /// Apply 1..32 clip operations atomically in a single Undo step.
    pub fn agent_edit_clips_batch(
        &mut self,
        operations: Vec<(u64, ClipOperation)>,
    ) -> Result<String, String> {
        if !(1..=32).contains(&operations.len()) {
            return Err("operations must contain 1..32 clip edits".into());
        }
        self.begin_transaction(Edit::ExternalChanges);
        let mut results = Vec::with_capacity(operations.len());
        for (index, (clip, operation)) in operations.into_iter().enumerate() {
            match self.agent_edit_clip_inner(clip, operation) {
                Ok(value) => results.push(value),
                Err(error) => {
                    self.revert_transaction();
                    return Err(format!("operations[{index}] (clip {clip}): {error}"));
                }
            }
        }
        self.end_transaction();
        Ok(serde_json::json!({"results": results, "count": results.len()}).to_string())
    }

    fn agent_edit_clip_inner(
        &mut self,
        clip: u64,
        operation: ClipOperation,
    ) -> Result<serde_json::Value, String> {
        let clip = ClipId(clip);
        let owner = self.track_of_clip(clip).ok_or("Unknown clip ID")?;
        let tick = |value| {
            if (0..=Ticks::QUARTER.raw() * 1_000_000).contains(&value) {
                Ok(Ticks(value))
            } else {
                Err("Tick must be within 0..1000000 quarter notes".to_string())
            }
        };
        let error = |e: crate::SessionError| e.to_string();
        let mut result_clip = clip;
        match operation {
            ClipOperation::IsolateVoice {
                indices,
                expected_revision,
            } => {
                if self.agent_document_revision()? != expected_revision {
                    return Err("Stale note indices. Read notes again".into());
                }
                let source = self.project().track(owner).ok_or("Unknown track")?;
                if !source.kind.is_instrument()
                    || source.kind.is_drum()
                    || !source.kind.holds_notes()
                    || self.project().tracks.iter().any(|t| {
                        t.kind
                            .as_instrument()
                            .and_then(|i| i.follows.as_ref())
                            .is_some_and(|layer| layer.track == owner)
                    })
                {
                    return Err(
                        "Select an independent pitched instrument without dependent layers".into(),
                    );
                }
                if source.kind.as_instrument().is_some_and(|i| i.is_hosted())
                    || source.mixer.effects.iter().any(|fx| fx.is_hosted())
                {
                    return Err("Voice isolation requires a built-in instrument and effects".into());
                }
                let clips = source.kind.note_clips().ok_or("Missing instrument clips")?;
                let position = clips
                    .iter()
                    .position(|c| c.id == clip)
                    .ok_or("Missing source clip")?;
                let midi = &clips[position];
                if midi.recipe.is_some()
                    || !midi.glissandi.is_empty()
                    || !midi.transforms.is_empty()
                {
                    return Err("Freeze the recipe and bake glissandi and performance before separating notes".into());
                }
                if indices.is_empty() || indices.len() >= midi.notes.len() {
                    return Err("Select a nonempty subset of notes".into());
                }
                let mut selected = vec![false; midi.notes.len()];
                for i in indices {
                    let slot = selected.get_mut(i).ok_or("Unknown note index")?;
                    if std::mem::replace(slot, true) {
                        return Err("Duplicate note index".into());
                    }
                }
                let mut voice = Vec::new();
                let mut rest = Vec::new();
                for (note, take) in midi.notes.iter().zip(selected) {
                    if take {
                        voice.push(note.clone())
                    } else {
                        rest.push(note.clone())
                    }
                }
                voice.sort_by_key(|n| n.start);
                if voice
                    .windows(2)
                    .any(|w| w[0].start.raw().saturating_add(w[0].length.raw()) > w[1].start.raw())
                {
                    return Err("Each isolated voice must be monophonic".into());
                }
                let count = voice.len();
                let new_track = self.duplicate_track(owner).map_err(error)?;
                let copies = self
                    .project()
                    .track(new_track)
                    .and_then(|t| t.kind.note_clips())
                    .ok_or("Missing copied clips")?;
                let new_clip = copies.get(position).ok_or("Missing copied clip")?.id;
                let others: Vec<_> = copies
                    .iter()
                    .filter(|c| c.id != new_clip)
                    .map(|c| c.id)
                    .collect();
                if !others.is_empty() {
                    self.remove_clips(&others).map_err(error)?
                }
                self.replace_notes(new_clip, voice).map_err(error)?;
                self.replace_notes(clip, rest).map_err(error)?;
                return Ok(
                    serde_json::json!({"track":new_track.0,"clip":new_clip.0,"source_clip":clip.0,"notes":count,"next":"Use edit_clip_curve on the returned clip for independent pitch or controllers"}),
                );
            }
            ClipOperation::Move { start_tick, track } => {
                let at = tick(start_tick)?;
                if let Some(track) = track {
                    if !self.clip_fits_track(clip, TrackId(track)) {
                        return Err("Clip does not fit destination track".into());
                    }
                    if TrackId(track) != owner {
                        self.move_clips_to_track(&[(clip, TrackId(track))])
                            .map_err(error)?;
                    }
                }
                self.move_clip(clip, at).map_err(error)?;
            }
            ClipOperation::Copy {
                start_tick,
                track,
                transpose,
            } => {
                let at = tick(start_tick)?;
                let target = TrackId(track);
                if !self.clip_fits_track(clip, target) {
                    return Err("Clip does not fit destination track".into());
                }
                let transpose = transpose.unwrap_or(0);
                if !(-127..=127).contains(&transpose) {
                    return Err("transpose must be -127..127".into());
                }
                if transpose != 0
                    && self.project().midi_clip(clip).is_none_or(|(_, source)| {
                        source
                            .notes
                            .iter()
                            .any(|note| !(0..=127).contains(&(i32::from(note.pitch) + transpose)))
                    })
                {
                    return Err("Transposition requires MIDI notes within 0..127".into());
                }
                result_clip = self.duplicate_clip(clip).map_err(error)?;
                self.move_clips_to_track(&[(result_clip, target)])
                    .map_err(error)?;
                self.move_clip(result_clip, at).map_err(error)?;
                if transpose != 0 {
                    let count = self
                        .project()
                        .midi_clip(result_clip)
                        .ok_or("Unknown copied clip")?
                        .1
                        .notes
                        .len();
                    self.transpose_notes(result_clip, &(0..count).collect::<Vec<_>>(), transpose)
                        .map_err(error)?;
                    if self.clip_recipe(result_clip).is_some() {
                        self.freeze_clip(result_clip).map_err(error)?;
                    }
                }
            }
            ClipOperation::Split { at_tick } => {
                result_clip = self.split_clip(clip, tick(at_tick)?).map_err(error)?;
            }
            ClipOperation::Resize { end_tick } => {
                self.resize_clip_window(clip, tick(end_tick)?)
                    .map_err(error)?;
            }
            ClipOperation::Loop { end_tick } => match end_tick {
                Some(end_tick) => {
                    let start = self.clip_start(clip).ok_or("Unknown clip ID")?;
                    let end = tick(end_tick)?;
                    self.set_clip_loop(clip, Ticks((end - start).raw().max(0)))
                        .map_err(error)?;
                }
                None => {
                    if !self.clip_is_looped(clip) {
                        self.toggle_clip_loop(clip).map_err(error)?;
                    }
                }
            },
            ClipOperation::Unloop => {
                self.set_clip_loop(clip, Ticks::ZERO).map_err(error)?;
            }
            ClipOperation::Remove => {
                self.remove_clip(clip).map_err(error)?;
            }
            ClipOperation::FreezeRecipe => {
                if self.clip_recipe(clip).is_some() {
                    self.freeze_clip(clip).map_err(error)?;
                }
            }
            ClipOperation::BakePerformance => {
                self.freeze_clip_transforms(clip).map_err(error)?;
            }
            ClipOperation::Rename { name } => {
                if name.trim().is_empty() || name.len() > 256 {
                    return Err("name must contain 1..256 bytes".into());
                }
                self.rename_clip(clip, name).map_err(error)?;
            }
            ClipOperation::Mute { muted } => {
                self.set_clip_muted(clip, muted).map_err(error)?;
            }
            ClipOperation::Audio {
                gain_db,
                source_bpm,
                clear_source_bpm,
                follows_tempo,
                fade_in_frames,
                fade_out_frames,
            } => {
                let audio = self
                    .project()
                    .audio_clip(clip)
                    .ok_or("Expected audio clip")?
                    .clone();
                if gain_db.is_some_and(|v| !(-60.0..=24.0).contains(&v))
                    || source_bpm
                        .is_some_and(|v| !(TempoMap::MIN_BPM..=TempoMap::MAX_BPM).contains(&v))
                {
                    return Err("Audio gain or tempo outside native range".into());
                }
                if clear_source_bpm && source_bpm.is_some() {
                    return Err("Supply source_bpm or clear_source_bpm, not both".into());
                }
                let fade_in = fade_in_frames.unwrap_or(audio.fade_in_frames);
                let fade_out = fade_out_frames.unwrap_or(audio.fade_out_frames);
                if fade_in
                    .checked_add(fade_out)
                    .is_none_or(|v| v > audio.length_frames)
                {
                    return Err("Fades must fit the source frame length".into());
                }
                if let Some(value) = gain_db {
                    self.set_clip_gain(clip, value).map_err(error)?;
                }
                if clear_source_bpm || source_bpm.is_some() {
                    self.set_clip_source_bpm(clip, source_bpm).map_err(error)?;
                }
                if let Some(value) = follows_tempo {
                    self.set_clip_follows_tempo(clip, value).map_err(error)?;
                }
                if fade_in_frames.is_some() || fade_out_frames.is_some() {
                    self.set_clip_fades(clip, fade_in, fade_out)
                        .map_err(error)?;
                }
            }
            ClipOperation::Crossfade { other } => {
                self.crossfade_clips(clip, ClipId(other)).map_err(error)?;
            }
            ClipOperation::Join { others } => {
                let mut pieces = vec![clip];
                pieces.extend(others.into_iter().map(ClipId));
                result_clip = self.join_clips(&pieces).map_err(error)?;
            }
        }
        let mut result = serde_json::json!({"clip":result_clip.0});
        if let (Some(start), Some(content), Some(sounding)) = (
            self.clip_start(result_clip),
            self.clip_content_length(result_clip),
            self.clip_sounding_length(result_clip),
        ) && sounding > content
        {
            result["loop_end_tick"] = (start + sounding).raw().into();
        }
        Ok(result)
    }

    /// Read or edit only one authored controller lane, preserving derived performance.
    pub fn agent_clip_curve(
        &mut self,
        clip: u64,
        target: CurveTarget,
        operation: CurveOperation,
        expected_revision: Option<String>,
    ) -> Result<String, String> {
        let clip = ClipId(clip);
        let curve = target.curve()?;
        let (_, midi) = self
            .project()
            .midi_clip(clip)
            .ok_or("Unknown MIDI clip ID")?;
        if matches!(operation, CurveOperation::ListPatterns) {
            return patterns::list(self.agent_document_revision()?);
        }
        if let CurveOperation::Read { offset } = operation {
            let lanes = authored_curves(midi);
            let all = midi.curve(curve);
            if offset > all.len() {
                return Err("Offset exceeds point count".into());
            }
            let points: Vec<_> = all
                .iter()
                .skip(offset)
                .take(128)
                .map(|point| serde_json::json!({"at_tick":point.at.raw(),"value":point.value}))
                .collect();
            let next = offset + points.len();
            return Ok(serde_json::json!({"clip":clip.0,"revision":self.agent_document_revision()?,"points":points,"total":all.len(),"next_offset":(next<all.len()).then_some(next),"range":curve.range(),"authored_curves":lanes}).to_string());
        }
        if expected_revision.as_deref() != Some(self.agent_document_revision()?.as_str()) {
            return Err(
                "Document changed or revision missing; read the lane before editing".into(),
            );
        }
        match operation {
            CurveOperation::SavePattern { name, pattern } => {
                pattern.validate(curve)?;
                return patterns::save(name, pattern);
            }
            CurveOperation::ApplyPattern { ref name, .. } => {
                let plan = patterns::load(name)?.expand(midi, curve, &operation)?;
                let count = plan.len();
                self.begin_transaction(Edit::ExternalChanges);
                for (lane, remove, insert) in plan {
                    for at in remove {
                        self.remove_curve_point(clip, lane, Ticks(at));
                    }
                    for (at, value) in insert {
                        self.set_curve_point(clip, lane, Ticks(at), value);
                    }
                }
                self.end_transaction();
                return Ok(serde_json::json!({"clip":clip.0,"pattern":name,"lanes":count,"revision":self.agent_document_revision()?}).to_string());
            }
            _ => {}
        }
        let replace = matches!(
            operation,
            CurveOperation::Replace { .. } | CurveOperation::Clear
        );
        let points = match operation {
            CurveOperation::Generate { shape } => {
                if midi
                    .curve(curve)
                    .iter()
                    .any(|p| (shape.start_tick..=shape.end_tick).contains(&p.at.raw()))
                {
                    return Err("Choose a free span on the clip lane".into());
                }
                shape
                    .sample(midi.length.raw(), curve.range(), |tick| {
                        midi.curve_at(curve, Ticks(tick))
                    })?
                    .into_iter()
                    .map(|(at_tick, value)| CurveValue { at_tick, value })
                    .collect()
            }
            CurveOperation::Merge { points } | CurveOperation::Replace { points } => points,
            _ => Vec::new(),
        };
        if points.len() > 4096 {
            return Err("At most 4096 points".into());
        }
        let (low, high) = curve.range();
        let mut seen = std::collections::HashSet::new();
        for point in &points {
            if point.at_tick < 0
                || point.at_tick > midi.length.raw()
                || !(low..=high).contains(&point.value)
                || !seen.insert(point.at_tick)
            {
                return Err("Points need unique ticks inside the clip and finite values in the lane's native range".into());
            }
        }
        self.begin_transaction(Edit::ExternalChanges);
        if replace {
            self.clear_curve(clip, curve);
        }
        for point in points {
            self.set_curve_point(clip, curve, Ticks(point.at_tick), point.value);
        }
        self.end_transaction();
        Ok(
            serde_json::json!({"clip":clip.0,"revision":self.agent_document_revision()?})
                .to_string(),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    pub(super) fn fixture() -> (Session, TrackId, ClipId) {
        let mut session = Session::new(crate::SessionOptions::headless()).unwrap();
        let track = session.add_default_instrument_track("Lead").unwrap();
        let clip = session
            .add_midi_clip(track, "Phrase", Ticks(0), Ticks(3840))
            .unwrap();
        session
            .replace_notes(
                clip,
                vec![
                    Note::new(60, Ticks(13), Ticks(997)),
                    Note::new(64, Ticks(1920), Ticks(960)),
                ],
            )
            .unwrap();
        (session, track, clip)
    }

    #[test]
    fn isolate_voice_bends_only_the_selected_chord_tone() {
        let (mut s, track, clip) = fixture();
        s.add_midi_clip(track, "Other", Ticks(4000), Ticks(960))
            .unwrap();
        s.replace_notes(
            clip,
            vec![
                Note::new(60, Ticks(0), Ticks(960)),
                Note::new(64, Ticks(0), Ticks(960)),
                Note::new(67, Ticks(0), Ticks(960)),
            ],
        )
        .unwrap();
        let before = s.project().clone();
        let rev = s.agent_document_revision().unwrap();
        let op = |indices| ClipOperation::IsolateVoice {
            indices,
            expected_revision: rev.clone(),
        };
        assert!(s.agent_edit_clip(clip.0, op(vec![0, 1])).is_err());
        assert_eq!(s.project(), &before);
        let answer: serde_json::Value =
            serde_json::from_str(&s.agent_edit_clip(clip.0, op(vec![2])).unwrap()).unwrap();
        let id = ClipId(answer["clip"].as_u64().unwrap());
        let (owner, isolated) = s.project().midi_clip(id).unwrap();
        assert_ne!(owner, track);
        assert_eq!(isolated.notes.len(), 1);
        assert_eq!(isolated.notes[0].pitch, 67);
        assert_eq!(
            s.project()
                .track(owner)
                .unwrap()
                .kind
                .note_clips()
                .unwrap()
                .len(),
            1
        );
        assert!(s.agent_edit_clip(clip.0, op(vec![0])).is_err());
        let bend = auris_core::project::ClipCurve::Bend;
        s.set_curve_point(id, bend, Ticks(480), 2.);
        assert_eq!(
            s.project()
                .midi_clip(id)
                .unwrap()
                .1
                .curve_at(bend, Ticks(480)),
            2.
        );
        assert!(s.project().midi_clip(clip).unwrap().1.bend.is_empty());
        s.undo().unwrap();
        s.undo().unwrap();
        assert_eq!(s.project(), &before);
    }

    #[test]
    fn clip_copy_preserves_source_and_undoes_every_destination_edit_together() {
        let (mut session, track, clip) = fixture();
        let before = session.project().clone();
        let result: serde_json::Value = serde_json::from_str(
            &session
                .agent_edit_clip(
                    clip.0,
                    ClipOperation::Copy {
                        start_tick: 7777,
                        track: track.0,
                        transpose: Some(12),
                    },
                )
                .unwrap(),
        )
        .unwrap();
        let copied = ClipId(result["clip"].as_u64().unwrap());
        assert_eq!(session.project().midi_clip(clip), before.midi_clip(clip));
        let copy = session.project().midi_clip(copied).unwrap().1;
        assert_eq!(copy.start.raw(), 7777);
        assert_eq!(
            copy.notes.iter().map(|n| n.pitch).collect::<Vec<_>>(),
            vec![72, 76]
        );
        session.undo();
        assert_eq!(session.project(), &before);
        assert!(
            session
                .agent_edit_clip(
                    clip.0,
                    ClipOperation::Copy {
                        start_tick: 99,
                        track: u64::MAX,
                        transpose: None
                    }
                )
                .is_err()
        );
        assert_eq!(session.project(), &before);
    }

    #[test]
    fn generated_clip_bend_resets_outside_the_window() {
        let (mut s, _, clip) = fixture();
        let op=serde_json::from_str(r#"{"kind":"generate","shape":{"start_tick":20,"end_tick":980,"from":0,"to":2,"wave":"triangle","cycles":2}}"#).unwrap();
        let rev = s.agent_document_revision().unwrap();
        s.agent_clip_curve(clip.0, CurveTarget::Bend, op, Some(rev))
            .unwrap();
        let midi = s.project().midi_clip(clip).unwrap().1;
        let bend = auris_core::project::ClipCurve::Bend;
        assert_eq!(midi.curve_at(bend, Ticks(260)), 2.);
        assert_eq!(midi.curve_at(bend, Ticks(981)), 0.);
    }
    #[test]
    fn a_join_glues_clips_on_one_track_and_is_one_undo_step() {
        let (mut session, track, clip) = fixture();
        let next = session
            .add_midi_clip(track, "Answer", Ticks(5760), Ticks(3840))
            .unwrap();
        session
            .replace_notes(next, vec![Note::new(67, Ticks(0), Ticks(480))])
            .unwrap();
        let before = session.project().clone();
        let reply: serde_json::Value = serde_json::from_str(
            &session
                .agent_edit_clip(
                    clip.0,
                    ClipOperation::Join {
                        others: vec![next.0],
                    },
                )
                .unwrap(),
        )
        .unwrap();
        assert_eq!(reply["clip"], clip.0);
        let joined = session.project().midi_clip(clip).unwrap().1;
        assert_eq!(joined.length.raw(), 9600);
        let mut starts: Vec<_> = joined
            .notes
            .iter()
            .map(|n| (n.pitch, n.start.raw()))
            .collect();
        starts.sort();
        assert_eq!(starts, vec![(60, 13), (64, 1920), (67, 5760)]);
        session.undo();
        assert_eq!(session.project(), &before);

        let other = session.add_default_instrument_track("Bass").unwrap();
        let elsewhere = session
            .add_midi_clip(other, "Bass", Ticks(0), Ticks(3840))
            .unwrap();
        assert!(
            session
                .agent_edit_clip(
                    clip.0,
                    ClipOperation::Join {
                        others: vec![elsewhere.0]
                    }
                )
                .is_err()
        );
    }

    #[test]
    fn a_loop_repeats_one_pass_out_to_the_tick_asked_for_and_is_one_undo_step() {
        let (mut session, track, clip) = fixture();
        let before = session.project().clone();
        // Two and a half passes of a one-bar clip: the last one is cut off, not squeezed.
        let reply: serde_json::Value = serde_json::from_str(
            &session
                .agent_edit_clip(
                    clip.0,
                    ClipOperation::Loop {
                        end_tick: Some(9600),
                    },
                )
                .unwrap(),
        )
        .unwrap();
        assert_eq!(reply["loop_end_tick"], 9600);
        let looped = session.project().midi_clip(clip).unwrap().1;
        assert_eq!(looped.length.raw(), 3840, "the content stays one pass");
        assert_eq!(looped.notes, before.midi_clip(clip).unwrap().1.notes);
        assert_eq!(looped.sounding_length().raw(), 9600);

        // inspect_project says where the repeats stop, so a model can read the loop back.
        let inspected: serde_json::Value = serde_json::from_str(
            &session
                .agent_command(super::super::Command::Inspect {})
                .unwrap(),
        )
        .unwrap();
        let summary = inspected["tracks"]
            .as_array()
            .unwrap()
            .iter()
            .find(|t| t["track"] == track.0)
            .unwrap()["clips"][0]
            .clone();
        assert_eq!(summary["loop_end_tick"], 9600);
        assert_eq!(summary["length_ticks"], 3840);

        session.undo();
        assert_eq!(session.project(), &before);
    }

    #[test]
    fn a_loop_without_an_end_fills_to_the_next_clip_and_unloop_stops_it() {
        let (mut session, track, clip) = fixture();
        session
            .add_midi_clip(track, "Next", Ticks(3840 * 4), Ticks(3840))
            .unwrap();
        session
            .agent_edit_clip(clip.0, ClipOperation::Loop { end_tick: None })
            .unwrap();
        assert_eq!(session.clip_sounding_length(clip), Some(Ticks(3840 * 4)));
        // Asking again for a clip that already repeats keeps the length it has rather than
        // toggling it off.
        session
            .agent_edit_clip(clip.0, ClipOperation::Loop { end_tick: None })
            .unwrap();
        assert!(session.clip_is_looped(clip));

        let reply: serde_json::Value = serde_json::from_str(
            &session
                .agent_edit_clip(clip.0, ClipOperation::Unloop)
                .unwrap(),
        )
        .unwrap();
        assert!(reply.get("loop_end_tick").is_none());
        assert!(!session.clip_is_looped(clip));
        // An end at or before the clip's own end is the same as turning it off.
        session
            .agent_edit_clip(
                clip.0,
                ClipOperation::Loop {
                    end_tick: Some(7680),
                },
            )
            .unwrap();
        session
            .agent_edit_clip(
                clip.0,
                ClipOperation::Loop {
                    end_tick: Some(2000),
                },
            )
            .unwrap();
        assert!(!session.clip_is_looped(clip));
    }

    #[test]
    fn the_loop_operation_parses_from_the_wire_shape() {
        let parsed: ClipOperation =
            serde_json::from_value(serde_json::json!({"kind":"loop","end_tick":7680})).unwrap();
        assert!(matches!(
            parsed,
            ClipOperation::Loop {
                end_tick: Some(7680)
            }
        ));
        let parsed: ClipOperation =
            serde_json::from_value(serde_json::json!({"kind":"loop"})).unwrap();
        assert!(matches!(parsed, ClipOperation::Loop { end_tick: None }));
        let parsed: ClipOperation =
            serde_json::from_value(serde_json::json!({"kind":"unloop"})).unwrap();
        assert!(matches!(parsed, ClipOperation::Unloop));
    }

    #[test]
    fn resizing_a_generated_window_does_not_rewrite_its_notes_or_recipe() {
        let (mut session, track, _) = fixture();
        session
            .agent_command(super::super::Command::EditHarmony {
                start_bar: 1,
                bars: 4,
                key: Some("C major".into()),
                chords: Some("| I | IV | V | I |".into()),
                section: None,
                clear_chords: false,
                clear_key: false,
                clear_section: false,
            })
            .unwrap();
        let generated: serde_json::Value = serde_json::from_str(
            &session
                .agent_command(super::super::Command::GeneratePhrase {
                    settings: Default::default(),
                    track: track.0,
                    part: "lead".into(),
                    start_bar: 1,
                    bars: 4,
                    seed: Some(42),
                })
                .unwrap(),
        )
        .unwrap();
        let clip = ClipId(generated["clip"].as_u64().unwrap());
        let before = session.project().midi_clip(clip).unwrap().1.clone();
        assert!(before.recipe.is_some());
        assert!(!before.notes.is_empty());
        session
            .agent_edit_clip(clip.0, ClipOperation::Resize { end_tick: 1000 })
            .unwrap();
        let after = session.project().midi_clip(clip).unwrap().1;
        assert_eq!(after.notes, before.notes);
        assert_eq!(after.recipe, before.recipe);
        assert_eq!(after.length.raw(), 1000);
        session.undo();
        assert_eq!(session.project().midi_clip(clip).unwrap().1, &before);
    }

    #[test]
    fn every_curve_read_lists_exactly_the_lanes_the_clip_carries() {
        let (mut session, _, clip) = fixture();
        let empty: serde_json::Value = serde_json::from_str(
            &session
                .agent_clip_curve(
                    clip.0,
                    CurveTarget::Bend,
                    CurveOperation::Read { offset: 0 },
                    None,
                )
                .unwrap(),
        )
        .unwrap();
        assert_eq!(empty["authored_curves"], serde_json::json!([]));

        session.set_curve_point(clip, auris_core::project::ClipCurve::Bend, Ticks(13), 0.25);
        session.set_curve_point(
            clip,
            auris_core::project::ClipCurve::Controller(1),
            Ticks(0),
            0.4,
        );
        session.set_curve_point(
            clip,
            auris_core::project::ClipCurve::Controller(1),
            Ticks(480),
            0.8,
        );
        // Reading one lane answers which lanes exist, so no sweep of all 128 is ever needed.
        let read: serde_json::Value = serde_json::from_str(
            &session
                .agent_clip_curve(
                    clip.0,
                    CurveTarget::Controller { number: 64 },
                    CurveOperation::Read { offset: 0 },
                    None,
                )
                .unwrap(),
        )
        .unwrap();
        assert_eq!(read["total"], 0);
        assert_eq!(
            read["authored_curves"],
            serde_json::json!([
                {"kind":"bend","points":1},
                {"kind":"controller","number":1,"points":2},
            ])
        );
    }

    #[test]
    fn sustain_points_are_atomic_revision_checked_and_preserve_bend_and_notes() {
        let (mut session, _, clip) = fixture();
        session.set_curve_point(clip, auris_core::project::ClipCurve::Bend, Ticks(13), 0.25);
        let before = session.project().clone();
        let revision = session.agent_document_revision().unwrap();
        session
            .agent_clip_curve(
                clip.0,
                CurveTarget::Controller { number: 64 },
                CurveOperation::Replace {
                    points: vec![
                        CurveValue {
                            at_tick: 13,
                            value: 1.0,
                        },
                        CurveValue {
                            at_tick: 1999,
                            value: 0.0,
                        },
                    ],
                },
                Some(revision.clone()),
            )
            .unwrap();
        let current = session.project().midi_clip(clip).unwrap().1;
        assert_eq!(current.notes, before.midi_clip(clip).unwrap().1.notes);
        assert_eq!(current.bend, before.midi_clip(clip).unwrap().1.bend);
        let after = session.project().clone();
        assert!(
            session
                .agent_clip_curve(
                    clip.0,
                    CurveTarget::Controller { number: 64 },
                    CurveOperation::Clear,
                    Some(revision)
                )
                .is_err()
        );
        assert_eq!(session.project(), &after);
        session.undo();
        assert_eq!(session.project(), &before);
    }

    #[test]
    fn set_style_replaces_both_axes_and_reports_them() {
        let (mut session, _, _) = fixture();
        let set = |genre: serde_json::Value| {
            serde_json::from_value::<TimelineOperation>(
                serde_json::json!({"kind":"set_style","genre":genre,"usage":"loop_bgm"}),
            )
            .unwrap()
        };
        let report: serde_json::Value =
            serde_json::from_str(&session.agent_edit_timeline(set("chiptune".into())).unwrap())
                .unwrap();
        assert_eq!(
            report["style"],
            serde_json::json!({"genre":"chiptune","usage":"loop_bgm"})
        );
        let only_usage: TimelineOperation =
            serde_json::from_value(serde_json::json!({"kind":"set_style","usage":"cue"})).unwrap();
        session.agent_edit_timeline(only_usage).unwrap();
        assert_eq!(session.project().style.genre, None);
        assert!(
            serde_json::from_value::<TimelineOperation>(
                serde_json::json!({"kind":"set_style","genre":"polka"})
            )
            .is_err(),
            "a genre outside the list is refused"
        );
    }

    #[test]
    fn mixed_meter_and_tempo_edits_leave_notes_in_exact_tick_positions() {
        let (mut session, _, clip) = fixture();
        let notes = session.project().midi_clip(clip).unwrap().1.notes.clone();
        session
            .agent_edit_timeline(TimelineOperation::SetMeter {
                at_tick: 1920,
                numerator: 6,
                denominator: 8,
            })
            .unwrap();
        session
            .agent_edit_timeline(TimelineOperation::SetTempo {
                at_tick: 997,
                bpm: 351.0,
                ramp: None,
            })
            .unwrap();
        assert_eq!(session.project().midi_clip(clip).unwrap().1.notes, notes);
        let before = session.project().clone();
        assert!(
            session
                .agent_edit_timeline(TimelineOperation::SetMeter {
                    at_tick: 0,
                    numerator: 6,
                    denominator: 7
                })
                .is_err()
        );
        assert_eq!(session.project(), &before);
    }

    #[test]
    fn a_ritardando_is_two_tempo_points_the_first_gliding() {
        let (mut session, _, _) = fixture();
        session
            .agent_edit_timeline(TimelineOperation::SetTempo {
                at_tick: 3840 * 4,
                bpm: 120.0,
                ramp: Some(true),
            })
            .unwrap();
        let read = session
            .agent_edit_timeline(TimelineOperation::SetTempo {
                at_tick: 3840 * 6,
                bpm: 80.0,
                ramp: None,
            })
            .unwrap();
        let read: serde_json::Value = serde_json::from_str(&read).unwrap();
        let points = read["tempo_map"]["points"].as_array().unwrap();
        let gliding: Vec<_> = points.iter().filter(|p| p["ramp"] == true).collect();
        assert_eq!(gliding.len(), 1, "{points:?}");
        assert_eq!(gliding[0]["tick"], 3840 * 4);
        let map = &session.project().tempo_map;
        assert!((map.bpm_at(Ticks(3840 * 5)) - 100.0).abs() < 1e-9);
        assert_eq!(map.bpm_at(Ticks(3840 * 7)), 80.0);
    }

    #[test]
    fn setup_sets_style_tempo_and_meter_in_one_transaction() {
        let (mut session, _, _) = fixture();
        let op: TimelineOperation = serde_json::from_value(serde_json::json!({
            "kind": "set_style",
            "genre": "j_pop",
            "usage": "song",
            "bpm": 132.0,
            "numerator": 3,
            "denominator": 4
        }))
        .unwrap();
        let text = session.agent_edit_timeline(op).unwrap();
        let response: serde_json::Value = serde_json::from_str(&text).unwrap();
        assert_eq!(response["style"]["genre"], "j_pop");
        assert_eq!(response["style"]["usage"], "song");
        assert_eq!(session.project().bpm(), 132.0);
        assert_eq!(
            session.project().signatures.signature_at(Ticks::ZERO),
            TimeSignature::new(3, 4)
        );
        assert!(session.undo().is_some());
        assert_eq!(session.project().style.genre, None);
    }
}
