//! A wrapping touch layout for desktop score diagnostics.
use super::{
    Panel, PianoRoll, button, controls::history_controls, problems_ui::Problems, ui_language,
};
use crate::gpui::{Context, Div, Stateful, div, prelude::*, px, rgb};
use crate::gpui_roll::palette;
use auris_i18n::Key;
use auris_session::lint::{LintSuppression, Severity};

fn t(key: Key) -> &'static str {
    key.get(ui_language())
}

pub(super) fn open_button(cx: &Context<PianoRoll>) -> Stateful<Div> {
    button("open-problems", Panel::Problems.label())
        .on_click(cx.listener(|view, _, _, cx| view.show_panel(Panel::Problems, cx)))
}

impl PianoRoll {
    #[cfg(target_os = "android")]
    fn prompt_ignore_reason(&mut self, rule: LintSuppression, cx: &mut Context<Self>) {
        let Ok(editor) = &self.editor else { return };
        let document = editor.document().to_owned();
        let revision = editor.session().revision();
        let current = rule.reason.clone();
        self.request_editor_text(
            t(Key::ProblemsWriteReason),
            &current,
            move |editor, reason| {
                if editor.document() != document {
                    return Err(t(Key::ErrorLintStale).into());
                }
                editor.change_ignore_reason(revision, &rule, reason)
            },
            cx,
        );
    }

    fn set_ignore(
        &mut self,
        revision: u64,
        rule: &LintSuppression,
        ignore: bool,
        cx: &mut Context<Self>,
    ) {
        self.ignore_menu = None;
        let Ok(editor) = &mut self.editor else { return };
        let stale = editor.change_ignore(revision, rule, ignore).is_err();
        self.message = stale.then(|| t(Key::ErrorLintStale).into());
        #[cfg(target_os = "android")]
        if ignore && !stale {
            self.prompt_ignore_reason(rule.clone(), cx);
        }
        cx.notify();
    }

    fn reveal_problem(&mut self, revision: u64, id: &str, cx: &mut Context<Self>) {
        let Ok(editor) = &mut self.editor else { return };
        let (_, report) = editor.score_problems();
        let Some(d) = report
            .find(id)
            .filter(|_| report.revision == revision)
            .cloned()
        else {
            self.message = Some(t(Key::ErrorLintStale).into());
            cx.notify();
            return;
        };
        self.arrangement
            .reveal_bar(editor.signatures().bar_of(d.start));
        if let Some((clip, indices)) = super::problems_ui::note_selection(&d) {
            if editor.select_clip(clip).is_err() {
                return;
            }
            let page = self
                .grid
                .reveal_notes(editor, &indices, d.notes[0].index)
                .map(|page| (editor.track(), page));
            #[cfg(target_os = "android")]
            {
                self.event_list.open = false;
                self.curve_lane.menu = false;
                self.curve_lane.shown = None;
            }
            self.show_panel(Panel::Roll, cx);
            self.lane_page = page;
        } else {
            self.grid.forget_notes();
            if let Some(clip) = d.clips.first() {
                if editor.select_clip(*clip).is_err() {
                    return;
                }
            } else if let Some(track) = d.track {
                let index = editor.track_rows().position(|row| row.id == track);
                if let Some(index) = index {
                    let _ = editor.select(index as i32);
                }
            }
            self.show_panel(Panel::Arrangement, cx);
        }
        cx.notify();
    }

    fn fix_problem(&mut self, revision: u64, id: Option<&str>, cx: &mut Context<Self>) {
        let Ok(editor) = &mut self.editor else { return };
        if id.is_some_and(|id| editor.normalization_requested(revision, id)) {
            match editor.begin_normalization(revision) {
                Err(err) => self.fixed_result(Err(err.into()), cx),
                Ok((job, flag)) => {
                    self.message = None;
                    super::problems_ui::normalize(
                        cx,
                        job,
                        flag,
                        |view, flag| view.editor.as_mut().ok()?.audio_job_session(flag),
                        |view, result, cx| {
                            let Ok(editor) = &mut view.editor else { return };
                            editor.end_audio_job();
                            view.fixed_result(result.map(|_| 1).map_err(Into::into), cx);
                        },
                    );
                    cx.notify();
                }
            }
            return;
        }
        let result = editor.fix_score(revision, id);
        self.fixed_result(result, cx);
    }

    fn fixed_result(&mut self, result: crate::editor::Result<usize>, cx: &mut Context<Self>) {
        self.message = Some(
            match result {
                Ok(n) => Key::ProblemsFixed
                    .get(ui_language())
                    .replace("{count}", &n.to_string()),
                Err(err)
                    if matches!(
                        err.downcast_ref::<auris_session::SessionError>(),
                        Some(auris_session::SessionError::LintStale)
                    ) =>
                {
                    Key::ErrorLintStale.get(ui_language()).to_owned()
                }
                Err(err) => err.to_string(),
            }
            .into(),
        );
        cx.notify();
    }

    #[cfg(target_os = "android")]
    pub(super) fn poll_background_check(&mut self, drums_busy: bool, cx: &mut Context<Self>) {
        let idle = self.background_lint
            && self.analysis_foreground
            && !drums_busy
            && self.audio.idle()
            && !self.monitoring_input()
            && !self.is_recording()
            && !self.project_browser.open
            && self.document_transfer.is_none()
            && self.export_progress.is_none()
            && self.clip_processor.is_none()
            && self.agent_poll.is_none()
            && !self.workshop.open
            && self.parameter_preview.is_none()
            && self.envelope_drag.is_none()
            && !self.grid.busy()
            && !self.arrangement.busy()
            && !self.singer.busy();
        let Ok(editor) = &mut self.editor else { return };
        let running = editor.automatic_check_running();
        if editor.background_due(
            std::time::Instant::now(),
            super::problems_ui::AUDIO_DEBOUNCE,
            idle,
        ) && std::thread::available_parallelism().is_ok_and(|n| n.get() >= 2)
        {
            self.toggle_audio_check(true, cx);
        } else if running && !editor.automatic_check_running() {
            cx.notify();
        }
    }

    #[cfg(target_os = "android")]
    fn toggle_background_check(&mut self, cx: &mut Context<Self>) {
        self.background_lint = !self.background_lint;
        if let Some(projects) = &self.projects
            && let Err(error) = auris_session::settings::write_config_bytes(
                &projects.background_lint_path(),
                if self.background_lint {
                    b"true"
                } else {
                    b"false"
                },
            )
        {
            self.message = Some(error.to_string().into());
        }
        if !self.background_lint {
            self.poll_background_check(false, cx);
        }
        cx.notify();
    }

    fn toggle_audio_check(&mut self, automatic: bool, cx: &mut Context<Self>) {
        let Ok(editor) = &mut self.editor else { return };
        let pending = editor.toggle_audio_check(automatic);
        cx.notify();
        let Some((job, flag)) = pending else { return };
        cx.spawn(async move |view, cx| {
            let cancel = flag.clone();
            let result = cx
                .background_executor()
                .spawn(async move { job.run(&cancel) })
                .await;
            let _ = view.update(cx, |view, cx| {
                if let Ok(editor) = &mut view.editor {
                    editor.finish_audio_check(&flag, result);
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub(super) fn render_problems(&mut self, cx: &Context<Self>) -> Div {
        let Ok(editor) = &mut self.editor else {
            return div();
        };
        let (running, error) = editor.check_status();
        let hosted = editor.session().has_hosted_plugins();
        let (project, report) = editor.score_problems();
        let ui = Problems {
            project,
            language: ui_language(),
        };
        let revision = report.revision;
        let row = || {
            div()
                .flex()
                .items_center()
                .flex_wrap()
                .flex_shrink_0()
                .gap(px(6.))
        };
        let mut header = row()
            .child(Panel::Problems.label())
            .child(history_controls(cx));
        if report
            .diagnostics
            .iter()
            .any(|d| d.fix.as_ref().is_some_and(|f| !f.renders()))
        {
            header = header.child(
                button("fix-score", Key::ProblemsFixAll.get(ui_language())).on_click(
                    cx.listener(move |view, _, _, cx| view.fix_problem(revision, None, cx)),
                ),
            );
        }
        let mut list = div()
            .id("score-problems")
            .flex()
            .flex_col()
            .flex_1()
            .min_h_0()
            .overflow_y_scroll()
            .gap(px(6.));
        if let Some((rev, id)) = &self.ignore_menu
            && *rev == revision
            && let Some(d) = report.find(id)
        {
            list = list.child(ui.message(d));
            for (index, (label, rule)) in ui.lint_ignore_options(d).into_iter().enumerate() {
                list = list.child(
                    div()
                        .id(("ignore-option", index))
                        .flex_shrink_0()
                        .min_h(px(36.))
                        .p(px(8.))
                        .bg(rgb(palette().raised))
                        .rounded_full()
                        .whitespace_normal()
                        .child(label)
                        .on_click(cx.listener(move |view, _, _, cx| {
                            view.set_ignore(revision, &rule, true, cx)
                        })),
                );
            }
            return div()
                .flex()
                .flex_col()
                .flex_1()
                .min_h_0()
                .gap(px(6.))
                .child(row().child(t(Key::ProblemsIgnore)).child(
                    button("cancel-ignore", t(Key::Cancel)).on_click(cx.listener(
                        |view, _, _, cx| {
                            view.ignore_menu = None;
                            cx.notify();
                        },
                    )),
                ))
                .child(list);
        }
        let (status, kind) = ui.audio_status(report, running, error.as_deref(), hosted);
        let color = match kind {
            super::problems_ui::AudioStatus::Failed => palette().danger,
            super::problems_ui::AudioStatus::Measured => palette().text,
            super::problems_ui::AudioStatus::Pending => palette().muted,
        };
        let action = if running {
            Key::Cancel
        } else {
            Key::ProblemsAnalyzeAudio
        };
        list = list.child(
            row()
                .child(
                    button("problems-audio", t(action))
                        .on_click(cx.listener(|view, _, _, cx| view.toggle_audio_check(false, cx))),
                )
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .whitespace_normal()
                        .text_color(rgb(color))
                        .child(status),
                ),
        );
        #[cfg(target_os = "android")]
        {
            let value = if self.background_lint {
                Key::ValueOn
            } else {
                Key::ValueOff
            };
            list = list.child(
                row().child(
                    button(
                        "problems-background",
                        format!("{} · {}", t(Key::ProblemsBackground), t(value)),
                    )
                    .on_click(cx.listener(|view, _, _, cx| view.toggle_background_check(cx))),
                ),
            );
        }
        if !project.lint_suppressions.is_empty() {
            list = list.child(
                row()
                    .child(
                        t(Key::ProblemsIgnoreRules)
                            .replace("{count}", &project.lint_suppressions.len().to_string()),
                    )
                    .child(
                        t(Key::ProblemsIgnored).replace("{count}", &report.suppressed.to_string()),
                    ),
            );
            for (index, rule) in project.lint_suppressions.iter().enumerate() {
                let remove = rule.clone();
                let actions = row().child(
                    button(("show-again", index), t(Key::ProblemsUnignore)).on_click(cx.listener(
                        move |view, _, _, cx| view.set_ignore(revision, &remove, false, cx),
                    )),
                );
                #[cfg(target_os = "android")]
                let actions = {
                    let edit = rule.clone();
                    actions.child(
                        button(("edit-reason", index), t(Key::ProblemsWriteReason)).on_click(
                            cx.listener(move |view, _, _, cx| {
                                view.prompt_ignore_reason(edit.clone(), cx)
                            }),
                        ),
                    )
                };
                list = list.child(
                    div()
                        .flex()
                        .flex_col()
                        .flex_shrink_0()
                        .gap(px(4.))
                        .p(px(8.))
                        .bg(rgb(palette().surface))
                        .rounded(px(5.))
                        .child(ui.lint_suppression_label(rule))
                        .when(!rule.reason.is_empty(), |entry| {
                            entry.child(div().whitespace_normal().child(rule.reason.clone()))
                        })
                        .child(actions),
                );
            }
        }
        if report.diagnostics.is_empty() {
            list = list.child(Key::ProblemsEmpty.get(ui_language()));
        }
        for (index, d) in report.diagnostics.iter().enumerate() {
            let color = match d.severity {
                Severity::Error => palette().danger,
                Severity::Warning => palette().warning,
                Severity::Info => palette().accent_text,
            };
            let reveal = d.id();
            let mut entry = div()
                .flex()
                .flex_col()
                .flex_shrink_0()
                .rounded(px(5.))
                .p(px(8.))
                .gap(px(4.))
                .bg(rgb(palette().surface))
                .child(
                    div()
                        .id(("reveal-problem", index))
                        .flex()
                        .flex_col()
                        .gap(px(4.))
                        .cursor_pointer()
                        .child(
                            row()
                                .child(div().text_color(rgb(color)).child(ui.severity(d)))
                                .child(ui.lint_location(d))
                                .child(div().text_color(rgb(palette().accent_text)).child("›")),
                        )
                        .child(ui.message(d))
                        .on_click(cx.listener(move |view, _, _, cx| {
                            view.reveal_problem(revision, &reveal, cx)
                        })),
                );
            if let Some(fix) = d.fix.as_ref() {
                let id = d.id();
                entry = entry.child(
                    row()
                        .child(
                            button(("problem-fix", index), Key::ProblemsFix.get(ui_language()))
                                .on_click(cx.listener(move |view, _, _, cx| {
                                    view.fix_problem(revision, Some(&id), cx)
                                })),
                        )
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .whitespace_normal()
                                .child(ui.lint_fix_label(fix)),
                        ),
                );
            }
            let id = d.id();
            let actions = row().child(
                button(("ignore-problem", index), t(Key::ProblemsIgnore)).on_click(cx.listener(
                    move |view, _, _, cx| {
                        view.ignore_menu = Some((revision, id.clone()));
                        cx.notify();
                    },
                )),
            );
            #[cfg(target_os = "android")]
            let actions = if self.agent.can_ask_problem() {
                let text = ui.agent_prompt(d);
                actions.child(
                    button(("ask-problem", index), t(Key::ProblemsAskAgent)).on_click(cx.listener(
                        move |view, _, _, cx| {
                            let Ok(editor) = &view.editor else { return };
                            let document = editor.document().to_owned();
                            view.request_text_with_mode(
                                t(Key::ProblemsAskAgent),
                                &text,
                                true,
                                move |view, value, cx| {
                                    if value.trim().is_empty() {
                                        return;
                                    }
                                    if !view.editor.as_ref().is_ok_and(|editor| {
                                        editor.document() == document
                                            && editor.session().revision() == revision
                                    }) {
                                        view.message = Some(t(Key::ErrorLintStale).into());
                                        cx.notify();
                                        return;
                                    }
                                    view.ask_problem(value.trim().to_owned(), cx);
                                    view.show_panel(Panel::Agent, cx);
                                },
                                cx,
                            );
                        },
                    )),
                )
            } else {
                actions
            };
            list = list.child(entry.child(actions));
        }
        div()
            .flex()
            .flex_col()
            .flex_1()
            .min_h_0()
            .gap(px(6.))
            .child(header)
            .child(ui.summary(report))
            .child(list)
    }
}
