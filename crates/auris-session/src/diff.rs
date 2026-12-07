//! What changed between two versions of a document, in the song's own terms.
//!
//! A line diff of two saved files answers the wrong question. The document is JSON in which a
//! note is half a dozen lines and a clip moved by a bar rewrites nothing but one number, so the
//! diff a text tool prints is either noise or silence. [`diff_projects`] compares the documents
//! themselves instead and reports in the units somebody editing the song works in: tracks and
//! clips by id, notes by where they sit and what they play, the timeline maps by the bars they
//! change.
//!
//! The report is data, never words. The session may not decide what a frontend says, so every
//! kind of change is a field or an enum here; the agent tools hand the same value over as JSON.
//! Where a part of the document is not itemised — the mixer strip of a track, the document's
//! tuning — the report names the field that differs rather than staying quiet: two documents
//! that differ in anything a listener could hear never produce an empty report.
//!
//! Bars are numbered by the later document's meter, so every position in one report is read
//! against one ruler.

use std::collections::{BTreeMap, HashMap};

use auris_core::Project;
use auris_core::project::{AudioClip, ClipId, MidiClip, Note, Track, TrackId};
use auris_core::time::{SignatureMap, TICKS_PER_QUARTER, Ticks};
use serde::{Deserialize, Serialize};
use serde_json::Value;

/// Everything that differs between two documents, grouped the way a song is read.
#[derive(Clone, Debug, Default, PartialEq, Serialize)]
pub struct ProjectDiff {
    /// Tempo, meter, key, chords, sections and lyric lines that were written, moved or erased.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub timeline: Vec<TimelineChange>,
    /// Automation lanes that gained, lost or changed points.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub automation: Vec<LaneChange>,
    /// Tracks that were added, removed or changed, in the later document's order, removed ones
    /// last.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub tracks: Vec<TrackChange>,
    /// Other document fields that differ, by their serialized name (`tuning`, `master`,
    /// `loop_region`, …). Identifiers, not words: a frontend maps them to its own text.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub settings: Vec<String>,
}

impl ProjectDiff {
    /// `true` when the two documents hold the same song.
    pub fn is_empty(&self) -> bool {
        self.timeline.is_empty()
            && self.automation.is_empty()
            && self.tracks.is_empty()
            && self.settings.is_empty()
    }
}

/// One of the maps laid along the timeline beside the tracks.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum TimelineMap {
    /// Tempo changes.
    Tempo,
    /// Time-signature changes.
    Signature,
    /// Key changes.
    Key,
    /// Chords.
    Chord,
    /// Section labels — イントロ, Aメロ, サビ.
    Section,
    /// Lyric lines as read, not as sung on notes.
    Lyric,
}

/// How many items appeared, disappeared or changed in place.
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Counts {
    /// Items only the later document has.
    pub added: usize,
    /// Items only the earlier document has.
    pub removed: usize,
    /// Items both documents have, in a different form.
    pub changed: usize,
}

impl Counts {
    /// `true` when nothing was counted.
    pub fn is_empty(&self) -> bool {
        self.added == 0 && self.removed == 0 && self.changed == 0
    }
}

/// An inclusive run of 1-based bars.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Bars {
    /// The first bar touched.
    pub first: u32,
    /// The last bar touched; equal to `first` for a single bar.
    pub last: u32,
}

/// A value before and after.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Change<T> {
    /// In the earlier document.
    pub from: T,
    /// In the later document.
    pub to: T,
}

/// Whether an item is new, gone or present in both documents.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Presence {
    /// Only in the later document.
    Added,
    /// Only in the earlier document.
    Removed,
    /// In both, with a difference.
    Changed,
}

/// Points of one timeline map that differ, matched by the tick they stand on.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct TimelineChange {
    /// Which map.
    pub map: TimelineMap,
    /// Points written, erased or rewritten.
    pub points: Counts,
    /// Where those points stand.
    pub bars: Bars,
}

/// Points of one automation lane that differ, or a lane that appeared or went away.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct LaneChange {
    /// The parameter the lane drives.
    pub target: auris_core::param::ParamTarget,
    /// Whether the lane itself is new, gone, or rewritten.
    pub change: Presence,
    /// Points written, erased or moved to another value.
    pub points: Counts,
    /// Where those points stand; absent when only the lane's curve shape changed.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub bars: Option<Bars>,
}

/// One track that differs.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct TrackChange {
    /// The track, by the id both documents share.
    pub track: TrackId,
    /// Its name in the later document, or in the earlier one when it was removed.
    pub name: String,
    /// Whether the track is new, gone, or edited.
    pub change: Presence,
    /// The earlier name, when the track was renamed.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub renamed_from: Option<String>,
    /// The track's kind before and after, when it was converted (an instrument made a drum
    /// track, say).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub kind: Option<Change<&'static str>>,
    /// Its index top to bottom before and after, when it was moved past another track.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub position: Option<Change<usize>>,
    /// Other parts of the track that differ: `instrument` for the sound it plays, otherwise
    /// the serialized field name (`mixer`, `outputs`, `comments`, `color`, …).
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub fields: Vec<String>,
    /// Clips that were added, removed or edited, in the later document's order, removed ones
    /// last. A track that was added or removed lists every clip it holds.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub clips: Vec<ClipChange>,
}

/// One clip that differs.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct ClipChange {
    /// The clip, by the id both documents share.
    pub clip: ClipId,
    /// Its name in the later document, or in the earlier one when it was removed.
    pub name: String,
    /// Whether the clip is new, gone, or edited.
    pub change: Presence,
    /// Where the change lies: the whole clip when it was added or removed, otherwise the notes
    /// that changed and the clip's edges when they moved.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub bars: Option<Bars>,
    /// The clip's start on the timeline in ticks, when it was moved.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub start: Option<Change<i64>>,
    /// The clip's length — ticks for a note clip, frames for an audio clip — when it was
    /// trimmed or extended.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub length: Option<Change<i64>>,
    /// The earlier name, when the clip was renamed.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub renamed_from: Option<String>,
    /// Notes written, erased or edited, for a note clip whose notes differ. A note that kept
    /// its pitch and moved by less than a beat counts as edited, not as one erased and one
    /// written, so quantising a part reads as the edit it is.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub notes: Option<Counts>,
    /// Other fields of the clip that differ, by serialized name (`muted`, `bend`,
    /// `controllers`, `gain_db`, …).
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub fields: Vec<String>,
}

/// Compares two documents and reports what changed from `before` to `after`.
pub fn diff_projects(before: &Project, after: &Project) -> ProjectDiff {
    let ruler = &after.signatures;
    let mut timeline = Vec::new();
    let maps: [(TimelineMap, Value, Value); 6] = [
        (
            TimelineMap::Tempo,
            json(&before.tempo_map)["points"].take(),
            json(&after.tempo_map)["points"].take(),
        ),
        (
            TimelineMap::Signature,
            json(&before.signatures)["points"].take(),
            json(&after.signatures)["points"].take(),
        ),
        (
            TimelineMap::Key,
            json(&before.harmony.keys)["points"].take(),
            json(&after.harmony.keys)["points"].take(),
        ),
        (
            TimelineMap::Chord,
            json(&before.harmony.chords)["points"].take(),
            json(&after.harmony.chords)["points"].take(),
        ),
        (
            TimelineMap::Section,
            json(&before.sections)["points"].take(),
            json(&after.sections)["points"].take(),
        ),
        (
            TimelineMap::Lyric,
            json(&before.lyrics)["points"].take(),
            json(&after.lyrics)["points"].take(),
        ),
    ];
    for (map, old, new) in maps {
        let (points, ticks) = diff_points(&old, &new);
        if let Some(bars) = bars_of(ticks, ruler) {
            timeline.push(TimelineChange { map, points, bars });
        }
    }
    ProjectDiff {
        timeline,
        automation: diff_automation(before, after, ruler),
        tracks: diff_tracks(before, after, ruler),
        settings: changed_keys(
            &json(before),
            &json(after),
            &[
                "format_version",
                "saved_by",
                "next_id",
                "tempo_map",
                "signatures",
                "harmony",
                "sections",
                "lyrics",
                "automation",
                "tracks",
            ],
        ),
    }
}

fn json<T: Serialize>(value: &T) -> Value {
    serde_json::to_value(value).unwrap_or(Value::Null)
}

/// Serialized field names whose values differ between two objects, skipping `skip`.
fn changed_keys(before: &Value, after: &Value, skip: &[&str]) -> Vec<String> {
    let empty = serde_json::Map::new();
    let old = before.as_object().unwrap_or(&empty);
    let new = after.as_object().unwrap_or(&empty);
    let mut keys: Vec<&String> = old.keys().chain(new.keys()).collect();
    keys.sort();
    keys.dedup();
    keys.into_iter()
        .filter(|key| !skip.contains(&key.as_str()))
        .filter(|key| old.get(*key) != new.get(*key))
        .map(|key| key.to_string())
        .collect()
}

/// Matches two serialized point lists by the tick each stands on.
///
/// Returns the counts and the ticks of every point that differs.
fn diff_points(before: &Value, after: &Value) -> (Counts, Vec<Ticks>) {
    let index = |points: &Value| -> BTreeMap<i64, Value> {
        points
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|point| {
                let tick = point.get("tick").or_else(|| point.get("at"))?.as_i64()?;
                Some((tick, point.clone()))
            })
            .collect()
    };
    let old = index(before);
    let new = index(after);
    let mut counts = Counts::default();
    let mut ticks = Vec::new();
    for (tick, point) in &old {
        match new.get(tick) {
            None => counts.removed += 1,
            Some(other) if other != point => counts.changed += 1,
            Some(_) => continue,
        }
        ticks.push(Ticks(*tick));
    }
    for tick in new.keys().filter(|tick| !old.contains_key(tick)) {
        counts.added += 1;
        ticks.push(Ticks(*tick));
    }
    (counts, ticks)
}

/// The run of bars the ticks fall in, or `None` for no ticks at all.
fn bars_of(ticks: impl IntoIterator<Item = Ticks>, ruler: &SignatureMap) -> Option<Bars> {
    let mut iter = ticks.into_iter();
    let first = iter.next()?;
    let (low, high) = iter.fold((first, first), |(low, high), tick| {
        (low.min(tick), high.max(tick))
    });
    Some(Bars {
        first: ruler.bar_of(low),
        last: ruler.bar_of(high),
    })
}

fn diff_automation(before: &Project, after: &Project, ruler: &SignatureMap) -> Vec<LaneChange> {
    let mut changes = Vec::new();
    let empty = Value::Array(Vec::new());
    for lane in after.automation.lanes() {
        let new = json(lane);
        let (change, old) = match before.automation.lane(lane.target) {
            Some(old) => (Presence::Changed, json(old)),
            None => (Presence::Added, Value::Null),
        };
        if old == new {
            continue;
        }
        let (points, ticks) = diff_points(old.get("points").unwrap_or(&empty), &new["points"]);
        changes.push(LaneChange {
            target: lane.target,
            change,
            points,
            bars: bars_of(ticks, ruler),
        });
    }
    for lane in before.automation.lanes() {
        if after.automation.lane(lane.target).is_none() {
            let (points, ticks) = diff_points(&json(lane)["points"], &empty);
            changes.push(LaneChange {
                target: lane.target,
                change: Presence::Removed,
                points,
                bars: bars_of(ticks, ruler),
            });
        }
    }
    changes
}

fn diff_tracks(before: &Project, after: &Project, ruler: &SignatureMap) -> Vec<TrackChange> {
    let old: HashMap<TrackId, (usize, &Track)> = before
        .tracks
        .iter()
        .enumerate()
        .map(|(index, track)| (track.id, (index, track)))
        .collect();
    let moved = moved_tracks(before, after);
    let mut changes = Vec::new();
    for (index, track) in after.tracks.iter().enumerate() {
        let change = match old.get(&track.id) {
            None => whole_track(track, Presence::Added, ruler),
            Some((old_index, old_track)) => {
                let position = moved.contains(&track.id).then_some(Change {
                    from: *old_index,
                    to: index,
                });
                match edited_track(old_track, track, position, ruler) {
                    Some(change) => change,
                    None => continue,
                }
            }
        };
        changes.push(change);
    }
    for track in &before.tracks {
        if !after.tracks.iter().any(|other| other.id == track.id) {
            changes.push(whole_track(track, Presence::Removed, ruler));
        }
    }
    changes
}

/// Tracks present in both documents that changed place relative to the others.
///
/// The tracks outside a longest common ordering, so dragging one track to the top reports that
/// track and not every track it passed.
fn moved_tracks(before: &Project, after: &Project) -> Vec<TrackId> {
    let old: Vec<TrackId> = before
        .tracks
        .iter()
        .map(|track| track.id)
        .filter(|id| after.tracks.iter().any(|track| track.id == *id))
        .collect();
    let new: Vec<TrackId> = after
        .tracks
        .iter()
        .map(|track| track.id)
        .filter(|id| old.contains(id))
        .collect();
    if old == new {
        return Vec::new();
    }
    let (n, m) = (old.len(), new.len());
    let mut table = vec![vec![0usize; m + 1]; n + 1];
    for i in (0..n).rev() {
        for j in (0..m).rev() {
            table[i][j] = if old[i] == new[j] {
                table[i + 1][j + 1] + 1
            } else {
                table[i + 1][j].max(table[i][j + 1])
            };
        }
    }
    let mut kept = Vec::new();
    let (mut i, mut j) = (0, 0);
    while i < n && j < m {
        if old[i] == new[j] {
            kept.push(old[i]);
            i += 1;
            j += 1;
        } else if table[i + 1][j] >= table[i][j + 1] {
            i += 1;
        } else {
            j += 1;
        }
    }
    new.into_iter().filter(|id| !kept.contains(id)).collect()
}

/// A track that exists on one side only, listing every clip it holds.
fn whole_track(track: &Track, change: Presence, ruler: &SignatureMap) -> TrackChange {
    let clips = match change {
        Presence::Added => diff_clips(&Clips::default(), &Clips::of(track), ruler),
        _ => diff_clips(&Clips::of(track), &Clips::default(), ruler),
    };
    TrackChange {
        track: track.id,
        name: track.name.clone(),
        change,
        renamed_from: None,
        kind: None,
        position: None,
        fields: Vec::new(),
        clips,
    }
}

fn edited_track(
    before: &Track,
    after: &Track,
    position: Option<Change<usize>>,
    ruler: &SignatureMap,
) -> Option<TrackChange> {
    let kind = (before.kind.label() != after.kind.label()).then(|| Change {
        from: before.kind.label(),
        to: after.kind.label(),
    });
    let mut fields = changed_keys(&json(before), &json(after), &["id", "name", "kind"]);
    if kind.is_none() && json(&without_clips(before)) != json(&without_clips(after)) {
        fields.insert(0, "instrument".into());
    }
    let clips = diff_clips(&Clips::of(before), &Clips::of(after), ruler);
    let renamed_from = (before.name != after.name).then(|| before.name.clone());
    if kind.is_none()
        && position.is_none()
        && fields.is_empty()
        && clips.is_empty()
        && renamed_from.is_none()
    {
        return None;
    }
    Some(TrackChange {
        track: after.id,
        name: after.name.clone(),
        change: Presence::Changed,
        renamed_from,
        kind,
        position,
        fields,
        clips,
    })
}

/// The track's kind with its clips taken out, so what is left is the sound it plays.
fn without_clips(track: &Track) -> auris_core::project::TrackKind {
    let mut kind = track.kind.clone();
    if let Some(clips) = kind.note_clips_mut() {
        clips.clear();
    }
    if let Some(audio) = kind.as_audio_mut() {
        audio.clips.clear();
    }
    kind
}

/// A track's clips of either kind, so one comparison serves both.
#[derive(Default)]
struct Clips<'a> {
    notes: Vec<&'a MidiClip>,
    audio: Vec<&'a AudioClip>,
}

impl<'a> Clips<'a> {
    fn of(track: &'a Track) -> Self {
        Self {
            notes: track.kind.note_clips().into_iter().flatten().collect(),
            audio: track
                .kind
                .as_audio()
                .map(|audio| audio.clips.iter().collect())
                .unwrap_or_default(),
        }
    }
}

fn diff_clips(before: &Clips<'_>, after: &Clips<'_>, ruler: &SignatureMap) -> Vec<ClipChange> {
    let mut changes = Vec::new();
    for clip in &after.notes {
        let old = before.notes.iter().find(|old| old.id == clip.id);
        if let Some(change) = diff_note_clip(old.copied(), Some(clip), ruler) {
            changes.push(change);
        }
    }
    for clip in &after.audio {
        let old = before.audio.iter().find(|old| old.id == clip.id);
        if let Some(change) = diff_audio_clip(old.copied(), Some(clip), ruler) {
            changes.push(change);
        }
    }
    for clip in &before.notes {
        if !after.notes.iter().any(|new| new.id == clip.id) {
            changes.extend(diff_note_clip(Some(clip), None, ruler));
        }
    }
    for clip in &before.audio {
        if !after.audio.iter().any(|new| new.id == clip.id) {
            changes.extend(diff_audio_clip(Some(clip), None, ruler));
        }
    }
    changes
}

fn diff_note_clip(
    before: Option<&MidiClip>,
    after: Option<&MidiClip>,
    ruler: &SignatureMap,
) -> Option<ClipChange> {
    let span = |clip: &MidiClip| {
        bars_of(
            [
                clip.start,
                clip.start + clip.length.max(Ticks(1)) - Ticks(1),
            ],
            ruler,
        )
    };
    let (clip, change, bars, notes) = match (before, after) {
        (None, Some(clip)) => {
            let notes = Counts {
                added: clip.notes.len(),
                ..Counts::default()
            };
            (clip, Presence::Added, span(clip), notes)
        }
        (Some(clip), None) => {
            let notes = Counts {
                removed: clip.notes.len(),
                ..Counts::default()
            };
            (clip, Presence::Removed, span(clip), notes)
        }
        (Some(old), Some(new)) => {
            if old == new {
                return None;
            }
            let (notes, old_ticks, new_ticks) = diff_notes(&old.notes, &new.notes);
            let mut ticks: Vec<Ticks> = old_ticks
                .into_iter()
                .map(|tick| old.start + tick)
                .chain(new_ticks.into_iter().map(|tick| new.start + tick))
                .collect();
            if old.start != new.start || old.length != new.length {
                ticks.extend([old.start, new.start]);
                ticks.push(old.start + old.length.max(Ticks(1)) - Ticks(1));
                ticks.push(new.start + new.length.max(Ticks(1)) - Ticks(1));
            }
            let fields = changed_keys(
                &json(old),
                &json(new),
                &["id", "name", "start", "length", "notes"],
            );
            return Some(ClipChange {
                clip: new.id,
                name: new.name.clone(),
                change: Presence::Changed,
                bars: bars_of(ticks, ruler),
                start: (old.start != new.start).then_some(Change {
                    from: old.start.0,
                    to: new.start.0,
                }),
                length: (old.length != new.length).then_some(Change {
                    from: old.length.0,
                    to: new.length.0,
                }),
                renamed_from: (old.name != new.name).then(|| old.name.clone()),
                notes: (!notes.is_empty()).then_some(notes),
                fields,
            });
        }
        (None, None) => return None,
    };
    Some(ClipChange {
        clip: clip.id,
        name: clip.name.clone(),
        change,
        bars,
        start: None,
        length: None,
        renamed_from: None,
        notes: (!notes.is_empty()).then_some(notes),
        fields: Vec::new(),
    })
}

fn diff_audio_clip(
    before: Option<&AudioClip>,
    after: Option<&AudioClip>,
    ruler: &SignatureMap,
) -> Option<ClipChange> {
    let (clip, change) = match (before, after) {
        (None, Some(clip)) => (clip, Presence::Added),
        (Some(clip), None) => (clip, Presence::Removed),
        (Some(old), Some(new)) => {
            if old == new {
                return None;
            }
            let length = |clip: &AudioClip| i64::try_from(clip.length_frames).unwrap_or(i64::MAX);
            return Some(ClipChange {
                clip: new.id,
                name: new.name.clone(),
                change: Presence::Changed,
                bars: bars_of([old.start, new.start], ruler),
                start: (old.start != new.start).then_some(Change {
                    from: old.start.0,
                    to: new.start.0,
                }),
                length: (old.length_frames != new.length_frames).then_some(Change {
                    from: length(old),
                    to: length(new),
                }),
                renamed_from: (old.name != new.name).then(|| old.name.clone()),
                notes: None,
                fields: changed_keys(
                    &json(old),
                    &json(new),
                    &["id", "name", "start", "length_frames"],
                ),
            });
        }
        (None, None) => return None,
    };
    Some(ClipChange {
        clip: clip.id,
        name: clip.name.clone(),
        change,
        bars: bars_of([clip.start], ruler),
        start: None,
        length: None,
        renamed_from: None,
        notes: None,
        fields: Vec::new(),
    })
}

/// Matches two note lists and counts what differs.
///
/// Notes have no ids, so they are matched by what they are. First an identical note at the same
/// place; then a note with the same pitch and drum voice at the same place, which was edited
/// (velocity, length, lyric); then, among what is left, notes of the same pitch and voice
/// paired in time order while they lie within a beat of each other, which were moved. Whatever
/// is still unpaired was erased or written.
///
/// Returns the counts and the clip-relative starts of every note that differs, earlier side
/// first.
fn diff_notes(before: &[Note], after: &[Note]) -> (Counts, Vec<Ticks>, Vec<Ticks>) {
    type Key<'a> = (u8, i64, &'a str);
    let mut unmatched_old: HashMap<Key<'_>, Vec<usize>> = HashMap::new();
    for (index, note) in before.iter().enumerate() {
        unmatched_old
            .entry((note.pitch, note.start.0, note.drum_voice.as_str()))
            .or_default()
            .push(index);
    }
    let mut counts = Counts::default();
    let mut old_ticks = Vec::new();
    let mut new_ticks = Vec::new();
    // Pass one: identical notes. Pass two: same place and pitch, edited.
    let mut pending: Vec<usize> = Vec::new();
    for (index, note) in after.iter().enumerate() {
        let slot = unmatched_old
            .get_mut(&(note.pitch, note.start.0, note.drum_voice.as_str()))
            .and_then(|candidates| {
                let at = candidates.iter().position(|&old| before[old] == *note)?;
                Some(candidates.remove(at))
            });
        if slot.is_none() {
            pending.push(index);
        }
    }
    let mut leftover_new = Vec::new();
    for index in pending {
        let note = &after[index];
        let slot = unmatched_old
            .get_mut(&(note.pitch, note.start.0, note.drum_voice.as_str()))
            .and_then(|candidates| (!candidates.is_empty()).then(|| candidates.remove(0)));
        match slot {
            Some(old) => {
                counts.changed += 1;
                old_ticks.push(before[old].start);
                new_ticks.push(note.start);
            }
            None => leftover_new.push(index),
        }
    }
    // Pass three: the same pitch and voice, moved by less than a beat.
    let mut leftover_old: Vec<usize> = unmatched_old.into_values().flatten().collect();
    type Voice<'a> = (u8, &'a str);
    let mut by_voice: BTreeMap<Voice<'_>, (Vec<usize>, Vec<usize>)> = BTreeMap::new();
    leftover_old.sort_unstable();
    for index in leftover_old {
        let note = &before[index];
        by_voice
            .entry((note.pitch, note.drum_voice.as_str()))
            .or_default()
            .0
            .push(index);
    }
    for index in leftover_new {
        let note = &after[index];
        by_voice
            .entry((note.pitch, note.drum_voice.as_str()))
            .or_default()
            .1
            .push(index);
    }
    for (mut old, mut new) in by_voice.into_values() {
        old.sort_by_key(|&index| before[index].start);
        new.sort_by_key(|&index| after[index].start);
        let (mut i, mut j) = (0, 0);
        while i < old.len() && j < new.len() {
            let (from, to) = (before[old[i]].start, after[new[j]].start);
            if (from.0 - to.0).abs() < TICKS_PER_QUARTER {
                counts.changed += 1;
                old_ticks.push(from);
                new_ticks.push(to);
                i += 1;
                j += 1;
            } else if from < to {
                counts.removed += 1;
                old_ticks.push(from);
                i += 1;
            } else {
                counts.added += 1;
                new_ticks.push(to);
                j += 1;
            }
        }
        for &index in &old[i..] {
            counts.removed += 1;
            old_ticks.push(before[index].start);
        }
        for &index in &new[j..] {
            counts.added += 1;
            new_ticks.push(after[index].start);
        }
    }
    (counts, old_ticks, new_ticks)
}

#[cfg(test)]
mod tests {
    use super::*;

    const BAR: Ticks = Ticks(4 * TICKS_PER_QUARTER);

    /// Two tracks; the lead holds a two-bar riff, the bass one long note.
    fn song() -> (Project, TrackId, ClipId) {
        let mut project = Project::new("Song", 48_000.0);
        let lead = project.add_instrument_track("Lead", "auris.synth.pulse");
        let bass = project.add_instrument_track("Bass", "auris.synth.pulse");
        let riff = project
            .add_midi_clip(lead, "Riff", Ticks::ZERO, BAR + BAR)
            .unwrap();
        let notes = &mut project.midi_clip_mut(riff).unwrap().notes;
        for (index, pitch) in [60, 62, 64, 65, 67, 65, 64, 62].into_iter().enumerate() {
            notes.push(Note::new(
                pitch,
                Ticks(index as i64 * TICKS_PER_QUARTER),
                Ticks::QUARTER,
            ));
        }
        let low = project
            .add_midi_clip(bass, "Root", Ticks::ZERO, BAR)
            .unwrap();
        project
            .midi_clip_mut(low)
            .unwrap()
            .notes
            .push(Note::new(36, Ticks::ZERO, BAR));
        (project, lead, riff)
    }

    fn only_clip(diff: &ProjectDiff) -> &ClipChange {
        assert_eq!(diff.tracks.len(), 1, "{diff:#?}");
        assert_eq!(diff.tracks[0].clips.len(), 1, "{diff:#?}");
        &diff.tracks[0].clips[0]
    }

    #[test]
    fn the_same_song_differs_in_nothing() {
        let (project, ..) = song();
        let mut saved = project.clone();
        saved.saved_by = "0.0.1".into();
        assert!(diff_projects(&project, &saved).is_empty());
    }

    #[test]
    fn a_note_nudged_by_a_sixteenth_is_one_edited_note_not_two() {
        let (before, _, riff) = song();
        let mut after = before.clone();
        after.midi_clip_mut(riff).unwrap().notes[5].start += Ticks(TICKS_PER_QUARTER / 4);
        let diff = diff_projects(&before, &after);
        let clip = only_clip(&diff);
        assert_eq!(
            clip.notes,
            Some(Counts {
                added: 0,
                removed: 0,
                changed: 1
            })
        );
        // The sixth quarter is in bar 2.
        assert_eq!(clip.bars, Some(Bars { first: 2, last: 2 }));
        assert!(clip.start.is_none() && clip.fields.is_empty());
    }

    #[test]
    fn velocity_and_length_edits_count_as_edited_in_place() {
        let (before, _, riff) = song();
        let mut after = before.clone();
        let notes = &mut after.midi_clip_mut(riff).unwrap().notes;
        notes[0].velocity = 0.3;
        notes[1].length = Ticks::QUARTER + Ticks::QUARTER;
        let diff = diff_projects(&before, &after);
        assert_eq!(only_clip(&diff).notes.unwrap().changed, 2);
        assert_eq!(only_clip(&diff).bars, Some(Bars { first: 1, last: 1 }));
    }

    #[test]
    fn transposed_notes_are_erased_and_written() {
        let (before, _, riff) = song();
        let mut after = before.clone();
        for note in &mut after.midi_clip_mut(riff).unwrap().notes {
            note.pitch += 12;
        }
        let notes = only_clip(&diff_projects(&before, &after)).notes.unwrap();
        assert_eq!((notes.added, notes.removed, notes.changed), (8, 8, 0));
    }

    #[test]
    fn a_moved_clip_reports_its_start_and_not_its_notes() {
        let (before, _, riff) = song();
        let mut after = before.clone();
        after.midi_clip_mut(riff).unwrap().start = BAR + BAR;
        let diff = diff_projects(&before, &after);
        let clip = only_clip(&diff);
        assert_eq!(
            clip.start,
            Some(Change {
                from: 0,
                to: 2 * BAR.0
            })
        );
        assert_eq!(clip.notes, None);
        assert_eq!(clip.bars, Some(Bars { first: 1, last: 4 }));
    }

    #[test]
    fn a_new_track_lists_its_clips_and_their_notes() {
        let (before, ..) = song();
        let mut after = before.clone();
        let pad = after.add_instrument_track("Pad", "auris.synth.pulse");
        let chords = after
            .add_midi_clip(pad, "Chords", BAR * 8, BAR * 4)
            .unwrap();
        let notes = &mut after.midi_clip_mut(chords).unwrap().notes;
        for pitch in [60, 64, 67] {
            notes.push(Note::new(pitch, Ticks::ZERO, BAR));
        }
        let diff = diff_projects(&before, &after);
        let track = &diff.tracks[0];
        assert_eq!((track.track, track.change), (pad, Presence::Added));
        assert_eq!(track.clips[0].change, Presence::Added);
        assert_eq!(track.clips[0].notes.unwrap().added, 3);
        assert_eq!(track.clips[0].bars, Some(Bars { first: 9, last: 12 }));
    }

    #[test]
    fn a_removed_track_comes_last_with_what_it_held() {
        let (before, lead, _) = song();
        let mut after = before.clone();
        after.tracks.retain(|track| track.id != lead);
        let diff = diff_projects(&before, &after);
        assert_eq!(diff.tracks.len(), 1);
        assert_eq!(diff.tracks[0].change, Presence::Removed);
        assert_eq!(diff.tracks[0].name, "Lead");
        assert_eq!(diff.tracks[0].clips[0].notes.unwrap().removed, 8);
    }

    #[test]
    fn dragging_one_track_to_the_top_moves_that_track_only() {
        let (mut before, ..) = song();
        for name in ["Pad", "Drums", "Vocal"] {
            before.add_instrument_track(name, "auris.synth.pulse");
        }
        let mut after = before.clone();
        let vocal = after.tracks.pop().unwrap();
        let id = vocal.id;
        after.tracks.insert(0, vocal);
        let diff = diff_projects(&before, &after);
        assert_eq!(diff.tracks.len(), 1, "{diff:#?}");
        assert_eq!(diff.tracks[0].track, id);
        assert_eq!(diff.tracks[0].position, Some(Change { from: 4, to: 0 }));
    }

    #[test]
    fn a_rename_and_a_fader_are_named_on_the_track() {
        let (before, lead, _) = song();
        let mut after = before.clone();
        let track = after.track_mut(lead).unwrap();
        track.name = "Melody".into();
        track.mixer.gain_db = -6.0;
        let diff = diff_projects(&before, &after);
        let track = &diff.tracks[0];
        assert_eq!(track.renamed_from.as_deref(), Some("Lead"));
        assert_eq!(track.fields, ["mixer"]);
        assert!(track.clips.is_empty());
    }

    #[test]
    fn a_tempo_change_is_placed_in_its_bar() {
        let (before, ..) = song();
        let mut after = before.clone();
        after.tempo_map.set_point(BAR * 8, 140.0);
        let diff = diff_projects(&before, &after);
        assert_eq!(
            diff.timeline,
            [TimelineChange {
                map: TimelineMap::Tempo,
                points: Counts {
                    added: 1,
                    removed: 0,
                    changed: 0
                },
                bars: Bars { first: 9, last: 9 },
            }]
        );
        assert!(diff.tracks.is_empty() && diff.settings.is_empty());
    }

    #[test]
    fn the_master_and_the_loop_are_reported_as_settings() {
        let (before, ..) = song();
        let mut after = before.clone();
        after.master.gain_db = -3.0;
        after.loop_region = Some((Ticks::ZERO, BAR));
        let diff = diff_projects(&before, &after);
        assert_eq!(diff.settings, ["loop_region", "master"]);
    }

    #[test]
    fn automation_lanes_report_their_points() {
        let (before, lead, _) = song();
        let mut after = before.clone();
        let target = auris_core::param::ParamTarget::TrackGain(lead);
        after
            .automation
            .set_point(target, None, Default::default(), BAR * 4, -12.0);
        after
            .automation
            .set_point(target, None, Default::default(), BAR * 5, 0.0);
        let diff = diff_projects(&before, &after);
        assert_eq!(diff.automation.len(), 1, "{diff:#?}");
        let lane = &diff.automation[0];
        assert_eq!((lane.target, lane.change), (target, Presence::Added));
        assert_eq!(lane.points.added, 2);
        assert_eq!(lane.bars, Some(Bars { first: 5, last: 6 }));
    }
}
