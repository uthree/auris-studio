//! The mobile history panel uses the desktop version rows, comparisons and branch descriptions.
use super::{
    Panel, PianoRoll, button,
    controls::history_controls,
    history_ui::{branch_label, edit_key, version_content},
};
use crate::gpui_roll::palette;
use crate::gpui_roll::ui_language;
use crate::{
    editor::{HistoryTarget, Result},
    gpui::{Context, Div, Stateful, div, prelude::*, px, rgb},
};
use auris_i18n::Key;

fn t(key: Key) -> &'static str {
    key.get(ui_language())
}

pub(super) fn open_button(cx: &Context<PianoRoll>) -> Stateful<Div> {
    button("open-history", Panel::History.label())
        .on_click(cx.listener(|view, _, _, cx| view.show_panel(Panel::History, cx)))
}

#[cfg(any(test, target_os = "android"))]
fn retry_version_name(error: &auris_session::SessionError) -> bool {
    use auris_session::SessionError;
    matches!(
        error,
        SessionError::InvalidVersionName | SessionError::VersionNameTaken(_)
    )
}

impl PianoRoll {
    #[cfg(target_os = "android")]
    fn prompt_version_name(
        &mut self,
        initial: &str,
        issue: Option<String>,
        cx: &mut Context<Self>,
    ) {
        let Ok(editor) = &self.editor else { return };
        let document = editor.document().to_owned();
        self.request_text(
            crate::gpui_text_input::DialogTitle::new(|lang| {
                let mut title = Key::HistoryNameVersion.get(lang).to_owned();
                if let Some(issue) = &issue {
                    title.push('\n');
                    title.push_str(issue);
                }
                title
            }),
            initial,
            move |view, name, cx| {
                let Ok(editor) = &view.editor else { return };
                if view.panel != Panel::History || editor.document() != document {
                    return;
                }
                match view.versions.name_version(editor.session(), name) {
                    Ok(()) => view.message = None,
                    Err(error) => {
                        let explanation = super::session_error::error_text(&error, ui_language());
                        if retry_version_name(&error) {
                            view.prompt_version_name(name, Some(explanation), cx);
                        } else {
                            view.message = Some(explanation.into());
                        }
                    }
                }
                cx.notify();
            },
            cx,
        );
    }

    fn restore_past(&mut self, target: HistoryTarget<'_>) -> Result<String> {
        #[cfg(target_os = "android")]
        self.agent.can_leave_project()?;
        let editor = self
            .editor
            .as_mut()
            .map_err(|_| crate::gpui_roll::open_project_first())?;
        let message = match &target {
            HistoryTarget::Version(reference) => {
                t(Key::HistoryRestored).replace("{version}", reference)
            }
            HistoryTarget::Branch(_) => t(Key::HistoryBranchRestored).to_owned(),
        };
        let missing = editor.restore_history(target)?;
        self.reset_score_views();
        Ok(if missing == 0 {
            message
        } else {
            format!("{message} · {} · {missing}", t(Key::MissingAudioTitle))
        })
    }

    pub(super) fn reset_score_views(&mut self) {
        self.grid.reset_score();
        self.arrangement = Default::default();
        self.lane_page = None;
        self.effect_in_editor = None;
        self.part = Default::default();
        self.performance_added.clear();
        self.chain = Default::default();
        self.parameter_scroll = crate::gpui::ScrollHandle::new();
        self.pad_list = None;
        self.pad_choke = None;
        self.sample_layers = None;
        self.soundfonts = Default::default();
        self.parameter_preview = None;
        self.envelope_drag = None;
        #[cfg(target_os = "android")]
        {
            self.singer.cancel();
            self.chord_analysis.clear();
            self.hum_analysis.cancel();
            self.drum_analysis.reset();
            self.spectrograms.clear();
            self.event_list = Default::default();
            self.curve_lane = Default::default();
            self.signal_flow = None;
            self.timbre_finder = Default::default();
            self.timbre_colours = Default::default();
        }
    }
    fn hear_version(&mut self, reference: &str) -> Result<String> {
        let editor = self
            .editor
            .as_mut()
            .map_err(|_| crate::gpui_roll::open_project_first())?;
        if editor.session().audition() == Some(reference) {
            editor.end_version_audition();
            Ok(t(Key::HistoryHearingSong).into())
        } else {
            let n = editor.listen_to_version(reference)?;
            Ok(super::history_ui::hearing_status(
                ui_language(),
                reference,
                n,
            ))
        }
    }

    fn history_feedback(&mut self, result: Result<String>, cx: &mut Context<Self>) {
        self.message = Some(
            result
                .unwrap_or_else(|err| super::failure_text(err.as_ref()))
                .into(),
        );
        cx.notify();
    }

    pub(super) fn render_versions(&mut self, cx: &Context<Self>) -> Div {
        let Ok(editor) = &self.editor else {
            return div();
        };
        let session = editor.session();
        self.versions.refresh_history(session);
        self.versions.refresh_comparison(session);
        let row = || {
            div()
                .flex()
                .items_center()
                .flex_wrap()
                .flex_shrink_0()
                .gap(px(6.))
        };
        let header = row()
            .child(t(Key::HistoryPanel))
            .child(history_controls(cx));
        #[cfg(target_os = "android")]
        let header = header.child(button("name-version", t(Key::HistoryNameVersion)).on_click(
            cx.listener(|view, _, _, cx| {
                view.prompt_version_name("", None, cx);
            }),
        ));
        let mut panel = div()
            .flex()
            .flex_col()
            .flex_1()
            .min_h_0()
            .gap(px(6.))
            .child(header);
        if let Some(reference) = session.audition() {
            panel = panel.child(
                row()
                    .child(t(Key::HistoryHearingBanner).replace("{version}", reference))
                    .child(
                        button("hear-song", t(Key::HistoryHearSong)).on_click(cx.listener(
                            |view, _, _, cx| {
                                if let Ok(editor) = &mut view.editor {
                                    editor.end_version_audition();
                                }
                                view.message = None;
                                cx.notify();
                            },
                        )),
                    ),
            );
        }
        let branches = session.undo_branches();
        let mut list = div()
            .id("history-list")
            .flex()
            .flex_col()
            .flex_1()
            .min_h_0()
            .overflow_y_scroll()
            .gap(px(6.));
        if branches.is_empty() && self.versions.versions.is_empty() && self.versions.error.is_none()
        {
            list = list.child(t(Key::HistoryEmpty));
        }
        if !branches.is_empty() {
            list = list.child(t(Key::HistoryUndone));
        }
        for branch in branches {
            let id = branch.id;
            let label = branch_label(
                branch.steps,
                t(edit_key(branch.last_edit)),
                branch.agent,
                ui_language(),
            );
            list = list.child(row().child(div().flex_1().min_w_0().child(label)).child(
                button(("restore-branch", id as usize), t(Key::HistoryRestore)).on_click(
                    cx.listener(move |view, _, _, cx| {
                        let outcome = view.restore_past(HistoryTarget::Branch(id));
                        view.history_feedback(outcome, cx);
                    }),
                ),
            ));
        }
        if let Some(error) = &self.versions.error {
            list = list.child(t(Key::HistoryUnreadable).replace("{error}", error));
        }
        if !self.versions.versions.is_empty() {
            list = list.child(t(Key::HistoryVersions));
        }
        for version in &self.versions.versions {
            let id = version.id;
            let selected = Some(id) == self.versions.selected;
            list = list.child(
                div()
                    .id(("history-version", id as usize))
                    .flex()
                    .flex_shrink_0()
                    .min_w_0()
                    .p(px(8.))
                    .rounded_md()
                    .bg(rgb(if selected {
                        palette().selected
                    } else {
                        palette().raised
                    }))
                    .child(version_content(
                        version,
                        ui_language(),
                        rgb(palette().text).into(),
                        rgb(palette().muted).into(),
                    ))
                    .on_click(cx.listener(move |view, _, _, cx| {
                        view.versions.select_version(id);
                        view.message = None;
                        cx.notify();
                    })),
            );
            if let Some(comparison) = self
                .versions
                .comparison
                .as_ref()
                .filter(|c| selected && c.version == id)
            {
                let reference = version.reference();
                let listen = reference.clone();
                let hearing = session.audition() == Some(&reference);
                let mut detail = div()
                    .flex()
                    .flex_col()
                    .flex_shrink_0()
                    .gap(px(4.))
                    .child(t(Key::HistoryChangesSince));
                if comparison.outcome.is_ok() {
                    detail = detail.child(
                        row()
                            .child(
                                button(("history-restore", id as usize), t(Key::HistoryRestore))
                                    .on_click(cx.listener(move |view, _, _, cx| {
                                        let outcome =
                                            view.restore_past(HistoryTarget::Version(&reference));
                                        view.history_feedback(outcome, cx);
                                    })),
                            )
                            .child(
                                button(("history-listen", id as usize), t(Key::HistoryListen))
                                    .bg(rgb(if hearing {
                                        palette().selected
                                    } else {
                                        palette().raised
                                    }))
                                    .on_click(cx.listener(move |view, _, _, cx| {
                                        let outcome = view.hear_version(&listen);
                                        view.history_feedback(outcome, cx);
                                    })),
                            ),
                    );
                }
                list = list.child(
                    detail.children(
                        comparison
                            .lines(ui_language())
                            .into_iter()
                            .map(|line| div().child(line)),
                    ),
                );
            }
        }
        panel.child(list)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{editor::Editor, gpui_roll::history_ui::HistoryPanel};
    use auris_session::SessionOptions;

    #[test]
    fn version_rows_compare_audition_restore_and_follow_the_open_project() {
        let dir = tempfile::tempdir().unwrap();
        let mut editor = Editor::open(dir.path(), SessionOptions::headless()).unwrap();
        editor.toggle(0, 60).unwrap();
        let mut panel = HistoryPanel::default();
        panel.name_version(editor.session(), "  verse  ").unwrap();
        panel.refresh_history(editor.session());
        let id = panel.selected.unwrap();
        let version = panel.versions.iter().find(|v| v.id == id).unwrap();
        let reference = version.reference();
        assert_eq!(version.name.as_deref(), Some("verse"));
        let duplicate = panel.name_version(editor.session(), "verse").unwrap_err();
        let invalid = panel.name_version(editor.session(), "verse 2").unwrap_err();
        assert!(retry_version_name(&duplicate) && retry_version_name(&invalid));
        assert!(!retry_version_name(&auris_session::SessionError::NoPath));
        let lang = auris_i18n::Language::Japanese;
        assert_eq!(
            super::super::session_error::error_text(&invalid, lang),
            Key::ErrorVersionName.get(lang)
        );
        assert!(super::super::session_error::error_text(&duplicate, lang).contains("verse"));
        panel.refresh_comparison(editor.session());
        assert_eq!(
            panel.comparison.as_ref().unwrap().lines(ui_language()),
            [t(Key::HistoryIdentical)]
        );
        editor.toggle(1, 64).unwrap();
        panel.refresh_comparison(editor.session());
        assert!(
            !panel
                .comparison
                .as_ref()
                .unwrap()
                .outcome
                .as_ref()
                .unwrap()
                .is_empty()
        );
        let revision = editor.session().revision();
        assert_eq!(editor.listen_to_version(&reference).unwrap(), 0);
        assert_eq!(editor.session().audition(), Some(reference.as_str()));
        assert_eq!(editor.session().revision(), revision);
        assert_eq!(editor.roll_notes().count(), 2);
        editor.end_version_audition();
        assert!(editor.session().audition().is_none());
        editor.save().unwrap();
        drop(editor);
        let mut editor = Editor::open(dir.path(), SessionOptions::headless()).unwrap();
        assert_eq!(
            editor
                .restore_history(HistoryTarget::Version(&reference))
                .unwrap(),
            0
        );
        assert_eq!(editor.roll_notes().count(), 1);
        editor.undo();
        assert_eq!(editor.roll_notes().count(), 2);
        let other = tempfile::tempdir().unwrap();
        let editor = Editor::open(other.path(), SessionOptions::headless()).unwrap();
        panel.refresh_history(editor.session());
        assert!(panel.selected.is_none() && panel.comparison.is_none());
    }

    #[test]
    fn divergent_edits_are_recoverable_without_losing_the_current_take() {
        let dir = tempfile::tempdir().unwrap();
        let mut editor = Editor::open(dir.path(), SessionOptions::headless()).unwrap();
        editor.toggle(0, 60).unwrap();
        editor.toggle(1, 64).unwrap();
        editor.undo();
        editor.toggle(2, 67).unwrap();
        let branch = editor.session().undo_branches().into_iter().next().unwrap();
        let pitches = |e: &Editor| e.roll_notes().map(|n| n.pitch).collect::<Vec<_>>();
        assert_eq!(pitches(&editor), [60, 67]);
        editor
            .restore_history(HistoryTarget::Branch(branch.id))
            .unwrap();
        assert_eq!(pitches(&editor), [60, 64]);
        editor.undo();
        assert_eq!(pitches(&editor), [60, 67]);
    }
}
