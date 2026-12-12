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
