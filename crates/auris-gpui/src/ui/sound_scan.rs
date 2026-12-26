//! Compact progress for library maps and agent searches.
use auris_i18n::{Key, Language};
use auris_session::TimbreMapControl;

/// Shared order and captions for switching between sound finders.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum MapTab {
    Sounds,
    Voices,
    Drums,
}

impl MapTab {
    pub(crate) const ALL: [Self; 3] = [Self::Sounds, Self::Voices, Self::Drums];

    pub(crate) fn label(self) -> Key {
        match self {
            Self::Sounds => Key::SoundMapTabSounds,
            Self::Voices => Key::SoundMapTabVoices,
            Self::Drums => Key::SoundMapTabDrums,
        }
    }
}

#[derive(Clone, Copy)]
pub(crate) enum Scan {
    Drums,
    Instruments,
}

impl Scan {
    pub(crate) fn summary(self, control: &TimbreMapControl, language: Language) -> String {
        let total = control.total();
        self.label(control.completed(), total, language)
    }

    fn label(self, done: usize, total: usize, language: Language) -> String {
        if total == 0 {
            return match self {
                Self::Drums => Key::DrumMapListing,
                Self::Instruments => Key::TimbreMapListing,
            }
            .get(language)
            .to_owned();
        }
        format!("{} {done}/{total}", Key::AnalysisRunning.get(language))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn discovery_precedes_measured_counts() {
        let control = TimbreMapControl::default();
        for (scan, listing) in [
            (Scan::Drums, Key::DrumMapListing),
            (Scan::Instruments, Key::TimbreMapListing),
        ] {
            for lang in [Language::Japanese, Language::English] {
                assert_eq!(scan.summary(&control, lang), listing.get(lang));
                assert_eq!(
                    scan.label(0, 12, lang),
                    format!("{} 0/12", Key::AnalysisRunning.get(lang))
                );
                assert!(scan.label(12, 12, lang).ends_with("12/12"));
            }
        }
    }
}
