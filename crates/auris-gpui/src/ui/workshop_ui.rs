//! Shared Workshop presentation and actions for desktop and touch layouts.
use auris_agent::workshop::{Command, Snapshot};
use auris_i18n::Key;
use auris_session::{
    AgentPreferences,
    workshop::{Candidate, ThreadInfo},
};

pub(super) fn thread_title(thread: &ThreadInfo, fallback: &str) -> String {
    if thread.title.is_empty() {
        fallback.to_owned()
    } else {
        thread.title.clone()
    }
}

pub(super) fn stage_key(stage: &str) -> Key {
    match stage {
        "harmony" => Key::WorkshopHarmonyProgress,
        "melody" => Key::WorkshopMelodyProgress,
        "compose" => Key::WorkshopComposing,
        "sing" => Key::WorkshopSinging,
        "render" => Key::WorkshopRendering,
        "render_wait" => Key::WorkshopQueued,
        "stopping" => Key::WorkshopStopping,
        "planning" => Key::WorkshopPlanning,
        "recovering" => Key::WorkshopRecovering,
        _ => Key::WorkshopArrangeProgress,
    }
}

#[derive(Clone, Copy)]
pub(super) struct CandidateAction {
    id: u64,
    running: bool,
    ready: bool,
    pub(super) enabled: bool,
}
impl CandidateAction {
    pub(super) fn new(snapshot: &Snapshot, candidate: &Candidate) -> Self {
        let running = snapshot.progress.contains_key(&candidate.id);
        Self {
            id: candidate.id,
            running,
            ready: candidate.ready,
            enabled: running || (!snapshot.planning && snapshot.progress.len() < 3),
        }
    }
    pub(super) fn key(self) -> Key {
        if self.running {
            Key::WorkshopCancel
        } else if self.ready {
            Key::WorkshopRetry
        } else {
            Key::WorkshopRecover
        }
    }
    pub(super) fn command(self, prefs: AgentPreferences) -> Command {
        if self.running {
            Command::Stop(Some(self.id))
        } else if self.ready {
            Command::Retry(self.id, Box::new(prefs))
        } else {
            Command::Recover(self.id, Box::new(prefs))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn workshop_action_preserves_candidate_and_recovery_mode() {
        for (running, ready) in [(true, false), (true, true), (false, false), (false, true)] {
            let action = CandidateAction {
                id: 73,
                running,
                ready,
                enabled: true,
            };
            match (running, ready, action.command(Default::default())) {
                (true, _, Command::Stop(Some(73))) => {
                    assert!(matches!(action.key(), Key::WorkshopCancel))
                }
                (false, true, Command::Retry(73, _)) => {
                    assert!(matches!(action.key(), Key::WorkshopRetry))
                }
                (false, false, Command::Recover(73, _)) => {
                    assert!(matches!(action.key(), Key::WorkshopRecover))
                }
                _ => panic!("wrong action for candidate"),
            }
        }
    }
}
