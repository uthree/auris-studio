//! Transient singer status shared by both agent composers.
use auris_i18n::{Key, Language};
use std::sync::{
    Arc,
    atomic::{AtomicU8, Ordering},
};

#[derive(Clone, Default)]
pub(super) struct VocalProgress(Arc<AtomicU8>);

impl VocalProgress {
    pub(super) fn update(&self, step: Option<(usize, usize)>) {
        let value = match step {
            None => 1,
            Some((done, total)) => 2 + (done.saturating_mul(100) / total.max(1)).min(100) as u8,
        };
        self.0.store(value, Ordering::Relaxed);
    }

    pub(super) fn label(&self, language: Language) -> Option<String> {
        match self.0.load(Ordering::Relaxed) {
            0 => None,
            1 => Some(Key::SingerLoadingModel.get(language).to_string()),
            n => Some(format!("{} {}%", Key::TakeRendering.get(language), n - 2)),
        }
    }
}
