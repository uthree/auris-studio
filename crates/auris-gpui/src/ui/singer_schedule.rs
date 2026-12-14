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

/// One track's failed render, held until its input changes or the person asks to retry.
pub struct SingerFailure {
    /// The editable note responsible for a lyric failure, when known.
    pub note: Option<(auris_session::prelude::ClipId, usize)>,
    /// The last document revision checked against this failure's input.
    pub revision: u64,
    /// The score and voice that failed.
    pub fingerprint: u64,
    /// Saving an untitled project supplies the folder a previous attempt lacked.
    pub folder: Option<std::path::PathBuf>,
    /// The diagnostic shown beside this track's synthesis controls.
    pub message: String,
}

impl SingerFailure {
    /// Location of the source note reported by the singer's lyric validator.
    pub(crate) fn lyric_note(
        error: &auris_session::SessionError,
    ) -> Option<(auris_session::prelude::ClipId, usize)> {
        match error {
            auris_session::SessionError::SingerLyric { clip, note, .. } => Some((*clip, *note)),
            _ => None,
        }
    }

    /// A change elsewhere in the project must not restart a failing model.
    pub(crate) fn still_applies(
        &mut self,
        session: &auris_session::Session,
        track: auris_session::prelude::TrackId,
    ) -> bool {
        if self.folder.as_deref() != session.project_folder() {
            return false;
        }
        if self.revision != session.revision() {
            if session.singer_input_fingerprint(track).ok() != Some(self.fingerprint) {
                return false;
            }
            self.revision = session.revision();
        }
        true
    }
}
