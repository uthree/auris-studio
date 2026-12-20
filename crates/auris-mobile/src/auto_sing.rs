//! Per-track opt-in. A failed attempt must not repeat on every repaint.
use auris_session::prelude::TrackId;

#[derive(Default)]
pub(super) struct AutoSing {
    // Move attempted tracks to the back so landing a take (a new revision)
    // cannot starve the other singers.
    queue: std::collections::VecDeque<(TrackId, Option<u64>)>,
}

impl AutoSing {
    pub(super) fn enabled(&self, track: TrackId) -> bool {
        self.queue.iter().any(|(id, _)| *id == track)
    }

    pub(super) fn disable(&mut self, track: TrackId) {
        self.queue.retain(|(id, _)| *id != track);
    }

    pub(super) fn toggle(&mut self, track: TrackId) {
        if self.enabled(track) {
            self.disable(track);
        } else {
            self.queue.push_back((track, None));
        }
    }

    pub(super) fn next(
        &mut self,
        revision: u64,
        exists: impl Fn(TrackId) -> bool,
        blocked: impl Fn(TrackId) -> bool,
    ) -> Option<TrackId> {
        self.queue.retain(|(id, _)| exists(*id));
        self.queue
            .iter()
            .find(|(id, attempted)| *attempted != Some(revision) && !blocked(*id))
            .map(|(id, _)| *id)
    }

    // One debounce per edit. Inspect the rest of the queue in the same pass
    // when the first candidate is already current or cannot be rendered.
    pub(super) fn claim_ready(
        &mut self,
        first: TrackId,
        captured: u64,
        current: u64,
        blocked: impl Fn(TrackId) -> bool,
        mut ready: impl FnMut(TrackId) -> bool,
    ) -> Option<TrackId> {
        if captured != current || !self.enabled(first) {
            return None;
        }
        let mut selected = None;
        for (id, checked) in &mut self.queue {
            if *checked == Some(current) || blocked(*id) {
                continue;
            }
            *checked = Some(current);
            if ready(*id) {
                selected = Some(*id);
                break;
            }
        }
        let track = selected?;
        self.disable(track);
        self.queue.push_back((track, Some(current)));
        Some(track)
    }
}

#[test]
fn queued_singers_rotate_after_landing_and_cancel_independently() {
    let mut state = AutoSing::default();
    let [lead, harmony, backing] = [TrackId(3), TrackId(1), TrackId(2)];
    for id in [lead, harmony, backing] {
        state.toggle(id);
    }
    assert_eq!(state.next(1, |_| true, |id| id == lead), Some(harmony));
    assert_eq!(state.next(1, |_| true, |_| false), Some(lead));
    assert_eq!(
        state.claim_ready(lead, 1, 1, |_| false, |_| true),
        Some(lead)
    );
    assert_eq!(state.next(2, |_| true, |_| false), Some(harmony));
    state.disable(harmony);
    assert_eq!(state.claim_ready(harmony, 2, 2, |_| false, |_| true), None);
    assert_eq!(state.next(2, |_| true, |_| false), Some(backing));
    assert_eq!(
        state.claim_ready(backing, 2, 2, |_| false, |_| true),
        Some(backing)
    );
    assert_eq!(state.next(2, |id| id != lead, |_| false), None);
    assert!(!state.enabled(lead));
    assert_eq!(state.next(3, |_| true, |_| false), Some(backing));
}

#[test]
fn a_new_edit_supersedes_the_timer_and_failure_waits_for_another_edit() {
    let mut state = AutoSing::default();
    let track = TrackId(1);
    assert!(state.next(1, |_| true, |_| false).is_none());
    state.toggle(track);
    assert_eq!(state.claim_ready(track, 1, 2, |_| false, |_| true), None);
    assert_eq!(
        state.claim_ready(TrackId(2), 2, 2, |_| false, |_| true),
        None
    );
    assert_eq!(
        state.claim_ready(track, 2, 2, |_| false, |_| true),
        Some(track)
    );
    assert_eq!(state.claim_ready(track, 2, 2, |_| false, |_| true), None);
    assert!(state.next(3, |_| true, |_| false) == Some(track));
    state.toggle(track);
    assert_eq!(state.claim_ready(track, 3, 3, |_| false, |_| true), None);
}

#[test]
fn one_debounce_skips_current_empty_and_failed_tracks_without_losing_opt_in() {
    let mut state = AutoSing::default();
    let [current, empty, failed, lead, harmony] = [1, 2, 3, 4, 5].map(TrackId);
    for id in [current, empty, failed, lead, harmony] {
        state.toggle(id);
    }
    assert_eq!(
        state.claim_ready(current, 1, 2, |_| false, |_| panic!("obsolete timer")),
        None
    );
    let mut inspected = Vec::new();
    assert_eq!(
        state.claim_ready(
            current,
            2,
            2,
            |id| id == failed,
            |id| {
                inspected.push(id);
                id == lead || id == harmony
            }
        ),
        Some(lead)
    );
    assert_eq!(inspected, [current, empty, lead]);
    assert_eq!(state.next(2, |_| true, |id| id == failed), Some(harmony));
    assert_eq!(
        state.claim_ready(harmony, 2, 2, |id| id == failed, |_| true),
        Some(harmony)
    );
    assert_eq!(state.next(2, |_| true, |id| id == failed), None);
    assert_eq!(state.next(2, |_| true, |_| false), Some(failed));
    assert_eq!(state.next(3, |_| true, |_| false), Some(current));
    assert!(state.enabled(empty));
    assert!(state.enabled(failed));
}
