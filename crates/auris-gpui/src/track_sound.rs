//! Track header sound labels for both GPUI frontends.
use auris_i18n::{Key, Language};
use auris_session::prelude::*;

/// The displayed sound and its fallback when a track has no playable source.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum TrackSoundLabel {
    /// Something plays it, and this is its name.
    Named {
        /// The sound, instrument or voice, as its owner calls it.
        name: String,
        /// The track's kind, which the label no longer shows and its tooltip still does.
        kind: Key,
    },
    /// The track has room for a sound and nothing in it that will play.
    Unset {
        /// What to say instead of a name.
        placeholder: Key,
        /// The track's kind, for the tooltip.
        kind: Key,
    },
    /// A track that plays no instrument at all, for which the kind is the right word.
    Kind(Key),
}

impl TrackSoundLabel {
    /// The words drawn in the header.
    pub(crate) fn text(&self, language: Language) -> String {
        match self {
            Self::Named { name, .. } => name.clone(),
            Self::Unset { placeholder, .. } => placeholder.get(language).to_string(),
            Self::Kind(kind) => kind.get(language).to_string(),
        }
    }

    /// The fuller account for the tooltip: the kind the label replaced, then the label.
    pub(crate) fn tooltip(&self, language: Language) -> String {
        match self {
            Self::Named { kind, .. } | Self::Unset { kind, .. } => {
                format!("{} · {}", kind.get(language), self.text(language))
            }
            Self::Kind(kind) => kind.get(language).to_string(),
        }
    }

    /// `true` when nothing will play, which the header draws more quietly than a name.
    pub(crate) fn is_unset(&self) -> bool {
        matches!(self, Self::Unset { .. })
    }
}

/// What a track's kind is called in its header.
pub fn track_kind_key(kind: &TrackKind) -> Key {
    match kind {
        TrackKind::Instrument(_) => Key::TrackKindInstrument,
        TrackKind::Drum(_) => Key::TrackKindDrum,
        TrackKind::Singer(_) => Key::TrackKindSinger,
        TrackKind::Audio(_) => Key::TrackKindAudio,
        TrackKind::Bus => Key::TrackKindBus,
    }
}

/// Resolve sampler, voice and instrument names against the same live session.
pub(crate) fn label(
    session: &Session,
    track: TrackId,
    singer: impl FnOnce() -> Option<String>,
    instrument: impl FnOnce(&str) -> String,
) -> TrackSoundLabel {
    let Some(entry) = session.project().track(track) else {
        return TrackSoundLabel::Kind(Key::TrackKindAudio);
    };
    let kind = track_kind_key(&entry.kind);
    let named = match &entry.kind {
        TrackKind::Singer(_) => {
            return match singer() {
                Some(voice) => TrackSoundLabel::Named { name: voice, kind },
                None => TrackSoundLabel::Unset {
                    placeholder: Key::TrackVoiceNone,
                    kind,
                },
            };
        }
        TrackKind::Instrument(inner) | TrackKind::Drum(inner) => {
            match inner.instrument_id.as_str() {
                SAMPLER_ID if session.track_plays_recordings(track) => session
                    .track_sample_name(track)
                    .filter(|_| session.track_sample_is_loaded(track)),
                SAMPLER_ID => session.track_preset_name(track),
                id => Some(instrument(id)),
            }
        }
        TrackKind::Audio(_) | TrackKind::Bus => return TrackSoundLabel::Kind(kind),
    };
    match named {
        Some(name) => TrackSoundLabel::Named { name, kind },
        None => TrackSoundLabel::Unset {
            placeholder: Key::TrackSoundNone,
            kind,
        },
    }
}
