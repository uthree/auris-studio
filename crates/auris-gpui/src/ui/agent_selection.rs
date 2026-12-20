//! Stable document addresses for an agent request, captured before queueing.
use auris_session::prelude::{ClipId, Session, TrackId};
use std::collections::BTreeSet;

/// Preserve storage indices even when the roll presents notes in another order.
pub(crate) fn context(
    session: &Session,
    selected_track: Option<TrackId>,
    selected_clip: Option<ClipId>,
    selected_clips: &BTreeSet<ClipId>,
    selected_notes: &BTreeSet<usize>,
) -> serde_json::Value {
    let project = session.project();
    let playhead = session.playhead();
    let clips: Vec<_> =
        project
            .tracks
            .iter()
            .flat_map(|track| {
                track.kind.note_clips().into_iter().flatten().enumerate()
                .filter(|(_, clip)| selected_clips.contains(&clip.id))
                .map(|(index, clip)| serde_json::json!({
                    "track": track.name, "clip": index + 1, "id": clip.id.0,
                    "primary": selected_clip == Some(clip.id),
                    "start_bar": project.signatures.bar_of(clip.start),
                    "start_tick": clip.start.raw(), "end_tick": (clip.start + clip.length).raw()
                }))
            })
            .collect();
    let notes: Vec<_> = selected_clip
        .and_then(|id| project.midi_clip(id))
        .map(|(_, clip)| {
            clip.notes
                .iter()
                .enumerate()
                .filter(|(index, _)| selected_notes.contains(index))
                .map(|(index, _)| index)
                .collect()
        })
        .unwrap_or_default();
    // The comments a person can see beside what they selected: "do what the comment says"
    // should not need a lookup first. Every other comment is in inspect_project.
    let here: Vec<_> = selected_track
        .and_then(|id| project.track(id))
        .into_iter()
        .flat_map(|track| {
            track.comments.iter().map(move |comment| {
                serde_json::json!({"track": track.id.0, "comment": comment.id.0,
                        "bar": project.signatures.bar_of(comment.at), "text": comment.text})
            })
        })
        .chain(
            selected_clip
                .and_then(|id| project.midi_clip(id))
                .into_iter()
                .flat_map(|(_, clip)| {
                    clip.comments.iter().map(move |comment| {
                        serde_json::json!({"clip": clip.id.0, "comment": comment.id.0,
                                "bar": project.signatures.bar_of(clip.start + comment.at),
                                "pitch": comment.pitch, "text": comment.text})
                    })
                }),
        )
        .collect();
    serde_json::json!({
        "comments_on_selection": here,
        "selected_track": selected_track.and_then(|id| project.track(id)).map(|track| &track.name),
        "song_creation_reference": project.creation_brief,
        "selected_track_id": selected_track.map(|id| id.0),
        "selected_clip_id": selected_clip.map(|id| id.0),
        "selected_clips": clips, "selected_note_indices": notes,
        "playhead_tick": playhead.raw(),
        "playhead_bar": project.signatures.bar_of(playhead),
        "loop_region_ticks": project.loop_region.map(|(start, end)| (start.raw(), end.raw())),
        "addressing": "Use stable numeric track and clip IDs. Note indices are zero-based storage indices as read_notes reports. The selection is context, not authorization to change unselected material."
    })
}
