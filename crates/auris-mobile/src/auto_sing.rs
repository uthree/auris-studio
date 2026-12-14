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

    pub(super) fn claim(&mut self, track: TrackId, captured: u64, current: u64) -> bool {
        if captured != current
            || !self.enabled(track)
            || self.queue.contains(&(track, Some(current)))
        {
            return false;
        }
        self.disable(track);
        self.queue.push_back((track, Some(current)));
        true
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
    assert!(state.claim(lead, 1, 1));
    assert_eq!(state.next(2, |_| true, |_| false), Some(harmony));
    state.disable(harmony);
    assert!(!state.claim(harmony, 2, 2));
    assert_eq!(state.next(2, |_| true, |_| false), Some(backing));
    assert!(state.claim(backing, 2, 2));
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
    assert!(!state.claim(track, 1, 2));
    assert!(!state.claim(TrackId(2), 2, 2));
    assert!(state.claim(track, 2, 2));
    assert!(!state.claim(track, 2, 2));
    assert!(state.next(3, |_| true, |_| false) == Some(track));
    state.toggle(track);
    assert!(!state.claim(track, 3, 3));
}
