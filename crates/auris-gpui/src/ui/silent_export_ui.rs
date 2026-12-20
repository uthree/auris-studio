//! The playback warning shared by the desktop and mobile export dialogs.

use auris_i18n::{Key, Language, messages};
use auris_session::prelude::{SilenceCause, SilentTrack};

/// The question's body: what exporting will do, then one line per cause.
pub(crate) fn silence_body(language: Language, silent: &[SilentTrack]) -> String {
    format!(
        "{}\n\n{}",
        Key::SilentExportBody.get(language),
        silence_lines(language, silent).join("\n")
    )
}

/// The silent tracks, gathered by what is missing, in track order of each cause's first track.
///
/// Gathered because one absent font usually silences most of a song, and its path repeated on a
/// line per track buries the names.
pub(super) fn silence_lines(language: Language, silent: &[SilentTrack]) -> Vec<String> {
    let mut groups: Vec<(&SilentTrack, Vec<&str>)> = Vec::new();
    for track in silent {
        let same = groups
            .iter_mut()
            .find(|(first, _)| (first.cause, &first.soundfont) == (track.cause, &track.soundfont));
        match same {
            Some((_, names)) => names.push(&track.name),
            None => groups.push((track, vec![&track.name])),
        }
    }
    groups
        .into_iter()
        .map(|(first, names)| {
            let tracks = names.join(", ");
            match (first.cause, &first.soundfont) {
                (SilenceCause::MissingSoundfont, Some(path)) => {
                    messages::silent_export_soundfont(language, tracks, path.display().to_string())
                }
                (SilenceCause::MissingSoundfont, None) => {
                    messages::silent_export_no_sound(language, tracks)
                }
                (SilenceCause::MissingSample, _) => {
                    messages::silent_export_sample(language, tracks)
                }
                (SilenceCause::MissingInstrument, _) => {
                    messages::silent_export_instrument(language, tracks)
                }
            }
        })
        .collect()
}
