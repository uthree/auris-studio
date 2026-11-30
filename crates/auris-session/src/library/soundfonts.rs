//! The application's shared SoundFont library: a catalogue of fonts, and the shelf they are kept on.
//!
//! The catalogue (`soundfonts.json`) is what every new or opened document adopts. The shelf is the
//! `SoundFonts` folder beside it, and an imported font is *placed* there before it is listed — a
//! hard link where the filesystem allows one, a copy where it does not. The catalogue used to
//! record the path a font was picked from and nothing else, which made the library exactly as
//! durable as that path: a font imported from a downloads folder went silent in every song that
//! played it on the day the folder was tidied, a month and a hundred songs later. One copy per
//! installation is not the gigabytes-per-project that keeps fonts out of project folders, and
//! [`crate::library::library_roots`] already searches the shelf, so a document that still names
//! the old path finds the font there by name and size.

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::SessionError;
use crate::settings::{read_config_text, write_config_bytes};

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct LibraryFont {
    pub path: PathBuf,
    pub name: String,
    pub byte_size: u64,
}

pub(crate) fn read(path: &Path) -> Result<Vec<LibraryFont>, SessionError> {
    let text = match read_config_text(path) {
        Ok(text) => text,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(error) => return Err(failed(path, error)),
    };
    let fonts: Vec<LibraryFont> =
        serde_json::from_str(&text).map_err(|error| failed(path, error))?;
    if fonts.iter().any(|font| !font.path.is_absolute()) {
        return Err(failed(path, "SoundFont paths must be absolute"));
    }
    Ok(fonts)
}

/// The folder a catalogue's fonts are kept in: `SoundFonts` beside the catalogue file.
///
/// Beside it rather than at a path of its own so that one option names both. For the real
/// catalogue that is the configuration directory's `SoundFonts`, the folder a downloaded shipped
/// font lands in too; a test's catalogue in a scratch directory gets a shelf in that directory.
pub(crate) fn shelf(library: &Path) -> Option<PathBuf> {
    library
        .parent()
        .map(|parent| parent.join(crate::library::LIBRARY_FOLDER))
}

/// Puts the font at `path` on `shelf`, returning where it is now.
///
/// A file already under the shelf is left where it is — that is what a font somebody dropped into
/// the folder by hand looks like, and what a second import of a placed one looks like. Anything
/// else is linked or copied in by [`auris_io::link_or_copy_into`], which never replaces a file
/// and recognises the same bytes under the same name. Both paths are canonical, so the answer
/// compares equal to what [`register`] records.
///
/// Slow when it has to copy, so a frontend calls this where it reads the font, off the thread
/// that draws; [`register`] calls it again and finds the work done.
pub(crate) fn place(shelf: &Path, path: &Path) -> Result<PathBuf, SessionError> {
    let source = std::fs::canonicalize(path).map_err(|error| failed(path, error))?;
    std::fs::create_dir_all(shelf).map_err(|error| failed(shelf, error))?;
    let shelf = std::fs::canonicalize(shelf).map_err(|error| failed(shelf, error))?;
    if source.starts_with(&shelf) {
        return Ok(source);
    }
    let name =
        auris_io::link_or_copy_into(&source, &shelf).map_err(|error| failed(&source, error))?;
    let placed = shelf.join(name);
    std::fs::canonicalize(&placed).map_err(|error| failed(&placed, error))
}

/// Places the font at `path` on the catalogue's shelf and lists it, returning the entry.
///
/// The entry names the placed file, not `path`: the document that adopts it is to go on playing
/// after the place the font was picked from has been emptied.
pub(crate) fn register(
    library: &Path,
    path: &Path,
    name: String,
) -> Result<LibraryFont, SessionError> {
    let path = match shelf(library) {
        Some(shelf) => place(&shelf, path)?,
        None => std::fs::canonicalize(path).map_err(|error| failed(path, error))?,
    };
    let byte_size = std::fs::metadata(&path)
        .map_err(|error| failed(&path, error))?
        .len();
    let entry = LibraryFont {
        path,
        name,
        byte_size,
    };
    if let Some(parent) = library.parent() {
        std::fs::create_dir_all(parent).map_err(|error| failed(library, error))?;
    }
    // Reload under a cross-process lock so two windows cannot overwrite each other's imports.
    let lock = std::fs::OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .open(library.with_extension("lock"))
        .map_err(|error| failed(library, error))?;
    lock.lock().map_err(|error| failed(library, error))?;
    let mut fonts = read(library)?;
    if fonts.iter().any(|font| font == &entry) {
        return Ok(entry);
    }
    // An entry of the same name and size is this font listed where it used to be: at the path it
    // was picked from, before fonts were placed, or at a path that has since stopped existing.
    // Either way the placed file replaces it. Two different fonts cannot collide here, because
    // placing compares bytes and gives the second one a name of its own.
    fonts.retain(|font| {
        font.path != entry.path
            && !(font.path.file_name() == entry.path.file_name()
                && font.byte_size == entry.byte_size)
    });
    fonts.push(entry.clone());
    let bytes = serde_json::to_vec_pretty(&fonts).map_err(|error| failed(library, error))?;
    write_config_bytes(library, &bytes).map_err(|error| failed(library, error))?;
    Ok(entry)
}

/// Takes every entry naming `path` out of the catalogue, returning whether there was one.
///
/// Only the catalogue changes. The file stays on the shelf, because a project whose tracks still
/// play it goes on finding it by its own path, and nothing here can know that no project does.
pub(crate) fn unregister(library: &Path, path: &Path) -> Result<bool, SessionError> {
    let canonical = std::fs::canonicalize(path).ok();
    let names = |font: &LibraryFont| {
        font.path == path
            || canonical
                .as_deref()
                .is_some_and(|canonical| font.path == canonical)
    };
    let lock = std::fs::OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .open(library.with_extension("lock"))
        .map_err(|error| failed(library, error))?;
    lock.lock().map_err(|error| failed(library, error))?;
    let mut fonts = read(library)?;
    let before = fonts.len();
    fonts.retain(|font| !names(font));
    if fonts.len() == before {
        return Ok(false);
    }
    let bytes = serde_json::to_vec_pretty(&fonts).map_err(|error| failed(library, error))?;
    write_config_bytes(library, &bytes).map_err(|error| failed(library, error))?;
    Ok(true)
}

fn failed(path: &Path, error: impl std::fmt::Display) -> SessionError {
    SessionError::SoundFontLibrary(format!("{}: {error}", path.display()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn concurrent_imports_merge_instead_of_overwriting_the_catalog() {
        let scratch = tempfile::tempdir().unwrap();
        let library = scratch.path().join("soundfonts.json");
        let first = scratch.path().join("first.sf2");
        let second = scratch.path().join("second.sf2");
        std::fs::write(&first, b"first").unwrap();
        std::fs::write(&second, b"second").unwrap();
        let barrier = std::sync::Barrier::new(2);
        std::thread::scope(|scope| {
            for path in [&first, &second] {
                let library = &library;
                let barrier = &barrier;
                scope.spawn(move || {
                    barrier.wait();
                    register(library, path, "Font".into()).unwrap();
                });
            }
        });
        let fonts = read(&library).unwrap();
        assert_eq!(fonts.len(), 2);
        let shelf = std::fs::canonicalize(shelf(&library).unwrap()).unwrap();
        for name in ["first.sf2", "second.sf2"] {
            assert!(
                fonts.iter().any(|font| font.path == shelf.join(name)),
                "{name} is listed on the shelf: {fonts:?}"
            );
        }
    }

    #[test]
    fn a_registered_font_outlives_the_file_it_was_picked_from() {
        // What happened to a month of songs: the catalogue named a file in a downloads folder,
        // and the folder was tidied.
        let scratch = tempfile::tempdir().unwrap();
        let library = scratch.path().join("soundfonts.json");
        let downloads = scratch.path().join("Downloads");
        std::fs::create_dir_all(&downloads).unwrap();
        let picked = downloads.join("Piano.sf2");
        std::fs::write(&picked, b"piano").unwrap();

        let entry = register(&library, &picked, "Piano".into()).unwrap();
        assert!(
            !entry
                .path
                .starts_with(std::fs::canonicalize(&downloads).unwrap()),
            "the catalogue must not name the place the font was picked from: {}",
            entry.path.display()
        );
        std::fs::remove_dir_all(&downloads).unwrap();
        assert_eq!(std::fs::read(&entry.path).unwrap(), b"piano");
        assert_eq!(read(&library).unwrap(), vec![entry]);
    }

    #[test]
    fn a_font_already_on_the_shelf_is_listed_where_it_lies() {
        let scratch = tempfile::tempdir().unwrap();
        let library = scratch.path().join("soundfonts.json");
        let shelf = shelf(&library).unwrap();
        std::fs::create_dir_all(&shelf).unwrap();
        let dropped = shelf.join("Piano.sf2");
        std::fs::write(&dropped, b"piano").unwrap();

        let entry = register(&library, &dropped, "Piano".into()).unwrap();
        assert_eq!(entry.path, std::fs::canonicalize(&dropped).unwrap());
        assert_eq!(std::fs::read_dir(&shelf).unwrap().count(), 1);
    }

    #[test]
    fn placing_replaces_the_entry_that_named_the_original() {
        // A catalogue written before fonts were placed lists the file where it was picked from.
        // Importing that file again must leave one entry, on the shelf, not two for one font.
        let scratch = tempfile::tempdir().unwrap();
        let library = scratch.path().join("soundfonts.json");
        let picked = scratch.path().join("Piano.sf2");
        std::fs::write(&picked, b"piano").unwrap();
        let unplaced = vec![LibraryFont {
            path: std::fs::canonicalize(&picked).unwrap(),
            name: "Piano".into(),
            byte_size: 5,
        }];
        std::fs::write(&library, serde_json::to_vec(&unplaced).unwrap()).unwrap();

        let entry = register(&library, &picked, "Piano".into()).unwrap();
        assert_eq!(read(&library).unwrap(), vec![entry]);
    }

    #[test]
    fn two_different_fonts_of_one_name_are_both_kept() {
        let scratch = tempfile::tempdir().unwrap();
        let library = scratch.path().join("soundfonts.json");
        let first = scratch.path().join("a").join("Piano.sf2");
        let second = scratch.path().join("b").join("Piano.sf2");
        for (path, bytes) in [(&first, b"upright"), (&second, b"grand!!")] {
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, bytes).unwrap();
        }

        let first = register(&library, &first, "Upright".into()).unwrap();
        let second = register(&library, &second, "Grand".into()).unwrap();
        assert_ne!(first.path, second.path);
        assert_eq!(std::fs::read(&first.path).unwrap(), b"upright");
        assert_eq!(std::fs::read(&second.path).unwrap(), b"grand!!");
        assert_eq!(read(&library).unwrap().len(), 2);
    }

    #[test]
    fn unregistering_takes_out_one_entry_and_leaves_the_file() {
        let scratch = tempfile::tempdir().unwrap();
        let library = scratch.path().join("soundfonts.json");
        let first = scratch.path().join("first.sf2");
        let second = scratch.path().join("second.sf2");
        std::fs::write(&first, b"first").unwrap();
        std::fs::write(&second, b"second").unwrap();
        // The catalogue names the placed file, which is what a document hands back to remove it.
        let first = register(&library, &first, "First".into()).unwrap().path;
        register(&library, &second, "Second".into()).unwrap();

        assert!(unregister(&library, &first).unwrap());
        let fonts = read(&library).unwrap();
        assert_eq!(fonts.len(), 1);
        assert_eq!(fonts[0].name, "Second");
        assert!(first.is_file(), "the file itself is never deleted");
        // A second attempt finds nothing to take out and writes nothing.
        assert!(!unregister(&library, &first).unwrap());
    }
}
