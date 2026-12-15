//! Track operations shared by headers, touch rows and mixer strips.
use auris_i18n::Key;
use auris_session::prelude::{ClipId, Project, Ticks, Track};

/// Whether a clip running from `start` to `end` can be cut at `playhead`.
///
/// Strictly inside, both ends: a cut on either edge makes an empty clip and leaves the other
/// exactly as it was, which is a command that appears to do nothing.
///
/// Free-standing because the window cannot check it. A headless session's playhead is an atomic
/// the *audio thread* writes and there is no audio thread, so a seek is invisible to a test that
/// drives the window — see the harness in `src/harness.rs`, which is a test build only.
/// The rule is worth more than the line it takes.
pub(crate) fn splittable(playhead: Ticks, start: Ticks, end: Ticks) -> bool {
    playhead > start && playhead < end
}

/// The cut applies to every selected source crossing the cursor, excluding loop repeats.
pub(crate) fn can_split(project: &Project, selected: &[ClipId], at: Ticks) -> bool {
    selected.iter().any(|&id| {
        if let Some((_, midi)) = project.midi_clip(id) {
            return splittable(at, midi.start, midi.end());
        }
        project.audio_clip(id).is_some_and(|audio| {
            audio.length_frames >= 2
                && splittable(
                    at,
                    audio.start,
                    audio.start + project.audio_clip_length_ticks(audio),
                )
        })
    })
}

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
