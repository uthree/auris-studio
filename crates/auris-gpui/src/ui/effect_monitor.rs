//! Poll an effect only while its editor is visible. Ignore frames from previous visits.
use auris_session::{
    ResonanceFrame,
    prelude::{EffectSlotId, Session},
};
use std::time::{Duration, Instant};

/// How long an effect may publish nothing before the last thing it published is not what it is
/// doing any more. It publishes thirty times a second, and a graph being rebuilt around it is
/// quiet for less than this.
const STILL: Duration = Duration::from_millis(500);

#[derive(Debug, Default)]
pub(crate) struct EffectMonitor {
    slot: Option<EffectSlotId>,
    /// What it is doing now, or `None` while nothing is running it.
    pub(crate) frame: Option<ResonanceFrame>,
    /// How many frames it had published when last looked at.
    published: u32,
    /// When it was last found to have published another.
    pub(super) heard: Option<Instant>,
}

impl EffectMonitor {
    pub(crate) fn watching(&self) -> bool {
        self.slot.is_some()
    }

    pub(crate) fn poll(
        &mut self,
        session: &mut Session,
        effect: Option<(EffectSlotId, bool)>,
        changed_picture: bool,
    ) {
        let slot = effect.map(|(slot, _)| slot);
        if slot.is_none() && !self.watching() {
            return;
        }
        let changed = slot != self.slot || changed_picture;
        if changed {
            self.slot = slot;
            session.watch_effect_resonance(slot);
        }
        let Some((slot, enabled)) = effect else {
            if changed {
                self.forget(0);
            }
            return;
        };
        let published = session.effect_resonance_count(slot);
        if changed || !enabled {
            self.forget(published);
        } else {
            self.follow(published, session.effect_resonance(slot), Instant::now());
        }
    }

    /// Takes in how many frames the effect has published by `now`, and the newest of them.
    ///
    /// A frame is what the effect is doing for as long as others keep coming after it. Once none
    /// has come for [`STILL`] nothing runs the effect, and what it was doing when it was last run
    /// is over however loud it was.
    fn follow(&mut self, published: u32, newest: Option<ResonanceFrame>, now: Instant) {
        if published != self.published {
            self.published = published;
            // A rebuilt effect starts counting again, and has nothing to say at first.
            if newest.is_some() {
                self.frame = newest;
                self.heard = Some(now);
            }
        }
        if self
            .heard
            .is_none_or(|heard| now.duration_since(heard) >= STILL)
        {
            self.frame = None;
        }
    }

    /// Lets go of what is shown, and leaves out the frames `published` up to now.
    fn forget(&mut self, published: u32) {
        self.published = published;
        self.frame = None;
        self.heard = None;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    /// A muted track runs none of its effects, and nothing is rebuilt when it is muted.
    #[test]
    fn what_an_effect_did_last_is_over_once_nothing_runs_it() {
        let loud = |input| {
            Some(ResonanceFrame {
                input,
                ..ResonanceFrame::default()
            })
        };
        let start = Instant::now();
        let at = |ms| start + Duration::from_millis(ms);
        let shown = |view: &EffectMonitor| view.frame.map(|frame| frame.input);
        let mut view = EffectMonitor::default();
        view.follow(0, None, at(0));
        assert_eq!(shown(&view), None);
        view.follow(1, loud(0.2), at(33));
        view.follow(2, loud(0.5), at(66));
        assert_eq!(shown(&view), Some(0.5));
        // The graph is rebuilt around it: the count starts again, with nothing to read yet.
        view.follow(0, None, at(100));
        assert_eq!(shown(&view), Some(0.5));
        view.follow(1, loud(0.3), at(133));
        assert_eq!(shown(&view), Some(0.3));
        // Then nothing more comes, and the last of it stays where it was to be read.
        view.follow(1, loud(0.3), at(400));
        assert_eq!(shown(&view), Some(0.3));
        view.follow(1, loud(0.3), at(633));
        assert_eq!(shown(&view), None);
        view.follow(2, loud(0.1), at(700));
        assert_eq!(shown(&view), Some(0.1));
        // What it had published by the time it was switched off is no news afterwards.
        view.forget(2);
        view.follow(2, loud(0.1), at(710));
        assert_eq!(shown(&view), None);
    }
}
