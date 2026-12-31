//! Local voice registrations shown beside setup controls on desktop and Android.
use auris_i18n::{Key, Language, messages};
use auris_session::library::{VoiceSourceKind, voice_source_kind};
use std::path::PathBuf;

#[derive(Default)]
pub(super) struct Banks {
    diff: Vec<String>,
    leap: Vec<String>,
}

impl Banks {
    pub(super) fn from_entries(entries: &[(String, PathBuf)]) -> Self {
        let mut result = Self::default();
        for (name, path) in entries {
            match voice_source_kind(path) {
                Some(VoiceSourceKind::DiffSinger) => result.diff.push(name.clone()),
                Some(VoiceSourceKind::LeapSinger) => result.leap.push(name.clone()),
                _ => {}
            }
        }
        result
    }

    pub(super) fn summary(&self, lang: Language) -> String {
        [
            (Key::VoiceSetupDiffSinger, &self.diff),
            (Key::VoiceSetupLeapSinger, &self.leap),
        ]
        .map(|(key, names)| {
            let status = if names.is_empty() {
                Key::VoicevoxConnectionsNone.get(lang).to_owned()
            } else {
                messages::voicevox_connections_registered(lang, names.join(", "))
            };
            format!("{} · {status}", key.get(lang))
        })
        .join("\n")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn local_banks_keep_backends_separate_and_exclude_engine_connections() {
        let entries = [
            ("Alpha".into(), "Alpha/dsconfig.yaml".into()),
            ("Remote".into(), "studio.voicevox.json".into()),
            ("Beta".into(), "Beta.leapsinger.json".into()),
        ];
        let banks = Banks::from_entries(&entries);
        assert_eq!(banks.diff, ["Alpha"]);
        assert_eq!(banks.leap, ["Beta"]);
        let summary = Banks::from_entries(&entries[..2]).summary(Language::Japanese);
        assert!(summary.contains("Alpha"));
        assert!(!summary.contains("Remote"));
        assert!(
            summary
                .lines()
                .nth(1)
                .unwrap()
                .contains(Key::VoicevoxConnectionsNone.get(Language::Japanese))
        );
    }
}
