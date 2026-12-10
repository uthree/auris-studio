//! Project folders private to the Android editor.

use std::{
    fs,
    io::{ErrorKind, Write},
    path::{Path, PathBuf},
};

use auris_session::SessionOptions;
use tempfile::{Builder, NamedTempFile, TempDir};

use crate::editor::{Editor, Result};

const LEGACY: &str = "Sketch";
const PROJECTS: &str = "Projects";
const TRASH: &str = "DeletedProjects";
const ACTIVE: &str = "ActiveProject";

#[derive(Clone)]
pub(super) struct ProjectEntry {
    id: String,
    document: PathBuf,
}

impl ProjectEntry {
    pub(super) fn id(&self) -> &str {
        &self.id
    }

    pub(super) fn name(&self) -> &str {
        self.document
            .file_stem()
            .and_then(|name| name.to_str())
            .unwrap_or("Project")
    }

    pub(super) fn is_open(&self, editor: &Editor) -> bool {
        self.document == editor.document()
    }
}

pub(super) struct ProjectLibrary {
    root: PathBuf,
    options: SessionOptions,
}

impl ProjectLibrary {
    pub(super) fn new(root: PathBuf, options: SessionOptions) -> Self {
        Self { root, options }
    }

    pub(super) fn agent_settings_path(&self) -> PathBuf {
        self.root.join("AgentConnection.json")
    }

    /// An empty marker is an intentional return to the chooser, including after deleting the
    /// open project. A missing marker on an older installation selects the existing sketch.
    pub(super) fn startup(&self) -> Result<Editor> {
        let marker = match fs::read_to_string(self.root.join(ACTIVE)) {
            Ok(value) if value.is_empty() => return Err("No project is open".into()),
            Ok(value) => Some(value),
            Err(error) if error.kind() == ErrorKind::NotFound => None,
            Err(error) => return Err(error.into()),
        };
        let entries = self.entries(false)?;
        if let Some(entry) = marker
            .as_deref()
            .and_then(|id| entries.iter().find(|entry| entry.id == id))
            .or_else(|| entries.iter().find(|entry| entry.id == LEGACY))
            .or_else(|| entries.first())
        {
            return Editor::open_document(&entry.document, self.options.clone());
        }
        if marker.is_none() && self.entries(true)?.is_empty() {
            return Editor::open(&self.root, self.options.clone());
        }
        Err("Choose a project to open".into())
    }

    pub(super) fn entries(&self, deleted: bool) -> Result<Vec<ProjectEntry>> {
        let shelf = self.root.join(if deleted { TRASH } else { PROJECTS });
        let mut projects = Vec::new();
        if !deleted && let Some(document) = find_document(&self.root.join(LEGACY))? {
            projects.push(ProjectEntry {
                id: LEGACY.into(),
                document,
            });
        }
        if let Some(dirs) = read_dir(&shelf)? {
            for dir in dirs {
                let dir = dir?;
                let Some(id) = dir.file_name().into_string().ok() else {
                    continue;
                };
                if !dir.file_type()?.is_dir() {
                    continue;
                }
                if deleted && id == LEGACY {
                    if let Some(document) = find_document(&dir.path())? {
                        projects.push(ProjectEntry { id, document });
                    }
                    continue;
                }
                if !id.starts_with("project-") {
                    continue;
                }
                for folder in fs::read_dir(dir.path())? {
                    let folder = folder?;
                    if folder.file_type()?.is_dir()
                        && let Some(document) = find_document(&folder.path())?
                    {
                        projects.push(ProjectEntry { id, document });
                        break;
                    }
                }
            }
        }
        projects.sort_by_cached_key(|entry| entry.name().to_lowercase());
        Ok(projects)
    }

    pub(super) fn install_import(&self, folder: &Path) -> Result<Editor> {
        let document =
            find_document(folder)?.ok_or("Choose a folder containing one .auris project")?;
        let stem = document
            .file_stem()
            .and_then(|name| name.to_str())
            .ok_or("Invalid project name")?;
        let stem = project_name(stem)?;
        let entries = self.entries(false)?;
        let name = std::iter::once(stem.to_owned())
            .chain((2..).map(|number| format!("{stem} ({number})")))
            .find(|candidate| {
                !entries
                    .iter()
                    .any(|entry| entry.name().to_lowercase() == candidate.to_lowercase())
            })
            .expect("a finite set of projects cannot occupy every name");
        let (slot, chosen) = self.reserve(&name)?;
        let destination = slot.path().join(&name);
        let old_filename = document.file_name().expect("project inside a folder");
        fs::rename(folder, &destination)?;
        let renamed = destination.join(chosen.file_name().expect("reserved project filename"));
        let original = destination.join(old_filename);
        if original != renamed {
            fs::rename(original, &renamed)?;
        }
        let editor = Editor::open_document(&renamed, self.options.clone())?;
        self.set_active(
            slot.path()
                .file_name()
                .and_then(|name| name.to_str())
                .unwrap_or_default(),
        )?;
        let _ = slot.keep();
        Ok(editor)
    }

    pub(super) fn open(&self, id: &str) -> Result<Editor> {
        let entry = self.find(id, false)?;
        Editor::open_document(&entry.document, self.options.clone())
    }

    pub(super) fn create(&self, name: &str) -> Result<Editor> {
        let (slot, path) = self.reserve(name)?;
        let editor = Editor::new_document(&path, self.options.clone())?;
        self.set_active(
            slot.path()
                .file_name()
                .and_then(|name| name.to_str())
                .unwrap_or_default(),
        )?;
        let _ = slot.keep();
        Ok(editor)
    }

    pub(super) fn save_as(&self, editor: &mut Editor, name: &str) -> Result<usize> {
        let (slot, path) = self.reserve(name)?;
        let missing = editor.save_document_as(&path)?;
        let slot = slot.keep();
        self.set_active(
            slot.file_name()
                .and_then(|name| name.to_str())
                .unwrap_or_default(),
        )?;
        Ok(missing)
    }

    pub(super) fn rename(&self, id: &str, name: &str, editor: Option<&mut Editor>) -> Result<()> {
        let entry = self.find(id, false)?;
        let name = self.available_name(name, Some(id))?;
        let destination = entry.document.with_file_name(format!("{name}.auris"));
        if destination == entry.document {
            return Ok(());
        }
        if let Some(editor) = editor.filter(|editor| entry.is_open(editor)) {
            return editor.rename_document(&destination);
        }
        if destination.try_exists()? {
            return Err("That project name is already in use".into());
        }
        fs::rename(&entry.document, destination)?;
        Ok(())
    }

    pub(super) fn delete(&self, id: &str) -> Result<()> {
        self.find(id, false)?;
        let trash = self.root.join(TRASH);
        fs::create_dir_all(&trash)?;
        let destination = trash.join(id);
        if destination.try_exists()? {
            return Err("A deleted project already uses that location".into());
        }
        fs::rename(self.slot(id), destination)?;
        Ok(())
    }

    pub(super) fn restore(&self, id: &str) -> Result<()> {
        let entry = self.find(id, true)?;
        self.available_name(entry.name(), None)?;
        fs::create_dir_all(self.root.join(PROJECTS))?;
        let destination = self.slot(id);
        if destination.try_exists()? {
            return Err("The original project location is already in use".into());
        }
        fs::rename(self.root.join(TRASH).join(id), destination)?;
        Ok(())
    }

    pub(super) fn set_active(&self, id: &str) -> Result<()> {
        let mut marker = NamedTempFile::new_in(&self.root)?;
        marker.write_all(id.as_bytes())?;
        marker.as_file().sync_all()?;
        marker.persist(self.root.join(ACTIVE))?;
        Ok(())
    }

    fn available_name<'a>(&self, name: &'a str, except: Option<&str>) -> Result<&'a str> {
        let name = project_name(name)?;
        let folded = name.to_lowercase();
        if self
            .entries(false)?
            .iter()
            .any(|entry| Some(entry.id.as_str()) != except && entry.name().to_lowercase() == folded)
        {
            return Err("That project name is already in use".into());
        }
        Ok(name)
    }

    fn reserve(&self, name: &str) -> Result<(TempDir, PathBuf)> {
        let name = self.available_name(name, None)?;
        let shelf = self.root.join(PROJECTS);
        fs::create_dir_all(&shelf)?;
        let slot = Builder::new().prefix("project-").tempdir_in(&shelf)?;
        let chosen = slot.path().join(format!("{name}.auris"));
        Ok((slot, chosen))
    }

    fn find(&self, id: &str, deleted: bool) -> Result<ProjectEntry> {
        self.entries(deleted)?
            .into_iter()
            .find(|entry| entry.id == id)
            .ok_or_else(|| "The project is no longer in this list".into())
    }

    fn slot(&self, id: &str) -> PathBuf {
        if id == LEGACY {
            self.root.join(LEGACY)
        } else {
            self.root.join(PROJECTS).join(id)
        }
    }
}

fn read_dir(path: &Path) -> std::io::Result<Option<fs::ReadDir>> {
    match fs::symlink_metadata(path) {
        Ok(meta) if meta.is_dir() => fs::read_dir(path).map(Some),
        Ok(_) => Ok(None),
        Err(error) if error.kind() == ErrorKind::NotFound => Ok(None),
        Err(error) => Err(error),
    }
}

fn find_document(dir: &Path) -> std::io::Result<Option<PathBuf>> {
    let Some(entries) = read_dir(dir)? else {
        return Ok(None);
    };
    let mut document = None;
    for entry in entries {
        let entry = entry?;
        if entry.file_type()?.is_file()
            && entry
                .path()
                .extension()
                .is_some_and(|ext| ext.eq_ignore_ascii_case("auris"))
            && document.replace(entry.path()).is_some()
        {
            return Err(std::io::Error::new(
                ErrorKind::InvalidData,
                "A project folder must contain one .auris file",
            ));
        }
    }
    Ok(document)
}

/// Keep names usable on the desktop as well as on the Android filesystem.
fn project_name(name: &str) -> Result<&str> {
    let name = name.trim();
    let stem = name
        .split('.')
        .next()
        .unwrap_or_default()
        .trim_end()
        .to_ascii_uppercase();
    let reserved = matches!(stem.as_str(), "CON" | "PRN" | "AUX" | "NUL")
        || (["COM", "LPT"].iter().any(|prefix| stem.starts_with(prefix))
            && stem.len() == 4
            && stem.as_bytes()[3].is_ascii_digit());
    if name.is_empty()
        || name.len() > 180
        || name.starts_with('.')
        || name.ends_with('.')
        || reserved
        || name
            .chars()
            .any(|ch| ch.is_control() || "/\\:*?\"<>|".contains(ch))
    {
        return Err("Enter a project name that can be used as a file name".into());
    }
    Ok(name)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn score(editor: &Editor) -> serde_json::Value {
        serde_json::from_slice(&fs::read(editor.document()).unwrap()).unwrap()
    }

    #[test]
    fn the_library_keeps_the_old_sketch_and_independent_copies() {
        let root = tempfile::tempdir().unwrap();
        let options = SessionOptions::headless();
        let mut legacy = Editor::open(root.path(), options.clone()).unwrap();
        legacy.toggle(0, 60).unwrap();
        legacy.save().unwrap();
        let original = score(&legacy);
        let library = ProjectLibrary::new(root.path().to_owned(), options);
        assert_eq!(
            library.agent_settings_path(),
            root.path().join("AgentConnection.json")
        );
        assert_eq!(score(&library.startup().unwrap()), original);
        assert_eq!(library.entries(false).unwrap()[0].id(), LEGACY);

        let mut editor = library.create("New Song").unwrap();
        assert_eq!(library.startup().unwrap().document(), editor.document());
        assert!(library.create("new song").is_err());
        editor.toggle(4, 64).unwrap();
        editor.save().unwrap();
        let first = editor.document().to_owned();
        let edited = score(&editor);
        library.save_as(&mut editor, "Second Take").unwrap();
        assert_ne!(editor.document(), first);
        assert_eq!(score(&editor)["tracks"], edited["tracks"]);
        assert_eq!(library.startup().unwrap().document(), editor.document());

        let duplicate = library
            .entries(false)
            .unwrap()
            .into_iter()
            .find(|entry| entry.is_open(&editor))
            .unwrap();
        let asset = editor.document().parent().unwrap().join("Audio/take.txt");
        fs::create_dir_all(asset.parent().unwrap()).unwrap();
        fs::write(&asset, "owned by the project folder").unwrap();

        let old_path = editor.document().to_owned();
        library
            .rename(duplicate.id(), "Second Draft", Some(&mut editor))
            .unwrap();
        assert!(!old_path.exists());
        assert_eq!(library.startup().unwrap().document(), editor.document());
        assert!(asset.exists());
        assert!(
            library
                .rename(duplicate.id(), "Sketch", Some(&mut editor))
                .is_err()
        );
        editor.undo();
        editor.save().unwrap();
        assert_ne!(score(&editor)["tracks"], edited["tracks"]);
        assert_eq!(
            serde_json::from_slice::<serde_json::Value>(&fs::read(first).unwrap()).unwrap()["tracks"],
            edited["tracks"]
        );

        drop(editor);
        library.delete(duplicate.id()).unwrap();
        library.set_active("").unwrap();
        assert!(library.startup().is_err());
        assert!(!asset.exists());
        assert!(library.open(duplicate.id()).is_err());
        assert_eq!(library.entries(true).unwrap()[0].name(), "Second Draft");
        library.restore(duplicate.id()).unwrap();
        assert!(asset.exists());
        assert_eq!(library.entries(true).unwrap().len(), 0);
        assert_eq!(score(&library.open(LEGACY).unwrap()), original);
    }

    #[test]
    fn desktop_audio_folders_round_trip_and_missing_files_are_isolated() {
        use auris_session::prelude::{Session, Ticks};
        use std::sync::atomic::AtomicBool;

        let desktop = tempfile::tempdir().unwrap();
        let app = tempfile::tempdir().unwrap();
        let options = SessionOptions::headless();
        let mut session = Session::new(options.clone()).unwrap();
        let second_at = crate::editor::BAR;
        for (name, hz, start) in [
            ("First.wav", 330., Ticks::ZERO),
            ("Second.wav", 660., second_at),
        ] {
            let path = desktop.path().join(name);
            let mut writer = hound::WavWriter::create(
                &path,
                hound::WavSpec {
                    channels: 1,
                    sample_rate: 48_000,
                    bits_per_sample: 16,
                    sample_format: hound::SampleFormat::Int,
                },
            )
            .unwrap();
            for sample in 0..24_000 {
                let phase = sample as f32 * (hz * std::f32::consts::TAU / 48_000.);
                writer.write_sample((phase.sin() * 10_000.) as i16).unwrap();
            }
            writer.finalize().unwrap();
            session.import_audio(&path, start).unwrap();
        }
        let desktop_document = session
            .save_as(&desktop.path().join("Song.auris"))
            .unwrap()
            .document;
        let cancelled = AtomicBool::new(false);
        let copy_to = tempfile::tempdir().unwrap();
        let staging = session
            .begin_save_as(&copy_to.path().join("Song.auris"))
            .unwrap()
            .write_copy(&cancelled)
            .unwrap()
            .unwrap();
        assert!(staging.uncollected.is_empty());
        assert_eq!(session.path(), Some(desktop_document.as_path()));
        let library = ProjectLibrary::new(app.path().to_owned(), options.clone());
        let mut editor = library
            .install_import(staging.document.parent().unwrap())
            .unwrap();
        assert!(editor.missing_audio_notice().is_none());
        assert!(editor.timeline_end() > second_at);
        let late = editor
            .track_rows()
            .find(|track| track.name == "Second")
            .unwrap()
            .id;
        let clip = editor.clip_rows(late).next().unwrap();
        let preview = clip.audio.unwrap();
        assert!(preview.peaks.is_some());
        assert_eq!(clip.start, second_at);
        assert_eq!((preview.offset_frames, preview.length_frames), (0, 24_000));
        let clip_id = clip.id;
        editor.select_clip(clip_id).unwrap();
        assert!(editor.clip_rows(late).next().unwrap().selected);
        let mobile_document = editor.document().to_owned();
        let written = editor
            .prepare_project_copy(copy_to.path())
            .unwrap()
            .write_copy(&cancelled)
            .unwrap()
            .unwrap();
        assert!(written.uncollected.is_empty());
        assert_eq!(editor.document(), mobile_document.as_path());
        assert!(desktop_document.exists());
        let mut desktop_roundtrip = Session::new(options).unwrap();
        assert!(
            desktop_roundtrip
                .open(&written.document)
                .unwrap()
                .is_empty()
        );
        assert_eq!(desktop_roundtrip.clip_start(clip_id), Some(second_at));

        let copied = written.document.parent().unwrap();
        fs::remove_file(copied.join("Audio/Second.wav")).unwrap();
        let mut partial = library.install_import(copied).unwrap();
        assert_eq!(
            partial.missing_audio_notice().as_deref(),
            Some("Missing audio: Second.wav")
        );
        assert!(
            partial
                .clip_rows(late)
                .next()
                .unwrap()
                .audio
                .unwrap()
                .peaks
                .is_none()
        );
        let rendered = app.path().join("partial.wav");
        partial.export_wave(&rendered).unwrap();
        let mut reader = hound::WavReader::open(rendered).unwrap();
        let samples: Vec<i32> = reader
            .samples::<i32>()
            .map(|sample| sample.unwrap())
            .collect();
        let split = samples.len() / 2;
        assert!(samples[..split].iter().any(|sample| sample.abs() > 1_000));
        assert!(samples[split..].iter().all(|sample| sample.abs() <= 2));
    }

    #[test]
    fn invalid_names_and_outside_paths_cannot_be_project_targets() {
        let root = tempfile::tempdir().unwrap();
        let library = ProjectLibrary::new(root.path().to_owned(), SessionOptions::headless());
        for name in [
            "",
            "..",
            "../escape",
            "other/folder",
            "other\\folder",
            "AUX.wav",
            "trailing.",
        ] {
            assert!(library.create(name).is_err(), "accepted {name:?}");
        }
        assert!(library.delete("../outside").is_err());
        assert!(library.restore("../outside").is_err());
        assert!(library.entries(false).unwrap().is_empty());
    }
}
