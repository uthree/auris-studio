//! Discover LeapSinger entries in the private copy of an imported voice folder.
use auris_i18n::{Key, Language};
use auris_session::{LeapSingerSetup, read_leapsinger_setup};
use std::{
    fs,
    path::{Path, PathBuf},
};

pub(crate) struct Bank {
    pub(crate) setup: Option<LeapSingerSetup>,
    pub(crate) entries: Vec<PathBuf>,
    pub(crate) models: Vec<PathBuf>,
    pub(crate) dictionaries: Vec<PathBuf>,
}

impl Bank {
    pub(crate) fn scan(folder: &Path, language: Language) -> Result<Self, String> {
        let mut models = vec![];
        let mut dictionaries = vec![];
        let mut entries = Vec::new();
        for file in fs::read_dir(folder).map_err(|e| e.to_string())? {
            let file = file.map_err(|e| e.to_string())?;
            if !file.file_type().map_err(|e| e.to_string())?.is_file() {
                continue;
            }
            let name = PathBuf::from(file.file_name());
            let lower = name.to_string_lossy().to_ascii_lowercase();
            if lower.ends_with(".leapsinger.json") {
                entries.push(file.path());
            } else if lower.ends_with(".onnx") {
                models.push(name);
            } else if lower.ends_with(".phonemes") || lower.ends_with(".txt") {
                dictionaries.push(name);
            }
        }
        models.sort();
        // Keep arbitrary text files available for manual selection, but never
        // infer a dictionary from alphabetical order among unrelated documents.
        dictionaries.sort();
        dictionaries.sort_by_cached_key(|path| dictionary_rank(path).unwrap_or(u8::MAX));
        entries.sort();
        let setup = if entries.len() > 1 {
            None
        } else if let Some(path) = entries.first() {
            Some(read_leapsinger_setup(path).map_err(|e| e.to_string())?)
        } else {
            if models.len() < 2 || dictionaries.is_empty() {
                return Err(Key::VoiceSetupLeapSingerNote.get(language).into());
            }
            let mut setup = LeapSingerSetup::default();
            setup.path = folder.join("singer.leapsinger.json");
            let manifest = &mut setup.manifest;
            manifest.name = folder
                .file_name()
                .unwrap_or_default()
                .to_string_lossy()
                .into_owned();
            let vocoder = models
                .iter()
                .find(|p| {
                    let name = p.to_string_lossy().to_ascii_lowercase();
                    name.contains("vocod") || name.contains("nhv")
                })
                .unwrap_or(&models[1]);
            manifest.vocoder = vocoder.clone();
            manifest.acoustic = models.iter().find(|p| *p != vocoder).unwrap().clone();
            manifest.phonemes = dictionaries
                .first()
                .filter(|path| dictionary_rank(path).is_some())
                .cloned()
                .unwrap_or_default();
            Some(setup)
        };

        Ok(Self {
            setup,
            entries,
            models,
            dictionaries,
        })
    }
}

fn dictionary_rank(path: &Path) -> Option<u8> {
    match path.to_str()?.to_ascii_lowercase().as_str() {
        "ja.phonemes" => Some(0),
        name if name.ends_with(".phonemes") => Some(1),
        "phonemes.txt" => Some(2),
        "phones.txt" => Some(3),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn loose_dictionary_selection_ignores_documents_and_preserves_manual_choices() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path();
        for name in [
            "voice.onnx",
            "vocoder.onnx",
            "LICENSE.txt",
            "利用規約.txt",
            "custom.txt",
        ] {
            fs::write(path.join(name), b"").unwrap();
        }
        let scan = || Bank::scan(path, Language::English).unwrap();
        let bank = scan();
        assert!(bank.setup.unwrap().manifest.phonemes.as_os_str().is_empty());
        assert!(bank.dictionaries.contains(&PathBuf::from("custom.txt")));
        for name in ["phones.txt", "phonemes.txt", "en.PHONEMES", "ja.phonemes"] {
            fs::write(path.join(name), b"").unwrap();
            assert_eq!(scan().setup.unwrap().manifest.phonemes, Path::new(name));
        }
        let mut setup = scan().setup.unwrap();
        setup.manifest.phonemes = "custom.txt".into();
        fs::write(&setup.path, serde_json::to_vec(&setup.manifest).unwrap()).unwrap();
        assert_eq!(
            scan().setup.unwrap().manifest.phonemes,
            Path::new("custom.txt")
        );
    }

    #[test]
    fn a_broken_sibling_does_not_prevent_choosing_a_valid_entry() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path();
        fs::write(path.join("a.leapsinger.json"), b"invalid").unwrap();
        fs::write(path.join("ignored.json"), b"invalid").unwrap();
        fs::create_dir(path.join("folder.leapsinger.json")).unwrap();
        let valid = path.join("z.leapsinger.json");
        let setup = LeapSingerSetup::default();
        fs::write(&valid, serde_json::to_vec(&setup.manifest).unwrap()).unwrap();
        let bank = Bank::scan(path, Language::Japanese).unwrap();
        assert!(bank.setup.is_none());
        assert_eq!(
            bank.entries,
            [path.join("a.leapsinger.json"), valid.clone()]
        );
        assert!(read_leapsinger_setup(&bank.entries[0]).is_err());
        let selected = read_leapsinger_setup(&bank.entries[1]).unwrap();
        assert_eq!(selected.path, valid);
        assert_eq!(selected.manifest.name, setup.manifest.name);
    }

    #[test]
    fn loose_files_and_single_entry_still_open_directly() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path();
        for name in ["voice.onnx", "vocoder.onnx", "ja.phonemes"] {
            fs::write(path.join(name), b"").unwrap();
        }
        let bank = Bank::scan(path, Language::English).unwrap();
        assert_eq!(bank.models.len(), 2);
        assert_eq!(bank.dictionaries.len(), 1);
        let setup = bank.setup.unwrap();
        assert_eq!(setup.manifest.acoustic, PathBuf::from("voice.onnx"));
        fs::write(&setup.path, serde_json::to_vec(&setup.manifest).unwrap()).unwrap();
        let saved = Bank::scan(path, Language::English).unwrap().setup.unwrap();
        assert_eq!(saved.path, setup.path);
    }
}
