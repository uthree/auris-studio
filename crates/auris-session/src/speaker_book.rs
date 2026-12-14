//! A per-installation book of measurements of singing voices, one entry per voice and speaker.
//!
//! Where a voice sings ([`crate::voice_ranges`]) and what it sounds like
//! ([`crate::voice_timbres`]) are both measured once by singing a probe, and both are kept in a
//! JSON file beside the other per-installation books, keyed by the voice's entry path and the
//! speaker's name. Each entry names the probe that wrote it: an entry from another version of the
//! probe is not read, because a measurement made differently is a different claim.

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize, de::DeserializeOwned};

use crate::SessionError;
use crate::settings::{config_dir, read_config_text, write_config_bytes};

/// One measured voice and speaker.
pub trait SpeakerEntry: Clone + PartialEq + Serialize + DeserializeOwned {
    /// The book's file name in the configuration directory.
    const FILE: &'static str;
    /// The probe version the current build writes and reads.
    const ALGORITHM: u32;
    /// The voice's entry file.
    fn voice(&self) -> &Path;
    /// The speaker's name in the voice's own list.
    fn speaker(&self) -> &str;
    /// The speaker's position in that list.
    fn speaker_index(&self) -> u32;
    /// The probe version that wrote this entry.
    fn algorithm(&self) -> u32;
}

/// Every measured voice of this installation, of one kind of measurement.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(transparent, bound = "E: SpeakerEntry")]
pub struct SpeakerBook<E> {
    entries: Vec<E>,
}

impl<E> Default for SpeakerBook<E> {
    fn default() -> Self {
        Self {
            entries: Vec::new(),
        }
    }
}

impl<E: SpeakerEntry> SpeakerBook<E> {
    /// Where the book lives by default.
    pub fn path() -> PathBuf {
        config_dir().join(E::FILE)
    }

    /// Loads the book at `path`; a missing or malformed file is an empty book, for the reason
    /// a malformed preset book is.
    pub fn load(path: &Path) -> Self {
        let Ok(text) = read_config_text(path) else {
            return Self::default();
        };
        serde_json::from_str(&text).unwrap_or_else(|error| {
            log::warn!("ignoring malformed {}: {error}", path.display());
            Self::default()
        })
    }

    fn save(&self, path: &Path) -> Result<(), SessionError> {
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent).map_err(|source| SessionError::SettingsWrite {
                path: parent.to_path_buf(),
                source,
            })?;
        }
        let text = serde_json::to_string_pretty(self).map_err(auris_io::IoError::from)?;
        write_config_bytes(path, text.as_bytes()).map_err(|source| SessionError::SettingsWrite {
            path: path.to_path_buf(),
            source,
        })
    }

    /// Reloads, edits and saves the book at `path` under a cross-process lock, so the window
    /// and an agent in another process do not each write over what the other measured.
    fn update(path: &Path, edit: impl FnOnce(&mut Self)) -> Result<Self, SessionError> {
        let lock_path = path.with_extension("lock");
        if let Some(parent) = lock_path.parent() {
            std::fs::create_dir_all(parent).map_err(|source| SessionError::SettingsWrite {
                path: parent.to_path_buf(),
                source,
            })?;
        }
        let lock = std::fs::OpenOptions::new()
            .read(true)
            .write(true)
            .create(true)
            .truncate(false)
            .open(&lock_path)
            .map_err(|source| SessionError::SettingsWrite {
                path: lock_path.clone(),
                source,
            })?;
        lock.lock().map_err(|source| SessionError::SettingsWrite {
            path: lock_path,
            source,
        })?;
        let mut book = Self::load(path);
        let before = book.clone();
        edit(&mut book);
        if book != before {
            book.save(path)?;
        }
        Ok(book)
    }

    /// A book holding `entries`, as a worker receives them.
    pub fn from_entries(entries: Vec<E>) -> Self {
        Self { entries }
    }

    /// Every entry the current probe wrote.
    pub fn entries(&self) -> impl Iterator<Item = &E> {
        self.entries
            .iter()
            .filter(|entry| entry.algorithm() == E::ALGORITHM)
    }

    /// The entries for one voice file, in speaker order.
    pub fn for_voice(&self, voice: &Path) -> Vec<&E> {
        let mut found: Vec<_> = self
            .entries()
            .filter(|entry| same_file(entry.voice(), voice))
            .collect();
        found.sort_by_key(|entry| entry.speaker_index());
        found
    }

    /// The entry for one voice and speaker; `None` names the voice's default speaker.
    pub fn get(&self, voice: &Path, speaker: Option<&str>) -> Option<&E> {
        self.entries().find(|entry| {
            same_file(entry.voice(), voice)
                && match speaker {
                    Some(name) => entry.speaker() == name,
                    None => entry.speaker_index() == 0,
                }
        })
    }

    /// Keeps `entry`, replacing any earlier measurement of the same voice and speaker.
    pub fn keep(&mut self, entry: E) {
        self.entries.retain(|kept| {
            !(same_file(kept.voice(), entry.voice()) && kept.speaker() == entry.speaker())
        });
        self.entries.push(entry);
    }
}

/// Whether two entry paths name one file. Windows paths compare without case, because the
/// same voice reached through two spellings is still one voice.
pub(crate) fn same_file(a: &Path, b: &Path) -> bool {
    if cfg!(windows) {
        a.to_string_lossy().to_lowercase() == b.to_string_lossy().to_lowercase()
    } else {
        a == b
    }
}

/// The book a session reads from, and the file it keeps it in, if any.
pub(crate) struct SpeakerLibrary<E> {
    path: Option<PathBuf>,
    pub(crate) book: SpeakerBook<E>,
}

impl<E: SpeakerEntry> SpeakerLibrary<E> {
    pub(crate) fn new(path: Option<PathBuf>) -> Self {
        let book = path.as_deref().map(SpeakerBook::load).unwrap_or_default();
        Self { path, book }
    }

    pub(crate) fn keep(&mut self, entries: Vec<E>) -> Result<(), SessionError> {
        let edit = |book: &mut SpeakerBook<E>| {
            for entry in entries {
                book.keep(entry);
            }
        };
        match &self.path {
            Some(path) => self.book = SpeakerBook::update(path, edit)?,
            None => edit(&mut self.book),
        }
        Ok(())
    }
}
