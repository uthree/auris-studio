//! Android media routing observations used by the two calibration panels.
#[derive(Default)]
pub(super) struct MusicRoute {
    last_known: Option<i64>,
    pub(super) bluetooth: Option<bool>,
}

impl MusicRoute {
    /// Ignore transient query failures when comparing the devices before and after a change.
    pub(super) fn observe(&mut self, route: i64) -> bool {
        self.bluetooth = (route != 0).then_some(route & 1 != 0);
        if route == 0 {
            return false;
        }
        self.last_known
            .replace(route)
            .is_some_and(|old| old != route)
    }
}

#[test]
fn music_route_tracks_replacements_without_guessing_when_unknown() {
    let mut state = MusicRoute::default();
    assert!(!state.observe(0));
    assert_eq!(state.bluetooth, None);
    assert!(!state.observe(6));
    assert_eq!(state.bluetooth, Some(false));
    assert!(!state.observe(6));
    assert!(!state.observe(0));
    assert_eq!(state.bluetooth, None);
    assert!(state.observe(7));
    assert_eq!(state.bluetooth, Some(true));
    assert!(state.observe(9));
    assert!(state.observe(6));
    assert_eq!(state.bluetooth, Some(false));
}
