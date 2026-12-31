//! The history panel: the song's versions on disk and the edits Undo walked back from.
//!
//! Undo answers "what did I just do"; this answers "what did the song sound like before" — before
//! the agent's request, at yesterday's save, at the take somebody named. Both kinds of past are
//! listed here because a person does not think of them as two systems: the edits an Undo left
//! behind sit at the top, since they are the newest, and the versions below them, newest first.
//!
//! Choosing a version shows what has changed since, in tracks, clips, notes and bars, and offers
//! to restore it. Restoring is one ordinary edit, so Undo takes it back — the panel needs no
//! confirmation for a step that is never final.
//!
//! The session owns the history and writes it on a thread of its own; the panel keeps a copy of
//! the list and reads it again only when the session says it has queued another version or the
//! project has moved, so drawing the panel never reads the disk.

use auris_i18n::{Key, Language};
use auris_session::versions::Version;
use gpui::{AnyElement, Context, IntoElement, Window, div, prelude::*};

use crate::app::AurisApp;
use crate::dock::Panel;
use crate::theme::Metrics;
use crate::ui::scrollbars::ScrollPanel;
use crate::ui::widgets::{ButtonState, ButtonStyle, button, button_with_content};

pub(crate) use super::history_ui::HistoryPanel;
#[cfg(test)]
use super::history_ui::change_lines;
use super::history_ui::{branch_label, version_content};

impl AurisApp {
    /// What the window does after the document was replaced whole, as after a reload.
    fn after_history_restore(&mut self, missing: &[auris_session::MissingAsset]) {
        self.reset_drum_analysis();
        self.resync_selection();
        self.cancel_auto_sing();
        self.invalidate_sung_previews();
        self.show_missing_notice(missing);
    }

    /// Restores a version as one undoable edit.
    pub(crate) fn restore_history_version(&mut self, reference: &str) {
        match self.session.restore_version(reference) {
            Ok(missing) => {
                self.after_history_restore(&missing);
                self.set_status(self.t(Key::HistoryRestored).replace("{version}", reference));
            }
            Err(error) => self.set_failed_status(self.failure(Key::HistoryRestore, &error)),
        }
    }

    /// Returns to the edits an Undo walked back from.
    fn restore_history_branch(&mut self, id: u64) {
        if self.session.restore_undo_branch(id) {
            self.after_history_restore(&[]);
            self.set_status(self.t(Key::HistoryBranchRestored));
        }
    }

    /// Hears a version in the song's place, or, when it is the one playing, the song again.
    fn toggle_audition(&mut self, reference: &str) {
        if self.session.audition() == Some(reference) {
            self.session.end_audition();
            self.set_status(self.t(Key::HistoryHearingSong));
            return;
        }
        match self.session.audition_version(reference) {
            Ok(missing) => self.set_status(super::history_ui::hearing_status(
                self.language(),
                reference,
                missing,
            )),
            Err(error) => self.set_failed_status(self.failure(Key::HistoryListen, &error)),
        }
    }

    /// Goes back to the song when nothing on screen says a version is playing instead.
    ///
    /// The panel's banner is the only sign of it, so hiding the panel ends the audition rather
    /// than leaving the window sounding unlike what it shows.
    pub(crate) fn end_unseen_audition(&mut self) {
        let shown = self.panels.is_open(Panel::History) || self.panels.is_detached(Panel::History);
        if !shown && self.session.audition().is_some() {
            self.session.end_audition();
        }
    }

    /// Asks for a name to keep the current song under.
    pub(crate) fn prompt_to_name_version(&mut self) {
        self.open_prompt(crate::ui::prompt::Prompt::new(
            self.t(Key::HistoryNameVersion),
            crate::ui::prompt::PromptTarget::VersionName,
            "",
        ));
    }

    /// Keeps the current song under `name`, from the prompt.
    pub(crate) fn name_version(&mut self, name: &str) -> Result<(), auris_session::SessionError> {
        self.history.name_version(&self.session, name)
    }

    /// Renders the history panel.
    pub(crate) fn render_history(
        &mut self,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        self.history.refresh_history(&self.session);
        self.history.refresh_comparison(&self.session);
        let theme = self.theme.clone();
        let language = self.language();

        let branches = self.session.undo_branches();
        let branch_rows: Vec<AnyElement> = branches
            .iter()
            .map(|branch| {
                let id = branch.id;
                let label = branch_label(
                    branch.steps,
                    self.t(crate::i18n::edit_key(branch.last_edit)),
                    branch.agent,
                    language,
                );
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .px_2()
                    .py_1()
                    .text_xs()
                    .debug_selector(move || format!("history-branch-{id}"))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .text_color(theme.text)
                            .child(label),
                    )
                    .child(
                        button(
                            ("history-branch-restore", id as usize),
                            self.t(Key::HistoryRestore),
                            ButtonStyle::Normal,
                            false,
                            theme.accent,
                            &theme,
                            cx.listener(move |this, _, _, cx| {
                                this.restore_history_branch(id);
                                cx.notify();
                            }),
                        )
                        .debug_selector(move || format!("history-branch-restore-{id}")),
                    )
                    .into_any_element()
            })
            .collect();

        let version_rows: Vec<AnyElement> = self
            .history
            .versions
            .iter()
            .map(|version| self.version_row(version, language, cx))
            .collect();
        let empty = version_rows.is_empty() && branch_rows.is_empty();
        let error = self.history.error.clone();
        let hearing = self.session.audition().map(str::to_owned);

        div()
            .flex()
            .flex_col()
            .flex_1()
            .min_h_0()
            .min_w_0()
            .rounded(atelier::Theme::concentric(
                theme.atelier.shape.radius_md,
                gpui::px(1.0),
            ))
            .bg(theme.surface_sunken)
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .h(Metrics::PANEL_HEADER_HEIGHT)
                    .px(theme.atelier.spacing.md)
                    .border_b_1()
                    .border_color(theme.atelier.colors.separator)
                    .text_size(theme.atelier.typography.size_xs)
                    .child(div().flex_1().min_w_0())
                    .child(button(
                        "history-name-version",
                        self.t(Key::HistoryNameVersion),
                        ButtonStyle::Normal,
                        false,
                        theme.accent,
                        &theme,
                        cx.listener(|this, _, _, cx| {
                            this.prompt_to_name_version();
                            cx.notify();
                        }),
                    )),
            )
            .when_some(hearing, |this, hearing| {
                this.child(
                    div()
                        .flex()
                        .items_center()
                        .gap_2()
                        .px_2()
                        .py_1()
                        .bg(theme.surface_raised)
                        .border_b_1()
                        .border_color(theme.border)
                        .text_xs()
                        .debug_selector(|| "history-hearing".to_owned())
                        .child(
                            div().flex_1().min_w_0().text_color(theme.accent).child(
                                self.t(Key::HistoryHearingBanner)
                                    .replace("{version}", &hearing),
                            ),
                        )
                        .child(
                            button(
                                "history-hear-song",
                                self.t(Key::HistoryHearSong),
                                ButtonStyle::Normal,
                                false,
                                theme.accent,
                                &theme,
                                cx.listener(|this, _, _, cx| {
                                    this.session.end_audition();
                                    cx.notify();
                                }),
                            )
                            .debug_selector(|| "history-hear-song".to_owned()),
                        ),
                )
            })
            .child(
                self.scrolling(
                    ScrollPanel::History,
                    div()
                        .id("history-rows")
                        .debug_selector(|| "history-rows".to_owned())
                        .flex()
                        .flex_col()
                        .p_1()
                        .gap_1()
                        .overflow_y_scroll()
                        .when(!branch_rows.is_empty(), |this| {
                            this.child(section_label(self.t(Key::HistoryUndone), &theme))
                                .children(branch_rows)
                        })
                        .when(!version_rows.is_empty(), |this| {
                            this.child(section_label(self.t(Key::HistoryVersions), &theme))
                                .children(version_rows)
                        })
                        .when_some(error, |this, error| {
                            this.child(
                                div().p_2().text_xs().text_color(theme.danger).child(
                                    self.t(Key::HistoryUnreadable).replace("{error}", &error),
                                ),
                            )
                        })
                        .when(empty, |this| {
                            this.child(
                                div()
                                    .p_2()
                                    .text_xs()
                                    .text_color(theme.text_faint)
                                    .child(self.t(Key::HistoryEmpty)),
                            )
                        }),
                    cx,
                ),
            )
    }

    /// One version: what it is and when, and, when chosen, what has changed since.
    fn version_row(
        &self,
        version: &Version,
        language: Language,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let theme = self.theme.clone();
        let id = version.id;
        let selected = self.history.selected == Some(id);
        let content = version_content(version, language, theme.text_muted, theme.text_faint);
        let row = button_with_content(
            ("history-version", id as usize),
            content,
            ButtonStyle::Ghost,
            ButtonState::Enabled(selected.into()),
            theme.surface_raised,
            &theme,
            cx.listener(move |this, _, _, cx| {
                this.history.select_version(id);
                cx.notify();
            }),
        )
        .w_full()
        // The helper sizes a button to one line of controls; this one holds two or three lines
        // of text, which would otherwise spill out over the section label above it.
        .h_auto()
        .min_h(theme.atelier.density.control_sm)
        .py_1()
        .justify_start()
        .text_xs()
        .debug_selector(move || format!("history-version-{id}"));

        let comparison = self
            .history
            .comparison
            .as_ref()
            .filter(|comparison| selected && comparison.version == id);
        div()
            .flex()
            .flex_col()
            .child(row)
            .when_some(comparison, |this, comparison| {
                let reference = version.reference();
                let lines = comparison.lines(language);
                let failed = comparison.outcome.is_err();
                let hearing = self.session.audition() == Some(reference.as_str());
                let listen = reference.clone();
                this.child(
                    div()
                        .flex()
                        .flex_col()
                        .gap_1()
                        .px_2()
                        .pb_2()
                        .text_xs()
                        .debug_selector(move || format!("history-changes-{id}"))
                        .child(
                            div()
                                .text_color(theme.text_muted)
                                .child(self.t(Key::HistoryChangesSince)),
                        )
                        .children(lines.into_iter().map(|line| {
                            div()
                                .text_color(if failed { theme.danger } else { theme.text })
                                .child(line)
                        }))
                        .child(
                            div()
                                .flex()
                                .gap_2()
                                .child(
                                    button(
                                        ("history-restore", id as usize),
                                        self.t(Key::HistoryRestore),
                                        ButtonStyle::Normal,
                                        false,
                                        theme.accent,
                                        &theme,
                                        cx.listener(move |this, _, _, cx| {
                                            this.restore_history_version(&reference);
                                            cx.notify();
                                        }),
                                    )
                                    .debug_selector(move || format!("history-restore-{id}")),
                                )
                                // Latched while this version plays in the song's place, so
                                // pressing it again is the B in A/B.
                                .child(
                                    button(
                                        ("history-listen", id as usize),
                                        self.t(Key::HistoryListen),
                                        ButtonStyle::Normal,
                                        hearing,
                                        theme.accent,
                                        &theme,
                                        cx.listener(move |this, _, _, cx| {
                                            this.toggle_audition(&listen);
                                            cx.notify();
                                        }),
                                    )
                                    .debug_selector(move || format!("history-listen-{id}")),
                                ),
                        ),
                )
            })
            .into_any_element()
    }
}

fn section_label(text: &str, theme: &crate::theme::Theme) -> AnyElement {
    div()
        .px_2()
        .pt_1()
        .text_xs()
        .text_color(theme.text_muted)
        .child(text.to_owned())
        .into_any_element()
}

#[cfg(test)]
mod window_tests {
    use super::*;
    use crate::dock::Panel;
    use crate::harness::{click, open, paint, remove_project_folder};
    use gpui::TestAppContext;

    /// `harness::click` takes a selector that lives as long as the test binary.
    fn selector(name: String) -> &'static str {
        Box::leak(name.into_boxed_str())
    }

    fn track_names(app: &gpui::Entity<AurisApp>, cx: &mut gpui::VisualTestContext) -> Vec<String> {
        app.read_with(cx, |this, _| {
            this.session
                .project()
                .tracks
                .iter()
                .map(|track| track.name.clone())
                .collect()
        })
    }

    #[gpui::test]
    fn a_named_version_shows_what_changed_since_and_comes_back_as_one_undoable_edit(
        cx: &mut TestAppContext,
    ) {
        let (app, cx) = open(cx);
        let root = tempfile::tempdir().unwrap().keep();
        app.update(cx, |this, _| {
            this.session.save_as(&root.join("Song.auris")).unwrap();
            this.show_panel(Panel::History);
        });
        paint(&app, cx);

        click("history-name-version", cx);
        cx.simulate_input("verse-take");
        cx.update(|window, cx| app.update(cx, |this, cx| this.commit_prompt(window, cx)));
        let named = app.read_with(cx, |this, _| {
            assert!(this.prompt.is_none(), "the name was taken");
            this.history
                .selected
                .expect("the version just named is the one shown")
        });

        app.update(cx, |this, _| {
            this.session.add_bus_track("Strings");
        });
        paint(&app, cx);
        app.read_with(cx, |this, _| {
            assert_eq!(
                this.history
                    .versions
                    .first()
                    .and_then(|v| v.name.as_deref()),
                Some("verse-take"),
                "newest first"
            );
            let comparison = this.history.comparison.as_ref().expect("a comparison");
            let diff = comparison.outcome.as_ref().expect("the version reads");
            assert_eq!(change_lines(diff, Language::English), ["Strings: added"]);
        });

        click(selector(format!("history-restore-{named}")), cx);
        assert!(!track_names(&app, cx).contains(&"Strings".to_owned()));
        app.update(cx, |this, _| {
            this.session.undo();
        });
        assert!(track_names(&app, cx).contains(&"Strings".to_owned()));

        remove_project_folder(&app, cx, &root);
    }

    #[gpui::test]
    fn listen_switches_between_a_version_and_the_song(cx: &mut TestAppContext) {
        let (app, cx) = open(cx);
        let root = tempfile::tempdir().unwrap().keep();
        let take = app.update(cx, |this, _| {
            this.session.save_as(&root.join("Song.auris")).unwrap();
            this.name_version("take").unwrap();
            this.session.add_bus_track("Later");
            this.show_panel(Panel::History);
            this.history.selected.unwrap()
        });
        paint(&app, cx);
        let listen = selector(format!("history-listen-{take}"));
        let hearing = |app: &gpui::Entity<AurisApp>, cx: &mut gpui::VisualTestContext| {
            app.read_with(cx, |this, _| this.session.audition().map(str::to_owned))
        };

        paint(&app, cx);
        click(listen, cx);
        assert_eq!(hearing(&app, cx).as_deref(), Some("take"));
        paint(&app, cx);
        assert!(
            cx.debug_bounds("history-hearing").is_some(),
            "the panel says so"
        );
        paint(&app, cx);
        click(listen, cx);
        assert_eq!(hearing(&app, cx), None, "pressed again, the song");

        paint(&app, cx);
        click(listen, cx);
        paint(&app, cx);
        click("history-hear-song", cx);
        assert_eq!(hearing(&app, cx), None);

        paint(&app, cx);
        click(listen, cx);
        app.update(cx, |this, _| {
            this.session.add_bus_track("Edit");
            this.session.poll();
        });
        assert_eq!(
            hearing(&app, cx),
            None,
            "an edit is heard, so it ends the audition"
        );

        paint(&app, cx);
        click(listen, cx);
        app.update(cx, |this, _| this.toggle_panel(Panel::History));
        paint(&app, cx);
        assert_eq!(
            hearing(&app, cx),
            None,
            "nothing on screen would say it is playing"
        );

        remove_project_folder(&app, cx, &root);
    }

    #[gpui::test]
    fn a_name_already_taken_keeps_the_prompt_open(cx: &mut TestAppContext) {
        let (app, cx) = open(cx);
        let root = tempfile::tempdir().unwrap().keep();
        app.update(cx, |this, _| {
            this.session.save_as(&root.join("Song.auris")).unwrap();
            this.session.name_version("chorus").unwrap();
            this.show_panel(Panel::History);
        });
        paint(&app, cx);
        click("history-name-version", cx);
        cx.simulate_input("chorus");
        cx.update(|window, cx| app.update(cx, |this, cx| this.commit_prompt(window, cx)));
        app.read_with(cx, |this, _| {
            assert!(this.prompt.is_some(), "the person can choose another name");
            let named = this
                .history
                .versions
                .iter()
                .filter(|version| version.name.as_deref() == Some("chorus"))
                .count();
            assert_eq!(named, 1);
        });
        remove_project_folder(&app, cx, &root);
    }

    #[gpui::test]
    fn the_edits_an_undo_walked_back_from_are_offered_back(cx: &mut TestAppContext) {
        let (app, cx) = open(cx);
        app.update(cx, |this, _| {
            this.session.add_bus_track("Kept");
            this.session.undo();
            this.session.add_bus_track("Instead");
            this.show_panel(Panel::History);
        });
        paint(&app, cx);
        let branch = app.read_with(cx, |this, _| {
            assert_eq!(this.history.error, None, "an unsaved song is not a fault");
            this.session.undo_branches()[0].id
        });
        click(selector(format!("history-branch-restore-{branch}")), cx);
        let names = track_names(&app, cx);
        assert!(names.contains(&"Kept".to_owned()), "{names:?}");
        assert!(!names.contains(&"Instead".to_owned()), "{names:?}");
    }
}
