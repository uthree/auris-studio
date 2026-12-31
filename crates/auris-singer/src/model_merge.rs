//! Assemble a candidate in private staging. Existing files are immutable after installation.
use std::{fs, io, path::Path};

pub(crate) fn retain_files(root: &Path, stage: &Path, remove: Option<&str>) -> io::Result<()> {
    fn copy_tree(src: &Path, dst: &Path, skip: Option<&str>, depth: usize) -> io::Result<()> {
        if depth > 64 {
            return Err(io::Error::other("Model folder nesting limit"));
        }
        for entry in fs::read_dir(src)? {
            let entry = entry?;
            let name = entry.file_name();
            let target = dst.join(&name);
            let kind = entry.file_type()?;
            if kind.is_dir() {
                if !target.is_dir() {
                    fs::create_dir(&target)?;
                }
                copy_tree(&entry.path(), &target, None, depth + 1)?;
            } else if kind.is_file() {
                if skip.is_some_and(|n| name == n) {
                    continue;
                }
                if target.exists() {
                    if depth == 0
                        && target
                            .extension()
                            .is_some_and(|ext| ext.eq_ignore_ascii_case("vvm"))
                    {
                        return Err(io::Error::new(
                            io::ErrorKind::AlreadyExists,
                            format!("{} already installed", name.to_string_lossy()),
                        ));
                    }
                    continue;
                }
                // Android SELinux denies hard links even inside the app's private directory.
                fs::copy(entry.path(), target)?;
            } else {
                return Err(io::Error::other("Unsupported library entry"));
            }
        }
        Ok(())
    }
    copy_tree(root, stage, remove, 0)
}

/// Caller holds the render and installation locks. The last model requires
/// explicit confirmation for removal of the entire library.
pub(crate) fn remove_if_incomplete(root: &Path, name: &str) -> io::Result<bool> {
    if crate::missing_open_jtalk_file(&root.join("open_jtalk_dic")).is_none() {
        return Ok(false);
    }
    let mut selected = None;
    let mut other = false;
    for entry in fs::read_dir(root)? {
        let entry = entry?;
        if entry.file_type()?.is_file()
            && entry
                .path()
                .extension()
                .is_some_and(|e| e.eq_ignore_ascii_case("vvm"))
        {
            if entry.file_name() == name {
                selected = Some(entry.path());
            } else {
                other = true;
            }
        }
    }
    match selected {
        Some(file) if other => fs::remove_file(file).map(|()| true),
        _ => Err(io::Error::other(
            "model library changed, reopen the voice menu",
        )),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn recovery_only_removes_the_named_model_from_an_incomplete_library() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let dict = root.join("open_jtalk_dic");
        fs::create_dir(&dict).unwrap();
        for file in ["sys.dic", "char.bin", "unk.dic", "matrix.bin"] {
            fs::write(dict.join(file), b"dict").unwrap();
        }
        for file in ["keep.vvm", "remove.VVM", "notes.txt"] {
            fs::write(root.join(file), b"original").unwrap();
        }
        assert!(!remove_if_incomplete(root, "remove.VVM").unwrap());
        fs::write(dict.join("sys.dic"), b"").unwrap();
        for invalid in ["notes.txt", "../keep.vvm", "missing.vvm", "open_jtalk_dic"] {
            assert!(remove_if_incomplete(root, invalid).is_err());
        }
        assert!(remove_if_incomplete(root, "remove.VVM").unwrap());
        assert!(!root.join("remove.VVM").exists());
        fs::create_dir(root.join("directory.vvm")).unwrap();
        assert!(remove_if_incomplete(root, "keep.vvm").is_err());
        assert_eq!(fs::read(root.join("keep.vvm")).unwrap(), b"original");
        assert_eq!(fs::read(root.join("notes.txt")).unwrap(), b"original");
        assert_eq!(fs::read(dict.join("char.bin")).unwrap(), b"dict");
    }

    #[test]
    fn retains_dictionary_and_rejects_name_collisions() {
        let root = tempfile::tempdir().unwrap();
        let stage = tempfile::tempdir().unwrap();
        let old = root.path().join("old.vvm");
        fs::write(&old, b"first").unwrap();
        fs::create_dir(root.path().join("open_jtalk_dic")).unwrap();
        fs::write(root.path().join("open_jtalk_dic/sys.dic"), b"dict").unwrap();
        fs::write(stage.path().join("new.vvm"), b"new").unwrap();
        retain_files(root.path(), stage.path(), None).unwrap();
        assert_eq!(fs::read(stage.path().join("old.vvm")).unwrap(), b"first");
        assert_eq!(
            fs::read(stage.path().join("open_jtalk_dic/sys.dic")).unwrap(),
            b"dict"
        );
        let dup = tempfile::tempdir().unwrap();
        fs::write(dup.path().join("old.vvm"), b"second").unwrap();
        assert!(retain_files(root.path(), dup.path(), None).is_err());
        assert_eq!(fs::read(old).unwrap(), b"first");
        let other = tempfile::tempdir().unwrap();
        retain_files(root.path(), other.path(), Some("old.vvm")).unwrap();
        assert!(!other.path().join("old.vvm").exists());
    }
}
