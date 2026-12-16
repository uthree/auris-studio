//! Drum measurement for the Android analysis panel.

use crate::gpui_roll::ui_language;
use std::{
    path::{Path, PathBuf},
    sync::Arc,
    time::{Duration, Instant},
};

use auris_i18n::Key;
use auris_session::prelude::TrackId;
use auris_session::{DrumMapBook, Session};

use crate::{
    editor::{Editor, Result},
    gpui::{Context, Div, Task, div, prelude::*, px, rgb},
};

use super::{Panel, PianoRoll, button, controls::history_controls};

#[path = "../../auris-gpui/src/ui/drums/display.rs"]
mod display;
#[path = "../../auris-gpui/src/ui/drums/state.rs"]
mod state;

use display::{analysis_controls, measured_roles};
use state::{CHECK_INTERVAL, DrumAnalysisState, Outcome};

pub(super) struct DrumAnalysis {
    state: DrumAnalysisState,
    book_path: Option<PathBuf>,
}

impl DrumAnalysis {
    pub(super) fn new(book_path: Option<PathBuf>) -> Self {
        Self {
            state: Default::default(),
            book_path,
        }
    }

    pub(super) fn reset(&mut self) {
        self.state.reset();
    }
}

impl Drop for DrumAnalysis {
    fn drop(&mut self) {
        self.reset();
    }
}

impl PianoRoll {
    pub(super) fn watch_background_analysis(cx: &mut Context<Self>) -> Task<()> {
        let executor = cx.background_executor().clone();
        cx.spawn(async move |view, cx| {
            loop {
                executor.timer(CHECK_INTERVAL).await;
                if view
                    .update(cx, |view, cx| {
                        view.poll_drum_analysis(cx);
                        view.poll_background_check(view.drum_analysis.state.busy(), cx);
                    })
                    .is_err()
                {
                    break;
                }
            }
        })
    }

    pub(super) fn begin_drum_analysis(&mut self, track: TrackId, cx: &mut Context<Self>) {
        if let Ok(editor) = &mut self.editor {
            editor.mixer_session().poll();
            if let Some(source) = editor.session().drum_analysis_source_key(track) {
                let now = Instant::now();
                self.drum_analysis
                    .state
                    .observe_session(editor.session(), now);
                self.drum_analysis.state.retry(track, source, now);
            }
        }
        self.poll_drum_analysis(cx);
        cx.notify();
    }

    fn poll_drum_analysis(&mut self, cx: &mut Context<Self>) {
        if !self.analysis_foreground
            || self.project_browser.open
            || self.is_recording()
            || self.document_transfer.is_some()
            || self.export_progress.is_some()
        {
            return;
        }
        let Ok(editor) = &mut self.editor else { return };
        let state = &mut self.drum_analysis.state;
        let now = Instant::now();
        if state
            .checked_at
            .is_none_or(|checked| now.duration_since(checked) >= CHECK_INTERVAL)
        {
            if editor
                .project()
                .tracks
                .iter()
                .any(|track| track.kind.is_drum())
            {
                // Even a stopped transport must observe hosted instrument edits and preset loads.
                editor.mixer_session().poll();
            }
            state.observe_session(editor.session(), now);
            if self.panel == Panel::Analysis && editor.is_drum() {
                cx.notify();
            }
        }
        let Some(job) = state.start_next(now) else {
            return;
        };
        let request = match editor
            .mixer_session()
            .drum_probe_request(job.track, &Default::default())
        {
            Ok(request) => request,
            Err(error) => {
                state.take_finished(&job.cancel);
                state.finish(job.track, job.source, Outcome::Failed(error.to_string()));
                cx.notify();
                return;
            }
        };
        let cancel = job.cancel;
        cx.notify();
        cx.spawn(async move |view, cx| {
            let control = Arc::clone(&cancel);
            let report = cx
                .background_executor()
                .spawn(async move {
                    auris_session::run_drum_probe_isolated(
                        &request,
                        &control,
                        Duration::from_secs(600),
                    )
                })
                .await;
            let _ = view.update(cx, |view, cx| {
                if let Ok(editor) = &mut view.editor {
                    view.drum_analysis.state.finish_report(
                        editor.mixer_session(),
                        &cancel,
                        report,
                        ui_language(),
                    );
                } else {
                    view.drum_analysis.state.take_finished(&cancel);
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn cancel_drum_analysis(&mut self, track: TrackId, cx: &mut Context<Self>) {
        if let Ok(editor) = &self.editor {
            self.drum_analysis
                .state
                .observe_session(editor.session(), Instant::now());
        }
        self.drum_analysis.state.cancel(track);
        cx.notify();
    }

    fn apply_measured_drums(
        &mut self,
        track: TrackId,
        remap_generated: bool,
        cx: &mut Context<Self>,
    ) {
        let Some(report) = self.drum_analysis.state.report(track) else {
            return;
        };
        let Ok(editor) = &mut self.editor else { return };
        let session = editor.mixer_session();
        let result = session
            .apply_drum_map(report, remap_generated)
            .and_then(|_| {
                if let Some(path) = &self.drum_analysis.book_path {
                    remember_drum_map(session, track, path)?;
                }
                Ok(())
            });
        self.lane_page = None;
        self.message = Some(match result {
            Ok(()) => if remap_generated {
                Key::EditApplyDrumMap
            } else {
                Key::MenuUseDrumMapForGeneration
            }
            .get(ui_language())
            .into(),
            Err(error) => error.to_string().into(),
        });
        cx.notify();
    }

    pub(super) fn edit_drum_source(
        &mut self,
        edit: impl FnOnce(&mut Editor) -> Result<()>,
        cx: &mut Context<Self>,
    ) {
        let path = self.drum_analysis.book_path.clone();
        self.edit(
            move |editor| {
                let before = (
                    editor.track(),
                    editor.session().drum_map_source(editor.track()),
                );
                edit(editor)?;
                let track = editor.track();
                let session = editor.mixer_session();
                let Some(source) = session.drum_map_source(track) else {
                    return Ok(());
                };
                if before.0 != track || before.1.as_ref() != Some(&source) {
                    let map = path
                        .as_deref()
                        .and_then(|path| {
                            DrumMapBook::load_at(path)
                                .map_for(&source)
                                .map(|saved| saved.map.clone())
                        })
                        .or_else(|| session.suggested_drum_map(track));
                    if let Some(map) = map {
                        session.set_drum_source_map(track, map)?;
                    }
                }
                Ok(())
            },
            cx,
        );
    }

    pub(super) fn drum_analysis_rows(&self, cx: &Context<Self>) -> Option<Div> {
        let editor = self
            .editor
            .as_ref()
            .ok()
            .filter(|editor| editor.is_drum())?;
        let track = editor.track();
        let entry = editor.project().track(track)?;
        let state = &self.drum_analysis.state;
        let outcome = state.outcome(track);
        let (status, label, cancel) = analysis_controls(outcome);
        let mut rows =
            div()
                .flex()
                .flex_col()
                .flex_shrink_0()
                .gap(px(6.))
                .child(entry.name.clone())
                .child(
                    div()
                        .text_size(crate::gpui::rems(12. / 16.))
                        .text_color(rgb(0xa5b5cd))
                        .child(status.get(ui_language())),
                )
                .children(match outcome {
                    Some(Outcome::Failed(detail)) => Some(
                        div()
                            .text_size(crate::gpui::rems(12. / 16.))
                            .child(detail.clone()),
                    ),
                    _ => None,
                })
                .child(
                    div()
                        .flex()
                        .flex_wrap()
                        .gap(px(6.))
                        .child(button("drum-measure", label.get(ui_language())).on_click(
                            cx.listener(move |view, _, _, cx| {
                                if cancel {
                                    view.cancel_drum_analysis(track, cx);
                                } else {
                                    view.begin_drum_analysis(track, cx);
                                }
                            }),
                        ))
                        .child(history_controls(cx)),
                );
        if let Some(report) = state.report(track) {
            rows = rows
                .child(
                    button(
                        "drum-apply-future",
                        Key::MenuUseDrumMapForGeneration.get(ui_language()),
                    )
                    .on_click(cx.listener(move |view, _, _, cx| {
                        view.apply_measured_drums(track, false, cx)
                    })),
                )
                .children((!report.proposed_map.voices.is_empty()).then(|| {
                    button("drum-apply", Key::MenuApplyDrumMap.get(ui_language())).on_click(
                        cx.listener(move |view, _, _, cx| {
                            view.apply_measured_drums(track, true, cx)
                        }),
                    )
                }))
                .children(measured_roles(report, ui_language()).map(|(role, detail)| {
                    div()
                        .flex()
                        .flex_col()
                        .flex_shrink_0()
                        .text_size(crate::gpui::rems(12. / 16.))
                        .text_color(rgb(0xa5b5cd))
                        .child(role.get(ui_language()))
                        .child(detail)
                }));
        }
        Some(rows)
    }
}

fn remember_drum_map(
    session: &Session,
    track: TrackId,
    path: &Path,
) -> std::result::Result<(), auris_session::SessionError> {
    if let (Some(entry), Some(source), Some(map)) = (
        session.project().track(track),
        session.drum_map_source(track),
        session.drum_assignments(track),
    ) {
        DrumMapBook::keep_saved_at(path, &entry.name, source, map)?;
    }
    Ok(())
}
