//! Moving an asset into a project folder, and finding one that has moved out from under it.
//!
//! The document decides *whether* an asset should be collected — that is a policy about what a
//! song owns, and it lives in the session. This module is the mechanism underneath: copy a file
//! in without ever destroying one already there, and look for a file that is no longer where it
//! was last seen.

use std::ffi::{OsStr, OsString};
use std::io::Read;
use std::path::{Path, PathBuf};

use crate::error::{IoError, Result};

/// Chunk size for comparing two files. Large enough that the read syscall is not the cost, small
/// enough that two of them are nothing next to the audio buffers this process already holds.
const COMPARE_CHUNK: usize = 64 * 1024;

/// How many names to try before giving up on placing a file.
///
/// A thousand distinct files called `kick.wav` in one project means something has gone wrong
/// upstream, and looping forever would hide it.
const MAX_ATTEMPTS: u32 = 1000;

/// Size of a file in bytes, or 0 when it cannot be read.
///
/// 0 for "unknown" rather than an error: this is only ever used to *recognise* a file later, and
/// a missing fingerprint should weaken that check, not fail the operation that recorded it.
pub fn byte_size(path: &Path) -> u64 {
    std::fs::metadata(path).map(|meta| meta.len()).unwrap_or(0)
}

/// Copies `file` into `directory`, returning the file name it ended up under.
///
/// The name is returned rather than the full path because that is what the document stores: a
/// reference relative to the project folder, so the folder can be moved afterwards.
///
/// A name already taken in `directory` is never overwritten. If the file there has the same
/// contents the copy is skipped and the existing name returned — re-collecting a project is then
/// free, and a file already inside the folder is recognised as itself. Otherwise the new file is
/// placed under `kick-2.wav`, `kick-3.wav` and so on, because two different drum hits that happen
/// to share a name are still two drum hits. The bytes are staged privately and the final name is
/// claimed without replacement, so concurrent callers cannot both overwrite and report the same
/// destination.
pub fn copy_into(file: &Path, directory: &Path) -> Result<OsString> {
    copy_into_numbered(file, directory, numbered, Placing::Copy)
}

/// [`copy_into`], sharing the file's bytes with `directory` instead of duplicating them where the
/// filesystem allows it.
///
/// A hard link is a second name for the same bytes: it costs no space, appears at once however
/// large the file is, and goes on existing after the first name is deleted — which is the point,
/// for a file somebody will later tidy away from where it was downloaded. Linking needs both names
/// on one volume and a filesystem that has links at all; anywhere else this is exactly
/// [`copy_into`]. The naming rules are the same either way: nothing already in `directory` is
/// replaced, and a file there holding the same bytes is recognised rather than duplicated.
///
/// What a link does not give is independence from *edits*: a program that rewrites the original
/// in place rewrites this name's contents too. Deleting, moving and replacing the original — what
/// tidying a folder does — leave the link alone.
pub fn link_or_copy_into(file: &Path, directory: &Path) -> Result<OsString> {
    copy_into_numbered(file, directory, numbered, Placing::Link)
}

/// How a file is brought into a directory.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Placing {
    /// Always duplicate the bytes.
    Copy,
    /// Share the bytes through a hard link, duplicating only where that is refused.
    Link,
}

/// Copies an asset without replacement, keeping a compound filename suffix intact.
///
/// For example, a collision for `voice.model.json` with suffix `.model.json` produces
/// `voice-2.model.json`. The source filename must be UTF-8 and end in `suffix`.
pub fn copy_into_with_suffix(file: &Path, directory: &Path, suffix: &str) -> Result<OsString> {
    let stem = file
        .file_name()
        .and_then(OsStr::to_str)
        .and_then(|name| name.strip_suffix(suffix))
        .filter(|stem| !stem.is_empty() && !suffix.is_empty())
        .ok_or_else(|| {
            IoError::from_fs(
                file,
                std::io::Error::new(
                    std::io::ErrorKind::InvalidInput,
                    "the asset filename must have the requested suffix",
                ),
            )
        })?;
    copy_into_numbered(
        file,
        directory,
        |name, attempt| {
            if attempt == 1 {
                name.to_os_string()
            } else {
                format!("{stem}-{attempt}{suffix}").into()
            }
        },
        Placing::Copy,
    )
}

fn copy_into_numbered(
    file: &Path,
    directory: &Path,
    numbered: impl Fn(&OsStr, u32) -> OsString,
    mut placing: Placing,
) -> Result<OsString> {
    std::fs::create_dir_all(directory).map_err(|error| IoError::from_fs(directory, error))?;

    let name = file
        .file_name()
        .map(OsStr::to_os_string)
        .unwrap_or_else(|| OsString::from("asset"));
    let mut staged = None;

    for attempt in 1..=MAX_ATTEMPTS {
        let candidate = numbered(&name, attempt);
        let target = directory.join(&candidate);
        if !target.exists() && placing == Placing::Link {
            match std::fs::hard_link(file, &target) {
                Ok(()) => return Ok(candidate),
                // Somebody claimed the name between the check and the link; it is compared below
                // like any other name already taken.
                Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => {}
                // Another volume, a filesystem without links, a missing privilege: the reasons
                // differ by platform and none of them is worth telling apart, because the answer
                // to every one is the copy this would otherwise have been.
                Err(_) => placing = Placing::Copy,
            }
        }
        if !target.exists() {
            let copy = match staged.take() {
                Some(copy) => copy,
                None => stage_copy(file, directory, &target)?,
            };
            match copy.persist_noclobber(&target) {
                Ok(_) => return Ok(candidate),
                Err(error) if error.error.kind() == std::io::ErrorKind::AlreadyExists => {
                    // Another caller claimed this exact name after our existence check. Compare
                    // what we actually staged rather than reopening the source, which may have
                    // changed while the copy was in flight. Equal bytes share the winner's name;
                    // different bytes carry the already-written stage on to the next suffix.
                    if same_contents(error.file.path(), &target)? {
                        return Ok(candidate);
                    }
                    staged = Some(error.file);
                }
                Err(error) => return Err(IoError::from_fs(&target, error.error)),
            }
        }
        if same_contents(file, &target)? {
            return Ok(candidate);
        }
    }

    Err(IoError::Filesystem {
        path: directory.join(&name),
        source: std::io::Error::new(
            std::io::ErrorKind::AlreadyExists,
            format!("{MAX_ATTEMPTS} files here are already called this"),
        ),
    })
}

/// Copies an asset to a private sibling so no other caller can observe partial bytes.
fn stage_copy(file: &Path, directory: &Path, target: &Path) -> Result<tempfile::NamedTempFile> {
    let mut source = std::fs::File::open(file)
        .map(std::io::BufReader::new)
        .map_err(|error| IoError::from_fs(file, error))?;
    let mut staged = tempfile::NamedTempFile::new_in(directory)
        .map_err(|error| IoError::from_fs(target, error))?;
    std::io::copy(&mut source, &mut staged).map_err(|error| IoError::from_fs(file, error))?;
    Ok(staged)
}

/// Looks for `file_name` directly inside each of `directories`, in order.
///
/// `expected_size` confirms a candidate is the file that was lost rather than a different one
/// wearing its name; 0 means the document recorded no size and any match has to be taken on
/// trust. The search is deliberately not recursive — walking a home directory to find a sample
/// would be slow, surprising, and would happily return something from a backup nobody meant to
/// open.
pub fn find_named(
    file_name: &OsStr,
    directories: &[PathBuf],
    expected_size: u64,
) -> Option<PathBuf> {
    directories
        .iter()
        .map(|directory| directory.join(file_name))
        .find(|candidate| match std::fs::metadata(candidate) {
            Ok(meta) => meta.is_file() && (expected_size == 0 || meta.len() == expected_size),
            Err(_) => false,
        })
}

/// `kick.wav` for attempt 1, then `kick-2.wav`, `kick-3.wav`, …
fn numbered(name: &OsStr, attempt: u32) -> OsString {
    if attempt == 1 {
        return name.to_os_string();
    }
    let as_path = Path::new(name);
    let stem = as_path.file_stem().unwrap_or(name);
    let mut numbered = stem.to_os_string();
    numbered.push(format!("-{attempt}"));
    if let Some(extension) = as_path.extension() {
        numbered.push(".");
        numbered.push(extension);
    }
    numbered
}

/// Whether two files hold the same bytes.
///
/// Size settles it in almost every case; when it does not, the contents are read. Two takes of
/// the same length recorded at the same settings have identical sizes, so stopping at the size
/// would sometimes quietly replace one with the other — and reading two files at save time is a
/// cheap price for never doing that.
fn same_contents(left: &Path, right: &Path) -> Result<bool> {
    let left_meta = std::fs::metadata(left).map_err(|error| IoError::from_fs(left, error))?;
    let right_meta = std::fs::metadata(right).map_err(|error| IoError::from_fs(right, error))?;
    if left_meta.len() != right_meta.len() {
        return Ok(false);
    }

    let mut left_file = std::io::BufReader::new(
        std::fs::File::open(left).map_err(|error| IoError::from_fs(left, error))?,
    );
    let mut right_file = std::io::BufReader::new(
        std::fs::File::open(right).map_err(|error| IoError::from_fs(right, error))?,
    );
    let mut left_chunk = vec![0u8; COMPARE_CHUNK];
    let mut right_chunk = vec![0u8; COMPARE_CHUNK];

    loop {
        let read =
            read_up_to(&mut left_file, &mut left_chunk).map_err(|e| IoError::from_fs(left, e))?;
        let matched = read_up_to(&mut right_file, &mut right_chunk)
            .map_err(|e| IoError::from_fs(right, e))?;
        if read != matched {
            return Ok(false);
        }
        if read == 0 {
            return Ok(true);
        }
        if left_chunk[..read] != right_chunk[..read] {
            return Ok(false);
        }
    }
}

/// Fills as much of `buffer` as the file has left, returning how many bytes that was.
///
/// `Read::read` may stop short of a full buffer for reasons that have nothing to do with the end
/// of the file, and a short read on one side would otherwise read as a difference.
fn read_up_to(source: &mut impl Read, buffer: &mut [u8]) -> std::io::Result<usize> {
    let mut filled = 0;
    while filled < buffer.len() {
        match source.read(&mut buffer[filled..])? {
            0 => break,
            read => filled += read,
        }
    }
    Ok(filled)
}

#[cfg(test)]
mod tests {
    use std::collections::HashSet;
    use std::sync::{Arc, Barrier};

    use super::*;
    use crate::test_support::TempFile;

    /// A directory in the temp area that deletes itself, with helpers for putting files in it.
    struct TempDir {
        file: TempFile,
    }

    impl TempDir {
        fn new(name: &str) -> Self {
            let file = TempFile::new(name);
            std::fs::create_dir_all(file.path()).unwrap();
            Self { file }
        }

        fn path(&self) -> &Path {
            self.file.path()
        }

        fn write(&self, name: &str, contents: &[u8]) -> PathBuf {
            let path = self.path().join(name);
            std::fs::write(&path, contents).unwrap();
            path
        }
    }

    impl Drop for TempDir {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(self.file.path());
        }
    }

    #[test]
    fn a_file_lands_under_its_own_name() {
        let source = TempDir::new("copy-source");
        let project = TempDir::new("copy-project");
        let file = source.write("kick.wav", b"one");

        let name = copy_into(&file, &project.path().join("Audio")).unwrap();
        assert_eq!(name, OsString::from("kick.wav"));
        assert_eq!(
            std::fs::read(project.path().join("Audio").join("kick.wav")).unwrap(),
            b"one"
        );
    }

    #[test]
    fn the_destination_directory_is_created() {
        let source = TempDir::new("mkdir-source");
        let project = TempDir::new("mkdir-project");
        let file = source.write("kick.wav", b"one");

        let audio = project.path().join("Audio");
        assert!(!audio.exists());
        copy_into(&file, &audio).unwrap();
        assert!(audio.is_dir());
    }

    #[test]
    fn copying_the_same_file_again_costs_nothing() {
        let source = TempDir::new("again-source");
        let project = TempDir::new("again-project");
        let file = source.write("kick.wav", b"one");

        assert_eq!(copy_into(&file, project.path()).unwrap(), "kick.wav");
        assert_eq!(
            copy_into(&file, project.path()).unwrap(),
            "kick.wav",
            "the file is already there and is the same file"
        );
        assert_eq!(std::fs::read_dir(project.path()).unwrap().count(), 1);
    }

    #[test]
    fn a_file_already_inside_recognises_itself() {
        // What re-collecting an assembled project does: the source and the destination are one
        // file, and copying it over itself would be at best pointless.
        let project = TempDir::new("self-project");
        let file = project.write("kick.wav", b"one");

        assert_eq!(copy_into(&file, project.path()).unwrap(), "kick.wav");
        assert_eq!(std::fs::read(&file).unwrap(), b"one");
    }

    #[test]
    fn a_different_file_of_the_same_name_does_not_replace_it() {
        let source = TempDir::new("clash-source");
        let project = TempDir::new("clash-project");
        project.write("kick.wav", b"first");
        let other = source.write("kick.wav", b"second");

        assert_eq!(copy_into(&other, project.path()).unwrap(), "kick-2.wav");
        assert_eq!(
            std::fs::read(project.path().join("kick.wav")).unwrap(),
            b"first",
            "the file that was there first must survive"
        );
        assert_eq!(
            std::fs::read(project.path().join("kick-2.wav")).unwrap(),
            b"second"
        );
    }

    #[test]
    fn compound_suffix_collisions_keep_the_complete_suffix_and_reuse_identical_copies() {
        let source = TempDir::new("compound-source");
        let project = TempDir::new("compound-project");
        project.write("歌声.model.json", b"first");
        let other = source.write("歌声.model.json", b"second");

        let name = copy_into_with_suffix(&other, project.path(), ".model.json").unwrap();
        assert_eq!(name, "歌声-2.model.json");
        assert_eq!(std::fs::read(project.path().join(name)).unwrap(), b"second");
        assert_eq!(
            std::fs::read(project.path().join("歌声.model.json")).unwrap(),
            b"first"
        );
        assert_eq!(
            copy_into_with_suffix(&other, project.path(), ".model.json").unwrap(),
            "歌声-2.model.json"
        );
    }

    #[test]
    fn simultaneous_copies_of_different_files_never_claim_the_same_name() {
        const WRITERS: usize = 32;

        let project = TempDir::new("simultaneous-copy-project");
        let source_directories: Vec<_> = (0..WRITERS)
            .map(|writer| TempDir::new(&format!("simultaneous-copy-source-{writer}")))
            .collect();
        let sources: Vec<(PathBuf, Vec<u8>)> = source_directories
            .iter()
            .enumerate()
            .map(|(writer, source)| {
                let contents = format!("contents from writer {writer}").into_bytes();
                let path = source.write("take.wav", &contents);
                (path, contents)
            })
            .collect();
        let destination = project.path().to_path_buf();
        let start = Arc::new(Barrier::new(WRITERS));

        let copied: Vec<(OsString, Vec<u8>)> = std::thread::scope(|scope| {
            let handles: Vec<_> = sources
                .iter()
                .map(|(path, contents)| {
                    let start = Arc::clone(&start);
                    let destination = destination.clone();
                    scope.spawn(move || {
                        start.wait();
                        let name = copy_into(path, &destination).expect("copy succeeds");
                        (name, contents.clone())
                    })
                })
                .collect();
            handles
                .into_iter()
                .map(|handle| handle.join().expect("copy thread finishes"))
                .collect()
        });

        let names: HashSet<_> = copied.iter().map(|(name, _)| name).collect();
        assert_eq!(
            names.len(),
            WRITERS,
            "two writers reported ownership of the same destination"
        );
        for (name, expected) in copied {
            assert_eq!(std::fs::read(project.path().join(name)).unwrap(), expected);
        }
    }

    #[test]
    fn simultaneous_copies_of_the_same_file_share_the_winning_name() {
        const WRITERS: usize = 32;

        let source = TempDir::new("simultaneous-identical-copy-source");
        let project = TempDir::new("simultaneous-identical-copy-project");
        let file = source.write("take.wav", b"one immutable take");
        let destination = project.path().to_path_buf();
        let start = Arc::new(Barrier::new(WRITERS));

        let names: Vec<OsString> = std::thread::scope(|scope| {
            let handles: Vec<_> = (0..WRITERS)
                .map(|_| {
                    let start = Arc::clone(&start);
                    let destination = destination.clone();
                    let file = file.clone();
                    scope.spawn(move || {
                        start.wait();
                        copy_into(&file, &destination).expect("copy succeeds")
                    })
                })
                .collect();
            handles
                .into_iter()
                .map(|handle| handle.join().expect("copy thread finishes"))
                .collect()
        });

        assert!(names.iter().all(|name| name == &OsString::from("take.wav")));
        assert_eq!(std::fs::read_dir(project.path()).unwrap().count(), 1);
        assert_eq!(
            std::fs::read(project.path().join("take.wav")).unwrap(),
            b"one immutable take"
        );
    }

    #[test]
    fn two_files_of_the_same_length_are_still_two_files() {
        // The case that rules out settling for a size comparison: two takes of the same length,
        // recorded at the same settings, are byte-for-byte different and must both survive.
        let source = TempDir::new("length-source");
        let project = TempDir::new("length-project");
        project.write("take.wav", b"aaaa");
        let other = source.write("take.wav", b"bbbb");

        assert_eq!(copy_into(&other, project.path()).unwrap(), "take-2.wav");
    }

    #[test]
    fn a_file_larger_than_one_chunk_compares_correctly() {
        let source = TempDir::new("big-source");
        let project = TempDir::new("big-project");
        let contents = vec![7u8; COMPARE_CHUNK * 2 + 13];

        let same = source.write("big.wav", &contents);
        project.write("big.wav", &contents);
        assert_eq!(
            copy_into(&same, project.path()).unwrap(),
            "big.wav",
            "identical past the first chunk is still identical"
        );

        // A difference in the very last byte has to be caught too, or the tail of a long file
        // could be silently replaced by a different take of the same length.
        let mut altered = contents.clone();
        *altered.last_mut().unwrap() = 8;
        let elsewhere = TempDir::new("big-other");
        let changed = elsewhere.write("big.wav", &altered);
        assert_eq!(copy_into(&changed, project.path()).unwrap(), "big-2.wav");
    }

    #[test]
    fn a_moved_file_is_found_by_name_and_size() {
        let library = TempDir::new("find-library");
        let elsewhere = TempDir::new("find-elsewhere");
        library.write("GM.sf2", b"the font");

        let found = find_named(
            OsStr::new("GM.sf2"),
            &[elsewhere.path().to_path_buf(), library.path().to_path_buf()],
            8,
        );
        assert_eq!(found, Some(library.path().join("GM.sf2")));
    }

    #[test]
    fn a_different_file_wearing_the_name_is_not_accepted() {
        let library = TempDir::new("wrong-library");
        library.write("GM.sf2", b"a different font entirely");

        assert_eq!(
            find_named(OsStr::new("GM.sf2"), &[library.path().to_path_buf()], 8),
            None
        );
    }

    #[test]
    fn an_unrecorded_size_takes_the_name_on_trust() {
        // Version 1 documents have no size to check against, and refusing to look for their
        // files at all would be worse than finding the wrong one.
        let library = TempDir::new("trust-library");
        library.write("GM.sf2", b"a font of some size");

        assert_eq!(
            find_named(OsStr::new("GM.sf2"), &[library.path().to_path_buf()], 0),
            Some(library.path().join("GM.sf2"))
        );
    }

    #[test]
    fn the_earlier_directory_wins() {
        let first = TempDir::new("order-first");
        let second = TempDir::new("order-second");
        first.write("GM.sf2", b"the font");
        second.write("GM.sf2", b"the font");

        assert_eq!(
            find_named(
                OsStr::new("GM.sf2"),
                &[first.path().to_path_buf(), second.path().to_path_buf()],
                8
            ),
            Some(first.path().join("GM.sf2"))
        );
    }

    #[test]
    fn nothing_is_found_when_nothing_is_there() {
        let empty = TempDir::new("empty-library");
        assert_eq!(
            find_named(OsStr::new("GM.sf2"), &[empty.path().to_path_buf()], 0),
            None
        );
        assert_eq!(find_named(OsStr::new("GM.sf2"), &[], 0), None);
    }

    #[test]
    fn a_directory_is_not_mistaken_for_the_file() {
        let library = TempDir::new("dir-library");
        std::fs::create_dir(library.path().join("GM.sf2")).unwrap();
        assert_eq!(
            find_named(OsStr::new("GM.sf2"), &[library.path().to_path_buf()], 0),
            None
        );
    }

    #[test]
    fn the_size_of_a_missing_file_is_zero() {
        assert_eq!(byte_size(Path::new("/no/such/file.sf2")), 0);
    }

    #[test]
    fn a_placed_file_outlives_the_one_it_was_placed_from() {
        // The whole reason for placing rather than pointing: the original is in a folder somebody
        // will tidy, and what was placed has to still be there afterwards.
        let downloads = TempDir::new("link-downloads");
        let library = TempDir::new("link-library");
        let file = downloads.write("GM.sf2", b"the font");

        assert_eq!(link_or_copy_into(&file, library.path()).unwrap(), "GM.sf2");
        std::fs::remove_file(&file).unwrap();
        assert_eq!(
            std::fs::read(library.path().join("GM.sf2")).unwrap(),
            b"the font"
        );
    }

    #[test]
    fn placing_the_same_file_twice_finds_it_already_there() {
        let downloads = TempDir::new("relink-downloads");
        let library = TempDir::new("relink-library");
        let file = downloads.write("GM.sf2", b"the font");

        assert_eq!(link_or_copy_into(&file, library.path()).unwrap(), "GM.sf2");
        assert_eq!(link_or_copy_into(&file, library.path()).unwrap(), "GM.sf2");
        assert_eq!(std::fs::read_dir(library.path()).unwrap().count(), 1);
    }

    #[test]
    fn placing_never_replaces_a_different_file_of_the_same_name() {
        let downloads = TempDir::new("link-clash-downloads");
        let library = TempDir::new("link-clash-library");
        library.write("GM.sf2", b"first");
        let other = downloads.write("GM.sf2", b"second");

        assert_eq!(
            link_or_copy_into(&other, library.path()).unwrap(),
            "GM-2.sf2"
        );
        assert_eq!(
            std::fs::read(library.path().join("GM.sf2")).unwrap(),
            b"first"
        );
        assert_eq!(
            std::fs::read(library.path().join("GM-2.sf2")).unwrap(),
            b"second"
        );
    }
}
