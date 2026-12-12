//! Shared Workshop presentation and actions for desktop and touch layouts.
#[cfg(target_os = "android")]
use crate::gpui;
use auris_agent::workshop::{Command, Snapshot};
use auris_i18n::Key;
use auris_session::workshop::Feedback;
use auris_session::{
    AgentPreferences,
    workshop::{Candidate, ThreadInfo},
};
use gpui::{Div, IntoElement, div, prelude::*};

use auris_session::{SongCandidate, WorkshopDraft};
use std::{
    path::{Path, PathBuf},
    sync::Arc,
};

#[derive(Clone)]
pub(super) enum CandidateProject {
    Finished(Arc<SongCandidate>),
    Checkpoint(PathBuf),
}

impl CandidateProject {
    pub(super) fn matches(&self, other: &Self) -> bool {
        match (self, other) {
            (Self::Finished(a), Self::Finished(b)) => Arc::ptr_eq(a, b),
            (Self::Checkpoint(a), Self::Checkpoint(b)) => a == b,
            _ => false,
        }
    }

    pub(super) fn draft(&self) -> Result<WorkshopDraft, auris_session::SessionError> {
        match self {
            Self::Finished(song) => Ok(song.draft()),
            Self::Checkpoint(path) => WorkshopDraft::load(path),
        }
    }

    pub(super) fn save_as(
        &self,
        path: &Path,
    ) -> Result<auris_session::SaveReport, auris_session::SessionError> {
        match self {
            Self::Finished(song) => song.save_as(path),
            Self::Checkpoint(checkpoint) => WorkshopDraft::save_checkpoint_as(checkpoint, path),
        }
    }
}

impl CandidateProject {
    /// A running composer still owns its checkpoint. Only expose stable scores.
    pub(super) fn for_entry(
        snapshot: &Snapshot,
        entry: &Candidate,
        switching: bool,
    ) -> Option<Self> {
        if snapshot.progress.contains_key(&entry.id) || switching {
            return None;
        }
        if entry.ready {
            snapshot
                .candidates
                .get(&entry.id)
                .cloned()
                .map(CandidateProject::Finished)
        } else {
            snapshot
                .checkpoints
                .get(&entry.id)
                .cloned()
                .map(CandidateProject::Checkpoint)
        }
    }

    #[cfg(target_os = "android")]
    pub(super) fn is_current(&self, snapshot: &Snapshot, thread: &str, id: u64) -> bool {
        snapshot.document.thread_id == thread
            && snapshot
                .document
                .rounds
                .iter()
                .flat_map(|r| &r.candidates)
                .find(|entry| entry.id == id)
                .and_then(|entry| Self::for_entry(snapshot, entry, false))
                .is_some_and(|current| self.matches(&current))
    }
}

pub(super) fn attachment_label(path: &Path, reattach: bool, template: &str) -> String {
    let name = path.file_name().unwrap_or_default().to_string_lossy();
    if reattach {
        template.replace("{name}", &name)
    } else {
        name.into_owned()
    }
}

pub(super) fn attachment_row(reference: impl IntoElement, remove: impl IntoElement) -> Div {
    div()
        .flex()
        .min_w_0()
        .max_w_full()
        .child(reference)
        .child(remove)
}

/// Keep the five rating controls together even if the caption must wrap.
pub(super) fn rating_row<E: IntoElement>(
    feedback: Option<&Feedback>,
    caption: impl IntoElement,
    gap: gpui::Pixels,
    mut star: impl FnMut(u8, bool) -> E,
) -> Div {
    let rating = feedback.map_or(0, |f| f.rating.min(5));
    let mut stars = div().flex().items_center().gap(gap).flex_shrink_0();
    for value in 1..=5 {
        stars = stars.child(star(value, value <= rating));
    }
    div()
        .flex()
        .flex_wrap()
        .items_center()
        .gap(gap)
        .child(caption)
        .child(stars)
}

pub(super) fn selection_message(
    doc: &auris_session::workshop::Document,
    candidate: &Candidate,
    template: &str,
) -> String {
    template
        .replace(
            "{label}",
            &doc.candidate_label(candidate.id).unwrap_or_default(),
        )
        .replace("{song}", &candidate.direction.title)
}

pub(super) fn impressions_key(feedback: &Feedback) -> Key {
    if feedback.comment.is_empty() {
        Key::WorkshopWriteImpressions
    } else {
        Key::WorkshopEditImpressions
    }
}

pub(super) fn visible_threads<'a>(
    threads: &'a [ThreadInfo],
    active: Option<&'a str>,
    archived: bool,
) -> impl Iterator<Item = &'a ThreadInfo> {
    threads
        .iter()
        .filter(move |t| !t.archived || archived || Some(t.id.as_str()) == active)
}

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
