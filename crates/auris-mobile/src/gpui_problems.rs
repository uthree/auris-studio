//! A wrapping touch layout for desktop score diagnostics.
use super::{
    Panel, PianoRoll, button, controls::history_controls, problems_ui::Problems, ui_language,
};
use crate::gpui::{Context, Div, Stateful, div, prelude::*, px, rgb};
use auris_i18n::Key;
use auris_session::lint::Severity;

pub(super) fn open_button(cx: &Context<PianoRoll>) -> Stateful<Div> {
    button("open-problems", Panel::Problems.label())
        .on_click(cx.listener(|view, _, _, cx| view.show_panel(Panel::Problems, cx)))
}

impl PianoRoll {
    fn fix_problem(&mut self, revision: u64, id: Option<&str>, cx: &mut Context<Self>) {
        let Ok(editor) = &mut self.editor else { return };
        let result = editor.fix_score(revision, id);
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

    pub(super) fn render_problems(&mut self, cx: &Context<Self>) -> Div {
        let Ok(editor) = &mut self.editor else {
            return div();
        };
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
        if report.diagnostics.is_empty() {
            list = list.child(Key::ProblemsEmpty.get(ui_language()));
        }
        for (index, d) in report.diagnostics.iter().enumerate() {
            let color = match d.severity {
                Severity::Error => 0xff9393,
                Severity::Warning => 0xffce72,
                Severity::Info => 0x99ceff,
            };
            let mut entry = div()
                .flex()
                .flex_col()
                .flex_shrink_0()
                .rounded(px(5.))
                .p(px(8.))
                .gap(px(4.))
                .bg(rgb(0x272e3a))
                .child(
                    row()
                        .child(div().text_color(rgb(color)).child(ui.severity(d)))
                        .child(ui.lint_location(d)),
                )
                .child(ui.message(d));
            if let Some(fix) = d.fix.as_ref().filter(|f| !f.renders()) {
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
            list = list.child(entry);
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
