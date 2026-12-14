//! Scheduling rules shared by the desktop and Android singer queues.
/// How long the document must hold still before an edited singer track is re-sung.
///
/// Long enough that a run of keystrokes or a chain of drags coalesces into one render,
/// short enough that the voice answers while the edit is still on the editor's mind.
pub(crate) const AUTO_SING_DEBOUNCE: std::time::Duration = std::time::Duration::from_millis(800);

/// Skip preview-only and empty tracks before calculating the take fingerprint.
pub(crate) fn eligible(track: &auris_session::prelude::Track) -> bool {
    track.kind.as_singer().is_some_and(|singer| {
        singer.voice.is_some() && singer.clips.iter().any(|clip| !clip.notes.is_empty())
    })
}
