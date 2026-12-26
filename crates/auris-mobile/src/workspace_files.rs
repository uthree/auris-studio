//! Files exchanged with the agent through the open project's workspace.
use auris_session::{Session, workspace_relative};
use std::{
    fs, io,
    path::{Path, PathBuf},
    time::SystemTime,
};

pub(crate) fn media() -> Vec<&'static str> {
    [
        auris_session::supported_audio_extensions(),
        auris_session::midi_extensions(),
    ]
    .concat()
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Entry {
    pub name: String,
    pub directory: bool,
    pub bytes: u64,
    modified: Option<SystemTime>,
}

pub(crate) struct Selection {
    root: PathBuf,
    relative: String,
    entry: Entry,
}

pub(crate) struct Folder {
    root: PathBuf,
    pub relative: String,
    pub entries: Vec<Entry>,
    pub page: usize,
}

pub(crate) fn child(folder: &str, name: &str) -> io::Result<String> {
    let relative = if folder.is_empty() {
        name.to_owned()
    } else {
        format!("{folder}/{name}")
    };
    if name.contains(['/', '\\']) || workspace_relative(&relative).is_none() {
        return Err(io::ErrorKind::InvalidInput.into());
    }
    Ok(relative)
}

// Walk only real directories. Never follow a link in a restored project.
fn directory(root: &Path, folder: &str) -> io::Result<PathBuf> {
    fs::create_dir_all(root)?;
    let mut path = root.to_owned();
    if !fs::symlink_metadata(&path)?.is_dir() {
        return Err(io::ErrorKind::InvalidInput.into());
    }
    if !folder.is_empty() {
        let relative = workspace_relative(folder).ok_or(io::ErrorKind::InvalidInput)?;
        for part in relative.iter() {
            path.push(part);
            if !fs::symlink_metadata(&path)?.is_dir() {
                return Err(io::ErrorKind::InvalidInput.into());
            }
        }
    }
    Ok(path)
}

impl Folder {
    pub(crate) fn read(root: &Path, relative: String) -> io::Result<Self> {
        let mut entries = Vec::new();
        for item in fs::read_dir(directory(root, &relative)?)? {
            let item = item?;
            let Ok(name) = item.file_name().into_string() else {
                continue;
            };
            if child(&relative, &name).is_err() {
                continue;
            }
            let meta = item.metadata()?;
            if meta.is_dir() || meta.is_file() {
                entries.push(Entry {
                    name,
                    directory: meta.is_dir(),
                    bytes: meta.len(),
                    modified: meta.modified().ok(),
                });
            }
        }
        entries.sort_by(|a, b| b.directory.cmp(&a.directory).then(a.name.cmp(&b.name)));
        Ok(Self {
            root: root.to_owned(),
            relative,
            entries,
            page: 0,
        })
    }

    // A refresh can replace the file at a row while its action is still queued.
    pub(crate) fn selection(&self, entry: &Entry) -> Selection {
        Selection {
            root: self.root.clone(),
            relative: self.relative.clone(),
            entry: entry.clone(),
        }
    }

    pub(crate) fn selected_file(
        &self,
        index: usize,
        selection: &Selection,
        session: &Session,
    ) -> Result<Option<(&Entry, PathBuf)>, String> {
        let Some(entry) = self.entries.get(index) else {
            return Ok(None);
        };
        if self.root != selection.root
            || self.relative != selection.relative
            || self.root != session.workspace_folder()
            || entry != &selection.entry
        {
            return Ok(None);
        }
        let folder = &self.relative;
        let path = session
            .resolve_workspace_path(&child(folder, &entry.name).map_err(|e| e.to_string())?)?;
        directory(&session.workspace_folder(), folder).map_err(|e| e.to_string())?;
        let meta = fs::symlink_metadata(&path).map_err(|e| e.to_string())?;
        if entry.directory
            || !meta.is_file()
            || meta.len() != entry.bytes
            || meta.modified().ok() != entry.modified
        {
            return Ok(None);
        }
        Ok(Some((entry, path)))
    }

    pub(crate) fn parent(&self) -> Option<String> {
        (!self.relative.is_empty()).then(|| {
            self.relative
                .rsplit_once('/')
                .map_or("", |p| p.0)
                .to_owned()
        })
    }
}

impl Entry {
    pub(crate) fn mime(&self) -> &'static str {
        file_mime(&self.name)
    }
}

pub(crate) fn file_mime(name: &str) -> &'static str {
    match name
        .rsplit_once('.')
        .map(|(_, ext)| ext.to_ascii_lowercase())
        .as_deref()
    {
        Some("mid" | "midi") => "audio/midi",
        Some("wav" | "wave") => "audio/wav",
        Some("ogg" | "oga") => "audio/ogg",
        Some("flac") => "audio/flac",
        Some("mp1" | "mp2" | "mp3") => "audio/mpeg",
        Some("m4a") => "audio/mp4",
        Some("mp4") => "video/mp4",
        Some("aac") => "audio/aac",
        Some("webm") => "video/webm",
        Some("aif" | "aiff") => "audio/aiff",
        Some("json") => "application/json",
        Some("csv") => "text/csv",
        Some("srt") => "application/x-subrip",
        Some("txt" | "lrc" | "edl") => "text/plain",
        _ => "application/octet-stream",
    }
}

/// Preserve the source bytes, independently of preview playback rate or gain.
pub(crate) fn stage_reference(source: &Path, destination: &Path) -> io::Result<()> {
    if !source.symlink_metadata()?.is_file() {
        return Err(io::ErrorKind::InvalidInput.into());
    }
    let mut input = fs::File::open(source)?;
    let mut output = fs::File::create_new(destination)?;
    io::copy(&mut input, &mut output)?;
    output.sync_all()
}

pub(crate) fn import(root: &Path, folder: &str, source: &Path) -> io::Result<String> {
    let name = source
        .file_name()
        .and_then(|s| s.to_str())
        .ok_or(io::ErrorKind::InvalidInput)?;
    let relative = child(folder, name)?;
    if !source
        .extension()
        .and_then(|s| s.to_str())
        .is_some_and(|ext| {
            media()
                .iter()
                .any(|candidate| ext.eq_ignore_ascii_case(candidate))
        })
    {
        return Err(io::ErrorKind::InvalidInput.into());
    }
    let target = directory(root, folder)?.join(name);
    let mut staged = tempfile::NamedTempFile::new_in(target.parent().unwrap())?;
    io::copy(&mut fs::File::open(source)?, &mut staged)?;
    staged.persist_noclobber(target).map_err(|e| e.error)?;
    Ok(relative)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn original_reference_export_keeps_bytes_and_never_overwrites() {
        let root = tempfile::tempdir().unwrap();
        let source = root.path().join("原音.FLAC");
        let target = root.path().join("copy.flac");
        let bytes = b"fLaC\x00\xffraw";
        fs::write(&source, bytes).unwrap();
        stage_reference(&source, &target).unwrap();
        assert_eq!(fs::read(&target).unwrap(), bytes);
        assert_eq!(file_mime("原音.FLAC"), "audio/flac");
        fs::write(&source, b"changed").unwrap();
        assert!(stage_reference(&source, &target).is_err());
        assert_eq!(fs::read(&target).unwrap(), bytes);
        assert!(stage_reference(root.path(), &root.path().join("bad")).is_err());
    }

    #[test]
    fn browser_and_agent_see_the_same_files_without_overwriting_or_escaping() {
        let temp = tempfile::tempdir().unwrap();
        let mut session = Session::new(auris_session::SessionOptions::headless()).unwrap();
        session.save_as(&temp.path().join("Song.auris")).unwrap();
        let root = session.workspace_folder();
        fs::create_dir_all(root.join("renders")).unwrap();
        let file = temp.path().join("Mix.WAV");
        fs::write(&file, b"one").unwrap();
        assert_eq!(import(&root, "renders", &file).unwrap(), "renders/Mix.WAV");
        fs::write(&file, b"two").unwrap();
        assert_eq!(
            import(&root, "renders", &file).unwrap_err().kind(),
            io::ErrorKind::AlreadyExists
        );
        assert!(import(&root, "..", &file).is_err());
        assert!(child("", "a/b").is_err());
        let top = Folder::read(&root, String::new()).unwrap();
        assert!(top.entries[0].directory && top.parent().is_none());
        assert_eq!(top.page, 0);
        let list = Folder::read(&root, "renders".into()).unwrap();
        assert_eq!(list.parent().as_deref(), Some(""));
        assert_eq!(list.entries.len(), 1);
        let entry = &list.entries[0];
        assert_eq!(entry.mime(), "audio/wav");
        assert!(media().contains(&"m4a") && media().contains(&"mid"));
        assert!(import(&root, "renders", &temp.path().join("hidden.so")).is_err());
        let selection = list.selection(entry);
        let (_, path) = list
            .selected_file(0, &selection, &session)
            .unwrap()
            .unwrap();
        fs::write(root.join("renders/A.wav"), b"two").unwrap();
        let refreshed = Folder::read(&root, "renders".into()).unwrap();
        assert!(
            refreshed
                .selected_file(0, &selection, &session)
                .unwrap()
                .is_none()
        );
        assert!(
            refreshed
                .selected_file(1, &selection, &session)
                .unwrap()
                .is_some()
        );
        assert_eq!(fs::read(&path).unwrap(), b"one");
        assert!(
            session
                .agent_list_workspace(None)
                .unwrap()
                .contains("renders/Mix.WAV")
        );
        fs::write(path, b"replaced").unwrap();
        assert!(
            list.selected_file(0, &selection, &session)
                .unwrap()
                .is_none()
        );
    }
}
