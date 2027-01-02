//! The complete, project-owned folders of offline singer models.

use std::{
    collections::HashSet,
    ffi::OsStr,
    fs::{self, Metadata},
    io::{self, ErrorKind},
    path::{Path, PathBuf},
    sync::atomic::{AtomicBool, Ordering},
};

use auris_core::AssetPath;
use auris_io::IoError;
use auris_singer::{BackendKind, SingError, validate_automatic_voice_entry};

use super::Session;
use crate::SessionError;

const VOICES: &str = "Voices";
const BANK_PREFIX: &str = "bank-";

/// A complete voice folder prepared on a worker. Dropping it before publication removes the copy.
pub struct StagedVoiceBank {
    directory: tempfile::TempDir,
    entry: PathBuf,
    reference: AssetPath,
}

impl StagedVoiceBank {
    /// Entry data that a worker can validate before the bank is published.
    pub fn entry(&self) -> &Path {
        &self.entry
    }

    /// Keeps the entire bank and returns the path to its entry for the voice selector.
    pub fn publish(self) -> PathBuf {
        let _ = self.directory.keep();
        self.entry
    }
}

impl Session {
    /// Finds the offline banks installed in the open project without opening their models.
    pub fn project_voice_banks(&self) -> Vec<(String, PathBuf)> {
        let Some(folder) = self.project_folder() else {
            return Vec::new();
        };
        let Ok(entries) = fs::read_dir(folder.join(VOICES)) else {
            return Vec::new();
        };
        let roots = entries
            .flatten()
            .filter(|entry| entry.file_name().to_string_lossy().starts_with(BANK_PREFIX))
            .map(|entry| entry.path())
            .collect::<Vec<_>>();
        crate::library::installed_voices_in(&roots)
    }

    /// Prepare a background reader for the local documents beside a selectable offline voice.
    /// Only project banks and direct children of the supplied private library qualify.
    pub fn voice_notice_reader(
        &self,
        entry: &Path,
        library: &Path,
    ) -> Option<
        impl FnOnce() -> std::collections::BTreeMap<PathBuf, Option<String>> + Send + 'static + use<>,
    > {
        let base = if self.is_project_voice_bank(entry) {
            self.project_folder()?
        } else if offline_entry(entry) && entry.parent()?.parent()? == library {
            library
        } else {
            return None;
        };
        let base = base.to_owned();
        let entry = entry.to_owned();
        Some(move || read_notices(&base, std::iter::once(entry.as_path())))
    }

    /// Checks whether the path names an offline bank already owned by the open project.
    pub fn is_project_voice_bank(&self, entry: &Path) -> bool {
        self.project_folder()
            .is_some_and(|folder| is_managed_entry(entry, folder))
    }
}

/// Copies an explicitly chosen DiffSinger or LeapSinger folder into a private project slot.
///
/// The complete tree travels together, including vocoders and separate model data. The selected
/// folder must contain one entry at its root. Entries are always opened by the normal voice loader
/// after import, which validates the manifest and models before the track changes.
pub fn stage_project_voice_bank(
    source: &Path,
    project: &Path,
    cancelled: &AtomicBool,
) -> Result<Option<StagedVoiceBank>, SessionError> {
    let mut entries = fs::read_dir(source)
        .map_err(|error| file_error(source, error))?
        .map(|entry| entry.map(|entry| entry.path()))
        .filter(|entry| entry.as_ref().map_or(true, |entry| offline_entry(entry)));
    let entry = entries
        .next()
        .transpose()
        .map_err(|error| file_error(source, error))?
        .ok_or(SingError::NotAVoice)?;
    if entries.next().is_some() {
        return Err(SingError::Metadata(
            "Choose a folder containing one DiffSinger or LeapSinger entry".into(),
        )
        .into());
    }
    stage_voice_bank_entry(&entry, project, None, cancelled)
}

pub(crate) fn is_managed_entry(entry: &Path, project: &Path) -> bool {
    let Ok(relative) = entry.strip_prefix(project) else {
        return false;
    };
    let mut parts = relative.components();
    parts.next().is_some_and(|part| part.as_os_str() == VOICES)
        && parts
            .next()
            .is_some_and(|part| part.as_os_str().to_string_lossy().starts_with(BANK_PREFIX))
        && parts.count() == 2
        && offline_entry(entry)
}

/// Turns a bank already staged in the destination into its project-relative reference.
pub(crate) fn staged_reference(bank: &StagedVoiceBank) -> AssetPath {
    bank.reference.clone()
}

pub(crate) fn copy_project_voice_bank(
    entry: &Path,
    project: &Path,
    cancelled: &AtomicBool,
) -> Result<Option<StagedVoiceBank>, SessionError> {
    let slot = entry
        .parent()
        .and_then(Path::parent)
        .and_then(Path::file_name);
    stage_voice_bank_entry(entry, project, slot, cancelled)
}

fn stage_voice_bank_entry(
    entry: &Path,
    project: &Path,
    preferred_slot: Option<&OsStr>,
    cancelled: &AtomicBool,
) -> Result<Option<StagedVoiceBank>, SessionError> {
    if cancelled.load(Ordering::Relaxed) {
        return Ok(None);
    }
    let entry = validate_automatic_voice_entry(entry)?;
    let source = entry.parent().ok_or(SessionError::NoPath)?;
    let name = portable_name(source)?;
    let shelf = project.join(VOICES);
    match fs::create_dir(&shelf) {
        Ok(()) => {}
        Err(error) if error.kind() == ErrorKind::AlreadyExists => {}
        Err(error) => return Err(file_error(&shelf, error)),
    }
    let meta = fs::symlink_metadata(&shelf).map_err(|error| file_error(&shelf, error))?;
    if !meta.is_dir() || redirected(&meta) {
        return Err(invalid_tree(
            &shelf,
            "The project voice directory must be a local directory",
        ));
    }
    let resolved_shelf = shelf
        .canonicalize()
        .map_err(|error| file_error(&shelf, error))?;
    let resolved_source = source
        .canonicalize()
        .map_err(|error| file_error(source, error))?;
    if resolved_shelf.starts_with(&resolved_source) {
        return Err(invalid_tree(
            source,
            "Choose a voice bank folder outside the project voice library",
        ));
    }
    // Keep the relative reference when possible. The path participates in a take's fingerprint.
    let preferred = preferred_slot
        .map(|slot| {
            tempfile::Builder::new()
                .prefix(slot)
                .rand_bytes(0)
                .tempdir_in(&shelf)
        })
        .transpose();
    let directory = match preferred {
        Ok(Some(directory)) => Ok(directory),
        Err(error) if error.kind() != ErrorKind::AlreadyExists => Err(error),
        _ => tempfile::Builder::new()
            .prefix(BANK_PREFIX)
            .tempdir_in(&shelf),
    }
    .map_err(|error| file_error(&shelf, error))?;
    let target = directory.path().join(name);
    if !copy_bank(source, &target, cancelled)? {
        return Ok(None);
    }
    let file = portable_name(&entry)?;
    let entry = target.join(file);
    let slot = directory
        .path()
        .file_name()
        .expect("reserved bank directory");
    let reference = AssetPath::inside(Path::new(VOICES).join(slot).join(name).join(file));
    Ok(Some(StagedVoiceBank {
        directory,
        entry,
        reference,
    }))
}

/// Carries an unsaved project's bank into its fresh autosave workspace at the same relative path.
pub(crate) fn copy_private_bank(
    entry: &Path,
    destination_entry: &Path,
    cancelled: &AtomicBool,
) -> Result<bool, SessionError> {
    let entry = validate_automatic_voice_entry(entry)?;
    let source = entry.parent().ok_or(SessionError::NoPath)?;
    let destination = destination_entry.parent().ok_or(SessionError::NoPath)?;
    let parent = destination.parent().ok_or(SessionError::NoPath)?;
    fs::create_dir_all(parent).map_err(|error| file_error(parent, error))?;
    copy_bank(source, destination, cancelled)
}

fn offline_entry(path: &Path) -> bool {
    matches!(
        BackendKind::from_path(path),
        Some(BackendKind::DiffSinger | BackendKind::LeapSinger)
    )
}

fn notice_name(path: &Path) -> bool {
    let Some(name) = path.file_name().and_then(OsStr::to_str) else {
        return false;
    };
    let name = name.to_ascii_lowercase();
    let stem = name.split(['.', '-', '_', ' ']).next().unwrap_or_default();
    matches!(
        stem,
        "license"
            | "licence"
            | "licenses"
            | "licences"
            | "readme"
            | "terms"
            | "copyright"
            | "copying"
            | "notice"
            | "credits"
            | "利用規約"
            | "規約"
            | "ライセンス"
            | "使用規約"
            | "クレジット"
    )
}

fn notice_text(path: &Path, remaining: &mut usize) -> Option<String> {
    use std::io::Read;
    let limit = (*remaining).min(256 * 1024);
    let mut text = String::new();
    fs::File::open(path)
        .ok()?
        .take(limit as u64 + 1)
        .read_to_string(&mut text)
        .ok()?;
    if text.len() > limit || text.trim().is_empty() || text.contains('\0') {
        return None;
    }
    *remaining -= text.len();
    Some(text.trim_start_matches('\u{feff}').replace("\r\n", "\n"))
}

pub(crate) fn notices<'a>(
    project: &Path,
    entries: impl Iterator<Item = &'a Path>,
) -> std::collections::BTreeMap<PathBuf, Option<String>> {
    read_notices(
        project,
        entries.filter(|entry| is_managed_entry(entry, project)),
    )
}

fn read_notices<'a>(
    project: &Path,
    entries: impl Iterator<Item = &'a Path>,
) -> std::collections::BTreeMap<PathBuf, Option<String>> {
    read_folders(project, entries.filter_map(Path::parent))
}

/// Read bounded plain-text terms and credits from a user-selected offline voice
/// folder before registration. Run on a worker. Missing previews do not imply
/// permission to use or redistribute the bank.
pub fn voice_folder_notices(folder: &Path) -> std::collections::BTreeMap<PathBuf, Option<String>> {
    if folder.file_name().is_none() {
        return Default::default();
    }
    read_folders(folder, std::iter::once(folder))
}

fn read_folders<'a>(
    project: &Path,
    roots: impl Iterator<Item = &'a Path>,
) -> std::collections::BTreeMap<PathBuf, Option<String>> {
    if !fs::symlink_metadata(project).is_ok_and(|m| m.is_dir() && !redirected(&m)) {
        return Default::default();
    }
    let mut result = std::collections::BTreeMap::new();
    let mut remaining = 1024 * 1024;
    let mut visited = HashSet::new();
    let mut budget = 4096;
    for root in roots {
        if !visited.insert(root)
            || root
                .ancestors()
                .take_while(|p| *p != project)
                .any(|p| !fs::symlink_metadata(p).is_ok_and(|m| m.is_dir() && !redirected(&m)))
        {
            continue;
        }
        let mut folders = vec![root.to_path_buf()];
        while let Some(folder) = folders.pop() {
            let Ok(children) = fs::read_dir(folder) else {
                continue;
            };
            for child in children.flatten() {
                if budget == 0 || result.len() >= 64 {
                    return result;
                }
                budget -= 1;
                let path = child.path();
                let Ok(meta) = fs::symlink_metadata(&path) else {
                    continue;
                };
                if redirected(&meta) {
                    continue;
                }
                if meta.is_dir() {
                    folders.push(path);
                } else if meta.is_file()
                    && notice_name(&path)
                    && let Ok(relative) = path.strip_prefix(project)
                {
                    result.insert(relative.to_path_buf(), notice_text(&path, &mut remaining));
                }
            }
        }
    }
    result
}

fn copy_bank(from: &Path, to: &Path, cancelled: &AtomicBool) -> Result<bool, SessionError> {
    let mut folders = vec![(from.to_path_buf(), to.to_path_buf())];
    while let Some((source, destination)) = folders.pop() {
        fs::create_dir(&destination).map_err(|error| file_error(&destination, error))?;
        let children = fs::read_dir(&source).map_err(|error| file_error(&source, error))?;
        let mut names = HashSet::new();
        for child in children {
            if cancelled.load(Ordering::Relaxed) {
                return Ok(false);
            }
            let path = child.map_err(|error| file_error(&source, error))?.path();
            let name = portable_name(&path)?;
            if !names.insert(name.to_lowercase()) {
                return Err(invalid_tree(&path, "Voice bank files have colliding names"));
            }
            let target = destination.join(name);
            let meta = fs::symlink_metadata(&path).map_err(|error| file_error(&path, error))?;
            if redirected(&meta) {
                return Err(invalid_tree(
                    &path,
                    "Voice banks cannot contain filesystem links",
                ));
            }
            if meta.is_dir() {
                folders.push((path, target));
            } else if meta.is_file() {
                let mut input = fs::File::open(&path).map_err(|error| file_error(&path, error))?;
                let mut output =
                    fs::File::create_new(&target).map_err(|error| file_error(&target, error))?;
                io::copy(&mut input, &mut output).map_err(|error| file_error(&target, error))?;
            } else {
                return Err(invalid_tree(
                    &path,
                    "Voice banks must contain regular files",
                ));
            }
        }
    }
    Ok(!cancelled.load(Ordering::Relaxed))
}

fn portable_name(path: &Path) -> Result<&str, SessionError> {
    path.file_name()
        .and_then(|name| name.to_str())
        .filter(|name| {
            let stem = name
                .split('.')
                .next()
                .unwrap_or_default()
                .trim_end()
                .to_ascii_uppercase();
            let reserved = matches!(stem.as_str(), "CON" | "PRN" | "AUX" | "NUL")
                || (stem.len() == 4
                    && (stem.starts_with("COM") || stem.starts_with("LPT"))
                    && stem.as_bytes()[3].is_ascii_digit());
            !name.ends_with(['.', ' '])
                && !reserved
                && !name
                    .chars()
                    .any(|ch| ch.is_control() || "/\\:*?\"<>|".contains(ch))
        })
        .ok_or_else(|| invalid_tree(path, "A voice bank contains a non-portable file name"))
}

fn redirected(meta: &Metadata) -> bool {
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt as _;
        const FILE_ATTRIBUTE_REPARSE_POINT: u32 = 0x400;
        if meta.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0 {
            return true;
        }
    }
    meta.file_type().is_symlink()
}

fn file_error(path: &Path, source: io::Error) -> SessionError {
    IoError::Filesystem {
        path: path.to_path_buf(),
        source,
    }
    .into()
}

fn invalid_tree(path: &Path, message: &str) -> SessionError {
    file_error(path, io::Error::new(ErrorKind::InvalidData, message))
}

#[cfg(test)]
mod notice_tests {
    use super::*;

    #[test]
    fn voice_folder_notices_work_before_registration_and_stay_inside_the_selection() {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path().join("voice");
        fs::create_dir_all(root.join("docs")).unwrap();
        fs::write(temp.path().join("LICENSE"), "outside").unwrap();
        fs::write(root.join("docs/利用規約.txt"), "規約\r\n本文").unwrap();
        fs::write(root.join("CREDITS.md"), "credit").unwrap();
        fs::write(root.join("README.txt"), vec![b'a'; 256 * 1024 + 1]).unwrap();
        fs::write(root.join("model.onnx"), "ignored").unwrap();
        #[cfg(unix)]
        std::os::unix::fs::symlink(temp.path(), root.join("linked")).unwrap();
        let docs = voice_folder_notices(&root);
        assert_eq!(docs.len(), 3);
        assert_eq!(
            docs[Path::new("docs/利用規約.txt")].as_deref(),
            Some("規約\n本文")
        );
        assert_eq!(docs[Path::new("CREDITS.md")].as_deref(), Some("credit"));
        assert_eq!(docs[Path::new("README.txt")], None);
    }
}
