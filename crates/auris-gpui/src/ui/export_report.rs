//! Measured results for completed media exports.
use auris_i18n::{Language, messages};
use auris_session::prelude::Seconds;

/// Measurements returned by the renderer before the destination is published.
pub(super) enum ExportReport {
    Audio { seconds: f64, peak_db: f32 },
    Video { seconds: f64 },
}

impl ExportReport {
    /// Call only after the destination has accepted the rendered file.
    pub(super) fn saved(self, language: Language, name: &str) -> String {
        match self {
            Self::Audio { seconds, peak_db } => {
                messages::exported(language, name, Seconds(seconds).format_clock(), peak_db)
            }
            Self::Video { seconds } => {
                messages::exported_video(language, name, Seconds(seconds).format_clock())
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn duration_rolls_into_minutes_and_only_audio_has_peak() {
        for language in [Language::Japanese, Language::English] {
            let audio = ExportReport::Audio {
                seconds: 59.9999,
                peak_db: -3.75,
            }
            .saved(language, "song.wav");
            assert!(
                audio.contains("song.wav") && audio.contains("01:00.000") && audio.contains("-3.8")
            );
            let video = ExportReport::Video { seconds: 62.125 }.saved(language, "song.mp4");
            assert!(
                video.contains("song.mp4") && video.contains("01:02.125") && !video.contains("dB")
            );
        }
    }
}
