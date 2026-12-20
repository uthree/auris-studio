use crate::gpui_roll::palette;
use crate::gpui_roll::ui_language;
use std::{
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    time::Duration,
};

use auris_i18n::Key;
use auris_session::{AnalysisControl, ChordAnalysisReport, ChordState, prelude::ClipId};

use crate::{
    editor::Editor,
    gpui::{Context, Div, Stateful, div, prelude::*, px, rgb},
};

use super::{
    Panel, PianoRoll, button,
    music_analysis_ui::{
        MusicAnalysisOutcome, MusicAnalysisViewState, PREVIEW_LIMIT, analysis_status,
        music_analysis_view_state, scored_candidate, segment_heading,
    },
};

/// One conversion from a selected audio clip.
#[derive(Default)]
pub(super) struct HumAnalysis {
    worker: Option<Arc<AtomicBool>>,
}

impl HumAnalysis {
    pub(super) fn cancel(&mut self) {
        if let Some(worker) = self.worker.take() {
            worker.store(true, Ordering::Relaxed);
        }
    }
}

pub(super) fn analysis_button(cx: &Context<PianoRoll>) -> Stateful<Div> {
    button("music-analysis", Key::AnalysisTitle.get(ui_language()))
        .on_click(cx.listener(|view, _, _, cx| view.show_panel(Panel::Analysis, cx)))
}

impl PianoRoll {
    pub(super) fn analyze_written_chords(&mut self, selected: bool, cx: &mut Context<Self>) {
        let Ok(editor) = &self.editor else { return };
        let track = selected.then(|| editor.track());
        let job = match editor.session().written_chord_analysis_job(track) {
            Ok(job) => job,
            Err(error) => {
                self.chord_analysis.fail(error.to_string());
                cx.notify();
                return;
            }
        };
        let (generation, control) = self.chord_analysis.start();
        cx.notify();
        cx.spawn(async move |view, cx| {
            let result = cx
                .background_executor()
                .spawn(async move { job.run(&control) })
                .await;
            let _ = view.update(cx, |view, cx| {
                if !view.chord_analysis.finish(generation) {
                    return;
                }
                match result {
                    Ok(report) if view.chord_draft_current(&report) => {
                        view.chord_analysis.report = Some(report);
                    }
                    Ok(_) => view.chord_analysis.stale(),
                    Err(error) => view.chord_analysis.fail(error.to_string()),
                }
                cx.notify();
            });
        })
        .detach();
        cx.spawn(async move |view, cx| {
            loop {
                cx.background_executor()
                    .timer(Duration::from_millis(150))
                    .await;
                let active = view
                    .update(cx, |view, cx| {
                        let active = view.chord_analysis.generation == generation
                            && view.chord_analysis.control.is_some();
                        if active && view.panel == Panel::Analysis {
                            cx.notify();
                        }
                        active
                    })
                    .unwrap_or(false);
                if !active {
                    break;
                }
            }
        })
        .detach();
    }

    fn chord_draft_current(&self, report: &ChordAnalysisReport) -> bool {
        self.editor
            .as_ref()
            .is_ok_and(|editor| editor.session().chord_analysis_is_current(report))
    }

    fn apply_chord_draft(&mut self, choice: Option<(usize, usize)>, cx: &mut Context<Self>) {
        let Some(report) = self.chord_analysis.report.take() else {
            return;
        };
        if let Ok(editor) = &mut self.editor {
            match editor.apply_chord_draft(&report, choice) {
                Ok(()) => {
                    self.chord_analysis.clear();
                    self.message = Some(Key::AnalysisApplyChords.get(ui_language()).into());
                }
                Err(error) => self.chord_analysis.fail(error.to_string()),
            }
        }
        cx.notify();
    }

    fn transcribe_hum(&mut self, clip: ClipId, cx: &mut Context<Self>) {
        let Ok(editor) = &self.editor else { return };
        let job = match editor.session().audio_analysis_job(clip) {
            Ok(job) => job,
            Err(error) => {
                self.message = Some(error.to_string().into());
                cx.notify();
                return;
            }
        };
        let name = editor
            .project()
            .audio_clip(clip)
            .map_or("", |clip| &clip.name);
        let name = Key::HumNotesTrackName
            .get(ui_language())
            .replace("{name}", name);
        self.hum_analysis.cancel();
        let worker = Arc::new(AtomicBool::new(false));
        let control = AnalysisControl::cancelled_by(Arc::clone(&worker));
        self.hum_analysis.worker = Some(Arc::clone(&worker));
        self.message = Some(Key::HumToNotesRunning.get(ui_language()).into());
        cx.notify();
        cx.spawn(async move |view, cx| {
            let result = cx
                .background_executor()
                .spawn(async move { job.run_hum(&control) })
                .await;
            let _ = view.update(cx, |view, cx| {
                if !view
                    .hum_analysis
                    .worker
                    .as_ref()
                    .is_some_and(|current| Arc::ptr_eq(current, &worker))
                {
                    return;
                }
                view.hum_analysis.worker = None;
                let Ok(editor) = &mut view.editor else { return };
                let added = result
                    .map_err(|error| error.to_string())
                    .and_then(|report| {
                        let count = report.notes.len();
                        editor
                            .import_hum_notes(&report, &name)
                            .map_err(|error| error.to_string())?;
                        Ok(count)
                    });
                match added {
                    Ok(count) => {
                        if view.panel == Panel::Analysis {
                            view.show_panel(Panel::Arrangement, cx);
                        }
                        view.message = Some(
                            Key::HumToNotesDone
                                .get(ui_language())
                                .replace("{count}", &count.to_string())
                                .into(),
                        );
                    }
                    Err(error) => view.message = Some(error.into()),
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub(super) fn render_music_analysis(&self, cx: &Context<Self>) -> Div {
        let back = self.graph_mixer_back(Panel::Arrangement);
        let editor = self.editor.as_ref().ok();
        let note_track = editor
            .and_then(|editor| editor.project().track(editor.track()))
            .is_some_and(|track| !track.kind.is_drum() && track.kind.note_clips().is_some());
        let audio_clip = editor.and_then(Editor::selected_audio_clip);
        let analysis = &self.chord_analysis;
        let state = music_analysis_view_state(
            analysis.control.is_some(),
            analysis.report.is_some(),
            analysis
                .report
                .as_ref()
                .is_none_or(|report| self.chord_draft_current(report)),
            &analysis.outcome,
        );
        let status = analysis_status(
            ui_language(),
            state,
            analysis
                .control
                .as_ref()
                .map_or(0., AnalysisControl::progress),
        );
        let running = analysis.control.is_some();
        let controls = div()
            .flex()
            .flex_wrap()
            .gap(px(6.))
            .child(
                button("music-all", Key::MenuAnalyzeAllChords.get(ui_language()))
                    .on_click(cx.listener(|view, _, _, cx| view.analyze_written_chords(false, cx))),
            )
            .when(note_track, |controls| {
                controls.child(
                    button("music-selected", Key::MenuAnalyzeChords.get(ui_language())).on_click(
                        cx.listener(|view, _, _, cx| view.analyze_written_chords(true, cx)),
                    ),
                )
            })
            .when(running, |controls| {
                controls.child(
                    button("music-cancel", Key::AnalysisCancel.get(ui_language())).on_click(
                        cx.listener(|view, _, _, cx| {
                            view.chord_analysis.cancel_requested();
                            cx.notify();
                        }),
                    ),
                )
            });
        let mut body = div()
            .id("music-analysis-scroll")
            .flex_1()
            .min_h_0()
            .overflow_y_scroll()
            .flex()
            .flex_col()
            .gap(px(8.))
            .child(status);
        if let MusicAnalysisOutcome::Failed(detail) = &analysis.outcome {
            body = body.child(
                div()
                    .text_color(rgb(palette().warning))
                    .child(detail.clone()),
            );
        }
        body = body.child(controls);
        if self.hum_analysis.worker.is_some() {
            body = body.child(
                button("hum-cancel", Key::AnalysisCancel.get(ui_language())).on_click(cx.listener(
                    |view, _, _, cx| {
                        view.hum_analysis.cancel();
                        view.message = Some(Key::AnalysisCancelled.get(ui_language()).into());
                        cx.notify();
                    },
                )),
            );
        } else if let Some((id, name)) = audio_clip {
            body = body.child(
                div()
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .gap(px(6.))
                    .child(
                        button("hum-to-notes", Key::MenuHumToNotes.get(ui_language())).on_click(
                            cx.listener(move |view, _, _, cx| view.transcribe_hum(id, cx)),
                        ),
                    )
                    .child(name.to_owned()),
            );
        }
        body = body.children(self.message.clone());
        if state == MusicAnalysisViewState::Ready
            && let Some(report) = &analysis.report
        {
            body = body.child(render_chord_draft(report, cx));
        }
        if let Some(drums) = self.drum_analysis_rows(cx) {
            body = body.child(drums);
        }
        div()
            .flex_1()
            .min_h_0()
            .flex()
            .flex_col()
            .gap(px(8.))
            .child(
                div()
                    .flex()
                    .flex_none()
                    .items_center()
                    .justify_between()
                    .child(Key::AnalysisTitle.get(ui_language()))
                    .child(
                        button("music-analysis-close", Key::Close.get(ui_language()))
                            .on_click(cx.listener(move |view, _, _, cx| view.show_panel(back, cx))),
                    ),
            )
            .child(body)
    }
}

fn render_chord_draft(report: &ChordAnalysisReport, cx: &Context<PianoRoll>) -> Div {
    div()
        .flex()
        .flex_col()
        .gap(px(8.))
        .child(
            button("music-apply", Key::AnalysisApplyChords.get(ui_language()))
                .on_click(cx.listener(|view, _, _, cx| view.apply_chord_draft(None, cx))),
        )
        .child(Key::AnalysisScores.get(ui_language()))
        .child(Key::AnalysisBeatUnits.get(ui_language()))
        .children(
            report
                .segments
                .iter()
                .take(PREVIEW_LIMIT)
                .enumerate()
                .map(|(segment, span)| {
                    let heading =
                        segment_heading(ui_language(), span.start, span.end, span.reading.state);
                    let choices =
                        span.reading
                            .candidates
                            .iter()
                            .enumerate()
                            .map(|(index, candidate)| {
                                let label = scored_candidate(
                                    &candidate.symbol,
                                    Key::AnalysisScoreLabel.get(ui_language()),
                                    candidate.score,
                                );
                                button(("music-candidate", segment * 4 + index), label).on_click(
                                    cx.listener(move |view, _, _, cx| {
                                        view.apply_chord_draft(Some((segment, index)), cx)
                                    }),
                                )
                            });
                    div()
                        .flex()
                        .flex_col()
                        .flex_shrink_0()
                        .gap(px(4.))
                        .child(heading)
                        .children(
                            (span.reading.state == ChordState::NoChord)
                                .then(|| Key::AnalysisNoChord.get(ui_language())),
                        )
                        .child(div().flex().flex_wrap().gap(px(6.)).children(choices))
                }),
        )
        .children(
            (report.segments.len() > PREVIEW_LIMIT)
                .then(|| Key::AnalysisPreviewLimit.get(ui_language())),
        )
}
