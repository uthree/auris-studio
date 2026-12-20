//! Drum roll row order and visibility for desktop and Android.
use auris_session::prelude::{DrumMap, DrumRole};
use std::collections::BTreeSet;

/// Which lanes the drum editor presents.
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq)]
pub(crate) enum DrumRowsMode {
    /// The authored map, plus otherwise hidden notes already used by the clip.
    #[default]
    Map,
    /// Only MIDI keys used by this clip and the others on its track.
    Used,
    /// Every physical MIDI key.
    All,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct DrumRow {
    pub(super) pitch: u8,
    pub(super) lane: Option<u64>,
    pub(super) name: String,
    pub(super) roles: Vec<DrumRole>,
}

pub(super) fn row_for(map: &DrumMap, pitch: u8) -> DrumRow {
    match map.lanes.iter().find(|lane| lane.note == pitch) {
        Some(lane) => DrumRow {
            pitch,
            lane: Some(lane.id),
            name: lane.name.clone(),
            roles: lane.roles.iter().copied().collect(),
        },
        None => DrumRow {
            pitch,
            lane: None,
            name: String::new(),
            roles: Vec::new(),
        },
    }
}

/// One row per physical key, even when multiple musical roles name the same sound.
pub(super) fn rows_for(
    map: &DrumMap,
    pitches: impl IntoIterator<Item = u8>,
    mode: DrumRowsMode,
) -> Vec<DrumRow> {
    let mut used: BTreeSet<u8> = pitches.into_iter().collect();
    if mode == DrumRowsMode::All {
        return (0..=127).map(|pitch| row_for(map, pitch)).collect();
    }
    let mut rows = Vec::new();
    for lane in &map.lanes {
        if mode == DrumRowsMode::Map || used.contains(&lane.note) {
            rows.push(row_for(map, lane.note));
            used.remove(&lane.note);
        }
    }
    for pitch in used {
        rows.push(row_for(map, pitch));
    }
    rows
}
