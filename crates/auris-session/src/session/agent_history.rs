//! Agent ownership of ordinary undo entries, without keeping a transaction open.

use super::*;
use crate::live_agent::HistoryOperation;

pub(super) struct AgentRequest {
    id: u64,
    /// Document revision when the request started (checked on completion to decide whether the
    /// request changed the song and should keep a post-agent version).
    start_revision: u64,
    /// Document revision after the most recent agent step (checked on the next step to detect
    /// intervening human edits).
    revision: u64,
    interrupted: bool,
    /// What the user asked for, kept with the versions on either side of the request.
    note: String,
}

impl Session {
    /// Starts one user request's edit group; the host must finish it on completion or stop.
    /// Playback and ordinary human gestures remain immediate between agent tool calls.
    ///
    /// `request` is what the user asked for, in their words; empty when there are none. A saved
    /// project keeps a version of the song as the request found it, and another as
    /// [`Self::end_agent_request`] leaves it, both carrying the request, so "before the agent
    /// touched it" is always there to compare with or go back to, after the session is gone.
    pub fn begin_agent_request(&mut self, request: &str) {
        self.last_record = None;
        self.agent_request_serial = self.agent_request_serial.wrapping_add(1);
        let request = AgentRequest {
            id: self.agent_request_serial,
            start_revision: self.revision,
            revision: self.revision,
            interrupted: false,
            note: request.trim().to_owned(),
        };
        self.keep_version(
            crate::versions::Author::Person,
            crate::versions::Reason::BeforeAgent,
            &request.note,
        );
        self.agent_request = Some(request);
    }

    /// Finishes the current agent request without recording an empty undo entry.
    ///
    /// A request that changed the song leaves a version of what it made.
    pub fn end_agent_request(&mut self) {
        if let Some(request) = self.agent_request.take()
            && request.start_revision != self.revision
        {
            self.keep_version(
                crate::versions::Author::Agent,
                crate::versions::Reason::Agent,
                &request.note,
            );
        }
        self.last_record = None;
    }

    /// Closes an active agent request without writing a post-agent version (for example when a
    /// human edit or undo intervened before an external MCP edit burst timed out).
    pub fn discard_agent_request(&mut self) {
        self.agent_request = None;
        self.last_record = None;
    }

    /// Run an agent's command under a phase lock, withdrawing it if it changed locked material.
    ///
    /// Withdrawn means gone: the document, the dirty flag and the undo history are as they were
    /// before the call, so neither the screen nor Undo shows an edit the agent was not allowed to
    /// make. The error the agent reads names what changed and the phase that may change it.
    ///
    /// Read-only commands skip the comparison. So does the agent's own undo and redo, which
    /// moves history in a way a history mark cannot put back; the lock is on new
    /// edits, not on stepping through ones already made.
    pub fn agent_command_locked(
        &mut self,
        command: crate::live_agent::Command,
        lock: Option<&crate::phase::Lock>,
        plugin_paths: &[std::path::PathBuf],
    ) -> Result<String, String> {
        // A return to a branch is a new edit like any other, so it stays under the lock.
        let lock = lock.filter(|_| {
            command.is_mutating()
                && !matches!(
                    command,
                    crate::live_agent::Command::History {
                        operation: HistoryOperation::Undo { .. } | HistoryOperation::Redo { .. }
                    }
                )
        });
        self.agent_locked(lock, |session| {
            session.agent_command_with_plugin_paths(command, plugin_paths)
        })
    }

    /// Publish a long job's result under a phase lock, as [`Self::agent_command_locked`] does
    /// for a command: a job that wrote locked material is withdrawn when it publishes.
    ///
    /// A restored checkpoint is exempt for the reason the agent's undo is.
    pub fn continue_agent_job_locked(
        &mut self,
        result: crate::live_agent::AgentResult,
        lock: Option<&crate::phase::Lock>,
        cancelled: &std::sync::atomic::AtomicBool,
    ) -> Result<crate::live_agent::AgentStep, String> {
        let lock = lock.filter(|_| !matches!(result, crate::live_agent::AgentResult::History(_)));
        self.agent_locked(lock, |session| {
            session.continue_agent_job(result, cancelled)
        })
    }

    /// Run `apply`, then withdraw everything it did if it changed what `lock` holds fixed.
    ///
    /// The one place the comparison lives, for commands, job publications and the workshop's
    /// direct vocal steps alike. With no lock it is `apply` and nothing more.
    pub fn agent_locked<T>(
        &mut self,
        lock: Option<&crate::phase::Lock>,
        apply: impl FnOnce(&mut Self) -> Result<T, String>,
    ) -> Result<T, String> {
        let Some(lock) = lock else {
            return apply(self);
        };
        let printed = crate::phase::print(&self.project, lock);
        let before = self.project.clone();
        let dirty = self.dirty;
        let mark = self.history.mark();
        let result = apply(self);
        let changes =
            crate::phase::changes(&printed, &crate::phase::print(&self.project, lock), &before);
        if changes.is_empty() {
            return result;
        }
        self.history.rollback(mark);
        self.restore_history_project(Edit::ExternalChanges, before);
        self.dirty = dirty;
        Err(crate::phase::refusal(lock, &changes))
    }

    pub(crate) fn with_agent_history<T>(
        &mut self,
        apply: impl FnOnce(&mut Self) -> Result<T, String>,
    ) -> Result<T, String> {
        if let Some(request) = &mut self.agent_request {
            self.last_record = None;
            request.interrupted |= request.revision != self.revision;
            self.history.recording_agent = Some(crate::history::AgentGroup {
                id: request.id,
                interrupted: request.interrupted,
            });
        }
        // An open human gesture owns its transaction; an agent must not join or close it.
        if self.transaction.is_some() && self.history.recording_agent.is_some() {
            self.history.recording_agent = None;
            return Err(
                "Finish the human editing gesture before applying an agent operation".into(),
            );
        }
        let result = apply(self);
        self.history.recording_agent = None;
        if self.agent_request.is_some() {
            self.last_record = None;
        }
        if let Some(request) = &mut self.agent_request {
            request.revision = self.revision;
        }
        result
    }

    pub(crate) fn agent_history(&mut self, operation: HistoryOperation) -> Result<String, String> {
        let (redo, group, expected) = match operation {
            HistoryOperation::Read => return Ok(self.agent_history_report()),
            HistoryOperation::Branch {
                id,
                expected_revision,
            } => {
                if expected_revision != self.revision {
                    return Err(
                        "Document changed; read history again before returning to a branch".into(),
                    );
                }
                if !self.restore_undo_branch(id) {
                    return Err("No such branch, or a human gesture owns the document".into());
                }
                return Ok(self.agent_history_report());
            }
            HistoryOperation::Undo {
                group,
                expected_revision,
            } => (false, group, expected_revision),
            HistoryOperation::Redo {
                group,
                expected_revision,
            } => (true, group, expected_revision),
        };
        if expected != self.revision {
            return Err(
                "Document changed; read history again before reversing an agent request".into(),
            );
        }
        if self.transaction.is_some() {
            return Err("A human gesture owns the document".into());
        }
        if self.history.agent_target(redo) != Some(group) {
            return Err("Only the latest uninterrupted agent group can be reversed; human edits are a history boundary".into());
        }
        let applied = if redo { self.redo() } else { self.undo() };
        if applied.is_none() {
            return Err("The history step could not be applied".into());
        }
        Ok(self.agent_history_report())
    }

    fn agent_history_report(&self) -> String {
        let branches: Vec<_> = self
            .history
            .branches()
            .into_iter()
            .take(8)
            .map(|branch| {
                serde_json::json!({"id":branch.id,"steps":branch.steps,
                    "last_edit":format!("{:?}",branch.last_edit),"agent":branch.agent})
            })
            .collect();
        serde_json::json!({"revision":self.revision,"undo":self.history.agent_summary(false),
            "redo":self.history.agent_summary(true),"branches":branches,
            "gesture_open":self.transaction.is_some(),
            "usage":"Use an available_group and this numeric revision to undo/redo one complete user request. Never reconstruct old notes. Only the latest uninterrupted agent group is reversible; human edits are boundaries. Branches are states left behind when an edit followed an undo; returning to one is a new undoable step. History is session-local and does not save the document."}).to_string()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{SessionOptions, live_agent::Command};
    use serde_json::Value;

    fn session() -> (Session, TrackId) {
        let mut session = Session::new(SessionOptions::headless()).unwrap();
        let track = session.add_default_instrument_track("Original").unwrap();
        session.forget_history();
        (session, track)
    }

    fn rename(session: &mut Session, track: TrackId, name: &str) {
        session
            .agent_command(Command::RenameTrack {
                track: track.0,
                name: name.into(),
            })
            .unwrap();
    }

    fn read(session: &mut Session) -> Value {
        serde_json::from_str(&session.agent_history(HistoryOperation::Read).unwrap()).unwrap()
    }

    #[test]
    fn an_undone_take_survives_a_new_edit_and_returning_to_it_is_one_undo_step() {
        let (mut session, track) = session();
        session.rename_track(track, "Take A").unwrap();
        let take_a = session.project().clone();
        session.undo().unwrap();
        session.rename_track(track, "Take B").unwrap();
        let take_b = session.project().clone();
        assert!(!session.can_redo());
        let branches = session.undo_branches();
        assert_eq!(branches.len(), 1);
        assert!(!session.restore_undo_branch(branches[0].id + 1));
        assert!(session.restore_undo_branch(branches[0].id));
        assert_eq!(session.project().tracks, take_a.tracks);
        assert_eq!(session.undo(), Some(Edit::RestoreBranch));
        assert_eq!(session.project(), &take_b);
        // The branch outlives the return being undone.
        assert_eq!(session.undo_branches(), branches);
    }

    #[test]
    fn an_agent_returns_to_a_branch_it_read_at_the_current_revision() {
        let (mut session, track) = session();
        rename(&mut session, track, "Take A");
        session.undo().unwrap();
        rename(&mut session, track, "Take B");
        let history = read(&mut session);
        let branch = &history["branches"][0];
        assert_eq!(branch["steps"], 1);
        let id = branch["id"].as_u64().unwrap();
        let revision = history["revision"].as_u64().unwrap();
        let stale = HistoryOperation::Branch {
            id,
            expected_revision: revision + 1,
        };
        assert!(session.agent_history(stale).is_err());
        session.begin_agent_request("");
        session
            .agent_command(Command::History {
                operation: HistoryOperation::Branch {
                    id,
                    expected_revision: revision,
                },
            })
            .unwrap();
        session.end_agent_request();
        assert_eq!(session.project().track(track).unwrap().name, "Take A");
    }

    #[test]
    fn a_request_is_one_ordinary_undo_step_and_redo_restores_every_edit() {
        let (mut session, track) = session();
        let before = session.project().clone();
        session.begin_agent_request("");
        rename(&mut session, track, "First edit");
        session
            .agent_command(Command::AddTrack {
                name: "Second edit".into(),
                kind: crate::live_agent::TrackKind::Instrument,
            })
            .unwrap();
        session.end_agent_request();
        let after = session.project().clone();
        session.undo().unwrap();
        assert_eq!(session.project(), &before);
        assert!(!session.can_undo());
        session.redo().unwrap();
        assert_eq!(session.project(), &after);
    }

    #[test]
    fn history_reverses_only_the_latest_request_and_does_not_add_its_own_step() {
        let (mut session, track) = session();
        session.begin_agent_request("");
        rename(&mut session, track, "First request");
        session.end_agent_request();
        let first = session.project().clone();
        session.begin_agent_request("");
        rename(&mut session, track, "Second request");
        rename(&mut session, track, "More of second");
        session.end_agent_request();
        let second = session.project().clone();
        let history = read(&mut session);
        let group = history["undo"]["available_group"].as_u64().unwrap();
        session.begin_agent_request("");
        session
            .agent_command(Command::History {
                operation: HistoryOperation::Undo {
                    group,
                    expected_revision: history["revision"].as_u64().unwrap(),
                },
            })
            .unwrap();
        session.end_agent_request();
        assert_eq!(session.project(), &first);
        let history = read(&mut session);
        assert_eq!(history["redo"]["available_group"], group);
        session
            .agent_history(HistoryOperation::Redo {
                group,
                expected_revision: history["revision"].as_u64().unwrap(),
            })
            .unwrap();
        assert_eq!(session.project(), &second);
    }

    #[test]
    fn stale_reversal_and_intervening_human_edits_preserve_the_document() {
        let (mut session, track) = session();
        session.begin_agent_request("");
        rename(&mut session, track, "Agent");
        session.end_agent_request();
        let history = read(&mut session);
        let group = history["undo"]["available_group"].as_u64().unwrap();
        session.add_default_instrument_track("Human").unwrap();
        let before = session.project().clone();
        assert!(
            session
                .agent_history(HistoryOperation::Undo {
                    group,
                    expected_revision: history["revision"].as_u64().unwrap()
                })
                .is_err()
        );
        let current = read(&mut session);
        assert!(current["undo"]["available_group"].is_null());
        assert!(
            session
                .agent_history(HistoryOperation::Undo {
                    group,
                    expected_revision: current["revision"].as_u64().unwrap()
                })
                .is_err()
        );
        assert_eq!(session.project(), &before);
    }

    #[test]
    fn human_edits_between_tools_make_the_entire_request_unavailable_to_the_agent() {
        let (mut session, track) = session();
        session.begin_agent_request("");
        rename(&mut session, track, "Agent before");
        session
            .add_default_instrument_track("Human interruption")
            .unwrap();
        rename(&mut session, track, "Agent after");
        session.end_agent_request();
        let history = read(&mut session);
        assert!(history["undo"]["available_group"].is_null());
        assert_eq!(history["undo"]["entries"][0]["interrupted"], true);
    }

    #[test]
    fn empty_or_cancelled_requests_create_no_step_and_open_gestures_cannot_be_joined() {
        let (mut session, track) = session();
        session.begin_agent_request("");
        read(&mut session);
        session.end_agent_request();
        assert!(!session.can_undo());
        session.begin_transaction(Edit::ExternalChanges);
        session.begin_agent_request("");
        assert!(
            session
                .agent_command(Command::RenameTrack {
                    track: track.0,
                    name: "Rejected".into()
                })
                .is_err()
        );
        session.end_agent_request();
        session.cancel_transaction();
        assert_eq!(session.project().track(track).unwrap().name, "Original");
        assert!(!session.can_undo());
    }
}
