//! What the window says when a project names files that are not there.
//!
//! Two decisions, both free functions so that they can be tested without a window: which
//! sentence goes on the status line, and whether that sentence is enough. It is not enough when
//! the missing file is a SoundFont. The status line is overwritten by the next command, the
//! tracks that lost their sound look like any others on the timeline, and a song can have every
//! one of its parts silenced by a single absent file — so a font always gets the notice, with
//! the tracks it silenced named.

use auris_i18n::{Language, messages};
use auris_session::prelude::TrackId;
use auris_session::{MissingAsset, MissingAssetKind};

/// What the status line has to say about the files a project could not find.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum MissingStatus {
    /// Everything the project names was found.
    Nothing,
    /// One audio file, by the path the document stores.
    Audio(String),
    /// One SoundFont, by file name, and how many tracks play it.
    SoundFont {
        /// The font's file name: the part of a long path that says which font.
        file: String,
        /// How many tracks are silent without it.
        tracks: usize,
    },
    /// Several files; the notice lists them.
    Several(usize),
}

impl MissingStatus {
    /// Prefer missing files over version information when opening a song.
    pub(crate) fn opened(self, language: Language, shown: &str, foreign: Option<&str>) -> String {
        match (self, foreign) {
            (MissingStatus::Nothing, Some("")) => {
                messages::opened_from_older_build(language, shown)
            }
            (MissingStatus::Nothing, Some(version)) => {
                messages::opened_from_build(language, shown, version)
            }
            (MissingStatus::Nothing, None) => messages::opened(language, shown),
            (MissingStatus::Audio(path), _) => messages::opened_missing_one(language, shown, path),
            (MissingStatus::SoundFont { file, tracks }, _) => {
                messages::opened_missing_soundfont(language, shown, file, tracks)
            }
            (MissingStatus::Several(count), _) => {
                messages::opened_missing_many(language, shown, count)
            }
        }
    }
    /// Report lost assets together with the unsaved recovery state.
    pub(crate) fn recovered(self, language: Language, name: &str) -> String {
        match self {
            MissingStatus::Nothing => messages::recovered(language, name),
            MissingStatus::Audio(path) => messages::recovered_missing_one(language, name, path),
            MissingStatus::SoundFont { file, tracks } => {
                messages::recovered_missing_soundfont(language, name, file, tracks)
            }
            MissingStatus::Several(count) => {
                messages::recovered_missing_many(language, name, count)
            }
        }
    }
}

/// Which status line a list of missing files gets.
pub(crate) fn missing_status(missing: &[MissingAsset]) -> MissingStatus {
    match missing {
        [] => MissingStatus::Nothing,
        [only] => match only.kind {
            MissingAssetKind::Audio => MissingStatus::Audio(only.path.display().to_string()),
            MissingAssetKind::SoundFont => MissingStatus::SoundFont {
                file: only.file_name(),
                tracks: only.tracks.len(),
            },
        },
        several => MissingStatus::Several(several.len()),
    }
}

/// Whether the status line alone is too little, and a notice listing the files should open.
///
/// Several files never fit a status line. One SoundFont does, but what it cannot say is which
/// tracks went silent, and that is the thing somebody opening the song needs to know.
pub(crate) fn wants_notice(missing: &[MissingAsset]) -> bool {
    missing.len() > 1
        || missing
            .iter()
            .any(|asset| asset.kind == MissingAssetKind::SoundFont)
}

/// The notice's lines: one per file, saying what kind of file and which tracks play it.
pub(crate) fn notice_lines(
    language: Language,
    missing: &[MissingAsset],
    track_name: impl Fn(TrackId) -> Option<String>,
) -> Vec<String> {
    missing
        .iter()
        .map(|asset| {
            let path = asset.path.display().to_string();
            let tracks = asset
                .tracks
                .iter()
                .filter_map(|track| track_name(*track))
                .collect::<Vec<_>>()
                .join(", ");
            match asset.kind {
                MissingAssetKind::SoundFont => {
                    messages::missing_soundfont_line(language, path, tracks)
                }
                MissingAssetKind::Audio if tracks.is_empty() => path,
                MissingAssetKind::Audio => messages::missing_audio_line(language, path, tracks),
            }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn font(tracks: &[u64]) -> MissingAsset {
        MissingAsset {
            path: r"C:\Users\me\Downloads\FluidR3_GM.sf2".into(),
            kind: MissingAssetKind::SoundFont,
            tracks: tracks.iter().map(|id| TrackId(*id)).collect(),
        }
    }

    fn audio(tracks: &[u64]) -> MissingAsset {
        MissingAsset {
            path: "Audio/kick.wav".into(),
            kind: MissingAssetKind::Audio,
            tracks: tracks.iter().map(|id| TrackId(*id)).collect(),
        }
    }

    #[test]
    fn opening_and_recovery_prioritize_missing_fonts_and_count_mixed_assets() {
        for lang in [Language::English, Language::Japanese] {
            let lost = [font(&[1, 2]), audio(&[3])];
            assert_eq!(
                missing_status(&lost[..1]).opened(lang, "Song", Some("old")),
                messages::opened_missing_soundfont(lang, "Song", "FluidR3_GM.sf2", 2)
            );
            assert_eq!(
                missing_status(&lost).recovered(lang, "Song"),
                messages::recovered_missing_many(lang, "Song", 2)
            );
            assert_eq!(
                missing_status(&[]).opened(lang, "Song", Some("old")),
                messages::opened_from_build(lang, "Song", "old")
            );
        }
    }

    #[test]
    fn one_missing_font_is_named_by_file_with_the_tracks_it_silences() {
        assert_eq!(
            missing_status(&[font(&[1, 2, 3])]),
            MissingStatus::SoundFont {
                file: "FluidR3_GM.sf2".into(),
                tracks: 3
            }
        );
    }

    #[test]
    fn a_missing_font_always_opens_the_notice_and_one_audio_file_does_not() {
        // The font is the case the status line cannot carry: it says a file is gone, and not
        // that five tracks went silent with it.
        assert!(wants_notice(&[font(&[1])]));
        assert!(!wants_notice(&[audio(&[1])]));
        assert!(wants_notice(&[audio(&[1]), audio(&[2])]));
        assert!(!wants_notice(&[]));
    }

    #[test]
    fn the_notice_says_which_tracks_each_file_leaves_silent() {
        let name = |track: TrackId| match track.0 {
            1 => Some("Lead".to_string()),
            2 => Some("Bass".to_string()),
            _ => None,
        };
        for language in [Language::English, Language::Japanese] {
            let lines = notice_lines(language, &[font(&[1, 2]), audio(&[]), audio(&[2])], name);
            assert_eq!(lines.len(), 3);
            assert!(
                lines[0].contains("SoundFont")
                    && lines[0].contains("FluidR3_GM.sf2")
                    && lines[0].contains("Lead, Bass"),
                "{}",
                lines[0]
            );
            assert_eq!(
                lines[1], "Audio/kick.wav",
                "nothing plays it: the path alone"
            );
            assert!(lines[2].contains("Bass"), "{}", lines[2]);
        }
    }
}
