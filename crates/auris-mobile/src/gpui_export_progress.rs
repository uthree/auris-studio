use std::{
    sync::{
        Arc,
        atomic::{AtomicBool, AtomicU32, Ordering},
    },
    time::Duration,
};

use auris_i18n::{Key, Language};
use auris_session::{SessionError, prelude::RenderProgress};

use crate::gpui::{Context, Div, div, prelude::*, px};

use super::{PianoRoll, button};

const LANGUAGE: Language = Language::English;

pub(super) struct ExportProgress {
    title: Key,
    cancelled: AtomicBool,
    finished: AtomicBool,
    percent: AtomicU32,
}

impl ExportProgress {
    pub(super) fn new(title: Key) -> Arc<Self> {
        Arc::new(Self {
            title,
            cancelled: AtomicBool::new(false),
            finished: AtomicBool::new(false),
            percent: AtomicU32::new(0),
        })
    }

    pub(super) fn render<T>(
        &self,
        write: impl FnOnce(&mut RenderProgress<'_>) -> Result<T, SessionError>,
    ) -> Result<T, String> {
        let mut report = |fraction: f32| {
            self.percent
                .store((fraction * 100.0).round() as u32, Ordering::Relaxed);
        };
        let result =
            write(&mut RenderProgress::reporting(&mut report).cancelled_by(&self.cancelled));
        self.finished.store(true, Ordering::Relaxed);
        result.map_err(|error| {
            if error.is_cancellation() {
                Key::ExportCancelled.get(LANGUAGE).to_owned()
            } else {
                error.to_string()
            }
        })
    }
}

impl PianoRoll {
    pub(super) fn track_export(&mut self, progress: Arc<ExportProgress>, cx: &mut Context<Self>) {
        self.export_progress = Some(progress.clone());
        let executor = cx.background_executor().clone();
        cx.spawn(async move |view, cx| {
            while !progress.finished.load(Ordering::Relaxed) {
                executor.timer(Duration::from_millis(100)).await;
                if view.update(cx, |_, cx| cx.notify()).is_err() {
                    return;
                }
            }
        })
        .detach();
    }

    pub(super) fn render_export_progress(&self, cx: &Context<Self>) -> Option<Div> {
        let progress = self.export_progress.as_ref()?;
        if progress.finished.load(Ordering::Relaxed) {
            return None;
        }
        let percent = progress.percent.load(Ordering::Relaxed);
        let cancelling = progress.cancelled.load(Ordering::Relaxed);
        let cancel = progress.clone();
        Some(
            div()
                .w_full()
                .flex()
                .flex_col()
                .gap(px(10.))
                .items_center()
                .child(format!("{} {percent}%", progress.title.get(LANGUAGE)))
                .when(cancelling, |panel| {
                    panel.child(Key::ExportCancelling.get(LANGUAGE))
                })
                .when(!cancelling, |panel| {
                    panel.child(button("export-stop", Key::Cancel.get(LANGUAGE)).on_click(
                        cx.listener(move |_, _, _, cx| {
                            cancel.cancelled.store(true, Ordering::Relaxed);
                            cx.notify();
                        }),
                    ))
                }),
        )
    }
}
