//! What the effects are doing, and keeping the ones that follow the song tuned to it.
//!
//! An effect publishes a [`ResonanceFrame`] the way a physical instrument publishes its motion,
//! and the window reads it through here by effect slot. Every built-in effect does but the
//! equaliser, whose picture is its curve over the analyser's spectrum; a hosted plugin has a
//! window of its own.
//!
//! An effect may also be tuned to the song's key and chords, which it was handed as a timeline
//! when the graph was built. Harmony edits deliberately leave the engine alone — nothing else
//! that plays depends on them — so while a graph holds such an effect, [`Session::poll`] notices
//! a changed harmony and rebuilds it, which is the one cost of following the song and is paid
//! only by a project that does.

use auris_core::EffectSlotId;
use auris_core::resonance::{HarmonySpan, HarmonyTimeline, ResonanceFrame};
use auris_engine::RenderGraph;

use super::Session;

impl Session {
    /// Collects the effects' readers out of a freshly built graph, by slot, and remembers the
    /// harmony its followers were tuned to.
    pub(super) fn collect_resonance_monitors(&mut self, graph: &RenderGraph) {
        for monitor in self.resonance_monitors.values() {
            monitor.watch(false);
        }
        let mut monitors = std::collections::HashMap::new();
        for (track, built) in self.project.tracks.iter().zip(graph.tracks()) {
            for (index, slot) in track.mixer.effects.iter().enumerate() {
                if let Some(monitor) = built.strip().effect_resonance_monitor(index) {
                    monitors.insert(slot.id, monitor);
                }
            }
        }
        for (index, slot) in self.project.master.effects.iter().enumerate() {
            if let Some(monitor) = graph.master().effect_resonance_monitor(index) {
                monitors.insert(slot.id, monitor);
            }
        }
        self.resonance_monitors = monitors;
        self.refresh_resonance_watch();
        self.tuned_harmony = graph
            .follows_harmony()
            .then(|| self.project.harmony.clone());
    }

    fn refresh_resonance_watch(&self) {
        for (slot, monitor) in &self.resonance_monitors {
            monitor.watch(Some(*slot) == self.resonance_slot);
        }
    }

    /// Rebuilds the graph when an effect in it follows the harmony and the harmony has moved
    /// since it was tuned. Cheap when nothing follows it: one comparison against `None`.
    pub(super) fn retune_resonators(&mut self) {
        if self
            .tuned_harmony
            .as_ref()
            .is_some_and(|tuned| *tuned != self.project.harmony)
            && self.transaction.is_none()
        {
            self.rebuild_graph();
        }
    }

    /// The song's key and chord at the playhead, as an effect that follows them is tuned.
    pub fn harmony_at_playhead(&self) -> Option<HarmonySpan> {
        let (tempo, rate) = (&self.project.tempo_map, self.sample_rate());
        let now = tempo.ticks_to_samples(self.playhead(), rate).raw();
        HarmonyTimeline::of(&self.project.harmony, tempo, rate)
            .at(now)
            .copied()
    }

    /// Whether the effect in `slot` has something to draw besides its parameters.
    pub fn has_effect_resonance(&self, slot: EffectSlotId) -> bool {
        self.resonance_monitors.contains_key(&slot)
    }

    /// Asks the effect in `slot` to publish what it is doing, and every other one to stop;
    /// `None` stops them all.
    pub fn watch_effect_resonance(&mut self, slot: Option<EffectSlotId>) {
        self.resonance_slot = slot;
        self.refresh_resonance_watch();
    }

    /// The effect in `slot` as it last published itself, without waiting for the audio thread.
    /// `None` before its first frame, and for a slot with nothing to draw.
    ///
    /// The last thing it published is not always what it is doing now: an effect nothing runs —
    /// bypassed, or on a muted track — leaves its last frame standing.
    /// [`Self::effect_resonance_count`] is what tells the two apart.
    pub fn effect_resonance(&self, slot: EffectSlotId) -> Option<ResonanceFrame> {
        self.resonance_monitors.get(&slot)?.read()
    }

    /// How many frames the effect in `slot` has published since the graph it is in was built.
    ///
    /// Only whether the count has moved means anything. While it stands still nothing is running
    /// the effect, however loud the last frame it left behind was; a rebuild starts it again.
    pub fn effect_resonance_count(&self, slot: EffectSlotId) -> u32 {
        self.resonance_monitors
            .get(&slot)
            .map_or(0, |monitor| monitor.published())
    }

    /// Puts a writer of the caller's own in the place of the effect in `slot`, and hands it over.
    ///
    /// A session without an audio device has nobody to run its effects, so what a test publishes
    /// through this is what the session answers for the slot, until the next rebuild gives it the
    /// effect's own reader back.
    #[cfg(any(test, feature = "testkit"))]
    pub fn stand_in_for_effect(
        &mut self,
        slot: EffectSlotId,
    ) -> auris_core::resonance::ResonanceCapture {
        let writer = auris_core::resonance::ResonanceCapture::default();
        self.resonance_monitors.insert(slot, writer.monitor());
        self.refresh_resonance_watch();
        writer
    }

    /// Readers by slot, for tests.
    #[cfg(test)]
    pub(super) fn resonance_monitor(
        &self,
        slot: EffectSlotId,
    ) -> Option<std::sync::Arc<auris_core::resonance::ResonanceMonitor>> {
        self.resonance_monitors.get(&slot).cloned()
    }
}

#[cfg(test)]
mod tests {
    use auris_core::Ticks;

    use crate::session::fixtures::session;

    #[test]
    fn an_effect_on_a_track_is_found_by_its_slot_and_watched_only_while_shown() {
        let mut session = session();
        let track = session.add_default_instrument_track("Lead").unwrap();
        let body = session.add_effect(Some(track), "auris.fx.body").unwrap();
        let reverb = session.add_effect(Some(track), "auris.fx.reverb").unwrap();
        let equalizer = session.add_effect(Some(track), "auris.fx.eq").unwrap();
        assert!(session.has_effect_resonance(body));
        assert!(session.has_effect_resonance(reverb));
        // The one that is drawn over the analyser instead.
        assert!(!session.has_effect_resonance(equalizer));
        let monitor = session.resonance_monitor(body).unwrap();
        assert!(!monitor.is_watched());
        session.watch_effect_resonance(Some(body));
        assert!(monitor.is_watched());
        // A rebuild hands out a fresh reader, and the watch carries over to it.
        let strings = session.add_effect(None, "auris.fx.sympathetic").unwrap();
        assert!(session.has_effect_resonance(strings));
        assert!(!monitor.is_watched());
        assert!(session.resonance_monitor(body).unwrap().is_watched());
        session.watch_effect_resonance(None);
        assert!(!session.resonance_monitor(body).unwrap().is_watched());
    }

    #[test]
    fn a_rebuild_forgets_what_an_effect_last_published() {
        use auris_core::resonance::ResonanceFrame;

        let mut session = session();
        let track = session.add_default_instrument_track("Lead").unwrap();
        let slot = session.add_effect(Some(track), "auris.fx.gate").unwrap();
        session.watch_effect_resonance(Some(slot));
        assert_eq!(session.effect_resonance_count(slot), 0);
        assert!(session.effect_resonance(slot).is_none());

        let mut writer = session.stand_in_for_effect(slot);
        assert!(writer.is_watched());
        for input in [0.25, 0.5] {
            writer.publish(&ResonanceFrame {
                input,
                ..ResonanceFrame::default()
            });
        }
        assert_eq!(session.effect_resonance_count(slot), 2);
        assert_eq!(session.effect_resonance(slot).unwrap().input, 0.5);

        // Bypassing rebuilds the graph, and what was heard before it is not what a bypassed
        // effect is doing.
        session.set_effect_enabled(Some(track), slot, false);
        assert!(session.has_effect_resonance(slot));
        assert_eq!(session.effect_resonance_count(slot), 0);
        assert!(session.effect_resonance(slot).is_none());
        // A slot nobody has is one nothing was ever heard from.
        session.remove_effect(slot);
        assert!(!session.has_effect_resonance(slot));
        assert_eq!(session.effect_resonance_count(slot), 0);
    }

    #[test]
    fn the_harmony_at_the_playhead_is_the_one_a_follower_is_tuned_to() {
        let mut session = session();
        let before = session.harmony_at_playhead().unwrap();
        assert_eq!(before.chord_root, None);
        session
            .stamp_named_progression("axis", Ticks::ZERO, 4)
            .unwrap();
        let chord = session.project.harmony.chord_at(Ticks::ZERO).unwrap();
        let after = session.harmony_at_playhead().unwrap();
        assert_eq!(after.chord_root, Some(chord.root.semitones() as u8));
        assert_ne!(after.chord_classes, 0);
    }

    #[test]
    fn a_harmony_edit_retunes_the_strings_and_leaves_other_projects_alone() {
        let mut session = session();
        let track = session.add_default_instrument_track("Lead").unwrap();
        session.add_effect(Some(track), "auris.fx.reverb").unwrap();
        assert!(session.tuned_harmony.is_none());
        session
            .add_effect(Some(track), "auris.fx.sympathetic")
            .unwrap();
        assert_eq!(
            session.tuned_harmony.as_ref(),
            Some(&session.project.harmony)
        );
        session
            .stamp_named_progression("axis", Ticks::ZERO, 4)
            .unwrap();
        assert_ne!(
            session.tuned_harmony.as_ref(),
            Some(&session.project.harmony)
        );
        session.poll();
        assert_eq!(
            session.tuned_harmony.as_ref(),
            Some(&session.project.harmony)
        );
    }
}
