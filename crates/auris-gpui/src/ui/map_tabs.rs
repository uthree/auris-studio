//! Tab order and labels shared by the desktop and Android sound maps.

use auris_i18n::Key;

/// One library in the unified sound map.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum MapTab {
    /// Instruments and presets.
    Sounds,
    /// Singing voices.
    Voices,
    /// Drum kits.
    Drums,
}

impl MapTab {
    /// Prefer the library that can supply the selected track.
    pub(crate) fn for_track(kind: Option<&auris_session::prelude::TrackKind>) -> Self {
        use auris_session::prelude::TrackKind;
        match kind {
            Some(TrackKind::Singer(_)) => Self::Voices,
            Some(TrackKind::Drum(_)) => Self::Drums,
            _ => Self::Sounds,
        }
    }

    /// Tabs in their display order.
    pub(crate) const ALL: [Self; 3] = [Self::Sounds, Self::Voices, Self::Drums];

    /// The tab's localized label key.
    pub(crate) fn label(self) -> Key {
        match self {
            Self::Sounds => Key::SoundMapTabSounds,
            Self::Voices => Key::SoundMapTabVoices,
            Self::Drums => Key::SoundMapTabDrums,
        }
    }

    /// The tab's zero-based position in the switcher.
    pub(crate) fn index(self) -> usize {
        Self::ALL
            .iter()
            .position(|tab| *tab == self)
            .expect("every sound map tab is in the display order")
    }

    /// The tab at a zero-based switcher position.
    pub(crate) fn from_index(index: usize) -> Option<Self> {
        Self::ALL.get(index).copied()
    }
}
