use crate::gpui_roll::palette;
use crate::gpui_roll::ui_language;
use std::{
    path::Path,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    time::Duration,
};

use auris_i18n::{Key, messages};
use auris_session::{IoError, RecoverySnapshot, Session, SessionError};

use crate::{
    editor::{Editor, Result},
    gpui::{Context, Div, SharedString, Task, div, prelude::*, px, rgb},
    projects::ProjectLibrary,
};

use super::{PianoRoll, button, recovery_ui};

#[derive(Default)]
pub(super) struct Autosave {
    writing: Option<Arc<AtomicBool>>,
    pub(super) error: Option<SharedString>,
}

impl Autosave {
    pub(super) fn reset(&mut self) {
        if let Some(cancel) = self.writing.take() {
            cancel.store(true, Ordering::Relaxed);
        }
        self.error = None;
    }

    fn set_error(&mut self, error: &SessionError, cx: &mut Context<PianoRoll>) {
        let reason = match error {
            SessionError::Io(IoError::Filesystem { source, .. }) => source.kind().to_string(),
            _ => error.to_string(),
        };
        let action = Key::Autosave.get(ui_language()).to_lowercase();
        let message: SharedString = messages::failed(ui_language(), action, reason).into();
        if self.error.as_ref() != Some(&message) {
            eprintln!("Could not autosave: {error}");
            self.error = Some(message);
            cx.notify();
        }
    }
}

#[derive(Clone, Copy, Default, PartialEq, Eq)]
pub(super) enum RecoveryDialog {
    #[default]
    Hidden,
    Snapshot,
    DiscardCurrent,
}

// Android may start a replacement Activity before the old GPUI window
// releases its workspace lease. Notify the replacement to scan again.
static RELEASES: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);

#[derive(Default)]
pub(super) struct Recovery {
    releases: usize,
    snapshots: Vec<RecoverySnapshot>,
    reading: Option<Arc<AtomicBool>>,
    pub(super) dialog: RecoveryDialog,
}

impl Recovery {
    pub(super) fn startup(
        projects: Option<&ProjectLibrary>,
        cx: &Context<PianoRoll>,
    ) -> (Self, Option<String>) {
        let Some(projects) = projects else {
            return (Self::default(), None);
        };
        let releases = RELEASES.load(Ordering::Acquire);
        let directory = projects.recovery_directory();
        let cleanup = Session::begin_recovery_quarantine_cleanup_at(&directory);
        cx.background_executor()
            .spawn(async move {
                if let Err(error) = cleanup.run() {
                    eprintln!("Could not clean up discarded recovery data: {error}");
                }
            })
            .detach();
        match Session::recovery_snapshots_at(&directory) {
            Ok(snapshots) => {
                let dialog = if snapshots.is_empty() {
                    RecoveryDialog::Hidden
                } else {
                    RecoveryDialog::Snapshot
                };
                (
                    Self {
                        releases,
                        snapshots,
                        reading: None,
                        dialog,
                    },
                    None,
                )
            }
            Err(error) => (Self::default(), Some(error.to_string())),
        }
    }

    pub(super) fn reading(&self) -> bool {
        self.reading.is_some()
    }

    pub(super) fn cancel_read(&self) {
        if let Some(cancelled) = &self.reading {
            cancelled.store(true, Ordering::Release);
        }
    }

    pub(super) fn available(&self) -> bool {
        !self.snapshots.is_empty()
    }

    fn remove(&mut self, snapshot: &RecoverySnapshot) {
        self.snapshots.retain(|entry| entry != snapshot);
    }
}

impl PianoRoll {
    pub(super) fn preserve_interrupted_project(&mut self) {
        self.autosave.reset();
        if let Ok(editor) = std::mem::replace(&mut self.editor, Err("Window closed".into())) {
            match editor.close_for_recovery() {
                Ok(false) => return,
                Ok(true) => log::info!("Saved interrupted Android project for recovery"),
                Err(error) => log::error!("Could not save interrupted project: {error}"),
            }
            RELEASES.fetch_add(1, Ordering::Release);
        }
    }

    fn refresh_recovery(&mut self, cx: &mut Context<Self>) {
        let releases = RELEASES.load(Ordering::Acquire);
        if releases == self.recovery.releases
            || !matches!(self.recovery.dialog, RecoveryDialog::Hidden)
        {
            return;
        }
        let Some(projects) = &self.projects else {
            return;
        };
        self.recovery.releases = releases;
        match Session::recovery_snapshots_at(&projects.recovery_directory()) {
            Ok(snapshots) => {
                let new = snapshots
                    .iter()
                    .any(|s| !self.recovery.snapshots.contains(s));
                self.recovery.snapshots = snapshots;
                if new
                    && !self
                        .editor
                        .as_ref()
                        .is_ok_and(|editor| editor.session().is_dirty())
                {
                    self.recovery.dialog = RecoveryDialog::Snapshot;
                }
                cx.notify();
            }
            Err(error) => self.autosave.set_error(&error, cx),
        }
    }

    pub(super) fn watch_autosave(cx: &mut Context<Self>) -> Task<()> {
        let executor = cx.background_executor().clone();
        cx.spawn(async move |view, cx| {
            loop {
                executor.timer(Duration::from_millis(500)).await;
                let Ok(pending) = view.update(cx, |view, cx| {
                    if view.document_transfer.is_some() {
                        return None;
                    }
                    view.refresh_recovery(cx);
                    let editor = view.editor.as_mut().ok()?;
                    match editor.autosave_job() {
                        Ok(Some(job)) => {
                            let cancel = Arc::new(AtomicBool::new(false));
                            view.autosave.writing = Some(Arc::clone(&cancel));
                            Some((job, cancel))
                        }
                        Ok(None) => None,
                        Err(error) => {
                            view.autosave.set_error(&error, cx);
                            None
                        }
                    }
                }) else {
                    break;
                };
                let Some((job, cancel)) = pending else {
                    continue;
                };
                let worker_cancel = Arc::clone(&cancel);
                let result = executor.spawn(async move { job.run(&worker_cancel) }).await;
                let _ = view.update(cx, |view, cx| {
                    if !view
                        .autosave
                        .writing
                        .as_ref()
                        .is_some_and(|writing| Arc::ptr_eq(writing, &cancel))
                    {
                        return;
                    }
                    view.autosave.writing = None;
                    let Ok(editor) = &mut view.editor else { return };
                    let published = result.and_then(|result| {
                        result.map_or(Ok(false), |result| editor.finish_autosave(result, &cancel))
                    });
                    match published {
                        Ok(true) => {
                            if view.autosave.error.take().is_some() {
                                cx.notify();
                            }
                        }
                        Ok(false) => {}
                        Err(error) => view.autosave.set_error(&error, cx),
                    }
                });
            }
        })
    }

    pub(super) fn render_recovery_progress(&mut self, cx: &Context<Self>) -> Option<Div> {
        if self.document_transfer == Some(Key::DiscardRecovery) {
            let frame = self.accessibility.recovery(None, cx);
            return Some(
                div()
                    .relative()
                    .child(frame.status(Key::DiscardRecovery))
                    .child(frame.publish()),
            );
        }
        let cancelled = self.recovery.reading.as_ref()?;
        let lang = ui_language();
        let name = recovery_ui::name(self.recovery.snapshots.first()?, lang);
        let stopping = cancelled.load(Ordering::Acquire);
        let request = Arc::clone(cancelled);
        let frame = self.accessibility.recovery(None, cx);
        Some(
            div()
                .w_full()
                .max_w(px(520.))
                .flex()
                .flex_col()
                .items_center()
                .gap(px(12.))
                .p(px(14.))
                .relative()
                .child(
                    frame
                        .progress(messages::recovering(lang, &name))
                        .w_full()
                        .truncate(),
                )
                .when(stopping, |panel| {
                    panel.child(frame.status(Key::ExportCancelling))
                })
                .when(!stopping, |panel| {
                    let label = Key::Cancel.get(lang);
                    panel.child(super::access::control(
                        Some(&frame),
                        button("cancel-recovery", label),
                        Key::Cancel as usize,
                        label.to_owned(),
                        false,
                        cx,
                        move |_, cx| {
                            request.store(true, Ordering::Release);
                            cx.notify();
                        },
                    ))
                })
                .child(frame.publish()),
        )
    }

    fn recover_project(&mut self, cx: &mut Context<Self>) {
        if self.document_transfer.is_some() {
            return;
        }
        let Some(snapshot) = self.recovery.snapshots.first().cloned() else {
            return;
        };
        self.report_project_operation(cx, |view, cx| {
            let start = std::time::Instant::now();
            view.prepare_project_switch()?;
            let library = view.project_library()?.clone();
            let (fresh, job) = library.prepare_recovery(&snapshot, view.editor.as_ref().ok())?;
            log::info!("Recovery preparation: {} ms, reused_session={}", start.elapsed().as_millis(), fresh.is_none());
            let executor = cx.background_executor().clone();
            let cancelled = Arc::new(AtomicBool::new(false));
            view.recovery.reading = Some(Arc::clone(&cancelled));
            view.document_transfer = Some(Key::Recover);
            cx.spawn(async move |view, cx| {
                let source = snapshot.clone();
                let stop = Arc::clone(&cancelled);
                let (proposed_name, recovered) = executor.spawn(async move {
                    let started = std::time::Instant::now();
                    let name = library.recovery_name(&source);
                    let result = job.run(&stop).map_err(|error| error.to_string());
                    log::info!("Recovery background read: {} ms", started.elapsed().as_millis());
                    (name, result)
                }).await;
                let cleanup = view.update(cx, |view, cx| {
                    let started = std::time::Instant::now();
                    if !view.recovery.reading.as_ref().is_some_and(|active| Arc::ptr_eq(active, &cancelled)) {
                        return None;
                    }
                    view.recovery.reading = None;
                    view.document_transfer = None;
                    // A cancellation can arrive after decoding but before the UI adopts the score.
                    if cancelled.load(Ordering::Acquire) || matches!(recovered, Ok(None)) {
                        view.message = Some(Key::BackgroundCommandCancelled.get(ui_language()).into());
                        cx.notify();
                        return None;
                    }
                    let result: Result<_> = (|| {
                        let recovered = recovered?.ok_or(Key::ErrorRecoveryUnavailable.get(ui_language()))?;
                        Editor::adopt_recovery(&mut view.editor, fresh, recovered, proposed_name)
                    })();
                    match result {
                        Ok((editor, cleanup)) => {
                            view.recovery.remove(&snapshot);
                            let name = recovery_ui::name(&snapshot, ui_language());
                            let message=super::missing_assets::missing_status(editor.missing_assets()).recovered(ui_language(),&name);
                            view.replace_project(Ok(editor));
                            view.close_projects(cx);
                            view.message=Some(message.into());
                            log::info!("Recovery adoption: {} ms", started.elapsed().as_millis());
                            Some(cleanup)
                        }
                        Err(error) => {
                            view.message = Some(error.to_string().into());
                            cx.notify();
                            None
                        }
                    }
                }).ok().flatten();
                if let Some(cleanup) = cleanup {
                    executor.spawn(async move {
                        if let Err(error) = cleanup.run() {
                            eprintln!("Recovered the project but retained its source snapshot: {error}");
                        }
                    }).await;
                }
            }).detach();
            Ok(())
        });
    }

    fn discard_recovery(&mut self, cx: &mut Context<Self>) {
        let Some(snapshot) = self.recovery.snapshots.first().cloned() else {
            return;
        };
        let executor = cx.background_executor().clone();
        self.document_transfer = Some(Key::DiscardRecovery);
        self.message = None;
        cx.notify();
        cx.spawn(async move |view, cx| {
            let job = Session::begin_discard_recovery(&snapshot);
            let discarded = executor
                .spawn(async move {
                    job.run(&AtomicBool::new(false))
                        .map_err(|error| error.to_string())
                })
                .await;
            let _ = view.update(cx, |view, cx| {
                view.document_transfer = None;
                match discarded {
                    Ok(Some(discarded)) => {
                        view.recovery.remove(&discarded);
                        if !view.recovery.available() {
                            view.recovery.dialog = RecoveryDialog::Hidden;
                        }
                    }
                    Ok(None) => {}
                    Err(error) => view.message = Some(error.into()),
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn discard_current_recovery(&mut self, cx: &mut Context<Self>) {
        self.report_project_operation(cx, |view, cx| {
            view.suspend_audio()?;
            let editor = view.project_library()?.startup();
            let message = match &editor {
                Ok(editor) => editor.opening_notice(),
                Err(error) => Some(error.to_string()),
            };
            view.replace_project(editor);
            view.close_projects(cx);
            view.message = message.map(Into::into);
            Ok(())
        });
    }

    pub(super) fn render_recovery(&mut self, cx: &Context<Self>) -> Option<Div> {
        let (title, body, confirm) = match self.recovery.dialog {
            RecoveryDialog::Hidden => return None,
            RecoveryDialog::Snapshot => {
                let snapshot = self.recovery.snapshots.first()?;
                let name = recovery_ui::name(snapshot, ui_language());
                let source = snapshot
                    .source_document()
                    .and_then(Path::file_name)
                    .map(Path::new);
                (
                    messages::recover_title(ui_language(), name),
                    recovery_ui::body(source, ui_language()),
                    Key::Recover,
                )
            }
            RecoveryDialog::DiscardCurrent => (
                Key::DiscardUnsavedProject.get(ui_language()).to_owned(),
                Key::UnsavedBody.get(ui_language()).to_owned(),
                Key::Discard,
            ),
        };
        let dialog = self.recovery.dialog;
        let frame = self.accessibility.recovery(Some(dialog), cx);
        let decision = |id: &'static str, key: Key, primary: bool| {
            let label = key.get(ui_language());
            super::access::control(
                Some(&frame),
                button(id, label).when(primary, |b| b.bg(rgb(palette().selected))),
                key as usize,
                label.to_owned(),
                false,
                cx,
                move |view, cx| {
                    if view.recovery.dialog != dialog || view.document_transfer.is_some() {
                        return;
                    }
                    match (dialog, key) {
                        (_, Key::Cancel) => {
                            view.recovery.dialog = RecoveryDialog::Hidden;
                            view.message = None;
                            cx.notify();
                        }
                        (RecoveryDialog::Snapshot, Key::DiscardRecovery) => {
                            view.discard_recovery(cx)
                        }
                        (RecoveryDialog::Snapshot, Key::Recover) => view.recover_project(cx),
                        (RecoveryDialog::DiscardCurrent, Key::Discard) => {
                            view.discard_current_recovery(cx)
                        }
                        _ => {}
                    }
                },
            )
        };
        Some(
            div()
                .w_full()
                .max_w(px(520.))
                .max_h_full()
                .flex()
                .flex_col()
                .gap(px(12.))
                .rounded_lg()
                .bg(rgb(palette().background))
                .p(px(14.))
                .child(
                    div()
                        .id("recovery-message")
                        .track_scroll(&frame.scroll)
                        .min_h_0()
                        .overflow_y_scroll()
                        .flex()
                        .flex_col()
                        .gap(px(8.))
                        .child(recovery_ui::content(
                            frame.readable(div().text_lg().child(title.clone()), 0, title),
                            div()
                                .flex()
                                .flex_col()
                                .gap(px(8.))
                                .child(frame.readable(div().child(body.clone()), 1, body))
                                .children(self.message.clone().map(|message| {
                                    frame.message(
                                        div().id("recovery-error").child(message.clone()),
                                        message.to_string(),
                                    )
                                })),
                        )),
                )
                .child(
                    div()
                        .flex()
                        .flex_none()
                        .flex_wrap()
                        .justify_end()
                        .gap(px(6.))
                        .child(decision("recovery-cancel", Key::Cancel, false))
                        .when(dialog == RecoveryDialog::Snapshot, |footer| {
                            footer.child(decision("recovery-discard", Key::DiscardRecovery, false))
                        })
                        .child(decision("recovery-confirm", confirm, true)),
                )
                .relative()
                .child(frame.publish()),
        )
    }
}
