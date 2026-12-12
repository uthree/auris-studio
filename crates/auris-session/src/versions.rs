//! The project's version history on disk.
//!
//! Undo is the fine grain of history and ends with the session. A *version* is the coarse grain
//! and stays with the project: the song as it was saved, as an agent request found it and as it
//! left it, and wherever somebody asked for a name. Those are the moments a person comes back
//! for — "before the agent touched it", "what I saved yesterday" — and a model reviewing another
//! model's work needs the same ones.
//!
//! The store lives in the project folder, under `.auris-history/`, so asset references inside a
//! version keep their meaning and the history travels when the folder does. It is git's object
//! model, done here rather than by git: every track is stored once under the hash of its JSON,
//! the rest of the document beside it, and a version is a line in `versions.jsonl` naming those
//! objects. An edit usually touches one track, so a version costs that track and one line, and a
//! document of half a megabyte can be versioned at every save without the folder growing by half
//! a megabyte each time. Git itself was not used: what it would contribute is the storage, which
//! this is, and what it cannot contribute — a diff in the song's own terms, a history a musician
//! never has to install anything for — is [`crate::diff`] and this module.
//!
//! Versions hold no audio. A version names the files in `Audio/` exactly as the document did,
//! and nothing in Auris deletes a file there, so an older version finds its recordings as long
//! as the folder has them; one that does not is reported missing on restore, as at open.
//!
//! Unnamed versions are pruned to the newest [`UNNAMED_LIMIT`]; named ones stay until the folder
//! goes. A version written by a build with another format version is listed but may not load,
//! which is the same promise a project file makes.

use std::collections::BTreeSet;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::mpsc;

use auris_core::Project;
use auris_io::IoError;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use crate::SessionError;
use crate::diff::{Counts, Presence, ProjectDiff, diff_projects};

/// The folder inside a project that holds its history.
pub const DIRECTORY: &str = ".auris-history";
const OBJECTS: &str = "objects";
const LOG: &str = "versions.jsonl";
const LOCK: &str = "versions.lock";

/// Unnamed versions kept; the oldest beyond this are pruned when a new one is written.
///
/// Two hundred is months of saving and agent requests on one song. Every version past the first
/// costs only what changed, so the bound is on how long a list a person or a model has to read,
/// not on the disk.
pub const UNNAMED_LIMIT: usize = 200;

/// Who made the change a version records.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Author {
    /// Somebody at the window or the command line.
    Person,
    /// A model working through the live agent tools.
    Agent,
    /// A headless tool call — the MCP server or an `auris` command — that saved the document.
    Tool,
}

/// Why a version was written.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Reason {
    /// The document was saved.
    Save,
    /// A document found on disk that no version held yet, kept before it was replaced.
    ///
    /// Written only when no version holds the same document, wherever it is in the list.
    Baseline,
    /// The song as an agent request found it.
    BeforeAgent,
    /// The song as an agent request left it.
    Agent,
    /// Somebody asked for this state to be kept under a name.
    Named,
}

/// How much a version changed from the one before it, for reading a list without a diff.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Summary {
    /// Tracks added, removed or edited.
    pub tracks: Counts,
    /// Clips added, removed or edited, on every track.
    pub clips: Counts,
    /// Notes written, erased or edited, on every clip.
    pub notes: Counts,
    /// Timeline maps (tempo, meter, key, chords, sections, lyrics) that changed.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub timeline: usize,
    /// Automation lanes that changed.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub automation: usize,
    /// Other document fields that changed, by serialized name.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub settings: Vec<String>,
}

fn is_zero(value: &usize) -> bool {
    *value == 0
}

fn count(counts: &mut Counts, presence: Presence) {
    match presence {
        Presence::Added => counts.added += 1,
        Presence::Removed => counts.removed += 1,
        Presence::Changed => counts.changed += 1,
    }
}

impl Summary {
    /// The totals of a full comparison.
    pub fn of(diff: &ProjectDiff) -> Self {
        let mut summary = Self {
            timeline: diff.timeline.len(),
            automation: diff.automation.len(),
            settings: diff.settings.clone(),
            ..Self::default()
        };
        for track in &diff.tracks {
            count(&mut summary.tracks, track.change);
            for clip in &track.clips {
                count(&mut summary.clips, clip.change);
                if let Some(notes) = clip.notes {
                    summary.notes.added += notes.added;
                    summary.notes.removed += notes.removed;
                    summary.notes.changed += notes.changed;
                }
            }
        }
        summary
    }
}

/// One kept state of the document.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Version {
    /// Unique within the project, increasing, never reused.
    pub id: u64,
    /// The version this one was compared with for its summary: the newest before it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub parent: Option<u64>,
    /// Seconds since the Unix epoch.
    pub time: u64,
    /// Who made the change.
    pub author: Author,
    /// Why it was kept.
    pub reason: Reason,
    /// The name it was kept under, when it was asked for by one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    /// A line the writer attached: the request an agent was answering, for one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub note: Option<String>,
    /// What changed since the parent.
    pub summary: Summary,
    manifest: Manifest,
}

impl Version {
    /// How a person or a model names this version: its name, or `#` and its id.
    ///
    /// A name may hold only letters, digits, hyphens and underscores, so `#12` can never be one.
    pub fn reference(&self) -> String {
        self.name.clone().unwrap_or_else(|| format!("#{}", self.id))
    }
}

/// The objects a version is made of.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
struct Manifest {
    /// Everything but the tracks.
    rest: String,
    /// Each track, top to bottom.
    tracks: Vec<String>,
}

/// What a writer says about the version it asks for.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Entry {
    /// Who made the change.
    pub author: Author,
    /// Why it is kept.
    pub reason: Reason,
    /// A name to keep it under; existing names are refused.
    pub name: Option<String>,
    /// A line to attach, shortened to 200 characters.
    pub note: Option<String>,
}

impl Entry {
    /// An unnamed version with nothing attached.
    pub fn new(author: Author, reason: Reason) -> Self {
        Self {
            author,
            reason,
            name: None,
            note: None,
        }
    }
}

/// Whether `name` may name a version: 1..=80 bytes of letters, digits, hyphens or underscores.
///
/// Letters of any script count — a Japanese name is a name — and nothing else does, which keeps
/// `#` free for ids and every name usable as a file name, should it ever become one.
pub fn valid_name(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= 80
        && name
            .chars()
            .all(|c| c.is_alphanumeric() || c == '-' || c == '_')
}

fn directory(folder: &Path) -> PathBuf {
    folder.join(DIRECTORY)
}

fn fs_error(path: &Path) -> impl Fn(std::io::Error) -> SessionError + '_ {
    move |error| IoError::from_fs(path, error).into()
}

/// Holds the history's lock until dropped, so two writers never interleave.
fn lock(folder: &Path) -> Result<std::fs::File, SessionError> {
    let directory = directory(folder);
    std::fs::create_dir_all(&directory).map_err(fs_error(&directory))?;
    let path = directory.join(LOCK);
    let file = std::fs::OpenOptions::new()
        .create(true)
        .truncate(false)
        .write(true)
        .open(&path)
        .map_err(fs_error(&path))?;
    file.lock().map_err(fs_error(&path))?;
    Ok(file)
}

/// Every version kept for the project in `folder`, oldest first.
///
/// A project that has never kept one has none. A line that does not parse — the torn end of a
/// write the machine did not finish — is skipped with a warning rather than hiding every version
/// before it.
pub fn list(folder: &Path) -> Result<Vec<Version>, SessionError> {
    let path = directory(folder).join(LOG);
    let text = match std::fs::read_to_string(&path) {
        Ok(text) => text,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(error) => return Err(IoError::from_fs(&path, error).into()),
    };
    Ok(text
        .lines()
        .filter(|line| !line.trim().is_empty())
        .filter_map(|line| match serde_json::from_str(line) {
            Ok(version) => Some(version),
            Err(error) => {
                log::warn!(
                    "{}: skipping an unreadable version: {error}",
                    path.display()
                );
                None
            }
        })
        .collect())
}

/// The version `reference` names: a name, or `#` and an id.
pub fn find(folder: &Path, reference: &str) -> Result<Version, SessionError> {
    let versions = list(folder)?;
    let id = reference
        .strip_prefix('#')
        .and_then(|id| id.parse::<u64>().ok());
    versions
        .into_iter()
        .rev()
        .find(|version| match id {
            Some(id) => version.id == id,
            None => version.name.as_deref() == Some(reference),
        })
        .ok_or_else(|| SessionError::UnknownVersion(reference.to_owned()))
}

/// The document a version holds.
pub fn load(folder: &Path, version: &Version) -> Result<Project, SessionError> {
    let objects = directory(folder).join(OBJECTS);
    let read = |hash: &str| -> Result<serde_json::Value, SessionError> {
        let path = objects.join(format!("{hash}.json"));
        let bytes = std::fs::read(&path).map_err(fs_error(&path))?;
        Ok(serde_json::from_slice(&bytes).map_err(IoError::from)?)
    };
    let mut document = read(&version.manifest.rest)?;
    let tracks = version
        .manifest
        .tracks
        .iter()
        .map(|hash| read(hash))
        .collect::<Result<Vec<_>, _>>()?;
    document["tracks"] = serde_json::Value::Array(tracks);
    let bytes = serde_json::to_vec(&document).map_err(IoError::from)?;
    Ok(auris_io::parse_project(
        &bytes,
        &directory(folder).join(version.reference()),
    )?)
}

/// Each object's bytes under its hash.
type Objects = Vec<(String, Vec<u8>)>;

/// The objects a document is stored as: the manifest and each object's bytes under its hash.
fn split(project: &Project) -> Result<(Manifest, Objects), SessionError> {
    let mut document = serde_json::to_value(project).map_err(IoError::from)?;
    let tracks = match document.get_mut("tracks").map(serde_json::Value::take) {
        Some(serde_json::Value::Array(tracks)) => tracks,
        _ => Vec::new(),
    };
    if let Some(object) = document.as_object_mut() {
        object.remove("tracks");
    }
    let mut objects = Vec::with_capacity(tracks.len() + 1);
    let mut store = |value: &serde_json::Value| -> Result<String, SessionError> {
        let bytes = serde_json::to_vec(value).map_err(IoError::from)?;
        let hash = hex::encode(Sha256::digest(&bytes));
        objects.push((hash.clone(), bytes));
        Ok(hash)
    };
    let rest = store(&document)?;
    let tracks = tracks
        .iter()
        .map(&mut store)
        .collect::<Result<Vec<_>, _>>()?;
    Ok((Manifest { rest, tracks }, objects))
}

/// Keeps `project` as a new version, unless it is unnamed and the newest version already holds
/// exactly this document.
///
/// Returns the version written, or `None` when nothing needed writing. The objects are written
/// before the line that names them, so a crash between the two leaves an unreferenced object for
/// the next pruning, never a version naming an object that is not there.
pub fn record(
    folder: &Path,
    project: &Project,
    entry: Entry,
) -> Result<Option<Version>, SessionError> {
    record_within(folder, project, entry, UNNAMED_LIMIT)
}

/// [`record`], keeping at most `limit` unnamed versions.
fn record_within(
    folder: &Path,
    project: &Project,
    entry: Entry,
    limit: usize,
) -> Result<Option<Version>, SessionError> {
    if entry.name.as_deref().is_some_and(|name| !valid_name(name)) {
        return Err(SessionError::InvalidVersionName);
    }
    let (manifest, objects) = split(project)?;
    let _lock = lock(folder)?;
    let versions = list(folder)?;
    let directory = directory(folder);
    if let Some(name) = &entry.name
        && versions
            .iter()
            .any(|version| version.name.as_deref() == Some(name.as_str()))
    {
        return Err(SessionError::VersionNameTaken(name.clone()));
    }
    let head = versions.last();
    // A baseline is kept only for a document no version holds; anything else unnamed only
    // when it differs from the newest.
    let held = match entry.reason {
        Reason::Baseline => versions.iter().any(|version| version.manifest == manifest),
        _ => head.is_some_and(|head| head.manifest == manifest),
    };
    if entry.name.is_none() && held {
        return Ok(None);
    }
    // A head that no longer loads — written under another format — summarises as nothing
    // rather than refusing to keep the new version.
    let summary = head
        .and_then(|head| load(folder, head).ok())
        .map(|before| Summary::of(&diff_projects(&before, project)))
        .unwrap_or_default();

    let store = directory.join(OBJECTS);
    std::fs::create_dir_all(&store).map_err(fs_error(&store))?;
    for (hash, bytes) in &objects {
        let path = store.join(format!("{hash}.json"));
        if !path.exists() {
            auris_io::stage_file_bytes(&path, bytes)?.publish()?;
        }
    }
    let version = Version {
        id: versions
            .iter()
            .map(|version| version.id + 1)
            .max()
            .unwrap_or(0),
        parent: head.map(|head| head.id),
        time: std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|elapsed| elapsed.as_secs())
            .unwrap_or_default(),
        author: entry.author,
        reason: entry.reason,
        name: entry.name,
        note: entry
            .note
            .map(|note| note.chars().take(200).collect::<String>())
            .filter(|note| !note.trim().is_empty()),
        summary,
        manifest,
    };
    let path = directory.join(LOG);
    let mut line = serde_json::to_string(&version).map_err(IoError::from)?;
    line.push('\n');
    let mut log = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(&path)
        .map_err(fs_error(&path))?;
    log.write_all(line.as_bytes())
        .and_then(|()| log.sync_data())
        .map_err(fs_error(&path))?;
    drop(log);

    let mut kept = versions;
    kept.push(version.clone());
    prune(folder, kept, limit)?;
    Ok(Some(version))
}

/// Drops the oldest unnamed versions past `limit` and every object nothing names.
///
/// Called with the lock held. The log is replaced whole, through a staged sibling, so a crash
/// leaves either the old list or the new one.
fn prune(folder: &Path, versions: Vec<Version>, limit: usize) -> Result<(), SessionError> {
    let unnamed = versions
        .iter()
        .filter(|version| version.name.is_none())
        .count();
    if unnamed <= limit {
        return Ok(());
    }
    let mut excess = unnamed - limit;
    let kept: Vec<Version> = versions
        .into_iter()
        .filter(|version| {
            if excess > 0 && version.name.is_none() {
                excess -= 1;
                false
            } else {
                true
            }
        })
        .collect();
    let directory = directory(folder);
    let mut text = String::new();
    for version in &kept {
        text.push_str(&serde_json::to_string(version).map_err(IoError::from)?);
        text.push('\n');
    }
    auris_io::stage_file_bytes(&directory.join(LOG), text.as_bytes())?.publish()?;

    let named: BTreeSet<&str> = kept
        .iter()
        .flat_map(|version| {
            std::iter::once(version.manifest.rest.as_str())
                .chain(version.manifest.tracks.iter().map(String::as_str))
        })
        .collect();
    let store = directory.join(OBJECTS);
    let entries = std::fs::read_dir(&store).map_err(fs_error(&store))?;
    for entry in entries.flatten() {
        let name = entry.file_name();
        let Some(hash) = name.to_str().and_then(|name| name.strip_suffix(".json")) else {
            continue;
        };
        if !named.contains(hash) {
            // Pruning is housekeeping: an object that cannot be removed now is removed next time.
            let _ = std::fs::remove_file(entry.path());
        }
    }
    Ok(())
}

/// Copies a history into a folder that has none, for Save As.
///
/// Every name in it is relative to the folder, so the copy is the whole move. A destination
/// with a history of its own keeps it: two projects' histories do not merge.
pub fn carry(from: &Path, to: &Path) -> Result<(), SessionError> {
    let source = directory(from);
    let destination = directory(to);
    if from == to || !source.join(LOG).is_file() || destination.join(LOG).exists() {
        return Ok(());
    }
    let objects = destination.join(OBJECTS);
    std::fs::create_dir_all(&objects).map_err(fs_error(&objects))?;
    let entries = std::fs::read_dir(source.join(OBJECTS)).map_err(fs_error(&source))?;
    for entry in entries.flatten() {
        let target = objects.join(entry.file_name());
        std::fs::copy(entry.path(), &target).map_err(fs_error(&target))?;
    }
    let log = destination.join(LOG);
    std::fs::copy(source.join(LOG), &log).map_err(fs_error(&log))?;
    Ok(())
}

/// One piece of work for the [`Writer`].
enum Job {
    Record {
        folder: PathBuf,
        project: Box<Project>,
        entry: Entry,
    },
    Carry {
        from: PathBuf,
        to: PathBuf,
    },
    Flush(mpsc::Sender<()>),
}

/// Writes a session's versions on a thread of its own, in the order they were asked for.
///
/// A version costs a diff against the one before it and a synchronised write, which is too much
/// for the thread a window draws on and too little to deserve a job with progress. The thread is
/// started by the first version and stopped by dropping the writer, which waits for the queue to
/// drain: a version asked for before the session went away is still written.
#[derive(Default)]
pub(crate) struct Writer {
    queue: Option<(mpsc::Sender<Job>, std::thread::JoinHandle<()>)>,
    /// Bumped whenever a version is queued or written, so a reader knows its list is stale.
    generation: std::sync::atomic::AtomicU64,
}

impl Writer {
    /// A number that changes whenever the history may have.
    pub(crate) fn generation(&self) -> u64 {
        self.generation.load(std::sync::atomic::Ordering::Relaxed)
    }

    /// Notes a version written outside the queue.
    pub(crate) fn touch(&self) {
        self.generation
            .fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    }

    fn submit(&mut self, job: Job) {
        if !matches!(job, Job::Flush(_)) {
            self.touch();
        }
        let (sender, _) = self.queue.get_or_insert_with(|| {
            let (sender, receiver) = mpsc::channel::<Job>();
            let thread = std::thread::Builder::new()
                .name("auris-versions".into())
                .spawn(move || {
                    for job in receiver {
                        run(job);
                    }
                })
                .expect("the version writer thread starts");
            (sender, thread)
        });
        if let Err(mpsc::SendError(job)) = sender.send(job) {
            // The thread is gone — a panic in a version write. Write this one here instead.
            run(job);
        }
    }

    /// Queues `project` to be kept in `folder`'s history.
    pub(crate) fn record(&mut self, folder: &Path, project: &Project, entry: Entry) {
        self.submit(Job::Record {
            folder: folder.to_owned(),
            project: Box::new(project.clone()),
            entry,
        });
    }

    /// Queues a copy of `from`'s history into `to`, ahead of any version queued after it.
    pub(crate) fn carry(&mut self, from: &Path, to: &Path) {
        self.submit(Job::Carry {
            from: from.to_owned(),
            to: to.to_owned(),
        });
    }

    /// Blocks until every version queued so far is on disk.
    pub(crate) fn flush(&self) {
        let Some((sender, _)) = &self.queue else {
            return;
        };
        let (done, wait) = mpsc::channel();
        // A thread that is gone has nothing left to write, and `submit` wrote whatever reached
        // it after that.
        if sender.send(Job::Flush(done)).is_ok() {
            let _ = wait.recv();
        }
    }
}

impl Drop for Writer {
    fn drop(&mut self) {
        if let Some((sender, thread)) = self.queue.take() {
            drop(sender);
            let _ = thread.join();
        }
    }
}

/// A version that cannot be written is a warning, never a failed save or request.
fn run(job: Job) {
    match job {
        Job::Record {
            folder,
            project,
            entry,
        } => {
            if let Err(error) = record(&folder, &project, entry) {
                log::warn!("{}: could not keep a version: {error}", folder.display());
            }
        }
        Job::Carry { from, to } => {
            if let Err(error) = carry(&from, &to) {
                log::warn!("{}: could not carry the history: {error}", to.display());
            }
        }
        Job::Flush(done) => {
            let _ = done.send(());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn folder(name: &str) -> tempfile::TempDir {
        tempfile::Builder::new()
            .prefix(&format!("auris-versions-{name}-"))
            .tempdir()
            .unwrap()
    }

    fn song(tracks: &[&str]) -> Project {
        let mut project = Project::default();
        for name in tracks {
            project.add_bus_track(*name);
        }
        project
    }

    fn saved() -> Entry {
        Entry::new(Author::Person, Reason::Save)
    }

    fn objects(folder: &Path) -> usize {
        std::fs::read_dir(folder.join(DIRECTORY).join(OBJECTS))
            .unwrap()
            .count()
    }

    #[test]
    fn a_version_loads_as_the_document_it_kept_and_an_unchanged_one_is_not_kept_twice() {
        let dir = folder("round-trip");
        let first = song(&["Drums", "Bass"]);
        let version = record(dir.path(), &first, saved()).unwrap().unwrap();
        assert_eq!(version.id, 0);
        assert_eq!(version.parent, None);
        assert_eq!(load(dir.path(), &version).unwrap(), first);
        assert_eq!(record(dir.path(), &first, saved()).unwrap(), None);
        // Three objects: the rest of the document and one per track.
        assert_eq!(objects(dir.path()), 3);

        let mut second = first.clone();
        second.tracks[1].name = "Synth bass".into();
        let next = record(dir.path(), &second, saved()).unwrap().unwrap();
        assert_eq!(next.parent, Some(0));
        assert_eq!(next.summary.tracks.changed, 1);
        // Only the renamed track was written again.
        assert_eq!(objects(dir.path()), 4);
        assert_eq!(find(dir.path(), "#1").unwrap(), next);
        assert_eq!(load(dir.path(), &next).unwrap(), second);
    }

    #[test]
    fn names_are_checked_unique_and_found_and_numbers_never_pass_for_names() {
        let dir = folder("names");
        let project = song(&["Lead"]);
        let named = |name: &str| Entry {
            name: Some(name.into()),
            ..Entry::new(Author::Agent, Reason::Named)
        };
        let kept = record(dir.path(), &project, named("サビ案"))
            .unwrap()
            .unwrap();
        assert_eq!(kept.reference(), "サビ案");
        // A name is kept even when the document is the newest one already.
        assert!(
            record(dir.path(), &project, named("Second"))
                .unwrap()
                .is_some()
        );
        assert!(matches!(
            record(dir.path(), &project, named("サビ案")),
            Err(SessionError::VersionNameTaken(_))
        ));
        for invalid in ["", "#0", "a b", "../x", &"x".repeat(81)] {
            assert!(matches!(
                record(dir.path(), &project, named(invalid)),
                Err(SessionError::InvalidVersionName)
            ));
        }
        assert_eq!(find(dir.path(), "サビ案").unwrap(), kept);
        assert!(matches!(
            find(dir.path(), "Missing"),
            Err(SessionError::UnknownVersion(_))
        ));
    }

    #[test]
    fn a_baseline_is_kept_only_for_a_document_no_version_holds() {
        let dir = folder("baseline");
        let (old, new) = (song(&["A"]), song(&["A", "B"]));
        record(dir.path(), &old, saved()).unwrap();
        record(dir.path(), &new, saved()).unwrap();
        let baseline = Entry::new(Author::Person, Reason::Baseline);
        assert_eq!(record(dir.path(), &old, baseline.clone()).unwrap(), None);
        let other = song(&["Elsewhere"]);
        assert!(record(dir.path(), &other, baseline).unwrap().is_some());
    }

    #[test]
    fn pruning_keeps_named_versions_and_drops_objects_nothing_names() {
        let dir = folder("prune");
        let named = Entry {
            name: Some("Keep".into()),
            ..Entry::new(Author::Person, Reason::Named)
        };
        record_within(dir.path(), &song(&["Kept"]), named, 2).unwrap();
        for take in ["One", "Two", "Three"] {
            record_within(dir.path(), &song(&[take]), saved(), 2).unwrap();
        }
        let kept: Vec<_> = list(dir.path())
            .unwrap()
            .iter()
            .map(Version::reference)
            .collect();
        assert_eq!(kept, ["Keep", "#2", "#3"]);
        // "One" was the only thing naming its track; every document shares the rest.
        assert_eq!(objects(dir.path()), 4);
        let keep = find(dir.path(), "Keep").unwrap();
        assert_eq!(load(dir.path(), &keep).unwrap(), song(&["Kept"]));
        // Ids are never reused after a prune.
        let next = record(dir.path(), &song(&["Four"]), saved())
            .unwrap()
            .unwrap();
        assert_eq!(next.id, 4);
    }

    #[test]
    fn a_torn_line_hides_nothing_before_it() {
        let dir = folder("torn");
        record(dir.path(), &song(&["A"]), saved()).unwrap();
        let log = dir.path().join(DIRECTORY).join(LOG);
        let mut text = std::fs::read_to_string(&log).unwrap();
        text.push_str("{\"id\":1,\"ti");
        std::fs::write(&log, text).unwrap();
        assert_eq!(list(dir.path()).unwrap().len(), 1);
    }

    #[test]
    fn a_history_is_carried_only_into_a_folder_without_one() {
        let (from, to, taken) = (folder("from"), folder("to"), folder("taken"));
        record(from.path(), &song(&["A"]), saved()).unwrap();
        record(taken.path(), &song(&["Other"]), saved()).unwrap();
        carry(from.path(), to.path()).unwrap();
        carry(from.path(), taken.path()).unwrap();
        let carried = list(to.path()).unwrap();
        assert_eq!(carried, list(from.path()).unwrap());
        assert_eq!(load(to.path(), &carried[0]).unwrap(), song(&["A"]));
        let kept = list(taken.path()).unwrap();
        assert_eq!(load(taken.path(), &kept[0]).unwrap(), song(&["Other"]));
        assert_eq!(kept.len(), 1);
    }

    #[test]
    fn the_writer_keeps_the_order_it_was_asked_in() {
        let dir = folder("writer");
        let mut writer = Writer::default();
        for take in ["One", "Two", "Three"] {
            writer.record(dir.path(), &song(&[take]), saved());
        }
        writer.flush();
        let kept = list(dir.path()).unwrap();
        let loaded: Vec<_> = kept
            .iter()
            .map(|version| load(dir.path(), version).unwrap().tracks[0].name.clone())
            .collect();
        assert_eq!(loaded, ["One", "Two", "Three"]);
    }
}
