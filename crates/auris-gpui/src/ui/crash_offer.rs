//! Startup notification shared by desktop and touch windows.
use super::*;
use auris_i18n::{Key, Language};
use auris_session::{diagnostics::CrashReport, issue_report::bounded};

/// The crash report the start screen should offer, once per process and once per report.
///
/// Marked as offered as soon as it is taken, so a report the user dismisses is not offered on
/// every launch after — it stays on disk. Once
/// per process because every project window builds its own view, and the offer belongs to the
/// first.
pub(crate) fn take_crash_offer() -> Option<auris_session::diagnostics::CrashReport> {
    static TAKEN: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
    if TAKEN.swap(true, std::sync::atomic::Ordering::Relaxed) {
        return None;
    }
    let crashes = auris_session::diagnostics::Crashes::default();
    let report = crashes.unseen()?;
    crashes.mark_seen(&report);
    Some(report)
}

pub(super) fn message(report: &CrashReport, language: Language, summary: Div) -> Div {
    div()
        .flex()
        .flex_col()
        .flex_shrink_0()
        .gap(px(6.))
        .child(Key::CrashOffer.get(language))
        .child(summary.child(bounded(report.summary(), 200)))
}
