//! Track operations shared by headers, touch rows and mixer strips.
use auris_i18n::Key;
use auris_session::prelude::{ClipId, Project, Track};

/// The editor named by a note clip's own track, independent of the focused track.
pub(crate) fn clip_editor(project: &Project, clip: ClipId) -> Option<Key> {
    let (track, _) = project.midi_clip(clip)?;
    Some(if project.track(track)?.kind.is_drum() {
        Key::MenuEditInDrumEditor
    } else {
        Key::MenuEditInPianoRoll
    })
}

/// Keep incompatible selections actionable so the session can explain its refusal.
pub(crate) fn show_join(project: &Project, clip: ClipId, chosen: usize) -> bool {
    chosen > 1 && project.midi_clip(clip).is_some()
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum TrackEdit {
    Duplicate,
    AddLayer,
    DetachLayer,
    Delete,
}

impl TrackEdit {
    pub(crate) fn choices(track: &Track) -> impl Iterator<Item = Self> {
        [
            Some(Self::Duplicate),
            track.kind.can_be_followed().then_some(Self::AddLayer),
            track.kind.layer().is_some().then_some(Self::DetachLayer),
            Some(Self::Delete),
        ]
        .into_iter()
        .flatten()
    }

    pub(crate) fn label(self) -> Key {
        match self {
            Self::Duplicate => Key::MenuDuplicateTrack,
            Self::AddLayer => Key::MenuAddLayer,
            Self::DetachLayer => Key::MenuDetachLayer,
            Self::Delete => Key::CmdDeleteTrack,
        }
    }
}
