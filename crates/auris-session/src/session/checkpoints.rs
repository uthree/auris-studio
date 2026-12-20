//! The project's versions as commands: list, name, compare and restore.
//!
//! The store is [`crate::versions`]; this is the session's side of it — which document a version
//! is taken of, who it is credited to, and how a restored one becomes an edit. Versions name
//! asset files as the document did and copy none of them, so collecting assets stays a command of
//! its own.

use std::path::PathBuf;
use std::sync::atomic::Ordering;

use auris_core::Project;
use auris_io::load_project;

use super::{MissingAsset, Session};
use crate::SessionError;
use crate::diff::{ProjectDiff, diff_projects};
use crate::versions::{self, Author, Entry, Reason, Version};

/// Versions a listing returns at once.
const LIST_PAGE: usize = 50;

/// Explicit document-history operation, shared by saved and live agents.
#[derive(Debug, serde::Serialize, serde::Deserialize, schemars::JsonSchema)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum CheckpointOperation {
    /// Page versions newest first: saves, agent requests and named ones.
    List {
        /// Zero-based offset, newest first.
        #[serde(default)]
        offset: usize,
    },
    /// Keep the current song under a new name; existing names are refused.
    Create {
        /// 1..80 bytes of letters, digits, hyphens or underscores. Letters of any script count;
        /// spaces and punctuation, including ：and ・, do not.
        name: String,
    },
    /// Restore one version as an undoable edit.
    Restore {
        /// Name or #number from list.
        version: String,
    },
    /// Report tracks, clips, notes and bars that differ. Changes nothing.
    Compare {
        /// Earlier version: name or #number.
        from: String,
        /// Later version; default: the current song.
        #[serde(default)]
        to: Option<String>,
    },
}

impl CheckpointOperation {
    /// Whether the operation replaces current document content.
    pub fn is_mutating(&self) -> bool {
        matches!(self, Self::Restore { .. })
    }
}

/// History work detached from its originating document thread.
pub struct CheckpointJob {
    owner: std::sync::Arc<auris_core::PluginRegistry>,
    revision: u64,
    content_revision: String,
    folder: PathBuf,
    project: Project,
    author: Author,
    render_rate: f64,
    operation: CheckpointOperation,
}

/// A checked name or a prepared restoration awaiting owner validation.
pub struct CheckpointResult {
    owner: std::sync::Arc<auris_core::PluginRegistry>,
    revision: u64,
    content_revision: String,
    folder: PathBuf,
    outcome: CheckpointOutcome,
}

enum CheckpointOutcome {
    Report(serde_json::Value),
    Create {
        name: String,
        project: Box<Project>,
        author: Author,
    },
    Restored {
        version: String,
        project: Box<Project>,
        assets: Box<super::assets::PreparedAssets>,
    },
}

/// How a version reads in a listing.
fn listed(version: &Version) -> serde_json::Value {
    serde_json::json!({
        "version": version.reference(),
        "time": version.time,
        "author": version.author,
        "reason": version.reason,
        "note": version.note,
        "summary": version.summary,
    })
}

/// The document `reference` names in `folder`'s history.
fn load_version(folder: &std::path::Path, reference: &str) -> Result<Project, SessionError> {
    versions::load(folder, &versions::find(folder, reference)?)
}

impl CheckpointJob {
    /// Read, compare or prepare assets on a worker, without keeping or editing anything.
    pub fn run(
        self,
        cancelled: &std::sync::atomic::AtomicBool,
    ) -> Result<CheckpointResult, String> {
        let check = || {
            if cancelled.load(Ordering::Relaxed) {
                Err("History operation cancelled".to_string())
            } else {
                Ok(())
            }
        };
        check()?;
        let outcome = match self.operation {
            CheckpointOperation::List { offset } => {
                let mut kept = versions::list(&self.folder).map_err(|e| e.to_string())?;
                kept.reverse();
                if offset > kept.len() {
                    return Err("offset exceeds the number of versions".into());
                }
                let next = (offset + LIST_PAGE).min(kept.len());
                let now = std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .map(|elapsed| elapsed.as_secs())
                    .unwrap_or_default();
                CheckpointOutcome::Report(serde_json::json!({
                    "versions": kept[offset..next].iter().map(listed).collect::<Vec<_>>(),
                    "total": kept.len(),
                    "next_offset": (next < kept.len()).then_some(next),
                    "now": now,
                }))
            }
            CheckpointOperation::Create { name } => {
                if !versions::valid_name(&name) {
                    return Err(SessionError::InvalidVersionName.to_string());
                }
                if versions::find(&self.folder, &name).is_ok() {
                    return Err(SessionError::VersionNameTaken(name).to_string());
                }
                CheckpointOutcome::Create {
                    name,
                    project: Box::new(self.project),
                    author: self.author,
                }
            }
            CheckpointOperation::Restore { version } => {
                let project = load_version(&self.folder, &version).map_err(|e| e.to_string())?;
                let assets = super::assets::prepare_project_assets(
                    &project,
                    Some(&self.folder),
                    self.render_rate,
                    cancelled,
                )
                .ok_or("History operation cancelled")?;
                CheckpointOutcome::Restored {
                    version,
                    project: Box::new(project),
                    assets: Box::new(assets),
                }
            }
            CheckpointOperation::Compare { from, to } => {
                let before = load_version(&self.folder, &from).map_err(|e| e.to_string())?;
                check()?;
                let after = match &to {
                    Some(reference) => {
                        load_version(&self.folder, reference).map_err(|e| e.to_string())?
                    }
                    None => self.project,
                };
                let diff = diff_projects(&before, &after);
                CheckpointOutcome::Report(serde_json::json!({
                    "from": from,
                    "to": to.as_deref().unwrap_or("current"),
                    "identical": diff.is_empty(),
                    "changes": diff,
                }))
            }
        };
        check()?;
        Ok(CheckpointResult {
            owner: self.owner,
            revision: self.revision,
            content_revision: self.content_revision,
            folder: self.folder,
            outcome,
        })
    }
}

impl Session {
    /// Capture history work and reject a restore aimed at an obsolete document revision.
    ///
    /// Versions still queued for writing are written first, so the job reads them.
    pub fn begin_agent_checkpoints(
        &self,
        operation: CheckpointOperation,
        expected_revision: Option<String>,
    ) -> Result<CheckpointJob, String> {
        if self.transaction.is_some() {
            return Err("An edit is already in progress".into());
        }
        let content_revision = self.agent_document_revision()?;
        if operation.is_mutating() && expected_revision.as_deref() != Some(&content_revision) {
            return Err("Document changed; inspect_project before restoring a version".into());
        }
        let folder = self
            .project_folder()
            .ok_or("The project has not been saved, so it has no versions")?
            .to_owned();
        self.versions.flush();
        Ok(CheckpointJob {
            owner: std::sync::Arc::clone(&self.registry),
            revision: self.revision,
            content_revision,
            folder,
            project: self.project.clone(),
            author: self.version_author(),
            render_rate: self.engine.sample_rate(),
            operation,
        })
    }

    /// Accept a current history result; restoration retains the current file and one Undo step.
    pub fn continue_agent_checkpoints(
        &mut self,
        result: CheckpointResult,
        cancelled: &std::sync::atomic::AtomicBool,
    ) -> Result<String, String> {
        if cancelled.load(Ordering::Relaxed)
            || self.revision != result.revision
            || !std::sync::Arc::ptr_eq(&self.registry, &result.owner)
            || self.project_folder() != Some(result.folder.as_path())
        {
            return Err("Document changed or history operation cancelled; nothing applied".into());
        }
        let mut response = match result.outcome {
            CheckpointOutcome::Report(response) => response,
            CheckpointOutcome::Create {
                name,
                project,
                author,
            } => {
                self.versions.flush();
                let entry = Entry {
                    name: Some(name),
                    ..Entry::new(author, Reason::Named)
                };
                let version = versions::record(&result.folder, &project, entry)
                    .map_err(|e| e.to_string())?
                    .expect("a named version is always written");
                self.versions.touch();
                serde_json::json!({"created": version.reference()})
            }
            CheckpointOutcome::Restored {
                version,
                mut project,
                assets,
            } => {
                if self.engine.sample_rate() != assets.render_rate {
                    return Err("Audio device rate changed during version preparation".into());
                }
                // The open document keeps its file's build provenance until the next save.
                project.saved_by.clone_from(&self.project.saved_by);
                if self.project == *project {
                    serde_json::json!({"restored":version,"changed":false})
                } else {
                    self.record(crate::Edit::ExternalChanges);
                    self.hosted.clear();
                    self.vst3.clear();
                    self.adopt_project(*project);
                    let missing = self.install_prepared_assets(*assets);
                    let missing = self.missing_assets(missing);
                    self.invalidate_graph();
                    self.publish_loop();
                    serde_json::json!({"restored":version,"changed":true,"missing_assets":missing})
                }
            }
        };
        response["revision"] = self.agent_document_revision()?.into();
        response["captured_revision"] = result.content_revision.into();
        Ok(response.to_string())
    }

    /// Who a version taken now is credited to: the agent during one of its requests.
    pub(super) fn version_author(&self) -> Author {
        if self.agent_request.is_some() {
            Author::Agent
        } else {
            Author::Person
        }
    }

    /// Queues the current document as a version, when the project has a folder to keep it in.
    pub(super) fn keep_version(&mut self, author: Author, reason: Reason, note: &str) {
        let Some(folder) = self.project_folder().map(std::path::Path::to_path_buf) else {
            return;
        };
        let entry = Entry {
            note: (!note.is_empty()).then(|| note.to_owned()),
            ..Entry::new(author, reason)
        };
        self.versions.record(&folder, &self.project, entry);
    }

    /// Blocks until every version queued so far is on disk.
    ///
    /// A host about to read the history with [`crate::versions`] directly, or a command line
    /// about to exit, calls this first; the session's own readers already do.
    pub fn wait_for_versions(&self) {
        self.versions.flush();
    }

    /// A number that changes whenever a version is kept or the history is carried, so a window
    /// can tell when to read [`Session::versions`] again without reading the disk to find out.
    pub fn versions_generation(&self) -> u64 {
        self.versions.generation()
    }

    /// Every version of the saved project, oldest first; none for one never saved.
    pub fn versions(&self) -> Result<Vec<Version>, SessionError> {
        let folder = self.project_folder().ok_or(SessionError::NoPath)?;
        self.versions.flush();
        versions::list(folder)
    }

    /// Keeps the current document as a version under `name`, for a later comparison or
    /// restoration.
    ///
    /// Names hold letters, digits, hyphens or underscores, up to 80 UTF-8 bytes, and one name
    /// is never given to a second version. Audio and SoundFont files stay where they are.
    pub fn name_version(&self, name: &str) -> Result<Version, SessionError> {
        let folder = self.project_folder().ok_or(SessionError::NoPath)?;
        self.versions.flush();
        let entry = Entry {
            name: Some(name.to_owned()),
            ..Entry::new(self.version_author(), Reason::Named)
        };
        let version = versions::record(folder, &self.project, entry)?;
        self.versions.touch();
        Ok(version.expect("a named version is always written"))
    }

    /// What differs between two versions, or between one and the current document.
    ///
    /// `from` and `to` are names or `#` and an id, as [`Version::reference`] gives them.
    pub fn compare_versions(
        &self,
        from: &str,
        to: Option<&str>,
    ) -> Result<ProjectDiff, SessionError> {
        let folder = self.project_folder().ok_or(SessionError::NoPath)?;
        self.versions.flush();
        let before = load_version(folder, from)?;
        Ok(match to {
            Some(to) => diff_projects(&before, &load_version(folder, to)?),
            None => diff_projects(&before, &self.project),
        })
    }

    /// Restores a version into the current document as an undoable edit; does not save.
    pub fn restore_version(&mut self, reference: &str) -> Result<Vec<MissingAsset>, SessionError> {
        if self.transaction.is_some() {
            return Err(SessionError::EditInProgress);
        }
        let folder = self.project_folder().ok_or(SessionError::NoPath)?;
        self.versions.flush();
        let mut project = load_version(folder, reference)?;
        project.saved_by.clone_from(&self.project.saved_by);
        self.record(crate::Edit::ExternalChanges);
        Ok(self.replace_external_project(project))
    }

    /// Plays a version in the song's place, for comparing the two by ear.
    ///
    /// Only the sound changes: the document, its selection and its undo history stay the song's,
    /// so switching back and forth while the transport runs is free of edits. The version lasts
    /// until [`Self::end_audition`] or until the song changes, whichever comes first, because an
    /// edit made while hearing something else would be an edit nobody could hear. Files the
    /// version names that the song no longer loads are decoded here; the count returned is how
    /// many could not be found, and their tracks are silent.
    pub fn audition_version(&mut self, reference: &str) -> Result<usize, SessionError> {
        if self.transaction.is_some() {
            return Err(SessionError::EditInProgress);
        }
        let folder = self
            .project_folder()
            .ok_or(SessionError::NoPath)?
            .to_path_buf();
        self.versions.flush();
        let project = load_version(&folder, reference)?;
        let missing = self.load_assets_for(&project);
        self.audition = Some(Audition {
            reference: reference.to_owned(),
            revision: self.revision,
            project: Box::new(project),
        });
        self.rebuild_graph();
        Ok(missing)
    }

    /// Goes back to hearing the song; `false` when no version was being heard.
    pub fn end_audition(&mut self) -> bool {
        if self.audition.take().is_none() {
            return false;
        }
        self.rebuild_graph();
        true
    }

    /// The version being heard in the song's place, as it was asked for.
    pub fn audition(&self) -> Option<&str> {
        self.audition
            .as_ref()
            .filter(|audition| audition.revision == self.revision)
            .map(|audition| audition.reference.as_str())
    }

    /// Saves for a headless tool: the document must be the one on disk, and both the disk
    /// version and the new one end up in the project's history.
    ///
    /// Headless tools use this because their in-memory undo history ends with the call. A
    /// stale session refuses before keeping a version or changing the project file. The versions
    /// are on disk when this returns, since a command line exits straight after.
    pub fn save_from_tool(&mut self) -> Result<(), SessionError> {
        let path = self.path.clone().ok_or(SessionError::NoPath)?;
        if load_project(&path)? != self.saved_project {
            return Err(SessionError::ExternalChanges(path));
        }
        let mut job = self.begin_save_in_place()?;
        job.author = Author::Tool;
        let result = job
            .run(&std::sync::atomic::AtomicBool::new(false))?
            .expect("a local save is not cancelled");
        self.continue_save(result)
            .expect("a local save keeps the same session identity and revision")?;
        self.versions.flush();
        Ok(())
    }
}

/// A version heard in place of the song.
pub(super) struct Audition {
    /// How it was asked for.
    reference: String,
    /// The song's revision when it began; any other ends it.
    pub(super) revision: u64,
    /// What the graph plays meanwhile.
    pub(super) project: Box<Project>,
}

#[cfg(test)]
mod tests {
    use crate::session::fixtures::{Scratch, session};
    use crate::versions::{Author, Reason};

    #[test]
    fn agent_history_restores_one_undo_and_rejects_concurrent_edits_and_name_races() {
        use super::*;
        let mut live = session();
        live.add_bus_track("Original");
        let cancelled = std::sync::atomic::AtomicBool::new(false);
        let saved_path = live.path().map(std::path::Path::to_owned);
        let snapshot = live.project().clone();
        let capture = || CheckpointOperation::Create {
            name: "TakeA".into(),
        };
        let first = live
            .begin_agent_checkpoints(capture(), None)
            .unwrap()
            .run(&cancelled)
            .unwrap();
        let raced = live
            .begin_agent_checkpoints(capture(), None)
            .unwrap()
            .run(&cancelled)
            .unwrap();
        live.continue_agent_checkpoints(first, &cancelled).unwrap();
        assert!(live.continue_agent_checkpoints(raced, &cancelled).is_err());
        assert!(
            live.begin_agent_checkpoints(capture(), None)
                .unwrap()
                .run(&cancelled)
                .is_err()
        );
        assert_eq!(live.project(), &snapshot);
        live.add_bus_track("Other take");
        let other = live.project().clone();
        let restore = || CheckpointOperation::Restore {
            version: "TakeA".into(),
        };
        assert!(live.begin_agent_checkpoints(restore(), None).is_err());
        let result = live
            .begin_agent_checkpoints(restore(), Some(live.agent_document_revision().unwrap()))
            .unwrap()
            .run(&cancelled)
            .unwrap();
        live.continue_agent_checkpoints(result, &cancelled).unwrap();
        assert_eq!(live.project(), &snapshot);
        assert_eq!(live.path(), saved_path.as_deref());
        live.undo();
        assert_eq!(live.project(), &other);
        let result = live
            .begin_agent_checkpoints(restore(), Some(live.agent_document_revision().unwrap()))
            .unwrap()
            .run(&cancelled)
            .unwrap();
        live.add_bus_track("User edit while waiting");
        let concurrent = live.project().clone();
        assert!(live.continue_agent_checkpoints(result, &cancelled).is_err());
        assert_eq!(live.project(), &concurrent);
        let listed = live
            .begin_agent_checkpoints(CheckpointOperation::List { offset: 0 }, None)
            .unwrap()
            .run(&cancelled)
            .unwrap();
        let listed: serde_json::Value =
            serde_json::from_str(&live.continue_agent_checkpoints(listed, &cancelled).unwrap())
                .unwrap();
        assert_eq!(listed["total"], 1, "{listed}");
        assert_eq!(listed["versions"][0]["version"], "TakeA");
        assert_eq!(listed["versions"][0]["reason"], "named");
    }

    #[test]
    fn versions_survive_fresh_sessions_and_restore_without_losing_the_other_take() {
        let scratch = Scratch::new("checkpoints");
        let path = scratch.join("Song.auris");
        let mut first = session();
        first.add_default_instrument_track("Original").unwrap();
        first.save(&path).unwrap();
        first.name_version("案A").unwrap();
        assert!(matches!(
            first.name_version("案A"),
            Err(crate::SessionError::VersionNameTaken(_))
        ));
        first.add_default_instrument_track("Second take").unwrap();
        first.save_from_tool().unwrap();
        let mut second = session();
        second.open(&path).unwrap();
        let kept = second.versions().unwrap();
        let reasons: Vec<_> = kept.iter().map(|version| version.reason).collect();
        assert_eq!(reasons, [Reason::Save, Reason::Named, Reason::Save]);
        assert_eq!(kept[2].author, Author::Tool);
        assert_eq!(kept[2].summary.tracks.added, 1);
        // The first save and the named version hold the same song.
        assert!(
            second
                .compare_versions("#0", Some("案A"))
                .unwrap()
                .is_empty()
        );
        second.restore_version("案A").unwrap();
        second.save_from_tool().unwrap();
        assert_eq!(second.project().tracks.len(), 1);
        assert_eq!(second.versions().unwrap().len(), 4);
        assert_eq!(second.undo(), Some(crate::Edit::ExternalChanges));
        assert_eq!(second.project().tracks.len(), 2);
        assert!(matches!(
            second.restore_version("#9"),
            Err(crate::SessionError::UnknownVersion(_))
        ));
        for name in ["../escape", "", "a/b", "a\\b", ".", "#1"] {
            assert!(second.name_version(name).is_err(), "{name}");
        }
    }

    #[test]
    fn an_agent_request_leaves_the_song_before_and_after_with_the_request() {
        let scratch = Scratch::new("agent-versions");
        let path = scratch.join("Song.auris");
        let mut live = session();
        live.save(&path).unwrap();
        live.add_bus_track("Before");
        live.begin_agent_request("  Add strings  ");
        live.add_bus_track("Strings");
        live.end_agent_request();
        // A request that changed nothing leaves no second version.
        live.begin_agent_request("Just look");
        live.end_agent_request();
        let kept = live.versions().unwrap();
        let described: Vec<_> = kept
            .iter()
            .map(|version| (version.reason, version.author.clone(), version.note.clone()))
            .collect();
        let request = Some("Add strings".to_owned());
        assert_eq!(
            described,
            [
                (Reason::Save, Author::Person, None),
                (Reason::BeforeAgent, Author::Person, request.clone()),
                (Reason::Agent, Author::Agent, request),
            ]
        );
        assert_eq!(kept[2].summary.tracks.added, 1);
        assert_eq!(kept[2].parent, Some(kept[1].id));
    }

    #[test]
    fn multiple_agent_commands_in_one_request_leave_one_before_and_one_after_version() {
        let scratch = Scratch::new("agent-command-versions");
        let path = scratch.join("Song.auris");
        let mut live = session();
        live.save(&path).unwrap();
        // Make an unsaved human edit so `BeforeAgent` differs from `Save`.
        live.add_bus_track("Before");
        live.begin_agent_request("MCP");
        for name in ["Piano", "Bass", "Drums"] {
            let cmd: crate::live_agent::Command = serde_json::from_value(serde_json::json!({
                "action": "add_track",
                "name": name,
                "kind": "instrument"
            }))
            .unwrap();
            live.agent_command_locked(cmd, None, &[]).unwrap();
        }
        live.end_agent_request();

        let kept = live.versions().unwrap();
        let described: Vec<_> = kept
            .iter()
            .map(|version| (version.reason, version.author.clone(), version.note.clone()))
            .collect();
        let note = Some("MCP".to_owned());
        assert_eq!(
            described,
            [
                (Reason::Save, Author::Person, None),
                (Reason::BeforeAgent, Author::Person, note.clone()),
                (Reason::Agent, Author::Agent, note),
            ]
        );
        assert_eq!(kept[2].summary.tracks.added, 3);
    }

    #[test]
    fn save_as_carries_the_history_and_keeps_a_replaced_project_as_a_baseline() {
        let scratch = Scratch::new("save-as-versions");
        let mut first = session();
        first.add_bus_track("Mine");
        first.save_as(&scratch.join("Mine.auris")).unwrap();
        first.name_version("Draft").unwrap();
        let mut other = session();
        other.add_bus_track("Theirs");
        let theirs = other
            .save_as(&scratch.join("Theirs.auris"))
            .unwrap()
            .document;
        other.wait_for_versions();
        std::fs::remove_dir_all(theirs.parent().unwrap().join(crate::versions::DIRECTORY)).unwrap();

        let copy = first.save_as(&scratch.join("Copy.auris")).unwrap().document;
        let carried = first.versions().unwrap();
        assert_eq!(first.path(), Some(copy.as_path()));
        // The copy is the song the draft already holds, so its save adds nothing.
        let references: Vec<_> = carried.iter().map(|version| version.reference()).collect();
        assert_eq!(references, ["#0", "Draft"]);

        // The project replaced had lost its history; no version held it, so it becomes one.
        first
            .save_as_replacing(&scratch.join("Theirs.auris"))
            .unwrap();
        let replaced = first.versions().unwrap();
        let reasons: Vec<_> = replaced.iter().map(|version| version.reason).collect();
        assert_eq!(
            reasons,
            [Reason::Save, Reason::Named, Reason::Baseline, Reason::Save]
        );
        let folder = theirs.parent().unwrap();
        let baseline = crate::versions::load(folder, &replaced[2]).unwrap();
        assert_eq!(baseline.tracks[0].name, "Theirs");
    }

    #[test]
    fn compare_names_the_track_an_edit_added_and_refuses_unknown_versions() {
        use super::*;
        let cancelled = std::sync::atomic::AtomicBool::new(false);
        let mut live = session();
        live.add_bus_track("Original");
        let run = |live: &mut Session, operation| -> Result<serde_json::Value, String> {
            let job = live.begin_agent_checkpoints(operation, None)?;
            let reply = live.continue_agent_checkpoints(job.run(&cancelled)?, &cancelled)?;
            Ok(serde_json::from_str(&reply).unwrap())
        };
        for name in ["Before", "Same"] {
            run(&mut live, CheckpointOperation::Create { name: name.into() }).unwrap();
        }
        let compare = |from: &str, to: Option<&str>| CheckpointOperation::Compare {
            from: from.into(),
            to: to.map(str::to_owned),
        };
        let same = run(&mut live, compare("Before", Some("Same"))).unwrap();
        assert_eq!(same["identical"], true);
        assert_eq!(same["changes"], serde_json::json!({}));
        live.add_bus_track("Strings");
        let project = live.project().clone();
        let report = run(&mut live, compare("#0", None)).unwrap();
        assert_eq!(report["to"], "current");
        assert_eq!(report["identical"], false);
        let tracks = report["changes"]["tracks"].as_array().unwrap();
        assert_eq!(tracks.len(), 1, "{report}");
        assert_eq!(tracks[0]["name"], "Strings");
        assert_eq!(tracks[0]["change"], "added");
        // Comparing only reads.
        assert_eq!(live.project(), &project);
        assert!(run(&mut live, compare("Missing", None)).is_err());
        assert!(run(&mut live, compare("../escape", None)).is_err());
    }

    #[test]
    fn a_version_is_heard_in_the_songs_place_until_the_song_changes() {
        let mut live = session();
        live.add_bus_track("Kept");
        live.name_version("Before").unwrap();
        let later = live.add_bus_track("Later");
        let project = live.project().clone();
        let revision = live.revision();

        assert_eq!(live.audition_version("Before").unwrap(), 0);
        assert_eq!(live.audition(), Some("Before"));
        assert!(
            !live.overview_scopes.contains_key(&later),
            "the graph plays the version"
        );
        // Only the sound changed.
        assert_eq!(live.project(), &project);
        assert_eq!(live.revision(), revision);
        assert!(!live.can_redo());

        assert!(live.end_audition());
        assert!(!live.end_audition());
        assert!(live.overview_scopes.contains_key(&later));

        live.audition_version("Before").unwrap();
        live.add_bus_track("Edit");
        live.poll();
        assert_eq!(live.audition(), None, "an edit ends it");
        assert!(live.overview_scopes.contains_key(&later));
        assert!(live.audition_version("Missing").is_err());
        assert_eq!(live.audition(), None);
    }
}
