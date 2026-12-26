//! Project ownership of range measurements survives closing the voice finder.
use auris_session::voice_timbres::VoiceMapControl;
use std::sync::Arc;

#[derive(Default)]
pub(crate) struct RangeWorker(Option<Arc<VoiceMapControl>>);

impl RangeWorker {
    // A cancelled worker may still be finishing the current vowel.
    pub(crate) fn active(&self) -> Option<&VoiceMapControl> {
        self.0.as_deref()
    }

    pub(crate) fn begin(&mut self) -> Option<Arc<VoiceMapControl>> {
        if self.0.is_some() {
            return None;
        }
        let control = Arc::new(VoiceMapControl::default());
        self.0 = Some(control.clone());
        Some(control)
    }

    pub(crate) fn reset(&mut self) {
        if let Some(control) = self.0.take() {
            control.cancel();
        }
    }

    /// Accept partial results once, only in the session that started the scan.
    pub(crate) fn finish<T>(
        &mut self,
        control: &Arc<VoiceMapControl>,
        keep: impl FnOnce() -> T,
    ) -> Option<T> {
        self.0
            .take_if(|current| Arc::ptr_eq(current, control))
            .map(|_| keep())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn switching_projects_rejects_a_late_result_without_releasing_the_new_worker() {
        let mut worker = RangeWorker::default();
        let old = worker.begin().unwrap();
        worker.reset();
        assert!(old.is_cancelled());
        assert!(worker.active().is_none());
        let new = worker.begin().unwrap();
        assert_eq!(
            worker.finish(&old, || panic!("old result reached the new session")),
            None::<()>
        );
        assert!(!worker.active().unwrap().is_cancelled());
        assert!(worker.begin().is_none());
        assert_eq!(worker.finish(&new, || 2), Some(2));
    }

    #[test]
    fn reopening_during_cancellation_waits_for_partial_results_exactly_once() {
        let mut worker = RangeWorker::default();
        let scan = worker.begin().unwrap();
        scan.cancel();
        assert!(worker.active().unwrap().is_cancelled());
        assert!(worker.begin().is_none());
        assert_eq!(worker.finish(&scan, || 1), Some(1));
        assert_eq!(worker.finish(&scan, || 2), None);
        assert!(worker.active().is_none());
        assert!(worker.begin().is_some());
    }
}
