//! Track header warnings for instruments limited to semitone playback.
use auris_session::prelude::{Session, TrackId};

/// One cache per document. Querying hosted instruments is too expensive for every repaint.
#[derive(Default)]
pub(crate) struct UntunedTracks {
    revision: Option<u64>,
    tracks: Vec<TrackId>,
}

impl UntunedTracks {
    /// Refresh before borrowing tracks for layout.
    pub(crate) fn refresh(&mut self, session: &mut Session) -> &[TrackId] {
        self.update(session.revision(), || session.tracks_playing_untuned())
    }

    fn update(&mut self, revision: u64, query: impl FnOnce() -> Vec<TrackId>) -> &[TrackId] {
        if self.revision != Some(revision) {
            self.tracks = query();
            self.revision = Some(revision);
        }
        &self.tracks
    }

    /// Only report warnings calculated for this revision.
    pub(crate) fn contains(&self, revision: u64, track: TrackId) -> bool {
        self.revision == Some(revision) && self.tracks.contains(&track)
    }
}

#[test]
fn repaint_reuses_warnings_and_edits_invalidate_them() {
    let mut cache = UntunedTracks::default();
    let id = TrackId(4);
    cache.update(0, || vec![id]);
    assert!(cache.contains(0, id));
    assert!(!cache.contains(0, TrackId(5)));
    assert_eq!(cache.update(0, || unreachable!()), &[id]);
    assert!(!cache.contains(1, id));
    assert!(cache.update(1, Vec::new).is_empty());
    assert!(!cache.contains(1, id));
    assert_eq!(cache.update(0, || vec![id]), &[id]);
}
