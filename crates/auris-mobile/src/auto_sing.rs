//! Per-track opt-in. A failed attempt must not repeat on every repaint.
use auris_session::prelude::TrackId;

#[derive(Default)]
pub(super) struct AutoSing {
    selected: Option<TrackId>,
    attempted: Option<u64>,
}

impl AutoSing {
    pub(super) fn enabled(&self, track: TrackId) -> bool {
        self.selected == Some(track)
    }

    pub(super) fn toggle(&mut self, track: TrackId) {
        self.selected = (!self.enabled(track)).then_some(track);
        self.attempted = None;
    }

    pub(super) fn pending(&self, track: TrackId, revision: u64) -> bool {
        self.enabled(track) && self.attempted != Some(revision)
    }

    pub(super) fn claim(&mut self, track: TrackId, captured: u64, current: u64) -> bool {
        if captured != current || !self.pending(track, current) {
            return false;
        }
        self.attempted = Some(current);
        true
    }
}

#[test]
fn a_new_edit_supersedes_the_timer_and_failure_waits_for_another_edit() {
    let mut state = AutoSing::default();
    let track = TrackId(1);
    assert!(!state.pending(track, 1));
    state.toggle(track);
    assert!(!state.claim(track, 1, 2));
    assert!(!state.claim(TrackId(2), 2, 2));
    assert!(state.claim(track, 2, 2));
    assert!(!state.claim(track, 2, 2));
    assert!(state.pending(track, 3));
    state.toggle(track);
    assert!(!state.claim(track, 3, 3));
}
