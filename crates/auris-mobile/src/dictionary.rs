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
    if dest.join("metadata.json").is_file() {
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
    fs::rename(staging.path(), dest)?;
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
        assert!(
            install(root, |name| {
                assert_eq!(name, "naist-jdic_License.md");
                fixture()
            })
            .unwrap()
        );
    }
}
