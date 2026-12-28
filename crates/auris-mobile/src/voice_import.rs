//! Validate the private picker staging area before handing it to the shared model installer.
use crate::editor::{Result, sample_paths};
use auris_i18n::{Key, Language};
use std::{
    collections::HashSet,
    fs,
    path::{Path, PathBuf},
};

pub(super) fn dictionary(folder: &Path, lang: Language) -> Result<()> {
    for name in ["sys.dic", "char.bin", "unk.dic", "matrix.bin"] {
        if !folder.join(name).is_file() {
            return Err(format!("{} {name}", Key::MobileVvmIncompleteDict.get(lang)).into());
        }
    }
    Ok(())
}

fn is_model(path: &Path) -> bool {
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
