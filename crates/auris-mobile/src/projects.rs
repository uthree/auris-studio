//! Project folders private to the Android editor.

use std::{
    fs,
    io::{ErrorKind, Write},
    path::{Path, PathBuf},
};

use auris_session::SessionOptions;
use tempfile::{Builder, NamedTempFile, TempDir};

use crate::editor::{Editor, Result};

/// One decision per track in the immutable SaveJob, even for shared banks.
#[cfg(any(test, all(target_os = "android", feature = "gpui-experiment")))]
pub(crate) fn all_voice_terms_checked(checks: &[bool], entries: usize) -> bool {
    entries != 0 && checks.len() == entries && checks.iter().all(|checked| *checked)
}

/// Optional files in either a folder or a ZIP export. None are included by default.
#[cfg(any(test, all(target_os = "android", feature = "gpui-experiment")))]
#[derive(Default)]
pub(crate) struct CopyOptions {
    pub(crate) workspace: bool,
    pub(crate) connections: bool,
    pub(crate) model_terms: Vec<bool>,
}

#[cfg(any(test, all(target_os = "android", feature = "gpui-experiment")))]
impl CopyOptions {
    pub(crate) fn write(
        self,
        job: auris_session::SaveJob,
    ) -> Result<Option<auris_session::SaveReport>> {
        // Exclude even a workspace that was empty when the review opened.
        let job = if self.workspace {
            job
        } else {
            job.without_workspace()
        };
        let job = if self.connections {
            job
        } else {
            job.without_voice_connections()
        };
        let cancelled = std::sync::atomic::AtomicBool::new(false);
        Ok(job.write_copy_with_reviewed_voice_banks(&self.model_terms, &cancelled)?)
    }
}

const LEGACY: &str = "Sketch";
const PROJECTS: &str = "Projects";
const TRASH: &str = "DeletedProjects";
const ACTIVE: &str = "ActiveProject";
const RECENT: &str = "RecentProjects.json";

fn is_clap_library(path: &Path) -> bool {
    path.extension()
        .and_then(|suffix| suffix.to_str())
        .is_some_and(|suffix| {
            suffix.eq_ignore_ascii_case("clap") || suffix.eq_ignore_ascii_case("so")
        })
}

#[derive(Clone)]
pub(super) struct ProjectEntry {
    id: String,
    document: PathBuf,
}

impl ProjectEntry {
    pub(super) fn id(&self) -> &str {
        &self.id
    }

    pub(super) fn workshop_document(&self) -> &std::path::Path {
        &self.document
    }

    pub(super) fn name(&self) -> &str {
        self.document
            .file_stem()
            .and_then(|name| name.to_str())
            .unwrap_or("Project")
    }

    #[cfg(any(test, all(target_os = "android", feature = "gpui-experiment")))]
    pub(super) fn prepare_input(
        &self,
    ) -> std::result::Result<auris_session::source_material::PreparedInput, String> {
        auris_session::source_material::PreparedInput::load(self.name(), &self.document)
            .map_err(|e| e.to_string())
    }

    #[cfg(any(test, all(target_os = "android", feature = "gpui-experiment")))]
    pub(super) fn input_id(&self, editor: &Editor) -> Option<u64> {
        editor
            .session()
            .input_projects()
            .find_map(|(id, _, folder)| (Some(folder) == self.document.parent()).then_some(id))
    }

    pub(super) fn is_open(&self, editor: &Editor) -> bool {
        self.document == editor.document()
    }
}

#[derive(Clone)]
pub(super) struct ProjectLibrary {
    root: PathBuf,
    options: SessionOptions,
}

impl ProjectLibrary {
    // Share only library paths. Workshop candidates must keep their own headless
    // transport, recovery policy and plugin permissions.
    pub(super) fn library_options(
        root: &std::path::Path,
        mut options: SessionOptions,
    ) -> SessionOptions {
        // Resolve each time a candidate starts, including imports since the workshop opened.
        options.bundled_clap_files = Self::imported_clap_files(root).unwrap_or_else(|error| {
            #[cfg(target_os = "android")]
            log::warn!("could not list the imported CLAP libraries: {error}");
            #[cfg(not(target_os = "android"))]
            eprintln!("could not list the imported CLAP libraries: {error}");
            Vec::new()
        });
        options.japanese_dictionary = crate::dictionary::selected(&root.join("UserDictionaries"));
        options
            .with_soundfont_library(root.join("soundfonts.json"))
            .with_performance_presets(root.join("performance-presets.json"))
            .with_voice_ranges(root.join("voice_ranges.json"))
            .with_voice_timbres(root.join("voice_timbres.json"))
    }

    // Audio setup belongs to this installation, outside project archives.
    #[cfg(any(test, all(target_os = "android", feature = "gpui-experiment")))]
    pub(super) fn save_audio_preferences(
        &mut self,
        audio: &auris_session::AudioPreferences,
    ) -> Result<()> {
        let mut file = NamedTempFile::new_in(&self.root)?;
        serde_json::to_writer(file.as_file_mut(), audio)?;
        file.persist(self.root.join("AudioPreferences.json"))?;
        self.options.audio_preferences = audio.clone();
        Ok(())
    }

    #[cfg(any(test, all(target_os = "android", feature = "gpui-experiment")))]
    pub(super) fn autosave_enabled(&self) -> bool {
        self.options.autosave
    }

    #[cfg(any(test, all(target_os = "android", feature = "gpui-experiment")))]
    pub(super) fn save_autosave_preference(&mut self, enabled: bool) -> Result<()> {
        let mut file = NamedTempFile::new_in(&self.root)?;
        serde_json::to_writer(file.as_file_mut(), &enabled)?;
        file.persist(self.root.join("Autosave.json"))?;
        self.options.autosave = enabled;
        Ok(())
    }

    pub(super) fn new(root: PathBuf, options: SessionOptions) -> Self {
        #[cfg(target_os = "android")]
        auris_session::voice_setup::set_voicevox_core_directory(root.join("VoicevoxCore"));
        let mut options = options;
        if let Ok(data) = fs::read(root.join("Autosave.json"))
            && let Ok(enabled) = serde_json::from_slice(&data)
        {
            options.autosave = enabled;
        }
        if let Ok(data) = fs::read(root.join("AudioPreferences.json"))
            && let Ok(audio) = serde_json::from_slice(&data)
        {
            options.audio_preferences = audio;
        } else if let Ok(data) = fs::read(root.join("KeyboardLatency.json"))
            && let Ok((typing, midi)) = serde_json::from_slice(&data)
        {
            options.audio_preferences.typing_calibration = typing;
            options.audio_preferences.midi_calibration = midi;
        }
        Self { root, options }
    }

    pub(super) fn imported_clap_files(root: &Path) -> Result<Vec<PathBuf>> {
        let entries = match fs::read_dir(root.join("ClapPlugins")) {
            Ok(entries) => entries,
            Err(error) if error.kind() == ErrorKind::NotFound => return Ok(Vec::new()),
            Err(error) => return Err(error.into()),
        };
        let mut paths = Vec::new();
        for entry in entries {
            let entry = entry?;
            if !entry.file_type()?.is_dir() || !entry.path().join("Installed").is_file() {
                continue;
            }
            for file in fs::read_dir(entry.path())? {
                let file = file?;
                if file.file_type()?.is_file() && is_clap_library(&file.path()) {
                    paths.push(file.path());
                }
            }
        }
        paths.sort_unstable();
        Ok(paths)
    }

    #[cfg(all(target_os = "android", feature = "gpui-experiment"))]
    pub(super) fn stage_clap_import(&self) -> Result<TempDir> {
        let root = self.root.join("ClapPlugins");
        fs::create_dir_all(&root)?;
        Ok(tempfile::tempdir_in(root)?)
    }

    #[cfg(all(target_os = "android", feature = "gpui-experiment"))]
    pub(super) fn import_clap(
        &mut self,
        installation: TempDir,
        file: PathBuf,
        editor: &mut Editor,
    ) -> Result<usize> {
        if file.parent() != Some(installation.path()) || !is_clap_library(&file) {
            return Err("Choose an Android CLAP library (.clap or .so)".into());
        }
        let mut permissions = fs::metadata(&file)?.permissions();
        permissions.set_readonly(true);
        fs::set_permissions(&file, permissions)?;
        fs::File::open(&file)?.sync_all()?;
        // Keep the library at the same path passed to its init callback. An uncommitted
        // directory is skipped on startup, including if the library crashes while loading.
        let marker = installation.path().join("Installed");
        let count = editor.register_clap_library(&file, || fs::File::create(marker).map(drop))?;
        let _ = installation.keep();
        self.options.bundled_clap_files.push(file);
        Ok(count)
    }

    pub(super) fn agent_settings_path(&self) -> PathBuf {
        self.root.join("AgentConnection.json")
    }

    #[cfg(all(target_os = "android", feature = "gpui-experiment"))]
    pub(super) fn dictionary_shelf(&self) -> PathBuf {
        self.root.join("UserDictionaries")
    }

    #[cfg(all(target_os = "android", feature = "gpui-experiment"))]
    pub(super) fn dictionary_preference(&mut self, folder: Option<PathBuf>) {
        self.options.japanese_dictionary = folder;
    }

    #[cfg(all(target_os = "android", feature = "gpui-experiment"))]
    pub(super) fn core_directory(&self) -> PathBuf {
        self.root.join("VoicevoxCore")
    }
    #[cfg(all(target_os = "android", feature = "gpui-experiment"))]
    pub(super) fn voices_directory(&self) -> PathBuf {
        self.root.join("Voices")
    }

    #[cfg(all(target_os = "android", feature = "gpui-experiment"))]
    pub(super) fn roll_settings_path(&self) -> PathBuf {
        self.root.join("PianoRollPreferences.json")
    }

    #[cfg(all(target_os = "android", feature = "gpui-experiment"))]
    pub(super) fn midi_settings_path(&self) -> PathBuf {
        self.root.join("MidiPreferences.json")
    }

    #[cfg(all(target_os = "android", feature = "gpui-experiment"))]
    pub(super) fn drum_maps_path(&self) -> PathBuf {
        self.root.join("DrumMaps.json")
    }

    #[cfg(all(target_os = "android", feature = "gpui-experiment"))]
    pub(super) fn timbre_plugin_paths(&self) -> Vec<PathBuf> {
        self.options
            .bundled_clap_files
            .iter()
            .chain(&self.options.bundled_vst3_files)
            .cloned()
            .collect()
    }

    #[cfg(all(target_os = "android", feature = "gpui-experiment"))]
    pub(super) fn timbre_icons_path(&self) -> PathBuf {
        self.root.join("TimbreCategories.json")
    }

    #[cfg(all(target_os = "android", feature = "gpui-experiment"))]
    pub(super) fn background_lint_path(&self) -> PathBuf {
        self.root.join("BackgroundLint.json")
    }

    #[cfg(all(target_os = "android", feature = "gpui-experiment"))]
    pub(super) fn export_settings_path(&self) -> PathBuf {
        self.root.join("ExportPreferences.json")
    }

    #[cfg(all(target_os = "android", feature = "gpui-experiment"))]
    pub(super) fn video_settings_path(&self) -> PathBuf {
        self.root.join("VideoSettings.json")
    }

    #[cfg(all(target_os = "android", feature = "gpui-experiment"))]
    pub(super) fn video_background_directory(&self) -> PathBuf {
        self.root.join("VideoBackgrounds")
    }

    #[cfg(all(target_os = "android", feature = "gpui-experiment"))]
    pub(super) fn recovery_directory(&self) -> PathBuf {
        self.root.join("Recovery")
    }

    // As on desktop, prepare the snapshot against the live session. Its registry,
    // revision, path and dirty state are checked again when the job completes.
    #[cfg(any(test, all(target_os = "android", feature = "gpui-experiment")))]
    pub(super) fn prepare_recovery(
        &self,
        snapshot: &auris_session::RecoverySnapshot,
        current: Option<&Editor>,
    ) -> Result<(Option<auris_session::Session>, auris_session::RecoveryJob)> {
        if let Some(editor) = current {
            return Ok((None, editor.session().begin_recover_autosave(snapshot)?));
        }
        let session = auris_session::Session::new(self.options.clone())?;
        let job = session.begin_recover_autosave(snapshot)?;
        Ok((Some(session), job))
    }

    #[cfg(any(test, all(target_os = "android", feature = "gpui-experiment")))]
    pub(super) fn recovery_name(&self, snapshot: &auris_session::RecoverySnapshot) -> String {
        let name = snapshot
            .source_document()
            .and_then(Path::file_stem)
            .and_then(|name| name.to_str())
            .or_else(|| snapshot.project_name())
            .and_then(|name| project_name(name).ok())
            .unwrap_or("Recovered Project");
        let proposed = self
            .available_name(name, None)
            .map_or_else(|_| format!("{name} (Recovered)"), str::to_owned);
        format!("{proposed}.auris")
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
        let (slot, chosen) = self.reserve_import(stem)?;
        let destination = slot
            .path()
            .join(chosen.file_stem().expect("reserved project name"));
        let old_filename = document.file_name().expect("project inside a folder");
        fs::rename(folder, &destination)?;
        let renamed = destination.join(chosen.file_name().expect("reserved project filename"));
        let original = destination.join(old_filename);
        if original != renamed {
            fs::rename(original, &renamed)?;
        }
        let editor = Editor::open_document(&renamed, self.options.clone())?;
        self.activate_new_slot(slot)?;
        Ok(editor)
    }

    pub(super) fn prepare_midi_import(
        &self,
        path: &Path,
    ) -> Result<(auris_session::Session, auris_session::MidiImportJob)> {
        let session = auris_session::Session::new(self.options.clone())?;
        let job = session.begin_midi_import(path)?;
        Ok((session, job))
    }

    pub(super) fn install_midi_import(
        &self,
        mut session: auris_session::Session,
        parsed: auris_session::MidiImportResult,
        source: &Path,
    ) -> Result<(Editor, auris_session::MidiReport)> {
        let report = session
            .continue_midi_import(parsed)
            .ok_or("The MIDI import is out of date")?;
        let name = source
            .file_stem()
            .and_then(|name| name.to_str())
            .and_then(|name| project_name(name).ok())
            .unwrap_or("Imported MIDI");
        let (slot, chosen) = self.reserve_import(name)?;
        let editor = Editor::save_new_document(session, &chosen)?;
        self.activate_new_slot(slot)?;
        Ok((editor, report))
    }

    pub(super) fn open(&self, id: &str) -> Result<Editor> {
        let entry = self.find(id, false)?;
        Editor::open_document(&entry.document, self.options.clone())
    }

    #[cfg(all(target_os = "android", feature = "gpui-experiment"))]
    pub(super) fn workshop_project(&self, draft: auris_session::WorkshopDraft) -> Result<Editor> {
        let title = auris_i18n::Key::DocumentUntitled.get(crate::gpui_roll::ui_language());
        Editor::from_workshop(self.options.clone(), draft, &format!("{title}.auris"))
    }

    pub(super) fn create(&self, name: &str) -> Result<Editor> {
        let (slot, path) = self.reserve(name)?;
        let editor = Editor::new_document(&path, self.options.clone())?;
        self.activate_new_slot(slot)?;
        Ok(editor)
    }

    pub(super) fn save_as(&self, editor: &mut Editor, name: &str) -> Result<usize> {
        let (slot, path) = self.reserve(name)?;
        #[cfg(all(target_os = "android", feature = "gpui-experiment"))]
        crate::gpui_agent::copy_project_conversations(
            editor,
            &self.root,
            &slot
                .path()
                .join(path.file_stem().expect("reserved project name")),
        )?;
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
            return Err(NameIssue::Taken.into());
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

    /// Restore the original slot so recent entries and project assets remain valid.
    pub(super) fn restore(&self, id: &str, replacement: Option<&str>) -> Result<()> {
        let entry = self.find(id, true)?;
        let name = self.available_name(replacement.unwrap_or_else(|| entry.name()), None)?;
        fs::create_dir_all(self.root.join(PROJECTS))?;
        let destination = self.slot(id);
        if destination.try_exists()? {
            return Err("The original project location is already in use".into());
        }
        let source = self.root.join(TRASH).join(id);
        if name == entry.name() {
            fs::rename(source, destination)?;
            return Ok(());
        }

        // Rename only the document inside the private trash slot. Publishing the
        // entire slot last keeps a failed restore out of the live project list.
        let renamed = entry.document.with_file_name(format!("{name}.auris"));
        match fs::symlink_metadata(&renamed) {
            Ok(_) => return Err(NameIssue::Taken.into()),
            Err(error) if error.kind() == ErrorKind::NotFound => {}
            Err(error) => return Err(error.into()),
        }
        fs::rename(&entry.document, &renamed)?;
        if let Err(error) = fs::rename(source, destination) {
            fs::rename(renamed, &entry.document)?;
            return Err(error.into());
        }
        Ok(())
    }

    // Use stable slot names, not document names. A rename keeps its position
    // and a deleted project is invisible until restored. Never open a path
    // supplied by the history file: only resolve IDs against the live shelf.
    fn recent_ids(&self) -> Result<Vec<PathBuf>> {
        match fs::File::open(self.root.join(RECENT)) {
            Ok(file) => Ok(serde_json::from_reader(file)?),
            Err(error) if error.kind() == ErrorKind::NotFound => {
                // Seed upgrades from the previous resume marker just once.
                Ok(fs::read_to_string(self.root.join(ACTIVE))
                    .ok()
                    .filter(|id| !id.is_empty())
                    .map(PathBuf::from)
                    .into_iter()
                    .collect())
            }
            Err(error) => Err(error.into()),
        }
    }

    pub(super) fn recent_entries(&self) -> Result<Vec<ProjectEntry>> {
        let mut entries = self.entries(false)?;
        let mut recent = Vec::new();
        for id in self.recent_ids()? {
            if let Some(index) = entries.iter().position(|entry| id == Path::new(entry.id())) {
                recent.push(entries.swap_remove(index));
                if recent.len() == auris_session::Settings::RECENT {
                    break;
                }
            }
        }
        Ok(recent)
    }

    fn write_recent(&self, ids: &[PathBuf]) -> Result<()> {
        let mut file = NamedTempFile::new_in(&self.root)?;
        serde_json::to_writer(&mut file, ids)?;
        file.as_file().sync_all()?;
        file.persist(self.root.join(RECENT))?;
        Ok(())
    }

    pub(super) fn forget_recent(&self) -> Result<()> {
        self.write_recent(&[])
    }

    pub(super) fn set_active(&self, id: &str) -> Result<()> {
        let mut settings = auris_session::Settings {
            recent: self.recent_ids().unwrap_or_default(),
            ..Default::default()
        };
        let mut marker = NamedTempFile::new_in(&self.root)?;
        marker.write_all(id.as_bytes())?;
        marker.as_file().sync_all()?;
        marker.persist(self.root.join(ACTIVE))?;
        if !id.is_empty() {
            settings.remember_recent(Path::new(id));
        }
        // A history write failure must not roll back a newly saved project.
        if self.write_recent(&settings.recent).is_err() {
            #[cfg(target_os = "android")]
            log::warn!("Could not update recent projects");
        }
        Ok(())
    }

    pub(super) fn available_name<'a>(
        &self,
        name: &'a str,
        except: Option<&str>,
    ) -> Result<&'a str> {
        let name = project_name(name)?;
        let folded = name.to_lowercase();
        if self
            .entries(false)?
            .iter()
            .any(|entry| Some(entry.id.as_str()) != except && entry.name().to_lowercase() == folded)
        {
            return Err(NameIssue::Taken.into());
        }
        Ok(name)
    }

    fn activate_new_slot(&self, slot: TempDir) -> Result<()> {
        let id = slot
            .path()
            .file_name()
            .and_then(|name| name.to_str())
            .ok_or("Invalid project folder")?;
        self.set_active(id)?;
        let _ = slot.keep();
        Ok(())
    }

    fn reserve_import(&self, stem: &str) -> Result<(TempDir, PathBuf)> {
        let stem = project_name(stem)?;
        let names: std::collections::HashSet<_> = self
            .entries(false)?
            .iter()
            .map(|entry| entry.name().to_lowercase())
            .collect();
        let name = std::iter::once(stem.to_owned())
            .chain((2..).map(|number| format!("{stem} ({number})")))
            .find(|candidate| !names.contains(&candidate.to_lowercase()))
            .expect("a finite set of projects cannot occupy every name");
        self.reserve(&name)
    }

    /// Save a candidate on the project shelf without changing the active document.
    pub(super) fn reserve_workshop_copy<F: FnOnce(&Path) -> Result<()> + Send + 'static>(
        &self,
        name: &str,
        save: F,
    ) -> Result<impl FnOnce() -> Result<()> + Send + use<F>> {
        let (slot, path) = self.reserve(name)?;
        Ok(move || {
            save(&path)?;
            let _ = slot.keep();
            Ok(())
        })
    }

    fn reserve(&self, name: &str) -> Result<(TempDir, PathBuf)> {
        let name = self.available_name(name, None)?;
        let shelf = self.root.join(PROJECTS);
        fs::create_dir_all(&shelf)?;
        let slot = Builder::new().prefix("project-").tempdir_in(&shelf)?;
        let chosen = slot.path().join(format!("{name}.auris"));
        Ok((slot, chosen))
    }

    pub(super) fn find(&self, id: &str, deleted: bool) -> Result<ProjectEntry> {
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

#[cfg(all(target_os = "android", feature = "gpui-experiment"))]
pub(super) fn archive_project_folder(root: &Path) -> Result<PathBuf> {
    if find_document(root)?.is_some() {
        return Ok(root.to_owned());
    }
    let mut project = None;
    for entry in fs::read_dir(root)? {
        let entry = entry?;
        if entry.file_type()?.is_dir()
            && entry.file_name() != "__MACOSX"
            && find_document(&entry.path())?.is_some()
            && project.replace(entry.path()).is_some()
        {
            return Err("The archive contains more than one project".into());
        }
    }
    project.ok_or_else(|| {
        "The archive has no .auris project at its root or in a project folder".into()
    })
}

#[cfg(any(test, all(target_os = "android", feature = "gpui-experiment")))]
pub(super) fn singer_frames_name(title: &str) -> String {
    let name: String = title
        .trim()
        .chars()
        .take(56)
        .map(|ch| {
            if ch.is_control() || r#"<>:"/\|?*"#.contains(ch) {
                '_'
            } else {
                ch
            }
        })
        .collect();
    let stem = name.trim_matches(['.', ' ']);
    format!(
        "{}.frames.json",
        if stem.is_empty() { "Singer" } else { stem }
    )
}

/// Keep names usable on the desktop as well as on the Android filesystem.
/// Only name validation errors should return to the editor with the draft intact.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum NameIssue {
    Empty,
    Taken,
    Long,
    Invalid,
}

impl NameIssue {
    pub(super) fn key(self) -> auris_i18n::Key {
        use auris_i18n::Key;
        match self {
            Self::Empty => Key::MobileProjectNameEmpty,
            Self::Taken => Key::MobileProjectNameTaken,
            Self::Long => Key::MobileProjectNameLong,
            Self::Invalid => Key::MobileProjectNameInvalid,
        }
    }
}

impl std::fmt::Display for NameIssue {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.key().get(auris_i18n::Language::English))
    }
}
impl std::error::Error for NameIssue {}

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
    if name.is_empty() {
        return Err(NameIssue::Empty.into());
    }
    if name.len() > 180 {
        return Err(NameIssue::Long.into());
    }
    if name.starts_with('.')
        || name.ends_with('.')
        || reserved
        || name
            .chars()
            .any(|ch| ch.is_control() || "/\\:*?\"<>|".contains(ch))
    {
        return Err(NameIssue::Invalid.into());
    }
    Ok(name)
}

#[cfg(test)]
mod tests {
    #[test]
    fn reviewed_project_copy_only_includes_workspace_on_request() {
        let root = tempfile::tempdir().unwrap();
        let library = ProjectLibrary::new(root.path().into(), SessionOptions::headless());
        let mut editor = library.create("Song").unwrap();
        let workspace = editor.session().workspace_folder();
        let output = tempfile::tempdir().unwrap();
        let snapshot = editor.prepare_project_copy(output.path()).unwrap();
        assert!(!snapshot.has_workspace_entries());
        fs::create_dir_all(&workspace).unwrap();
        fs::write(workspace.join("notes.txt"), "private").unwrap();
        let read_note = |saved: auris_session::SaveReport| {
            saved
                .document
                .parent()
                .unwrap()
                .join(workspace.file_name().unwrap())
                .join("notes.txt")
        };
        let omitted = CopyOptions::default().write(snapshot).unwrap().unwrap();
        assert!(!read_note(omitted).exists());
        let second = tempfile::tempdir().unwrap();
        let snapshot = editor.prepare_project_copy(second.path()).unwrap();
        assert!(snapshot.has_workspace_entries());
        let included = CopyOptions {
            workspace: true,
            ..Default::default()
        }
        .write(snapshot)
        .unwrap()
        .unwrap();
        assert_eq!(fs::read_to_string(read_note(included)).unwrap(), "private");
        assert!(workspace.join("notes.txt").is_file());
    }

    #[test]
    fn voice_terms_require_every_entry_in_the_copy() {
        use super::all_voice_terms_checked as ready;
        assert!(!ready(&[], 0));
        assert!(!ready(&[false, true], 2));
        assert!(!ready(&[true], 2));
        assert!(!ready(&[true, true], 1));
        assert!(ready(&[true, true], 2));
    }

    use super::*;

    #[test]
    fn restore_as_keeps_the_active_namesake_and_deleted_assets_separate() {
        let root = tempfile::tempdir().unwrap();
        let library = ProjectLibrary::new(root.path().into(), SessionOptions::headless());
        let old = library.create("Song").unwrap();
        let old_id = library.entries(false).unwrap()[0].id.clone();
        let old_bytes = fs::read(old.document()).unwrap();
        let audio = old.document().parent().unwrap().join("Audio");
        fs::create_dir_all(&audio).unwrap();
        fs::write(audio.join("original.wav"), b"original").unwrap();
        drop(old);
        library.delete(&old_id).unwrap();
        let current = library.create("song").unwrap();
        let current_bytes = fs::read(current.document()).unwrap();
        for replacement in [None, Some(" SONG "), Some("../outside"), Some("AUX")] {
            let error = library.restore(&old_id, replacement).unwrap_err();
            assert!(error.is::<NameIssue>());
            assert_eq!(library.find(&old_id, true).unwrap().name(), "Song");
            assert_eq!(library.entries(false).unwrap().len(), 1);
        }
        library.restore(&old_id, Some(" Original ")).unwrap();
        assert!(library.entries(true).unwrap().is_empty());
        let restored = library.find(&old_id, false).unwrap();
        assert_eq!(restored.name(), "Original");
        assert_eq!(fs::read(&restored.document).unwrap(), old_bytes);
        assert_eq!(
            fs::read(
                restored
                    .document
                    .parent()
                    .unwrap()
                    .join("Audio/original.wav")
            )
            .unwrap(),
            b"original"
        );
        assert_eq!(fs::read(current.document()).unwrap(), current_bytes);
        assert_eq!(library.startup().unwrap().document(), current.document());
        assert_eq!(library.open(&old_id).unwrap().document(), restored.document);
    }

    #[test]
    fn autosave_preference_survives_restart_and_defaults_on_corrupt_data() {
        let root = tempfile::tempdir().unwrap();
        let reopen = || {
            let mut options = SessionOptions::headless();
            options.autosave = true;
            options.recovery_directory = Some(root.path().join("Recovery"));
            ProjectLibrary::new(root.path().into(), options)
        };
        let mut library = reopen();
        assert!(library.autosave_enabled());
        library.save_autosave_preference(false).unwrap();
        assert!(
            !library
                .create("First")
                .unwrap()
                .session()
                .autosave_enabled()
        );
        let mut library = reopen();
        assert!(!library.startup().unwrap().session().autosave_enabled());
        library.save_autosave_preference(true).unwrap();
        assert!(reopen().options.autosave);
        fs::write(root.path().join("Autosave.json"), b"broken").unwrap();
        assert!(reopen().options.autosave);
    }

    #[test]
    fn recent_projects_follow_slots_and_forgetting_keeps_the_active_song() {
        let root = tempfile::tempdir().unwrap();
        let library = ProjectLibrary::new(root.path().into(), SessionOptions::headless());
        let first = library.create("First").unwrap();
        let first_id = library.entries(false).unwrap()[0].id.clone();
        drop(first);
        fs::remove_file(root.path().join(RECENT)).unwrap();
        assert_eq!(library.recent_entries().unwrap()[0].name(), "First");
        drop(library.create("Second").unwrap());
        let names = || {
            library
                .recent_entries()
                .unwrap()
                .into_iter()
                .map(|e| e.name().to_owned())
                .collect::<Vec<_>>()
        };
        assert_eq!(names(), ["Second", "First"]);
        library.set_active(&first_id).unwrap();
        library.rename(&first_id, "Renamed", None).unwrap();
        assert_eq!(names(), ["Renamed", "Second"]);
        library.delete(&first_id).unwrap();
        library.set_active("").unwrap();
        assert_eq!(names(), ["Second"]);
        library.restore(&first_id, None).unwrap();
        library.set_active(&first_id).unwrap();
        library.forget_recent().unwrap();
        let reopened = ProjectLibrary::new(root.path().into(), SessionOptions::headless());
        assert!(reopened.recent_entries().unwrap().is_empty());
        assert_eq!(reopened.entries(false).unwrap().len(), 2);
        assert_eq!(
            reopened.startup().unwrap().document().file_stem().unwrap(),
            "Renamed"
        );
    }

    #[test]
    fn recent_projects_ignore_unknown_slots_and_recover_from_broken_history() {
        let root = tempfile::tempdir().unwrap();
        let library = ProjectLibrary::new(root.path().into(), SessionOptions::headless());
        drop(library.create("Saved").unwrap());
        let id = library.entries(false).unwrap()[0].id.clone();
        library
            .write_recent(&["../outside".into(), id.clone().into(), id.clone().into()])
            .unwrap();
        assert_eq!(library.recent_entries().unwrap().len(), 1);
        fs::write(root.path().join(RECENT), b"{").unwrap();
        assert!(library.recent_entries().is_err());
        library.set_active(&id).unwrap();
        assert_eq!(library.recent_entries().unwrap()[0].name(), "Saved");
    }

    #[test]
    fn recovery_without_an_open_project_can_cancel_retry_and_stay_unsaved() {
        use auris_session::Session;
        use std::sync::atomic::AtomicBool;
        let root = tempfile::tempdir().unwrap();
        let registry = root.path().join("Recovery");
        let mut options = SessionOptions::headless();
        options.autosave = true;
        options.recovery_directory = Some(registry.clone());
        let library = ProjectLibrary::new(root.path().to_owned(), options.clone());
        let mut source = Session::new(options).unwrap();
        let original = source
            .save_as(&root.path().join("Original.auris"))
            .unwrap()
            .document;
        let saved = fs::read(&original).unwrap();
        source.add_default_instrument_track("Unsaved").unwrap();
        assert!(source.close_for_recovery().unwrap());
        library.set_active("").unwrap();
        let mut current = library.startup();
        assert!(current.is_err());
        let snapshot = Session::recovery_snapshots_at(&registry)
            .unwrap()
            .into_iter()
            .find(|entry| entry.document().starts_with(&registry))
            .unwrap();
        let copy = fs::read(snapshot.document()).unwrap();
        for cancel_before_read in [true, false] {
            let (fresh, job) = library.prepare_recovery(&snapshot, None).unwrap();
            assert!(fresh.is_some());
            let result = job.run(&AtomicBool::new(cancel_before_read)).unwrap();
            assert_eq!(result.is_none(), cancel_before_read);
            // A late cancellation releases the prepared workspace without committing.
            drop(result);
            drop(fresh);
            assert_eq!(fs::read(snapshot.document()).unwrap(), copy);
            assert_eq!(fs::read(&original).unwrap(), saved);
            assert!(library.startup().is_err());
        }
        let (fresh, job) = library.prepare_recovery(&snapshot, None).unwrap();
        let result = job.run(&AtomicBool::new(false)).unwrap().unwrap();
        let (editor, cleanup) = Editor::adopt_recovery(
            &mut current,
            fresh,
            result,
            library.recovery_name(&snapshot),
        )
        .unwrap();
        assert!(editor.session().path().is_none());
        assert!(editor.session().is_dirty());
        assert_eq!(editor.session().project().tracks[0].name, "Unsaved");
        cleanup.run().unwrap();
        assert!(!snapshot.document().exists());
        assert_eq!(fs::read(&original).unwrap(), saved);
    }

    #[test]
    fn recovery_reuses_a_clean_session_and_rejects_intervening_edits() {
        use auris_session::Session;
        use std::sync::atomic::AtomicBool;
        let root = tempfile::tempdir().unwrap();
        let registry = root.path().join("Recovery");
        let mut options = SessionOptions::headless();
        options.autosave = true;
        options.recovery_directory = Some(registry.clone());
        let library = ProjectLibrary::new(root.path().to_owned(), options.clone());
        let mut source = Session::new(options).unwrap();
        source.add_default_instrument_track("Restored").unwrap();
        assert!(source.close_for_recovery().unwrap());
        let snapshot = Session::recovery_snapshots_at(&registry)
            .unwrap()
            .into_iter()
            .find(|entry| entry.document().starts_with(&registry))
            .unwrap();
        let mut current = Ok(library.create("Existing").unwrap());
        let saved = current.as_ref().unwrap().document().to_owned();
        let original = fs::read(&saved).unwrap();
        let read = |editor: Option<&Editor>| {
            let (fresh, job) = library.prepare_recovery(&snapshot, editor).unwrap();
            let result = job.run(&AtomicBool::new(false)).unwrap().unwrap();
            (fresh, result)
        };
        let (fresh, result) = read(None);
        assert!(fresh.is_some());
        let name = library.recovery_name(&snapshot);
        assert!(Editor::adopt_recovery(&mut current, fresh, result, name.clone()).is_err());
        let (fresh, result) = read(current.as_ref().ok());
        assert!(fresh.is_none());
        current.as_mut().unwrap().add_track(false).unwrap();
        assert!(Editor::adopt_recovery(&mut current, fresh, result, name.clone()).is_err());
        assert!(current.as_ref().unwrap().session().is_dirty());
        assert_eq!(current.as_ref().unwrap().document(), saved);
        assert_eq!(fs::read(&saved).unwrap(), original);
        assert!(
            library
                .prepare_recovery(&snapshot, current.as_ref().ok())
                .is_err()
        );
        current.as_mut().unwrap().save().unwrap();
        let saved_bytes = fs::read(&saved).unwrap();
        let (fresh, result) = read(current.as_ref().ok());
        let (editor, cleanup) = Editor::adopt_recovery(&mut current, fresh, result, name).unwrap();
        assert_eq!(editor.session().project().tracks[0].name, "Restored");
        assert!(editor.session().path().is_none());
        assert!(editor.session().is_dirty());
        assert_eq!(fs::read(&saved).unwrap(), saved_bytes);
        cleanup.run().unwrap();
        assert!(!snapshot.document().exists());
    }

    #[test]
    fn workshop_sees_committed_imports_without_a_restart() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path();
        let resolve = || ProjectLibrary::library_options(root, SessionOptions::headless());
        let folder = root.join("ClapPlugins/one");
        fs::create_dir_all(&folder).unwrap();
        let file = folder.join("instrument.so");
        fs::write(&file, []).unwrap();
        fs::write(folder.join("notes.txt"), []).unwrap();
        assert!(resolve().bundled_clap_files.is_empty());
        fs::write(folder.join("Installed"), []).unwrap();
        assert_eq!(resolve().bundled_clap_files, [file]);
    }

    #[test]
    fn audio_setup_migrates_keyboard_offsets_and_matches_the_input_and_buffer() {
        let root = tempfile::tempdir().unwrap();
        let open = || ProjectLibrary::new(root.path().into(), SessionOptions::headless());
        fs::write(
            root.path().join("KeyboardLatency.json"),
            br#"[{"offset_ms":7.0,"spread_ms":1.0},null]"#,
        )
        .unwrap();
        let mut library = open();
        let mut audio = library.options.audio_preferences.clone();
        assert_eq!(audio.typing_calibration.unwrap().offset_ms, 7.);
        audio.typing_calibration = None;
        audio.block_frames = 256;
        audio.input_device = Some("USB".into());
        audio.set_input_calibration(auris_session::InputCalibration {
            host: None,
            output: None,
            input: audio.input_device.clone(),
            block_frames: 256,
            offset_ms: 9.,
            spread_ms: 1.,
        });
        library.save_audio_preferences(&audio).unwrap();
        let mut restored = open().options.audio_preferences;
        assert_eq!(restored, audio);
        restored.block_frames = 512;
        assert!(restored.input_calibration().is_none());
        restored.block_frames = 256;
        restored.input_device = None;
        assert!(restored.input_calibration().is_none());
        restored.input_device = Some("USB".into());
        assert_eq!(restored.input_calibration().unwrap().offset_ms, 9.);
        restored.clear_input_calibration();
        library.save_audio_preferences(&restored).unwrap();
        assert!(
            open()
                .options
                .audio_preferences
                .input_calibration()
                .is_none()
        );
    }

    #[test]
    fn keyboard_offsets_survive_project_changes_and_reset_independently() {
        let root = tempfile::tempdir().unwrap();
        let open = || ProjectLibrary::new(root.path().into(), SessionOptions::headless());
        let mut library = open();
        let mut audio = auris_session::AudioPreferences {
            typing_calibration: Some(auris_session::TypingCalibration {
                offset_ms: -8.,
                spread_ms: 2.,
            }),
            midi_calibration: Some(auris_session::TypingCalibration {
                offset_ms: 21.,
                spread_ms: 3.,
            }),
            ..Default::default()
        };
        library.save_audio_preferences(&audio).unwrap();
        let song = library.create("Latency").unwrap();
        assert_eq!(
            song.session().audio_preferences().typing_calibration,
            audio.typing_calibration
        );
        assert_eq!(
            open().options.audio_preferences.midi_calibration,
            audio.midi_calibration
        );
        audio.typing_calibration = None;
        library.save_audio_preferences(&audio).unwrap();
        let reopened = open();
        assert_eq!(reopened.options.audio_preferences.typing_calibration, None);
        assert_eq!(
            reopened.options.audio_preferences.midi_calibration,
            audio.midi_calibration
        );
    }

    #[test]
    fn workshop_reloads_the_editor_libraries_without_enabling_audio() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path();
        let shelf = root.join("UserDictionaries");
        let marker = shelf.join("selected");
        let resolve = || {
            ProjectLibrary::library_options(
                root,
                SessionOptions::headless().with_master_limiter(true),
            )
        };
        assert!(resolve().japanese_dictionary.is_none());
        for name in ["custom-first", "custom-second"] {
            fs::create_dir_all(shelf.join(name)).unwrap();
            fs::write(&marker, name).unwrap();
            let options = resolve();
            assert_eq!(options.japanese_dictionary, Some(shelf.join(name)));
            assert_eq!(
                options.soundfont_library,
                Some(root.join("soundfonts.json"))
            );
            assert_eq!(
                options.performance_presets,
                Some(root.join("performance-presets.json"))
            );
            assert_eq!(options.voice_ranges, Some(root.join("voice_ranges.json")));
            assert_eq!(options.voice_timbres, Some(root.join("voice_timbres.json")));
            assert!(!options.audio && !options.autosave && options.master_limiter);
        }
        fs::write(marker, "").unwrap();
        assert!(resolve().japanese_dictionary.is_none());
    }

    fn score(editor: &Editor) -> serde_json::Value {
        serde_json::from_slice(&fs::read(editor.document()).unwrap()).unwrap()
    }

    #[test]
    fn reference_songs_are_explicit_read_only_and_revocable() {
        use serde_json::{Value, json};
        let root = tempfile::tempdir().unwrap();
        let library = ProjectLibrary::new(root.path().to_owned(), SessionOptions::headless());
        let mut song = library.create("First").unwrap();
        song.toggle(0, 64).unwrap();
        song.save().unwrap();
        let before = score(&song);
        let entry = library
            .entries(false)
            .unwrap()
            .into_iter()
            .find(|e| e.is_open(&song))
            .unwrap();
        let mut active = library.create("Second").unwrap();
        let command = |op| {
            auris_toolbox::live_agent::command("source_material", &json!({"operation":op}))
                .unwrap()
                .unwrap()
        };
        assert!(
            active
                .attach_input(
                    &song.session().agent_document(),
                    entry.prepare_input().unwrap()
                )
                .is_err()
        );
        assert!(entry.input_id(&active).is_none());
        let doc = active.session().agent_document();
        let id = active
            .attach_input(&doc, entry.prepare_input().unwrap())
            .unwrap();
        assert!(
            active
                .attach_input(&doc, entry.prepare_input().unwrap())
                .is_err()
        );
        assert_eq!(entry.input_id(&active), Some(id));
        let list = active
            .agent_command(command(json!({"kind":"list"})), None)
            .unwrap();
        let list: Value = serde_json::from_str(&list).unwrap();
        assert_eq!(list["sources"][0]["kind"], "input_project");
        assert_eq!(list["sources"][0]["title"], "First");
        let outline = || command(json!({"kind":"outline","source":id}));
        let details: Value =
            serde_json::from_str(&active.agent_command(outline(), None).unwrap()).unwrap();
        assert_eq!(list["sources"][0]["bars"], details["bars"]);
        assert_eq!(details["bars"], 1);
        let current = active.session().project().clone();
        let revision = active.session().agent_document_revision().unwrap();
        active.agent_command(command(json!({"kind":"place","source":id,"start_bar":1,"bars":1,"expected_revision":revision})),None).unwrap();
        assert_ne!(active.session().project(), &current);
        active.detach_input(id);
        assert!(active.agent_command(outline(), None).is_err());
        active.undo();
        assert_eq!(active.session().project(), &current);
        assert_eq!(score(&song), before);
    }

    #[test]
    fn workshop_checkpoint_copy_preserves_active_score_and_cleans_failed_slots() {
        let root = tempfile::tempdir().unwrap();
        let library = ProjectLibrary::new(root.path().to_owned(), SessionOptions::headless());
        let mut source = library.create("Checkpoint").unwrap();
        source.toggle(0, 64).unwrap();
        source.save().unwrap();
        let expected = score(&source);
        let active = library.create("Current").unwrap();
        let path = source.document().to_owned();
        let job = library
            .reserve_workshop_copy("Verse", move |target| {
                auris_session::WorkshopDraft::save_checkpoint_as(&path, target)?;
                Ok(())
            })
            .unwrap();
        job().unwrap();
        assert_eq!(library.startup().unwrap().document(), active.document());
        assert!(library.reserve_workshop_copy("verse", |_| Ok(())).is_err());
        let failed = library
            .reserve_workshop_copy("Broken", |path| {
                fs::write(path, b"partial")?;
                Err("interrupted".into())
            })
            .unwrap();
        assert!(failed().is_err());
        assert_eq!(fs::read_dir(root.path().join(PROJECTS)).unwrap().count(), 3);
        let copy = library
            .entries(false)
            .unwrap()
            .into_iter()
            .find(|item| item.name() == "Verse")
            .unwrap();
        assert_eq!(
            score(&library.open(copy.id()).unwrap())["tracks"],
            expected["tracks"]
        );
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
        library.restore(duplicate.id(), None).unwrap();
        assert!(asset.exists());
        assert_eq!(library.entries(true).unwrap().len(), 0);
        assert_eq!(score(&library.open(LEGACY).unwrap()), original);
    }

    #[test]
    fn singer_tension_round_trips_through_the_mobile_roll_at_clip_local_ticks() {
        use auris_session::prelude::{ClipCurve, CurvePoint, Note, Session, Ticks};
        use std::sync::atomic::AtomicBool;

        let desktop = tempfile::tempdir().unwrap();
        let app = tempfile::tempdir().unwrap();
        let export = tempfile::tempdir().unwrap();
        let options = SessionOptions::headless();
        let mut author = Session::new(options.clone()).unwrap();
        let track = author.add_singer_track("Voice");
        let clip = author
            .add_midi_clip(track, "Verse", Ticks::from_beats(8.), Ticks::from_beats(4.))
            .unwrap();
        author
            .add_note(clip, Note::new(60, Ticks::ZERO, Ticks::QUARTER))
            .unwrap();
        author.set_note_lyric(clip, 0, "あ").unwrap();
        let tension = ClipCurve::Tension;
        let first = CurvePoint {
            at: Ticks::ZERO,
            value: -0.25,
        };
        let moved = CurvePoint {
            at: Ticks(120),
            value: 0.5,
        };
        let last = CurvePoint {
            at: Ticks::QUARTER,
            value: -0.5,
        };
        assert!(author.set_curve_point(clip, tension, first.at, first.value));
        assert!(author.set_curve_point(clip, ClipCurve::Bend, first.at, 1.));
        let path = author
            .save_as(&desktop.path().join("Song.auris"))
            .unwrap()
            .document;
        let library = ProjectLibrary::new(app.path().into(), options.clone());
        let mut mobile = library.install_import(path.parent().unwrap()).unwrap();
        assert_eq!(
            mobile.session().midi_clip(clip).unwrap().curve(tension),
            &[first]
        );
        mobile
            .edit_roll_curve(clip, tension, Some(first.at), moved)
            .unwrap();
        mobile.undo();
        assert_eq!(
            mobile.session().midi_clip(clip).unwrap().curve(tension),
            &[first]
        );
        mobile.redo();
        mobile.edit_roll_curve(clip, tension, None, last).unwrap();
        mobile.save().unwrap();
        let mut mobile = Editor::open_document(mobile.document(), options.clone()).unwrap();
        let copy = mobile
            .prepare_project_copy(export.path())
            .unwrap()
            .write_copy(&AtomicBool::new(false))
            .unwrap()
            .unwrap();
        let mut returned = Session::new(options).unwrap();
        returned.open(&copy.document).unwrap();
        let result = returned.midi_clip(clip).unwrap();
        assert_eq!(result.curve(tension), &[moved, last]);
        let mut expected = author.midi_clip(clip).unwrap().clone();
        expected.tension = vec![moved, last];
        assert_eq!(result, &expected);
    }

    #[test]
    fn mobile_copy_preserves_unavailable_plugins_automation_and_singing() {
        use auris_session::prelude::{
            AutomationCurve, EffectSlot, Note, ParamId, ParamTarget, Session, Ticks,
        };
        use std::sync::atomic::AtomicBool;

        let desktop = tempfile::tempdir().unwrap();
        let app = tempfile::tempdir().unwrap();
        let export = tempfile::tempdir().unwrap();
        let options = SessionOptions::headless();
        let mut author = Session::new(options.clone()).unwrap();
        let editable = author.add_default_instrument_track("Keys").unwrap();
        let synth = author.add_default_instrument_track("External").unwrap();
        let singer = author.add_singer_track("Voice");
        let clip = author
            .add_midi_clip(singer, "Verse", Ticks::ZERO, Ticks::from_beats(4.))
            .unwrap();
        author
            .add_note(clip, Note::new(60, Ticks::ZERO, Ticks::QUARTER))
            .unwrap();
        author.set_note_lyric(clip, 0, "わ").unwrap();
        author.set_lyric_line(Ticks::ZERO, Some("は".into()));
        let file = author
            .save_as(&desktop.path().join("Song.auris"))
            .unwrap()
            .document;

        // Model a desktop plugin library absent on the phone, without loading native code.
        let mut score = author.project().clone();
        score
            .track_mut(singer)
            .unwrap()
            .kind
            .as_singer_mut()
            .unwrap()
            .voice = Some(
            serde_json::from_value(serde_json::json!({
                "path": {"external": desktop.path().join("absent-voice.onnx")},
                "name": "Unavailable singer",
                "speaker": "Voice B"
            }))
            .unwrap(),
        );
        let path = serde_json::json!({"external": desktop.path().join("absent.clap")});
        let instrument = score
            .track_mut(synth)
            .unwrap()
            .kind
            .as_instrument_mut()
            .unwrap();
        instrument.instrument_id = "clap:missing.synth".into();
        instrument.file = Some(serde_json::from_value(path.clone()).unwrap());
        instrument
            .instrument_state
            .set_hosted_bytes(b"opaque synth patch");
        let slot = score.next_effect_slot_id();
        let mut effect = EffectSlot::hosted(
            slot,
            "clap:missing.effect",
            serde_json::from_value(path).unwrap(),
        );
        effect.state.set_hosted_bytes(b"opaque effect patch");
        score.master.effects.push(effect);
        for (target, key) in [
            (
                ParamTarget::Instrument {
                    track: synth,
                    param: ParamId(5),
                },
                "cutoff",
            ),
            (
                ParamTarget::Effect {
                    track: None,
                    slot,
                    param: ParamId(7),
                },
                "mix",
            ),
        ] {
            score.automation.set_point(
                target,
                Some(key.into()),
                AutomationCurve::Linear,
                Ticks::ZERO,
                0.25,
            );
            score.automation.set_point(
                target,
                Some(key.into()),
                AutomationCurve::Linear,
                Ticks::QUARTER,
                0.75,
            );
        }
        fs::write(&file, serde_json::to_vec(&score).unwrap()).unwrap();

        let library = ProjectLibrary::new(app.path().to_owned(), options.clone());
        let mut mobile = library.install_import(file.parent().unwrap()).unwrap();
        // An absent desktop plugin can supply its saved patch for inspection,
        // but a changed patch must never be committed without a live instance.
        let patch = |operation| {
            auris_toolbox::live_agent::command(
                "plugin_state",
                &serde_json::json!({"track":synth.0,"operation":operation}),
            )
            .unwrap()
            .unwrap()
        };
        let read = mobile
            .agent_command(patch(serde_json::json!({"kind":"read"})), None)
            .unwrap();
        let report: serde_json::Value = serde_json::from_str(&read).unwrap();
        assert_eq!(report["state"], "opaque synth patch");
        assert_eq!(report["plugin"], "missing.synth");
        let before = mobile.session().revision();
        let write = patch(
            serde_json::json!({"kind":"write","encoding":"utf8","expected_revision":report["revision"],"state":"new patch"}),
        );
        assert!(
            mobile
                .agent_command(write, None)
                .unwrap_err()
                .contains("not loaded")
        );
        assert_eq!(mobile.session().revision(), before);
        mobile.rename_track(editable, "Edited on mobile").unwrap();
        mobile.save().unwrap();
        let mut mobile = Editor::open_document(mobile.document(), options.clone()).unwrap();
        let written = mobile
            .prepare_project_copy(export.path())
            .unwrap()
            .write_copy(&AtomicBool::new(false))
            .unwrap()
            .unwrap();
        let mut reopened = Session::new(options).unwrap();
        reopened.open(&written.document).unwrap();
        let returned = reopened.project();
        assert_eq!(returned.track(editable).unwrap().name, "Edited on mobile");
        assert_eq!(returned.track(singer), score.track(singer));
        assert_eq!(returned.lyrics, score.lyrics);
        assert_eq!(returned.track(synth), score.track(synth));
        assert_eq!(returned.master.effects, score.master.effects);
        assert_eq!(returned.automation, score.automation);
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
        assert!(editor.missing_assets().is_empty());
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
        assert!(
            partial
                .missing_assets()
                .iter()
                .any(|asset| asset.kind == auris_session::MissingAssetKind::Audio
                    && asset.file_name() == "Second.wav"
                    && asset.tracks.contains(&late))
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
    fn midi_import_creates_an_independent_project_and_exports_its_clock_and_notes() {
        use auris_session::prelude::{Session, Ticks};
        use std::sync::atomic::AtomicBool;

        fn chunk(bytes: &mut Vec<u8>, track: &[u8]) {
            bytes.extend_from_slice(b"MTrk");
            bytes.extend_from_slice(&(track.len() as u32).to_be_bytes());
            bytes.extend_from_slice(track);
        }

        let root = tempfile::tempdir().unwrap();
        let source = root.path().join("Test.mid");
        let mut midi = b"MThd\0\0\0\x06\0\x01\0\x03\x01\xe0".to_vec();
        // 480 PPQN. The second bar starts at tick 1440 under the initial 3/4 meter.
        chunk(
            &mut midi,
            &[
                0, 0xff, 0x51, 3, 0x09, 0x27, 0xc0, 0, 0xff, 0x58, 4, 3, 2, 24, 8, 0x8b, 0x20,
                0xff, 0x51, 3, 0x07, 0xa1, 0x20, 0, 0xff, 0x58, 4, 4, 2, 24, 8, 0, 0xff, 0x2f, 0,
            ],
        );
        chunk(
            &mut midi,
            &[
                0, 0xff, 3, 4, b'L', b'e', b'a', b'd', 0, 0xc0, 0, 0, 0x90, 60, 100, 0x83, 0x60,
                0x80, 60, 0, 0x87, 0x40, 0x90, 64, 90, 0x83, 0x60, 0x80, 64, 0, 0, 0xff, 0x2f, 0,
            ],
        );
        chunk(
            &mut midi,
            &[
                0, 0xff, 3, 4, b'D', b'r', b'u', b'm', 0, 0x99, 36, 112, 120, 0x89, 36, 0, 0, 0xff,
                0x2f, 0,
            ],
        );
        fs::write(&source, &midi).unwrap();
        let options = SessionOptions::headless();
        let library = ProjectLibrary::new(root.path().to_owned(), options.clone());
        let mut original = library.create("Test").unwrap();
        original.toggle(0, 62).unwrap();
        original.save().unwrap();
        let original_path = original.document().to_owned();
        let original_bytes = fs::read(&original_path).unwrap();
        let cancelled = AtomicBool::new(false);

        let (session, job) = library.prepare_midi_import(&source).unwrap();
        let parsed = job.run(&cancelled).unwrap().unwrap();
        let (editor, report) = library
            .install_midi_import(session, parsed, &source)
            .unwrap();
        assert_eq!((report.tracks, report.notes), (2, 3));
        assert_eq!(editor.document().file_stem().unwrap(), "Test (2)");
        assert_eq!(library.startup().unwrap().document(), editor.document());
        assert_eq!(fs::read(original_path).unwrap(), original_bytes);
        assert_eq!(fs::read(&source).unwrap(), midi);

        let output = root.path().join("Export.mid");
        let job = editor.prepare_midi_export(&output);
        let written = editor
            .publish_midi_export(job.run(&cancelled).unwrap().unwrap())
            .unwrap();
        assert_eq!(written.notes, 3);
        let mut pc = Session::new(options).unwrap();
        assert_eq!(pc.import_midi(&output).unwrap().notes, 3);
        let project = pc.project();
        assert_eq!(project.tempo_map.bpm_at(Ticks::ZERO), 100.);
        let start = project.signatures.bar_start(2);
        assert_eq!(project.tempo_map.bpm_at(start), 120.);
        assert_eq!(project.signatures.signature_at(Ticks::ZERO).numerator, 3);
        assert_eq!(project.signatures.signature_at(start).numerator, 4);
        assert!(project.tracks.iter().any(|track| track.kind.is_drum()));
    }

    #[test]
    fn audio_import_requires_an_owned_copy_and_undo_restores_the_loop() {
        use auris_session::prelude::{Ticks, decode_audio};
        let root = tempfile::tempdir().unwrap();
        let source = root.path().join("Take.wav");
        let mut wav = hound::WavWriter::create(
            &source,
            hound::WavSpec {
                channels: 1,
                sample_rate: 48_000,
                bits_per_sample: 16,
                sample_format: hound::SampleFormat::Int,
            },
        )
        .unwrap();
        for i in 0..4_800 {
            wav.write_sample(if i % 80 < 40 { 8_000i16 } else { -8_000i16 })
                .unwrap();
        }
        wav.finalize().unwrap();
        let options = SessionOptions::headless();
        let library = ProjectLibrary::new(root.path().to_owned(), options);
        let mut editor = library.create("Song").unwrap();
        let audio = editor.document().parent().unwrap().join("Audio");
        if audio.is_dir() {
            fs::remove_dir(&audio).unwrap();
        }
        fs::write(&audio, "temporary collision").unwrap();
        let at = crate::editor::BAR + Ticks::QUARTER;
        let old_cycle = editor.loop_region();
        let load = || decode_audio(&source, 48_000.).unwrap();

        assert!(editor.place_imported_audio(&source, load(), at).is_err());
        assert_eq!(editor.track_rows().len(), 1);
        assert_eq!(editor.loop_region(), old_cycle);
        fs::remove_file(&audio).unwrap();
        editor.place_imported_audio(&source, load(), at).unwrap();
        let track = editor
            .track_rows()
            .find(|track| track.name == "Take")
            .unwrap()
            .id;
        let clip = editor.clip_rows(track).next().unwrap();
        assert_eq!(clip.start, at);
        assert!(clip.selected);
        assert_eq!(
            editor.loop_region(),
            Some((Ticks::ZERO, editor.timeline_end()))
        );
        assert_eq!(
            fs::read(audio.join("Take.wav")).unwrap(),
            fs::read(source).unwrap()
        );
        editor.undo();
        assert_eq!(editor.track_rows().len(), 1);
        assert_eq!(editor.loop_region(), old_cycle);
    }

    #[test]
    fn frame_export_suggestions_keep_unicode_and_fit_a_single_filename() {
        assert_eq!(super::singer_frames_name(" 歌 / A "), "歌 _ A.frames.json");
        assert_eq!(super::singer_frames_name(".."), "Singer.frames.json");
        assert!(super::singer_frames_name(&"🎼".repeat(200)).len() < 256);
    }

    #[test]
    fn name_retry_distinguishes_invalid_and_taken_without_creating_a_slot() {
        let root = tempfile::tempdir().unwrap();
        let library = ProjectLibrary::new(root.path().to_owned(), SessionOptions::headless());
        let editor = library.create("Song").unwrap();
        let entries = library.entries(false).unwrap();
        let id = &entries[0].id;
        for (input, expected) in [
            ("  ".to_owned(), NameIssue::Empty),
            ("song ".to_owned(), NameIssue::Taken),
            ("曲".repeat(61), NameIssue::Long),
            ("AUX.wav".to_owned(), NameIssue::Invalid),
            ("A/B".to_owned(), NameIssue::Invalid),
        ] {
            let error = library.available_name(&input, None).unwrap_err();
            assert_eq!(error.downcast_ref::<NameIssue>(), Some(&expected));
            assert_ne!(
                expected.key().get(auris_i18n::Language::Japanese),
                error.to_string()
            );
        }
        assert_eq!(library.available_name(" Song ", Some(id)).unwrap(), "Song");
        assert!(library.available_name(&"曲".repeat(60), None).is_ok());
        assert_eq!(library.entries(false).unwrap().len(), 1);
        assert!(library.find(id, false).unwrap().is_open(&editor));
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
        assert!(library.restore("../outside", None).is_err());
        assert!(library.entries(false).unwrap().is_empty());
    }
}
