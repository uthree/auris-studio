//! Bars of one song laid into another: what a medley and a mashup are made of.
//!
//! A medley strings sections of several songs together; a mashup lays one song's part over
//! another's. Both are the same operation at two granularities — *take these tracks between these
//! two positions of that document, and put them here in this one* — and both have to be exact.
//! A model that rewrites a remembered melody writes a different melody, so the copying is done
//! here, by the document, and the model is left the part that is genuinely composition: which
//! bars, in which order, and how one gets into the next.
//!
//! It happens in two steps because of what sits between them. [`Excerpt::cut`] reads the source
//! and nothing else: the tracks, the clips cut to the range, the automation over it and the
//! timeline maps under it, all measured from the start of the range. [`Project::place_excerpt`]
//! then lays that down at a position in this document under fresh ids. In between, the caller
//! makes the excerpt's *assets* exist here — a SoundFont the source names, a recording a sampler
//! plays — because only the session can load a file, and this crate may not name the sampler
//! whose state says which file that is. [`ExcerptAssets`] is how it hands the answers back.
//!
//! Everything a placed track points at is renumbered or let go. Buses a part is routed through
//! and the track a layer follows come with it, so nothing placed arrives pointing at a track that
//! is not there; a sidechain keyed by a track left behind is cleared. What cannot travel is
//! reported rather than guessed at: a hosted plugin cannot be instantiated from here, and a
//! recording cannot be transposed by renumbering it, so both are skipped and named in the
//! [`Placement`].
//!
//! A sung part arrives without its take. The take is audio rendered from the notes where they
//! were, and the notes are now somewhere else, so the part is listed in
//! [`Placement::resing`] instead of playing a recording that no longer matches it.

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

use crate::asset::AssetPath;
use crate::automation::{AutomationLane, AutomationPoint};
use crate::error::{CoreError, Result};
use crate::harmony::{ChordMap, ChordPoint, KeyMap, KeyPoint};
use crate::lyrics::{LyricLine, LyricMap};
use crate::param::ParamTarget;
use crate::plugin::PluginState;
use crate::structure::{SectionMap, SectionPoint};
use crate::time::{SignatureMap, SignaturePoint, TempoMap, TempoPoint, Ticks};

use super::{
    AudioClip, AudioSource, ClipId, Destination, EffectSlotId, MidiClip, PitchClasses, Project,
    SourceId, Track, TrackId, TrackKind,
};

/// The most tracks one excerpt may carry, buses and followed tracks included.
pub const MAX_EXCERPT_TRACKS: usize = 64;

/// One part, or one clip, that an excerpt or a placement left out, and why.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SkippedPart {
    /// The source track it was on.
    pub track: TrackId,
    /// The source clip, when only a clip was left out rather than the whole track.
    pub clip: Option<ClipId>,
    /// What stopped it, in a sentence an agent can act on.
    pub reason: String,
}

/// What [`Excerpt::cut`] reads from the timeline maps under the range.
///
/// Each list holds the value in force at the start of the range, at tick zero, followed by every
/// change inside it, measured from the start of the range.
#[derive(Clone, Debug, PartialEq)]
struct Timeline {
    tempo: Vec<TempoPoint>,
    signatures: Vec<SignaturePoint>,
    keys: Vec<KeyPoint>,
    chords: Vec<ChordPoint>,
    sections: Vec<SectionPoint>,
    lyrics: Vec<LyricLine>,
}

/// Tracks and timeline of one stretch of a source project, measured from the stretch's start.
///
/// Holds source ids throughout: nothing is renumbered until [`Project::place_excerpt`] knows
/// where it is going. Read [`Self::tracks`] and [`Self::audio_sources`] to find which assets the
/// destination has to provide first.
#[derive(Clone, Debug, PartialEq)]
pub struct Excerpt {
    length: Ticks,
    tracks: Vec<Track>,
    lanes: Vec<AutomationLane>,
    timeline: Timeline,
    audio_sources: BTreeMap<SourceId, AudioSource>,
    skipped: Vec<SkippedPart>,
}

/// Which of the excerpt's timeline maps a placement writes into the destination.
///
/// Each is either the source's over the placed range, or left as the destination has it. A
/// medley wants the source's; a mashup laying a vocal over another song's backing wants the
/// backing's harmony and timing and only the vocal's notes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Carry {
    /// Tempo and meter.
    pub timing: bool,
    /// Key and chords. The key is transposed with the notes.
    pub harmony: bool,
    /// Section labels.
    pub sections: bool,
    /// The song-wide lyric lines.
    pub lyrics: bool,
}

impl Carry {
    /// Every map, as a medley wants.
    pub const ALL: Self = Self {
        timing: true,
        harmony: true,
        sections: true,
        lyrics: true,
    };
}

/// Where and how an excerpt is laid down.
#[derive(Clone, Debug, PartialEq)]
pub struct PlaceOptions {
    /// Destination position the start of the excerpt lands on; a bar start, by the caller.
    pub at: Ticks,
    /// Semitones every pitched note and the key move by. Drum notes name sounds and stay.
    pub transpose: i32,
    /// Source tracks whose clips land on an existing destination track instead of a new one.
    /// The destination track keeps its own sound, strip and automation.
    pub into: BTreeMap<TrackId, TrackId>,
    /// Which timeline maps travel.
    pub carry: Carry,
}

/// What the destination provides for an excerpt's assets.
///
/// The session's half of the work: it has loaded the fonts and recordings the excerpt names and
/// knows, as this crate cannot, where an instrument's state names them.
pub trait ExcerptAssets {
    /// Rewrites an instrument's state so every asset it names is the destination's copy.
    /// An error leaves the track out of the placement with that reason.
    fn instrument_state(
        &mut self,
        instrument_id: &str,
        state: &mut PluginState,
    ) -> std::result::Result<(), String>;

    /// The destination's id for a source recording an audio clip plays, or `None` when it could
    /// not be provided; the clip is then left out.
    fn audio_source(&mut self, source: SourceId) -> Option<SourceId>;
}

/// Assets that need no rewriting: for excerpts of built-in instruments, and for tests.
pub struct NoAssets;

impl ExcerptAssets for NoAssets {
    fn instrument_state(
        &mut self,
        _: &str,
        _: &mut PluginState,
    ) -> std::result::Result<(), String> {
        Ok(())
    }

    fn audio_source(&mut self, _: SourceId) -> Option<SourceId> {
        None
    }
}

/// One source track as it was placed.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PlacedTrack {
    /// The track in the source.
    pub source: TrackId,
    /// The destination track its clips landed on.
    pub track: TrackId,
    /// Whether that track was made for it, rather than named by [`PlaceOptions::into`].
    pub created: bool,
    /// Each source clip and the destination clip it became, in source order.
    pub clips: Vec<(ClipId, ClipId)>,
}

/// What a placement did.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Placement {
    /// Every source track that arrived.
    pub tracks: Vec<PlacedTrack>,
    /// Destination singer tracks whose notes are new and need singing.
    pub resing: Vec<TrackId>,
    /// What was left out, the excerpt's own omissions first.
    pub skipped: Vec<SkippedPart>,
    /// Notes a transposition would have pushed outside 0..=127, which were dropped.
    pub dropped_notes: usize,
    /// The destination range the excerpt covers, start inclusive and end exclusive.
    pub range: (Ticks, Ticks),
}

fn invalid(message: impl Into<String>) -> CoreError {
    CoreError::InvalidExcerpt(message.into())
}

impl Excerpt {
    /// Cuts `tracks` of `source` between `from` and `to`, or every track with material in the
    /// range when `tracks` is empty.
    ///
    /// `source_folder` is the folder the source document sits in, which its singer voices'
    /// relative paths are resolved against so the excerpt names them absolutely.
    ///
    /// Clips crossing either end are cut there the way a split cuts them, a looped clip after
    /// its repeats are written out. A clip's recipe is let go, for the reason a join lets it go:
    /// the cut piece is text nobody composed whole, and regenerating it from the recipe would
    /// write the whole clip back into the part of the song that only wanted some of it.
    pub fn cut(
        source: &Project,
        source_folder: Option<&Path>,
        tracks: &[TrackId],
        from: Ticks,
        to: Ticks,
    ) -> Result<Self> {
        if from < Ticks::ZERO || to <= from {
            return Err(invalid(format!(
                "the range {}..{} is empty or starts before the song",
                from.raw(),
                to.raw()
            )));
        }
        let mut skipped = Vec::new();
        let chosen = choose_tracks(source, tracks, from, to)?;
        let mut cut_tracks = Vec::with_capacity(chosen.len());
        let mut audio_sources = BTreeMap::new();
        for id in &chosen {
            let track = source
                .track(*id)
                .ok_or(CoreError::UnknownId {
                    kind: "track",
                    id: id.0,
                })?
                .clone();
            let cut = cut_track(source, source_folder, track, from, to, &mut skipped);
            if let Some(inner) = cut.kind.as_audio() {
                for clip in &inner.clips {
                    if let Some(found) = source.audio_sources.get(&clip.source) {
                        audio_sources.insert(clip.source, found.clone());
                    }
                }
            }
            cut_tracks.push(cut);
        }
        let lanes = source
            .automation
            .lanes()
            .iter()
            .filter(|lane| lane_track(lane.target).is_some_and(|track| chosen.contains(&track)))
            .filter_map(|lane| cut_lane(lane, from, to))
            .collect();
        Ok(Self {
            length: to - from,
            tracks: cut_tracks,
            lanes,
            timeline: cut_timeline(source, from, to),
            audio_sources,
            skipped,
        })
    }

    /// How long the excerpt is.
    pub fn length(&self) -> Ticks {
        self.length
    }

    /// The cut tracks, under their source ids, clips measured from the excerpt's start.
    pub fn tracks(&self) -> &[Track] {
        &self.tracks
    }

    /// The source recordings the excerpt's audio clips play, by source id.
    pub fn audio_sources(&self) -> &BTreeMap<SourceId, AudioSource> {
        &self.audio_sources
    }

    /// What the cut left out.
    pub fn skipped(&self) -> &[SkippedPart] {
        &self.skipped
    }
}

/// The tracks an excerpt takes: those asked for, or every one with material in the range, then
/// whatever they cannot sound without — the track a layer follows and every bus on the way to
/// the master. In source order.
fn choose_tracks(
    source: &Project,
    asked: &[TrackId],
    from: Ticks,
    to: Ticks,
) -> Result<Vec<TrackId>> {
    let mut chosen: BTreeSet<TrackId> = BTreeSet::new();
    if asked.is_empty() {
        for track in &source.tracks {
            if has_material(source, track, from, to) {
                chosen.insert(track.id);
            }
        }
        if chosen.is_empty() {
            return Err(invalid("no track has notes or audio in that range"));
        }
    } else {
        for id in asked {
            if source.track(*id).is_none() {
                return Err(CoreError::UnknownId {
                    kind: "track",
                    id: id.0,
                });
            }
            chosen.insert(*id);
        }
    }
    // Closure over what a chosen track depends on. Bounded by the track count, since each pass
    // either adds a track or stops.
    loop {
        let mut more = Vec::new();
        for id in &chosen {
            let Some(track) = source.track(*id) else {
                continue;
            };
            for output in &track.outputs {
                if let Destination::Bus(bus) = output.to
                    && !chosen.contains(&bus)
                    && source.track(bus).is_some()
                {
                    more.push(bus);
                }
            }
            if let Some(follows) = track.kind.as_instrument().and_then(|i| i.follows.as_ref())
                && !chosen.contains(&follows.track)
                && source.track(follows.track).is_some()
            {
                more.push(follows.track);
            }
        }
        if more.is_empty() {
            break;
        }
        chosen.extend(more);
    }
    if chosen.len() > MAX_EXCERPT_TRACKS {
        return Err(invalid(format!(
            "an excerpt carries at most {MAX_EXCERPT_TRACKS} tracks; name fewer"
        )));
    }
    Ok(source
        .tracks
        .iter()
        .map(|track| track.id)
        .filter(|id| chosen.contains(id))
        .collect())
}

fn has_material(source: &Project, track: &Track, from: Ticks, to: Ticks) -> bool {
    if let Some(clips) = track.kind.note_clips() {
        return clips
            .iter()
            .any(|clip| clip.start < to && clip.sounding_end() > from);
    }
    if let Some(inner) = track.kind.as_audio() {
        return inner.clips.iter().any(|clip| {
            clip.start < to && clip.start + source.audio_clip_length_ticks(clip) > from
        });
    }
    false
}

/// The track a lane's parameter belongs to, or `None` for the master's.
fn lane_track(target: ParamTarget) -> Option<TrackId> {
    match target {
        ParamTarget::TrackGain(track)
        | ParamTarget::TrackPan(track)
        | ParamTarget::Instrument { track, .. }
        | ParamTarget::Output { track, .. } => Some(track),
        ParamTarget::Effect { track, .. } => track,
        ParamTarget::MasterGain | ParamTarget::MasterPan => None,
    }
}

/// A lane over the range, measured from its start: the value in force at the start, then every
/// point inside.
fn cut_lane(lane: &AutomationLane, from: Ticks, to: Ticks) -> Option<AutomationLane> {
    let mut points = vec![AutomationPoint::new(Ticks::ZERO, lane.value_at(from))];
    points.extend(
        lane.points()
            .iter()
            .filter(|point| point.tick > from && point.tick < to)
            .map(|point| AutomationPoint::new(point.tick - from, point.value)),
    );
    AutomationLane::new(
        lane.target,
        lane.key().map(String::from),
        lane.curve,
        points,
    )
    .ok()
}

/// One track with only the material between `from` and `to`, moved to start at zero.
fn cut_track(
    source: &Project,
    source_folder: Option<&Path>,
    mut track: Track,
    from: Ticks,
    to: Ticks,
    skipped: &mut Vec<SkippedPart>,
) -> Track {
    let id = track.id;
    track
        .comments
        .retain(|comment| comment.at >= from && comment.at < to);
    for comment in &mut track.comments {
        comment.at -= from;
    }
    if let Some(singer) = track.kind.as_singer_mut() {
        // The take was rendered from the notes where they were.
        singer.take = None;
        if let Some(voice) = &mut singer.voice
            && let AssetPath::Inside(_) = voice.path
            && let Some(resolved) = voice.path.resolve(source_folder)
        {
            voice.path = AssetPath::external(resolved);
        }
    }
    if let Some(clips) = track.kind.note_clips_mut() {
        let taken: Vec<MidiClip> = clips
            .iter()
            .filter(|clip| clip.start < to && clip.sounding_end() > from)
            .filter_map(|clip| cut_midi_clip(clip, from, to))
            .collect();
        *clips = taken;
    }
    if let Some(inner) = track.kind.as_audio_mut() {
        let mut taken = Vec::new();
        for clip in &inner.clips {
            match cut_audio_clip(source, clip, from, to) {
                Ok(Some(clip)) => taken.push(clip),
                Ok(None) => {}
                Err(reason) => skipped.push(SkippedPart {
                    track: id,
                    clip: Some(clip.id),
                    reason,
                }),
            }
        }
        inner.clips = taken;
    }
    track
}

/// A note clip with only what sounds between `from` and `to`, measured from `from`.
fn cut_midi_clip(clip: &MidiClip, from: Ticks, to: Ticks) -> Option<MidiClip> {
    let mut clip = unrolled(clip);
    // Cut on the timeline the way `Project::split_clip` cuts: notes keep their start, and one
    // crossing a cut is shortened to it.
    let left = (from - clip.start).max(Ticks::ZERO);
    let right = (to - clip.start).min(clip.length);
    if right <= left {
        return None;
    }
    let notes: Vec<_> = clip
        .notes
        .iter()
        .filter(|note| note.start >= left && note.start < right)
        .map(|note| {
            let mut note = note.clone();
            note.start -= left;
            note.length = note.length.min(right - left - note.start);
            note
        })
        .collect();
    let curve = |points: &[super::CurvePoint]| -> Vec<super::CurvePoint> {
        let mut kept: Vec<super::CurvePoint> = Vec::new();
        if left > Ticks::ZERO && !points.is_empty() {
            kept.push(super::CurvePoint {
                at: Ticks::ZERO,
                value: super::curve_at(points, left),
            });
        }
        kept.extend(
            points
                .iter()
                .filter(|point| point.at >= left && point.at < right)
                .filter(|point| !(left > Ticks::ZERO && point.at == left))
                .map(|point| super::CurvePoint {
                    at: point.at - left,
                    value: point.value,
                }),
        );
        kept
    };
    clip.bend = curve(&clip.bend);
    let controllers: BTreeMap<u8, Vec<super::CurvePoint>> = clip
        .controllers
        .iter()
        .map(|(number, points)| (*number, curve(points)))
        .collect();
    clip.controllers = controllers;
    clip.forget_empty_curves();
    clip.glissandi = clip
        .glissandi
        .iter()
        .filter_map(|line| line.after(left))
        .filter_map(|line| line.before(right - left))
        .collect();
    clip.comments
        .retain(|comment| comment.at >= left && comment.at < right);
    for comment in &mut clip.comments {
        comment.at -= left;
    }
    clip.notes = notes;
    clip.start = clip.start + left - from;
    clip.length = right - left;
    clip.loop_end = Ticks::ZERO;
    clip.recipe = None;
    Some(clip)
}

/// A looped clip with its repeats written out, so a cut can fall in any pass of it.
fn unrolled(clip: &MidiClip) -> MidiClip {
    let mut out = clip.clone();
    if !clip.is_looped() {
        return out;
    }
    out.notes.clear();
    out.bend.clear();
    out.controllers.clear();
    out.glissandi.clear();
    for (offset, span) in super::loop_passes(clip.length, clip.loop_end) {
        for note in clip.playable_notes().filter(|note| note.start < span) {
            let mut note = note;
            note.start += offset;
            note.length = note.length.min(span - (note.start - offset));
            out.notes.push(note);
        }
        let shift = |points: &[super::CurvePoint]| -> Vec<super::CurvePoint> {
            points
                .iter()
                .filter(|point| point.at < span)
                .map(|point| super::CurvePoint {
                    at: point.at + offset,
                    value: point.value,
                })
                .collect()
        };
        out.bend.extend(shift(&clip.bend));
        for (number, points) in &clip.controllers {
            out.controllers
                .entry(*number)
                .or_default()
                .extend(shift(points));
        }
        // Each pass strikes its own run; the ids are scoped to the clip, so each copy takes the
        // next one free.
        for line in clip.glissandi.iter().filter_map(|line| line.before(span)) {
            let mut line = line;
            for point in &mut line.path {
                point.at += offset;
            }
            line.id = super::GlissandoId(out.glissandi.len() as u64 + 1);
            out.glissandi.push(line);
        }
    }
    out.length = clip.sounding_length();
    out.loop_end = Ticks::ZERO;
    out
}

/// An audio clip with only what plays between `from` and `to`, measured from `from`; `Ok(None)`
/// when none of it does.
fn cut_audio_clip(
    source: &Project,
    clip: &AudioClip,
    from: Ticks,
    to: Ticks,
) -> std::result::Result<Option<AudioClip>, String> {
    let end = clip.start + source.audio_clip_length_ticks(clip);
    if clip.start >= to || end <= from {
        return Ok(None);
    }
    if clip.loop_end > end - clip.start {
        return Err("a looped audio clip cannot be cut yet; place its whole loop".into());
    }
    // Cut on a scratch copy holding only this clip, so a split's frame arithmetic is the one
    // that decides where the audio is cut.
    let mut scratch = source.clone();
    let track = scratch
        .tracks
        .iter_mut()
        .find(|track| {
            track
                .kind
                .as_audio()
                .is_some_and(|inner| inner.clips.iter().any(|c| c.id == clip.id))
        })
        .ok_or_else(|| format!("clip {} is not on an audio track", clip.id.0))?;
    if let Some(inner) = track.kind.as_audio_mut() {
        inner.clips.retain(|c| c.id == clip.id);
    }
    let mut id = clip.id;
    if clip.start < from {
        id = scratch
            .split_clip(id, from)
            .ok_or("the audio clip is too short to cut")?;
    }
    if end > to {
        scratch.split_clip(id, to);
    }
    let mut piece = scratch
        .audio_clip(id)
        .ok_or("the audio clip vanished while being cut")?
        .clone();
    // The piece keeps the original's id; placement gives it a new one.
    piece.id = clip.id;
    piece.start -= from;
    // A placed clip obeys the tempo where it lands, as a pasted one does.
    piece.tempo_anchor = None;
    Ok(Some(piece))
}

/// Every timeline map over the range, each beginning with the value in force at `from`.
fn cut_timeline(source: &Project, from: Ticks, to: Ticks) -> Timeline {
    let inside = |tick: Ticks| tick > from && tick < to;
    let tempo_points = source.tempo_map.points();
    let mut tempo = vec![TempoPoint {
        tick: Ticks::ZERO,
        bpm: source.tempo_map.bpm_at(from),
        ramp: source.tempo_map.glides_from(from)
            && tempo_points.iter().any(|point| inside(point.tick)),
    }];
    tempo.extend(
        tempo_points
            .iter()
            .filter(|point| inside(point.tick))
            .map(|point| TempoPoint {
                tick: point.tick - from,
                ..*point
            }),
    );
    let mut signatures = vec![SignaturePoint {
        tick: Ticks::ZERO,
        signature: source.signatures.signature_at(from),
    }];
    signatures.extend(
        source
            .signatures
            .points()
            .iter()
            .filter(|point| inside(point.tick))
            .map(|point| SignaturePoint {
                tick: point.tick - from,
                ..*point
            }),
    );
    let mut keys = vec![KeyPoint {
        tick: Ticks::ZERO,
        key: source.harmony.key_at(from),
    }];
    keys.extend(
        source
            .harmony
            .keys
            .points()
            .iter()
            .filter(|point| inside(point.tick))
            .map(|point| KeyPoint {
                tick: point.tick - from,
                ..*point
            }),
    );
    let mut chords = vec![ChordPoint {
        tick: Ticks::ZERO,
        chord: source.harmony.numeral_at(from),
    }];
    chords.extend(
        source
            .harmony
            .chords
            .points()
            .iter()
            .filter(|point| inside(point.tick))
            .map(|point| ChordPoint {
                tick: point.tick - from,
                ..*point
            }),
    );
    let mut sections = vec![SectionPoint {
        tick: Ticks::ZERO,
        label: source.sections.label_at(from).map(String::from),
    }];
    sections.extend(
        source
            .sections
            .points()
            .iter()
            .filter(|point| inside(point.tick))
            .map(|point| SectionPoint {
                tick: point.tick - from,
                label: point.label.clone(),
            }),
    );
    let mut lyrics = vec![LyricLine {
        tick: Ticks::ZERO,
        text: source.lyrics.text_at(from).map(String::from),
    }];
    lyrics.extend(
        source
            .lyrics
            .points()
            .iter()
            .filter(|point| inside(point.tick))
            .map(|point| LyricLine {
                tick: point.tick - from,
                text: point.text.clone(),
            }),
    );
    Timeline {
        tempo,
        signatures,
        keys,
        chords,
        sections,
        lyrics,
    }
}

/// `dest` with `excerpt`'s points laid over `at..end`, and whatever `dest` read at `end` put
/// back there when `restore` holds it, so the song after the placement reads as it did.
///
/// `excerpt` is measured from zero and starts with the value in force there.
fn splice<P: Clone>(
    dest: &[P],
    excerpt: &[P],
    tick: impl Fn(&P) -> Ticks,
    moved: impl Fn(&P, Ticks) -> P,
    at: Ticks,
    end: Ticks,
    restore: Option<P>,
) -> Vec<P> {
    let mut points: Vec<P> = dest.iter().filter(|p| tick(p) < at).cloned().collect();
    points.extend(excerpt.iter().map(|p| moved(p, tick(p) + at)));
    let after: Vec<P> = dest.iter().filter(|p| tick(p) >= end).cloned().collect();
    if let Some(restore) = restore
        && !after.first().is_some_and(|p| tick(p) == end)
    {
        points.push(moved(&restore, end));
    }
    points.extend(after);
    points
}

impl Project {
    /// Lays `excerpt` down at `options.at` under fresh ids, as one change.
    ///
    /// Either everything that can be placed is, or — when something asked for cannot be, such as
    /// an [`PlaceOptions::into`] track of the wrong kind — nothing changes and the error says
    /// why. Parts that are merely unplaceable here (a hosted plugin, a recording with nowhere to
    /// come from) are left out and listed in the result instead, beside the excerpt's own
    /// omissions.
    pub fn place_excerpt(
        &mut self,
        excerpt: &Excerpt,
        options: &PlaceOptions,
        assets: &mut dyn ExcerptAssets,
    ) -> Result<Placement> {
        let at = options.at;
        if at < Ticks::ZERO {
            return Err(invalid(
                "an excerpt cannot be placed before the song starts",
            ));
        }
        let end = at + excerpt.length;
        let semitones = options.transpose;
        if semitones.abs() > 24 {
            return Err(invalid("transpose by at most two octaves either way"));
        }
        self.check_into(excerpt, options, at, end)?;

        let mut next = self.clone();
        let mut placement = Placement {
            range: (at, end),
            skipped: excerpt.skipped.clone(),
            ..Placement::default()
        };
        let had_after = self.end_tick() > end;

        // Tracks first, every id they own reissued; references between them second, once every
        // new id is known.
        let mut map: BTreeMap<TrackId, TrackId> = options.into.clone();
        let mut slots: BTreeMap<(TrackId, EffectSlotId), EffectSlotId> = BTreeMap::new();
        let mut created: Vec<Track> = Vec::new();
        for track in &excerpt.tracks {
            if options.into.contains_key(&track.id) {
                continue;
            }
            match next.excerpt_track(track, assets, &mut slots) {
                Ok(track_copy) => {
                    map.insert(track.id, track_copy.id);
                    created.push(track_copy);
                }
                Err(reason) => placement.skipped.push(SkippedPart {
                    track: track.id,
                    clip: None,
                    reason,
                }),
            }
        }
        for track in &mut created {
            track.outputs.retain_mut(|output| match output.to {
                Destination::Master => true,
                Destination::Bus(bus) => match map.get(&bus) {
                    Some(placed) => {
                        output.to = Destination::Bus(*placed);
                        true
                    }
                    None => false,
                },
            });
            if track.outputs.is_empty() && !track.kind.is_bus() {
                track.outputs.push(super::Output::master());
            }
            for slot in &mut track.mixer.effects {
                slot.sidechain = slot.sidechain.and_then(|key| map.get(&key).copied());
            }
            if let Some(instrument) = track.kind.as_instrument_mut()
                && let Some(follows) = &mut instrument.follows
            {
                match map.get(&follows.track) {
                    Some(placed) => follows.track = *placed,
                    None => instrument.follows = None,
                }
            }
        }

        // Clips, onto the made tracks and the named ones alike.
        for source in &excerpt.tracks {
            let Some(&target) = map.get(&source.id) else {
                continue;
            };
            let made = !options.into.contains_key(&source.id);
            let mut placed = PlacedTrack {
                source: source.id,
                track: target,
                created: made,
                clips: Vec::new(),
            };
            let drum = source.kind.is_drum();
            let mut midi: Vec<MidiClip> = Vec::new();
            let mut audio: Vec<AudioClip> = Vec::new();
            for clip in source.kind.note_clips().into_iter().flatten() {
                let mut clip = clip.clone();
                let new_id = next.next_clip_id();
                placed.clips.push((clip.id, new_id));
                clip.id = new_id;
                clip.start += at;
                if !drum && semitones != 0 {
                    placement.dropped_notes += transpose_clip(&mut clip, semitones);
                }
                midi.push(clip);
            }
            if let Some(inner) = source.kind.as_audio() {
                for clip in &inner.clips {
                    if semitones != 0 {
                        placement.skipped.push(SkippedPart {
                            track: source.id,
                            clip: Some(clip.id),
                            reason: "recorded audio cannot be transposed; place it without \
                                     transpose or replace it"
                                .into(),
                        });
                        continue;
                    }
                    let Some(recording) = assets.audio_source(clip.source) else {
                        placement.skipped.push(SkippedPart {
                            track: source.id,
                            clip: Some(clip.id),
                            reason: "its recording could not be found".into(),
                        });
                        continue;
                    };
                    let mut clip = clip.clone();
                    let new_id = next.next_clip_id();
                    placed.clips.push((clip.id, new_id));
                    clip.id = new_id;
                    clip.start += at;
                    clip.source = recording;
                    audio.push(clip);
                }
            }
            let holder = if made {
                created.iter_mut().find(|track| track.id == target)
            } else {
                next.tracks.iter_mut().find(|track| track.id == target)
            };
            let Some(holder) = holder else {
                continue;
            };
            if !midi.is_empty() {
                if let Some(clips) = holder.kind.note_clips_mut() {
                    clips.extend(midi);
                }
                if let Some(singer) = holder.kind.as_singer_mut() {
                    // Named or made, the part's notes have changed under its take.
                    singer.take = None;
                    placement.resing.push(target);
                }
            }
            if !audio.is_empty()
                && let Some(inner) = holder.kind.as_audio_mut()
            {
                inner.clips.extend(audio);
            }
            placement.tracks.push(placed);
        }
        next.tracks.extend(created);

        // Automation of the made tracks; a named track keeps its own.
        for lane in &excerpt.lanes {
            let Some(target) = retarget(lane.target, &map, &slots, &options.into) else {
                continue;
            };
            let points = lane
                .points()
                .iter()
                .map(|point| AutomationPoint::new(point.tick + at, point.value))
                .collect();
            if let Ok(lane) =
                AutomationLane::new(target, lane.key().map(String::from), lane.curve, points)
            {
                next.automation.insert_lane(lane);
            }
        }

        next.splice_timeline(&excerpt.timeline, options, at, end, had_after)?;
        if next.conflicting_object_id().is_some() {
            return Err(invalid("placing the excerpt would reuse an id"));
        }
        *self = next;
        Ok(placement)
    }

    /// Refuses an [`PlaceOptions::into`] that cannot hold what it is given, before anything
    /// changes.
    fn check_into(
        &self,
        excerpt: &Excerpt,
        options: &PlaceOptions,
        at: Ticks,
        end: Ticks,
    ) -> Result<()> {
        for (source, target) in &options.into {
            let from = excerpt
                .tracks
                .iter()
                .find(|track| track.id == *source)
                .ok_or_else(|| invalid(format!("the excerpt has no track {}", source.0)))?;
            let into = self.track(*target).ok_or(CoreError::UnknownId {
                kind: "track",
                id: target.0,
            })?;
            let fits = match (&from.kind, &into.kind) {
                (TrackKind::Drum(_), TrackKind::Drum(_)) => true,
                (TrackKind::Drum(_), _) | (_, TrackKind::Drum(_)) => false,
                (TrackKind::Audio(_), TrackKind::Audio(_)) => true,
                (TrackKind::Bus, TrackKind::Bus) => true,
                (kind, into) => kind.holds_notes() && into.holds_notes(),
            };
            if !fits {
                return Err(invalid(format!(
                    "track {} ({}) cannot take the clips of a {} track",
                    target.0,
                    into.kind.label(),
                    from.kind.label()
                )));
            }
            let busy = into
                .kind
                .note_clips()
                .into_iter()
                .flatten()
                .any(|clip| clip.start < end && clip.sounding_end() > at)
                || into.kind.as_audio().is_some_and(|inner| {
                    inner.clips.iter().any(|clip| {
                        clip.start < end && clip.start + self.audio_clip_length_ticks(clip) > at
                    })
                });
            if busy {
                return Err(invalid(format!(
                    "track {} already has a clip in that range; place onto a new track or \
                     clear the range first",
                    target.0
                )));
            }
        }
        Ok(())
    }

    /// A copy of an excerpt track with every id it owns reissued and its assets rewritten.
    /// Clips are left to the caller.
    fn excerpt_track(
        &mut self,
        source: &Track,
        assets: &mut dyn ExcerptAssets,
        slots: &mut BTreeMap<(TrackId, EffectSlotId), EffectSlotId>,
    ) -> std::result::Result<Track, String> {
        let mut track = source.clone();
        if track
            .kind
            .as_instrument()
            .is_some_and(|instrument| instrument.is_hosted())
        {
            return Err(
                "a hosted plugin instrument cannot be placed; place its notes onto \
                        another track with into"
                    .into(),
            );
        }
        match &mut track.kind {
            TrackKind::Instrument(inner) | TrackKind::Drum(inner) => {
                assets
                    .instrument_state(&inner.instrument_id.clone(), &mut inner.instrument_state)?;
                inner.clips.clear();
            }
            TrackKind::Singer(inner) => {
                assets
                    .instrument_state(&inner.instrument_id.clone(), &mut inner.instrument_state)?;
                inner.clips.clear();
            }
            TrackKind::Audio(inner) => inner.clips.clear(),
            TrackKind::Bus => {}
        }
        track.id = TrackId(self.allocate_id());
        // A hosted effect is the same problem as a hosted instrument, but one slot of a chain
        // rather than the part: the rest of the chain still says how the part sat in its mix.
        track.mixer.effects.retain(|slot| slot.file.is_none());
        for slot in &mut track.mixer.effects {
            let old = slot.id;
            slot.id = EffectSlotId(self.allocate_id());
            slots.insert((source.id, old), slot.id);
        }
        Ok(track)
    }

    /// Writes the carried timeline maps over `at..end`.
    fn splice_timeline(
        &mut self,
        timeline: &Timeline,
        options: &PlaceOptions,
        at: Ticks,
        end: Ticks,
        had_after: bool,
    ) -> Result<()> {
        let carry = options.carry;
        if carry.timing {
            let restore = had_after.then(|| TempoPoint {
                tick: end,
                bpm: self.tempo_map.bpm_at(end),
                ramp: false,
            });
            let points = splice(
                self.tempo_map.points(),
                &timeline.tempo,
                |p| p.tick,
                |p, tick| TempoPoint { tick, ..*p },
                at,
                end,
                restore,
            );
            self.tempo_map = TempoMap::from_points(points)?;
            let restore = had_after.then(|| SignaturePoint {
                tick: end,
                signature: self.signatures.signature_at(end),
            });
            let points = splice(
                self.signatures.points(),
                &timeline.signatures,
                |p| p.tick,
                |p, tick| SignaturePoint { tick, ..*p },
                at,
                end,
                restore,
            );
            self.signatures = SignatureMap::from_points(points);
        }
        if carry.harmony {
            let keys: Vec<KeyPoint> = timeline
                .keys
                .iter()
                .map(|point| KeyPoint {
                    tick: point.tick,
                    key: point.key.transposed(options.transpose),
                })
                .collect();
            let restore = had_after.then(|| KeyPoint {
                tick: end,
                key: self.harmony.key_at(end),
            });
            let points = splice(
                self.harmony.keys.points(),
                &keys,
                |p| p.tick,
                |p, tick| KeyPoint { tick, ..*p },
                at,
                end,
                restore,
            );
            self.harmony.keys = KeyMap::from_points(points);
            // Chords are numerals against the key, so a transposed key carries them with it.
            let restore = had_after.then(|| ChordPoint {
                tick: end,
                chord: self.harmony.numeral_at(end),
            });
            let points = splice(
                self.harmony.chords.points(),
                &timeline.chords,
                |p| p.tick,
                |p, tick| ChordPoint { tick, ..*p },
                at,
                end,
                restore,
            );
            self.harmony.chords = ChordMap::new(points);
        }
        if carry.sections {
            let restore = SectionPoint {
                tick: end,
                label: self.sections.label_at(end).map(String::from),
            };
            let points = splice(
                self.sections.points(),
                &timeline.sections,
                |p| p.tick,
                |p, tick| SectionPoint {
                    tick,
                    label: p.label.clone(),
                },
                at,
                end,
                Some(restore),
            );
            self.sections = SectionMap::new(points);
        }
        if carry.lyrics {
            let restore = LyricLine {
                tick: end,
                text: self.lyrics.text_at(end).map(String::from),
            };
            let points = splice(
                self.lyrics.points(),
                &timeline.lyrics,
                |p| p.tick,
                |p, tick| LyricLine {
                    tick,
                    text: p.text.clone(),
                },
                at,
                end,
                Some(restore),
            );
            self.lyrics = LyricMap::new(points);
        }
        Ok(())
    }
}

/// A lane's target on the placed tracks, or `None` when its track was not made here.
fn retarget(
    target: ParamTarget,
    map: &BTreeMap<TrackId, TrackId>,
    slots: &BTreeMap<(TrackId, EffectSlotId), EffectSlotId>,
    into: &BTreeMap<TrackId, TrackId>,
) -> Option<ParamTarget> {
    let placed = |track: TrackId| (!into.contains_key(&track)).then(|| map.get(&track).copied())?;
    Some(match target {
        ParamTarget::TrackGain(track) => ParamTarget::TrackGain(placed(track)?),
        ParamTarget::TrackPan(track) => ParamTarget::TrackPan(placed(track)?),
        ParamTarget::Instrument { track, param } => ParamTarget::Instrument {
            track: placed(track)?,
            param,
        },
        ParamTarget::Output { track, to, tap } => ParamTarget::Output {
            track: placed(track)?,
            to: match to {
                Destination::Master => Destination::Master,
                Destination::Bus(bus) => Destination::Bus(*map.get(&bus)?),
            },
            tap,
        },
        ParamTarget::Effect {
            track: Some(track),
            slot,
            param,
        } => ParamTarget::Effect {
            track: Some(placed(track)?),
            slot: *slots.get(&(track, slot))?,
            param,
        },
        ParamTarget::Effect { track: None, .. }
        | ParamTarget::MasterGain
        | ParamTarget::MasterPan => {
            return None;
        }
    })
}

/// Moves a clip's pitched content by `semitones`, and says how many notes fell off the keyboard.
fn transpose_clip(clip: &mut MidiClip, semitones: i32) -> usize {
    let before = clip.notes.len();
    clip.notes.retain_mut(|note| {
        let pitch = i32::from(note.pitch) + semitones;
        if (0..=127).contains(&pitch) {
            note.pitch = pitch as u8;
            true
        } else {
            false
        }
    });
    for line in &mut clip.glissandi {
        for point in &mut line.path {
            point.value = (point.value + semitones as f32).clamp(0.0, 127.0);
        }
        line.steps = PitchClasses::from_classes(
            line.steps
                .classes()
                .map(|class| (i32::from(class) + semitones).rem_euclid(12) as u8),
        );
    }
    before - clip.notes.len()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::project::{Note, Output};
    use crate::theory::key::Key;
    use crate::theory::numeral::Numeral;
    use crate::time::TimeSignature;

    const BAR: Ticks = Ticks(3840);

    fn bars(n: i64) -> Ticks {
        Ticks(BAR.0 * n)
    }

    /// Eight bars in A minor at 90 BPM: a verse, then a chorus from bar 5 at 100 BPM in C major,
    /// with a lead line of one note a bar and a bass routed through a bus.
    fn song() -> (Project, TrackId, TrackId, TrackId) {
        let mut project = Project::new("Source", 48_000.0);
        project.set_bpm(90.0);
        project.tempo_map.set_point(bars(4), 100.0);
        project
            .harmony
            .keys
            .set_initial(Key::parse("A minor").unwrap());
        project
            .harmony
            .keys
            .set_point(bars(4), Key::parse("C major").unwrap());
        project
            .harmony
            .chords
            .set_point(Ticks::ZERO, Some(Numeral::parse("i").unwrap()));
        project
            .harmony
            .chords
            .set_point(bars(4), Some(Numeral::parse("IV").unwrap()));
        project
            .sections
            .set_point(Ticks::ZERO, Some("Verse".into()));
        project.sections.set_point(bars(4), Some("Chorus".into()));
        project.lyrics.set_line(bars(4), Some("サビの歌詞".into()));
        let lead = project.add_instrument_track("Lead", "x");
        let clip = project
            .add_midi_clip(lead, "Line", Ticks::ZERO, bars(8))
            .unwrap();
        for bar in 0..8 {
            project.midi_clip_mut(clip).unwrap().notes.push(Note::new(
                60 + bar as u8,
                bars(bar),
                BAR,
            ));
        }
        let bus = project.add_bus_track("Verb");
        let bass = project.add_instrument_track("Bass", "x");
        project.track_mut(bass).unwrap().outputs = vec![Output {
            to: Destination::Bus(bus),
            ..Output::master()
        }];
        let low = project
            .add_midi_clip(bass, "Low", Ticks::ZERO, bars(8))
            .unwrap();
        project
            .midi_clip_mut(low)
            .unwrap()
            .notes
            .push(Note::new(36, Ticks::ZERO, bars(8)));
        (project, lead, bass, bus)
    }

    fn medley() -> PlaceOptions {
        PlaceOptions {
            at: Ticks::ZERO,
            transpose: 0,
            into: BTreeMap::new(),
            carry: Carry::ALL,
        }
    }

    fn notes_on(project: &Project, track: TrackId) -> Vec<(i64, u8, i64)> {
        let mut found: Vec<_> = project
            .track(track)
            .unwrap()
            .kind
            .note_clips()
            .unwrap()
            .iter()
            .flat_map(|clip| {
                clip.notes.iter().map(move |note| {
                    (
                        (clip.start + note.start).raw(),
                        note.pitch,
                        note.length.raw(),
                    )
                })
            })
            .collect();
        found.sort();
        found
    }

    #[test]
    fn a_chorus_lands_at_the_bar_asked_with_its_own_notes_and_timeline() {
        let (source, lead, _, _) = song();
        let excerpt = Excerpt::cut(&source, None, &[lead], bars(4), bars(8)).unwrap();
        assert_eq!(excerpt.length(), bars(4));

        let mut dest = Project::new("Medley", 48_000.0);
        dest.set_bpm(120.0);
        let placement = dest
            .place_excerpt(
                &excerpt,
                &PlaceOptions {
                    at: bars(2),
                    ..medley()
                },
                &mut NoAssets,
            )
            .unwrap();
        assert_eq!(placement.range, (bars(2), bars(6)));
        let placed = placement.tracks[0].track;
        assert_eq!(placement.tracks[0].source, lead);
        assert!(placement.tracks[0].created);
        // The chorus's four notes, one a bar, starting where it was asked to.
        assert_eq!(
            notes_on(&dest, placed),
            (0..4)
                .map(|bar| (bars(2 + bar).raw(), 64 + bar as u8, BAR.raw()))
                .collect::<Vec<_>>()
        );
        // Its timeline under it: 100 BPM in C major, Chorus, IV, and the lyric line.
        assert_eq!(dest.tempo_map.bpm_at(Ticks::ZERO), 120.0);
        assert_eq!(dest.tempo_map.bpm_at(bars(3)), 100.0);
        assert_eq!(dest.harmony.key_at(bars(3)).to_text(), "C major");
        assert_eq!(dest.harmony.numeral_at(bars(3)).unwrap().to_string(), "IV");
        assert_eq!(dest.sections.label_at(bars(3)), Some("Chorus"));
        assert_eq!(dest.lyrics.text_at(bars(3)), Some("サビの歌詞"));
        assert!(dest.conflicting_object_id().is_none());
    }

    #[test]
    fn the_song_after_a_placement_reads_as_it_did() {
        let (source, lead, _, _) = song();
        let excerpt = Excerpt::cut(&source, None, &[lead], bars(4), bars(8)).unwrap();
        let mut dest = Project::new("Medley", 48_000.0);
        dest.set_bpm(120.0);
        dest.harmony
            .keys
            .set_initial(Key::parse("E major").unwrap());
        dest.sections.set_point(Ticks::ZERO, Some("Intro".into()));
        let tail = dest.add_instrument_track("Tail", "x");
        dest.add_midi_clip(tail, "Later", bars(10), bars(2))
            .unwrap();

        dest.place_excerpt(&excerpt, &medley(), &mut NoAssets)
            .unwrap();
        assert_eq!(dest.tempo_map.bpm_at(bars(5)), 120.0);
        assert_eq!(dest.harmony.key_at(bars(5)).to_text(), "E major");
        assert_eq!(dest.sections.label_at(bars(5)), Some("Intro"));
        assert_eq!(dest.lyrics.text_at(bars(5)), None);
    }

    #[test]
    fn a_cut_shortens_the_notes_it_crosses_and_drops_the_ones_outside() {
        let (source, _, bass, _) = song();
        // The bass holds one note over all eight bars; the cut keeps the part from bar 3 to 5,
        // which starts after the note did and so takes none of it.
        let excerpt = Excerpt::cut(&source, None, &[bass], bars(2), bars(4)).unwrap();
        let cut = excerpt.tracks().iter().find(|t| t.id == bass).unwrap();
        assert!(
            cut.kind
                .note_clips()
                .unwrap()
                .iter()
                .all(|clip| clip.notes.is_empty())
        );
        // From the start, the note is kept and shortened to the cut.
        let excerpt = Excerpt::cut(&source, None, &[bass], Ticks::ZERO, bars(3)).unwrap();
        let bass_track = excerpt.tracks().iter().find(|t| t.id == bass).unwrap();
        let notes = &bass_track.kind.note_clips().unwrap()[0].notes;
        assert_eq!(notes.len(), 1);
        assert_eq!(notes[0].length, bars(3));
    }

    #[test]
    fn a_routed_part_brings_its_bus_and_arrives_routed_through_the_copy() {
        let (source, _, bass, bus) = song();
        let excerpt = Excerpt::cut(&source, None, &[bass], Ticks::ZERO, bars(4)).unwrap();
        assert_eq!(
            excerpt.tracks().iter().map(|t| t.id).collect::<Vec<_>>(),
            vec![bus, bass]
        );
        let mut dest = Project::new("Medley", 48_000.0);
        let placement = dest
            .place_excerpt(&excerpt, &medley(), &mut NoAssets)
            .unwrap();
        let placed = |id| {
            placement
                .tracks
                .iter()
                .find(|p| p.source == id)
                .unwrap()
                .track
        };
        assert_eq!(
            dest.track(placed(bass)).unwrap().outputs[0].to,
            Destination::Bus(placed(bus))
        );
    }

    #[test]
    fn a_transposed_part_moves_its_key_but_not_its_drums() {
        let (mut source, lead, _, _) = song();
        let drums = source.add_drum_track("Drums", "x");
        let hits = source
            .add_midi_clip(drums, "Beat", Ticks::ZERO, bars(4))
            .unwrap();
        source
            .midi_clip_mut(hits)
            .unwrap()
            .notes
            .push(Note::new(36, Ticks::ZERO, Ticks::QUARTER));
        let excerpt = Excerpt::cut(&source, None, &[lead, drums], Ticks::ZERO, bars(4)).unwrap();
        let mut dest = Project::new("Mashup", 48_000.0);
        let placement = dest
            .place_excerpt(
                &excerpt,
                &PlaceOptions {
                    transpose: 3,
                    ..medley()
                },
                &mut NoAssets,
            )
            .unwrap();
        let placed = |id| {
            placement
                .tracks
                .iter()
                .find(|p| p.source == id)
                .unwrap()
                .track
        };
        assert_eq!(notes_on(&dest, placed(lead))[0].1, 63);
        assert_eq!(notes_on(&dest, placed(drums))[0].1, 36);
        assert_eq!(dest.harmony.key_at(Ticks::ZERO).to_text(), "C minor");
        // The chord is a numeral against the key, so it moved with it.
        assert_eq!(
            dest.harmony.chord_at(Ticks::ZERO).unwrap().to_string(),
            "Cm"
        );
    }

    #[test]
    fn notes_onto_a_named_track_keep_its_sound_and_leave_the_timeline_when_asked() {
        let (source, lead, _, _) = song();
        let excerpt = Excerpt::cut(&source, None, &[lead], bars(4), bars(8)).unwrap();
        let mut dest = Project::new("Mashup", 48_000.0);
        dest.set_bpm(128.0);
        dest.harmony
            .keys
            .set_initial(Key::parse("G major").unwrap());
        let vocal = dest.add_singer_track("Vocal", "x");
        let tracks = dest.tracks.len();
        let placement = dest
            .place_excerpt(
                &excerpt,
                &PlaceOptions {
                    into: BTreeMap::from([(lead, vocal)]),
                    carry: Carry {
                        timing: false,
                        harmony: false,
                        sections: false,
                        lyrics: false,
                    },
                    ..medley()
                },
                &mut NoAssets,
            )
            .unwrap();
        assert_eq!(dest.tracks.len(), tracks, "no track was made");
        assert_eq!(notes_on(&dest, vocal).len(), 4);
        assert_eq!(placement.resing, vec![vocal]);
        assert_eq!(dest.tempo_map.bpm_at(bars(2)), 128.0);
        assert_eq!(dest.harmony.key_at(bars(2)).to_text(), "G major");
    }

    #[test]
    fn a_track_already_busy_in_the_range_or_of_the_wrong_kind_refuses_and_changes_nothing() {
        let (source, lead, _, _) = song();
        let excerpt = Excerpt::cut(&source, None, &[lead], Ticks::ZERO, bars(4)).unwrap();
        let mut dest = Project::new("Mashup", 48_000.0);
        let keys = dest.add_instrument_track("Keys", "x");
        dest.add_midi_clip(keys, "Busy", bars(1), bars(1)).unwrap();
        let drums = dest.add_drum_track("Drums", "x");
        let before = dest.clone();
        for into in [keys, drums] {
            let error = dest
                .place_excerpt(
                    &excerpt,
                    &PlaceOptions {
                        into: BTreeMap::from([(lead, into)]),
                        ..medley()
                    },
                    &mut NoAssets,
                )
                .unwrap_err();
            assert!(matches!(error, CoreError::InvalidExcerpt(_)), "{error}");
            assert_eq!(dest, before);
        }
    }

    #[test]
    fn a_looped_clip_cut_in_its_third_pass_plays_that_pass() {
        let mut source = Project::new("Loop", 48_000.0);
        let track = source.add_instrument_track("Riff", "x");
        let clip = source
            .add_midi_clip(track, "Riff", Ticks::ZERO, BAR)
            .unwrap();
        {
            let clip = source.midi_clip_mut(clip).unwrap();
            clip.notes.push(Note::new(60, Ticks::ZERO, Ticks::QUARTER));
            clip.notes
                .push(Note::new(67, Ticks::QUARTER * 2, Ticks::QUARTER));
            clip.loop_end = bars(4);
        }
        let excerpt = Excerpt::cut(&source, None, &[track], bars(2), bars(3)).unwrap();
        let mut dest = Project::new("Medley", 48_000.0);
        let placement = dest
            .place_excerpt(&excerpt, &medley(), &mut NoAssets)
            .unwrap();
        assert_eq!(
            notes_on(&dest, placement.tracks[0].track),
            vec![
                (0, 60, Ticks::QUARTER.raw()),
                ((Ticks::QUARTER * 2).raw(), 67, Ticks::QUARTER.raw())
            ]
        );
    }

    #[test]
    fn a_sung_part_arrives_without_its_take_and_asks_to_be_sung() {
        let mut source = Project::new("Song", 48_000.0);
        let singer = source.add_singer_track("Lead", "x");
        let clip = source
            .add_midi_clip(singer, "Hook", Ticks::ZERO, BAR)
            .unwrap();
        source
            .midi_clip_mut(clip)
            .unwrap()
            .notes
            .push(Note::new(64, Ticks::ZERO, Ticks::QUARTER));
        let excerpt = Excerpt::cut(&source, None, &[], Ticks::ZERO, BAR).unwrap();
        let mut dest = Project::new("Medley", 48_000.0);
        let placement = dest
            .place_excerpt(&excerpt, &medley(), &mut NoAssets)
            .unwrap();
        let placed = placement.tracks[0].track;
        assert_eq!(placement.resing, vec![placed]);
        assert!(
            dest.track(placed)
                .unwrap()
                .kind
                .as_singer()
                .unwrap()
                .take
                .is_none()
        );
    }

    #[test]
    fn a_meter_change_inside_the_range_travels_with_it() {
        let (mut source, lead, _, _) = song();
        source
            .signatures
            .set_point(bars(6), TimeSignature::new(3, 4));
        let excerpt = Excerpt::cut(&source, None, &[lead], bars(4), bars(8)).unwrap();
        let mut dest = Project::new("Medley", 48_000.0);
        dest.place_excerpt(
            &excerpt,
            &PlaceOptions {
                at: bars(1),
                ..medley()
            },
            &mut NoAssets,
        )
        .unwrap();
        assert_eq!(
            dest.signatures.signature_at(bars(3)),
            TimeSignature::new(3, 4)
        );
        assert_eq!(
            dest.signatures.signature_at(bars(2)),
            TimeSignature::new(4, 4)
        );
    }

    #[test]
    fn an_empty_or_backwards_range_is_refused() {
        let (source, lead, _, _) = song();
        assert!(Excerpt::cut(&source, None, &[lead], bars(4), bars(4)).is_err());
        assert!(Excerpt::cut(&source, None, &[lead], bars(4), bars(2)).is_err());
        assert!(Excerpt::cut(&source, None, &[], bars(20), bars(24)).is_err());
    }
}
