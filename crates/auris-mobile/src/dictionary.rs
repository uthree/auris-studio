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

#[cfg(test)]
mod tests {
    use super::*;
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
