//! Validate the private picker staging area before handing it to the shared model installer.
use crate::editor::{Result, sample_paths};
use auris_i18n::{Key, Language};
use std::{
    collections::HashSet,
    fs,
    path::{Path, PathBuf},
};

fn missing_file(folder: &Path) -> Option<&'static str> {
    ["sys.dic", "char.bin", "unk.dic", "matrix.bin"]
        .into_iter()
        .find(|name| {
            !folder
                .join(name)
                .metadata()
                .is_ok_and(|entry| entry.is_file() && entry.len() > 0)
        })
}

pub(super) fn dictionary(folder: &Path, lang: Language) -> Result<()> {
    if let Some(name) = missing_file(folder) {
        return Err(format!("{} {name}", Key::MobileVvmIncompleteDict.get(lang)).into());
    }
    Ok(())
}

/// Once models exist, only the installed dictionary is used for synthesis.
pub(super) fn dictionary_ready(root: &Path, cache: &Path, installed: bool) -> bool {
    if installed {
        missing_file(&root.join("open_jtalk_dic")).is_none()
    } else {
        missing_file(cache).is_none()
    }
}

/// Stage a dictionary beside retained models for atomic validation by CORE.
/// Before the first model, only the private download cache is populated.
pub(super) fn install_dictionary(
    source: &Path,
    root: &Path,
    cache: &Path,
    lang: Language,
    publish: impl FnOnce(&Path) -> Result<()>,
) -> Result<bool> {
    dictionary(source, lang)?;
    let mut installed = false;
    if root.is_dir() {
        for entry in fs::read_dir(root)? {
            if is_model(&entry?.path()) {
                installed = true;
                break;
            }
        }
    }
    if dictionary_ready(root, cache, installed) {
        return Err(Key::MobileVvmChanged.get(lang).into());
    }
    let parent = cache.parent().ok_or(Key::MobileVvmNeedDict.get(lang))?;
    let staging = tempfile::tempdir_in(parent)?;
    if installed {
        fs::rename(source, staging.path().join("open_jtalk_dic"))?;
        publish(staging.path())?;
        return Ok(true);
    }
    let backup = staging.path().join("incomplete");
    if cache.try_exists()? {
        fs::rename(cache, &backup)?;
    }
    if let Err(error) = fs::rename(source, cache) {
        if backup.exists() {
            fs::rename(backup, cache)?;
        }
        return Err(error.into());
    }
    Ok(false)
}

pub(super) fn is_model(path: &Path) -> bool {
    path.extension()
        .is_some_and(|e| e.eq_ignore_ascii_case("vvm"))
        && path.is_file()
}

fn check_name(path: &Path, root: &Path, lang: Language) -> Result<PathBuf> {
    let name = path.file_name().ok_or(Key::MobileVvmSelection.get(lang))?;
    if root.join(name).try_exists()? {
        return Err(format!(
            "{} {}",
            Key::MobileVvmInstalled.get(lang),
            name.to_string_lossy()
        )
        .into());
    }
    Ok(name.into())
}

pub(super) fn stage_files(
    batch: Option<PathBuf>,
    folder: &Path,
    root: &Path,
    lang: Language,
) -> Result<()> {
    let invalid = Key::MobileVvmSelection.get(lang);
    let selection = batch.ok_or(invalid)?;
    let paths = if selection.is_dir() {
        sample_paths(&selection).map_err(|_| invalid)?
    } else {
        vec![selection]
    };
    let mut targets = HashSet::new();
    let mut moves = Vec::new();
    for path in paths {
        if !is_model(&path) {
            return Err(invalid.into());
        }
        let name = check_name(&path, root, lang)?;
        let target = folder.join(&name);
        if target.try_exists()? || !targets.insert(name.clone()) {
            return Err(format!("{} {}", Key::MobileVvmDuplicate.get(lang), name.display()).into());
        }
        moves.push((path, target));
    }
    for (path, target) in moves {
        fs::rename(path, target)?;
    }
    Ok(())
}

pub(super) fn check_folder(folder: &Path, root: &Path, lang: Language) -> Result<()> {
    let mut found = false;
    for entry in fs::read_dir(folder)? {
        let path = entry?.path();
        if is_model(&path) {
            check_name(&path, root, lang)?;
            found = true;
        }
    }
    if !found {
        return Err(Key::MobileVvmEmpty.get(lang).into());
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use Language::{English, Japanese};

    #[test]
    fn a_bad_second_file_leaves_the_whole_selection_and_library_intact() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("installed");
        let stage = dir.path().join("candidate");
        let batch = dir.path().join("picked");
        for path in [&root, &stage, &batch.join("0"), &batch.join("1")] {
            fs::create_dir_all(path).unwrap();
        }
        let first = batch.join("0/a.vvm");
        let second = batch.join("1/a.vvm");
        fs::write(&first, b"one").unwrap();
        fs::write(&second, b"two").unwrap();
        let import = |lang| stage_files(Some(batch.clone()), &stage, &root, lang);
        let error = import(Japanese).unwrap_err().to_string();
        assert!(error.contains("同名") && error.contains("a.vvm"));
        assert!(!error.contains("picked"));
        fs::rename(&second, batch.join("1/b.txt")).unwrap();
        assert_eq!(
            import(English).unwrap_err().to_string(),
            Key::MobileVvmSelection.get(English)
        );
        fs::rename(batch.join("1/b.txt"), batch.join("1/b.VVM")).unwrap();
        fs::write(root.join("b.VVM"), b"installed").unwrap();
        assert!(
            import(English)
                .unwrap_err()
                .to_string()
                .contains("already installed")
        );
        assert_eq!(fs::read(root.join("b.VVM")).unwrap(), b"installed");
        assert_eq!(fs::read(&first).unwrap(), b"one");
        assert_eq!(fs::read_dir(&stage).unwrap().count(), 0);
        assert!(
            check_folder(&stage, &root, Japanese)
                .unwrap_err()
                .to_string()
                .contains("歌唱モデル")
        );
        fs::rename(batch.join("1/b.VVM"), batch.join("1/c.VVM")).unwrap();
        import(Japanese).unwrap();
        check_folder(&stage, &root, English).unwrap();
        assert_eq!(fs::read(stage.join("c.VVM")).unwrap(), b"two");
        assert_eq!(fs::read(stage.join("a.vvm")).unwrap(), b"one");
    }

    fn make_dictionary(folder: &Path) {
        fs::create_dir_all(folder).unwrap();
        for name in ["sys.dic", "char.bin", "unk.dic", "matrix.bin"] {
            fs::write(folder.join(name), b"test").unwrap();
        }
    }

    #[test]
    fn incomplete_cache_can_be_repaired_before_the_first_model() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("models");
        let cache = dir.path().join("cache");
        let source = dir.path().join("incoming");
        make_dictionary(&cache);
        fs::write(cache.join("sys.dic"), []).unwrap();
        assert!(!dictionary_ready(&root, &cache, false));
        make_dictionary(&source);
        assert!(!install_dictionary(&source, &root, &cache, English, |_| unreachable!()).unwrap());
        assert!(dictionary_ready(&root, &cache, false));
        assert!(!root.exists());
        // A picker result can arrive after another task completed the dictionary.
        make_dictionary(&source);
        fs::write(source.join("sys.dic"), b"replacement").unwrap();
        assert!(install_dictionary(&source, &root, &cache, English, |_| unreachable!()).is_err());
        assert_eq!(fs::read(cache.join("sys.dic")).unwrap(), b"test");
        assert_eq!(fs::read(source.join("sys.dic")).unwrap(), b"replacement");
    }

    #[test]
    fn cached_dictionary_cannot_mask_a_damaged_installation() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("models");
        let cache = dir.path().join("cache");
        let source = dir.path().join("incoming");
        make_dictionary(&cache);
        let installed = root.join("open_jtalk_dic");
        fs::create_dir_all(&installed).unwrap();
        fs::write(root.join("voice.vvm"), b"original").unwrap();
        fs::write(installed.join("char.bin"), b"old").unwrap();
        assert!(!dictionary_ready(&root, &cache, true));
        make_dictionary(&source);
        let result = install_dictionary(&source, &root, &cache, Japanese, |stage| {
            dictionary(&stage.join("open_jtalk_dic"), Japanese)?;
            Err("CORE validation failed".into())
        });
        assert_eq!(result.unwrap_err().to_string(), "CORE validation failed");
        assert_eq!(fs::read(root.join("voice.vvm")).unwrap(), b"original");
        assert_eq!(fs::read(installed.join("char.bin")).unwrap(), b"old");
        assert!(!dictionary_ready(&root, &cache, true));
        make_dictionary(&source);
        assert!(
            install_dictionary(&source, &root, &cache, English, |stage| {
                dictionary(&stage.join("open_jtalk_dic"), English)
            })
            .unwrap()
        );
    }

    #[test]
    fn dictionary_feedback_names_the_missing_file_in_both_languages() {
        let dir = tempfile::tempdir().unwrap();
        for name in ["sys.dic", "char.bin", "unk.dic", "matrix.bin"] {
            for lang in [English, Japanese] {
                let error = dictionary(dir.path(), lang).unwrap_err().to_string();
                assert!(error.starts_with(Key::MobileVvmIncompleteDict.get(lang)));
                assert!(error.ends_with(name));
            }
            fs::write(dir.path().join(name), b"test").unwrap();
        }
        dictionary(dir.path(), English).unwrap();
    }
}
