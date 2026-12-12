//! Track operations shared by headers, touch rows and mixer strips.
use auris_i18n::Key;
use auris_session::prelude::Track;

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
