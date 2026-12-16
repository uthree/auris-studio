//! Shared staged mix measurement and reporting for both GPUI editors.
#[cfg(target_os = "android")]
use crate::gpui;
use auris_session::{
    BalanceReport, ComposeBalanceJob, ComposeBalanceStep, Session, SessionError,
    prelude::RenderProgress,
};
use std::sync::{
    Arc,
    atomic::{AtomicBool, AtomicU32, Ordering},
};

pub(crate) fn summary(language: auris_i18n::Language, report: &BalanceReport) -> String {
    let parts = report.tracks.len();
    let lufs = report.now_lufs.unwrap_or(auris_session::TARGET_LUFS);
    let short = report.short_by_db();
    if short >= 1.0 {
        auris_i18n::messages::mix_balanced_short(language, parts, lufs, short)
    } else {
        auris_i18n::messages::mix_balanced(language, parts, lufs)
    }
}

/// Only the editor that started the job may advance it or publish its final edit.
pub(crate) fn balance<T: 'static>(
    cx: &mut gpui::Context<T>,
    mut job: ComposeBalanceJob,
    cancel: Arc<AtomicBool>,
    progress: Arc<AtomicU32>,
    session: impl for<'a> Fn(&'a mut T, &Arc<AtomicBool>) -> Option<&'a mut Session> + 'static,
    finish: impl Fn(&mut T, Result<BalanceReport, SessionError>, &mut gpui::Context<T>) + 'static,
) {
    cx.spawn(async move |view, cx| {
        loop {
            let flag = cancel.clone();
            let meter = progress.clone();
            let measured = cx
                .background_executor()
                .spawn(async move {
                    let mut update =
                        |fraction: f32| meter.store(fraction.to_bits(), Ordering::Relaxed);
                    job.run(&mut RenderProgress::reporting(&mut update).cancelled_by(&flag))
                })
                .await;
            let step = view.update(cx, |view, cx| {
                let live = session(view, &cancel)?;
                let result = measured.and_then(|data| live.continue_composed_balance(data));
                match result {
                    Ok(ComposeBalanceStep::Pending(next)) => return Some(next),
                    Ok(ComposeBalanceStep::Complete(report)) => finish(view, Ok(report), cx),
                    Err(error) => finish(view, Err(error), cx),
                }
                cx.notify();
                None
            });
            let Ok(Some(next)) = step else { break };
            job = next;
        }
    })
    .detach();
}
