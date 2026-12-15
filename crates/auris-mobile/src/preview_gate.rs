//! One voice worker at a time, with at most one audible response per tap.
use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
};

#[derive(Default)]
pub(crate) struct PreviewGate {
    pending: Option<Arc<AtomicBool>>,
    fallback: bool,
}

impl PreviewGate {
    pub(crate) fn begin(&mut self) -> Option<Arc<AtomicBool>> {
        if self.pending.is_some() {
            return None;
        }
        let flag = Arc::new(AtomicBool::new(false));
        self.pending = Some(flag.clone());
        self.fallback = false;
        Some(flag)
    }

    pub(crate) fn cancel(&self) {
        if let Some(flag) = &self.pending {
            flag.store(true, Ordering::Relaxed);
        }
    }

    fn owns(&self, flag: &Arc<AtomicBool>) -> bool {
        self.pending
            .as_ref()
            .is_some_and(|current| Arc::ptr_eq(current, flag))
    }

    pub(crate) fn fallback(&mut self, flag: &Arc<AtomicBool>) -> bool {
        if !self.owns(flag) || flag.load(Ordering::Relaxed) || self.fallback {
            return false;
        }
        self.fallback = true;
        true
    }

    /// None discards a stale result. False warms the cache without playing twice.
    pub(crate) fn finish(&mut self, flag: &Arc<AtomicBool>) -> Option<bool> {
        if !self.owns(flag) {
            return None;
        }
        self.pending = None;
        (!flag.load(Ordering::Relaxed)).then_some(!self.fallback)
    }

    pub(crate) fn busy(&self) -> bool {
        self.pending.is_some()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cold_voice_warms_once_and_old_timers_cannot_sound_again() {
        let mut gate = PreviewGate::default();
        let first = gate.begin().unwrap();
        assert!(gate.fallback(&first));
        assert!(!gate.fallback(&first));
        assert_eq!(gate.finish(&first), Some(false));
        let next = gate.begin().unwrap();
        assert!(!gate.fallback(&first));
        assert_eq!(gate.finish(&first), None);
        assert_eq!(gate.finish(&next), Some(true));
        assert!(!gate.fallback(&next));
    }

    #[test]
    fn cancelled_inference_blocks_another_load_but_never_plays() {
        let mut gate = PreviewGate::default();
        let pending = gate.begin().unwrap();
        gate.cancel();
        assert!(gate.busy());
        assert!(gate.begin().is_none());
        assert!(!gate.fallback(&pending));
        assert_eq!(gate.finish(&pending), None);
        assert!(!gate.busy());
    }
}
