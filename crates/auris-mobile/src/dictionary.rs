//! Install the signed APK's desktop dictionary once per pinned archive.
use std::{fs, io, path::Path};

const FILES: &str = include_str!("../../../mobile/android-gpui/dictionary-files.txt");

pub(super) fn install<R: io::Read>(
    root: &Path,
    mut asset: impl FnMut(&str) -> Option<(R, usize)>,
) -> io::Result<bool> {
    let Some((notice, size)) = asset("naist-jdic_License.md") else {
        return Ok(false);
    };
    let dict = auris_session::library::JAPANESE_DICTIONARY;
    let dest = root.join(dict.folder);
    let matches = |name: &str, size: usize| {
        size > 0
            && dest
                .join(name)
                .metadata()
                .is_ok_and(|meta| meta.is_file() && meta.len() == size as u64)
    };
    // Opening an asset for its length does not require decoding the dictionary.
    if matches("License.md", size)
        && FILES.lines().all(|name| {
            asset(&format!("{}-{name}", dict.folder)).is_some_and(|(_, len)| matches(name, len))
        })
    {
        return Ok(true);
    }
    fs::create_dir_all(root)?;
    let staging = tempfile::tempdir_in(root)?;
    let copy = |name: &str, mut input: R, expected: usize| -> io::Result<()> {
        let mut output = fs::File::create(staging.path().join(name))?;
        if io::copy(&mut input, &mut output)? != expected as u64 || expected == 0 {
            return Err(io::Error::new(
                io::ErrorKind::UnexpectedEof,
                name.to_owned(),
            ));
        }
        Ok(())
    };
    copy("License.md", notice, size)?;
    for name in FILES.lines() {
        let (reader, len) = asset(&format!("{}-{name}", dict.folder))
            .ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, name.to_owned()))?;
        copy(name, reader, len)?;
    }
    // Keep the previous copy until every replacement file has arrived.
    if dest.try_exists()? {
        let backup = tempfile::tempdir_in(root)?;
        let old = backup.path().join(dict.folder);
        fs::rename(&dest, &old)?;
        if let Err(error) = fs::rename(staging.path(), &dest) {
            if fs::rename(&old, &dest).is_err() {
                let _ = backup.keep();
            }
            return Err(error);
        }
    } else {
        fs::rename(staging.path(), dest)?;
    }
    Ok(true)
}

/// Use only direct children of the private dictionary shelf. A preference can never name
/// an arbitrary folder on the device, even if a backup contains a damaged marker.
pub(super) fn selected(root: &Path) -> Option<std::path::PathBuf> {
    let name = fs::read_to_string(root.join("selected")).ok()?;
    let suffix = name.strip_prefix("custom-")?;
    if suffix.is_empty() || !suffix.bytes().all(|b| b.is_ascii_alphanumeric()) {
        return None;
    }
    let folder = root.join(name);
    folder.symlink_metadata().ok()?.is_dir().then_some(folder)
}

pub(super) fn stage(root: &Path) -> io::Result<tempfile::TempDir> {
    fs::create_dir_all(root)?;
    tempfile::Builder::new().prefix("custom-").tempdir_in(root)
}

/// Commit the selection only after loading has succeeded.
pub(super) fn select(
    root: &Path,
    staging: Option<tempfile::TempDir>,
    shipped: Option<&Path>,
) -> Result<
    (
        Option<std::path::PathBuf>,
        auris_session::session::PreparedDictionary,
    ),
    String,
> {
    let folder = staging.as_ref().map(|s| s.path());
    if let Some(path) = folder {
        for name in FILES.lines() {
            if !path
                .join(name)
                .symlink_metadata()
                .is_ok_and(|m| m.is_file() && m.len() > 0)
            {
                return Err(format!("Incomplete naist-jdic: {name}"));
            }
        }
    }
    let prepared = auris_session::session::PreparedDictionary::load(folder.or(shipped))
        .map_err(|error| error.to_string())?;
    let marker = folder
        .and_then(Path::file_name)
        .and_then(|s| s.to_str())
        .unwrap_or_default();
    let old = selected(root);
    auris_session::settings::write_file_atomic(&root.join("selected"), marker.as_bytes())
        .map_err(|e| e.to_string())?;
    let custom = staging.map(tempfile::TempDir::keep);
    if let Some(previous) = old
        && Some(&previous) != custom.as_ref()
    {
        let _ = fs::remove_dir_all(previous);
    }
    Ok((custom, prepared))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn dictionary_override_is_private_validated_and_reversible() {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path();
        fs::write(root.join("selected"), "custom-../other").unwrap();
        assert!(selected(root).is_none());
        let bad = stage(root).unwrap();
        assert!(select(root, Some(bad), None).is_err());
        assert!(selected(root).is_none());
        let fixture = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../Dictionary/naist-jdic");
        if !fixture.join("metadata.json").is_file() {
            return;
        }
        let candidate = stage(root).unwrap();
        for name in FILES.lines() {
            fs::copy(fixture.join(name), candidate.path().join(name)).unwrap();
        }
        let (custom, prepared) = select(root, Some(candidate), None).unwrap();
        assert_eq!(selected(root), custom);
        let mut session =
            auris_session::Session::new(auris_session::SessionOptions::headless()).unwrap();
        session.apply_prepared_dictionary(prepared);
        assert_eq!(session.japanese_dictionary(), custom.as_deref());
        assert!(select(root, Some(stage(root).unwrap()), None).is_err());
        assert_eq!(selected(root), custom);
        let mut options = auris_session::SessionOptions::headless();
        options.japanese_dictionary = selected(root);
        let reopened = auris_session::Session::new(options).unwrap();
        assert_eq!(reopened.japanese_dictionary(), custom.as_deref());
        let (_, fallback) = select(root, None, Some(&fixture)).unwrap();
        session.apply_prepared_dictionary(fallback);
        assert!(selected(root).is_none());
        assert_eq!(session.japanese_dictionary(), Some(fixture.as_path()));
    }

    #[test]
    fn incomplete_assets_are_not_published_and_an_installed_copy_is_reused() {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path();
        assert!(!install(root, |_| None::<(&[u8], usize)>).unwrap());
        let fixture = || Some((&b"abc"[..], 3));
        assert!(
            install(root, |name| if name.ends_with("dict.words") {
                Some((&b"a"[..], 3))
            } else {
                fixture()
            })
            .is_err()
        );
        assert!(root.read_dir().unwrap().next().is_none());
        assert!(install(root, |_| fixture()).unwrap());
        let installed =
            auris_session::library::installed_dictionary_in(&[root.to_owned()]).unwrap();
        assert!(installed.join("License.md").is_file());
        let words = installed.join("dict.words");
        fs::write(&words, b"xyz").unwrap();
        assert!(install(root, |_| fixture()).unwrap());
        assert_eq!(fs::read(&words).unwrap(), b"xyz");
        fs::write(&words, b"x").unwrap();
        assert!(
            install(root, |name| if name.ends_with("dict.da") {
                None
            } else {
                fixture()
            })
            .is_err()
        );
        assert_eq!(fs::read(&words).unwrap(), b"x");
        assert!(install(root, |_| fixture()).unwrap());
        assert_eq!(fs::read(&words).unwrap(), b"abc");
        fs::remove_file(&words).unwrap();
        assert!(install(root, |_| fixture()).unwrap());
        assert_eq!(fs::read(&words).unwrap(), b"abc");
    }
}
