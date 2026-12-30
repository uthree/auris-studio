use super::project_share::ProjectDestination;
use crate::gpui_roll::palette;
use crate::gpui_roll::ui_language;
use std::path::{Path, PathBuf};

use auris_i18n::Key;

use crate::{
    editor::{Editor, Result},
    gpui::{Context, Div, div, prelude::*, px, rgb},
    projects::ProjectEntry,
};

use super::audio_export_ui::AudioExportTarget;
use super::recovery::RecoveryDialog;
use super::{Navigation, Panel, PianoRoll, button};

fn project_action(
    nav: &Navigation,
    id: &'static str,
    key: Key,
    cx: &Context<PianoRoll>,
    run: impl Fn(&mut PianoRoll, &mut Context<PianoRoll>) + 'static,
) -> crate::gpui::Stateful<Div> {
    let label = key.get(ui_language());
    let control = button(id, label).when(key == Key::MobileDeleteProject, |b| {
        b.bg(rgb(palette().danger_soft()))
    });
    nav.bind(control, key as usize, label, false, cx, run)
}

#[derive(Default)]
pub(super) struct ProjectBrowser {
    pub(super) open: bool,
    pub(super) workspace: Option<crate::workspace_files::Folder>,
    deleted: bool,
    pub(super) recent: Option<Vec<ProjectEntry>>,
    recent_from_library: bool,
    recent_index: usize,
    recent_scroll: crate::gpui::ScrollHandle,
    selected: Option<String>,
    confirm_delete: bool,
    confirm_input: Option<String>,
    pub(super) archive: Option<super::project_share::ArchiveReview>,
    pub(super) about: Option<About>,
}

pub(super) struct About {
    pub(super) crash: Option<auris_session::diagnostics::CrashReport>,
    notices: Vec<String>,
    error: Option<String>,
    pub(super) document: Option<(String, super::voice_policy::Notice)>,
}

enum NameAction {
    Create,
    SaveAs,
    Rename(String),
    Restore(String),
}

impl PianoRoll {
    pub(super) fn show_projects(&mut self, cx: &mut Context<Self>) {
        if self.panel == Panel::History
            && let Ok(editor) = &mut self.editor
        {
            editor.end_version_audition();
        }
        self.watch_signal_flow(false);
        if self.panel == Panel::TimbreMap {
            self.close_timbre_finder();
        }
        let recording = self.is_recording();
        self.project_browser = ProjectBrowser {
            open: true,
            ..ProjectBrowser::default()
        };
        self.grid.cancel_paste();
        self.message = None;
        if recording {
            self.stop_audio(cx);
        }
        cx.notify();
    }

    fn notice_asset(&self, name: &str) -> Result<String> {
        use std::io::Read;
        let assets = self.android_app.asset_manager();
        let mut file = assets
            .open(&std::ffi::CString::new(name)?)
            .ok_or_else(|| std::io::Error::from(std::io::ErrorKind::NotFound))?;
        let mut text = String::new();
        file.read_to_string(&mut text)?;
        Ok(text)
    }

    pub(super) fn show_about(&mut self, cx: &mut Context<Self>) {
        let index = self
            .notice_asset("auris-notices.json")
            .and_then(|s| Ok(serde_json::from_str::<Vec<String>>(&s)?));
        let (notices, error) = match index {
            Ok(names) => (names, None),
            Err(err) => (Vec::new(), Some(err.to_string())),
        };
        self.project_browser.about = Some(About {
            crash: self
                .android_app
                .internal_data_path()
                .and_then(|_| auris_session::diagnostics::Crashes::default().latest()),
            notices,
            error,
            document: None,
        });
        cx.notify();
    }

    pub(super) fn show_voice_notice(&mut self, name: String, text: String, cx: &mut Context<Self>) {
        self.project_browser.about = Some(About {
            crash: None,
            notices: Vec::new(),
            error: None,
            document: Some((name, super::voice_policy::Notice::new(text))),
        });
        cx.notify();
    }

    pub(super) fn leave_about(&mut self, cx: &mut Context<Self>) {
        if let Some(about) = &mut self.project_browser.about
            && (!self.project_browser.open
                || self.project_browser.archive.is_some()
                || about.document.take().is_none())
        {
            self.project_browser.about = None;
        }
        cx.notify();
    }

    fn render_about(&self, about: &About, cx: &Context<Self>) -> Div {
        let lang = ui_language();
        let title = about.document.as_ref().map_or_else(
            || Key::CmdAbout.get(lang).to_owned(),
            |(name, _)| name.clone(),
        );
        let mut list = div()
            .id(if about.document.is_some() {
                "notice-text"
            } else {
                "about-list"
            })
            .flex()
            .flex_col()
            .flex_1()
            .min_h_0()
            .overflow_y_scroll()
            .gap(px(10.));
        if let Some((_, notice)) = &about.document {
            list = list.children(notice.actions(lang));
            for paragraph in notice.text.split("\n\n") {
                list = list.child(div().flex_shrink_0().text_sm().child(paragraph.to_owned()));
            }
        } else {
            let directory = self.android_app.internal_data_path();
            for line in super::about::lines(
                lang,
                self.editor.as_ref().ok().map(Editor::session),
                directory.as_deref(),
            ) {
                list = list.child(div().flex_shrink_0().child(line));
            }
            list = list.child(
                button("report-problem", Key::IssueReport.get(lang))
                    .on_click(cx.listener(|view, _, _, cx| view.start_issue(cx))),
            );
            if about.crash.is_some() {
                list = list.child(
                    button("latest-crash", Key::IssueCrashReport.get(lang)).on_click(cx.listener(
                        |view, _, _, cx| {
                            view.crash = view
                                .project_browser
                                .about
                                .as_ref()
                                .and_then(|a| a.crash.clone());
                            view.reviewing_crash = view.crash.is_some();
                            cx.notify();
                        },
                    )),
                );
            }
            list = list.child(
                div()
                    .flex_shrink_0()
                    .child(Key::ThirdPartyLicenses.get(lang)),
            );
            if let Some(error) = &about.error {
                list = list.child(error.clone());
            }
            for (index, name) in about.notices.iter().enumerate() {
                let name = name.clone();
                list = list.child(button(("open-notice", index), name.clone()).on_click(
                    cx.listener(move |view, _, _, cx| {
                        let text = view
                            .notice_asset(&name)
                            .map(|text| text.replace("\r\n", "\n"))
                            .unwrap_or_else(|err| err.to_string());
                        if let Some(about) = &mut view.project_browser.about {
                            about.document =
                                Some((name.clone(), super::voice_policy::Notice::plain(text)));
                        }
                        cx.notify();
                    }),
                ));
            }
        }
        div()
            .flex()
            .flex_col()
            .flex_1()
            .min_h_0()
            .gap(px(10.))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .child(
                        button("about-back", Key::WorkshopBack.get(lang))
                            .on_click(cx.listener(|view, _, _, cx| view.leave_about(cx))),
                    )
                    .child(div().flex_1().child(title)),
            )
            .child(list)
    }

    pub(super) fn show_recent(&mut self, cx: &mut Context<Self>) {
        let from_library = self.project_browser.open;
        self.report_project_operation(cx, |view, cx| {
            let entries = view.project_library()?.recent_entries()?;
            if !from_library {
                view.show_projects(cx);
            }
            view.project_browser.recent_from_library = from_library;
            view.project_browser.recent_index = 0;
            view.project_browser.recent_scroll = Default::default();
            view.project_browser.recent = Some(entries);
            Ok(())
        });
    }

    pub(super) fn leave_recent(&mut self, cx: &mut Context<Self>) {
        if self.project_browser.recent_from_library {
            self.project_browser.recent = None;
            self.message = None;
            cx.notify();
        } else {
            self.close_projects(cx);
        }
    }

    fn recent_key(
        &mut self,
        event: &crate::gpui::KeyDownEvent,
        window: &mut crate::gpui::Window,
        cx: &mut Context<Self>,
    ) {
        if !self.roll_focus.is_focused(window) || self.document_transfer.is_some() {
            return;
        }
        let browser = &mut self.project_browser;
        let Some(entries) = browser.recent.as_ref() else {
            return;
        };
        let key = event.keystroke.key.as_str();
        let mods = event.keystroke.modifiers;
        if let Some(next) = super::startup::navigation::next(
            browser.recent_index,
            entries.len(),
            key,
            mods.shift,
            mods.number_of_modifiers(),
        ) {
            browser.recent_index = next;
            browser.recent_scroll.scroll_to_item(next);
        } else if !event.is_held && mods.number_of_modifiers() == 0 {
            match key {
                "escape" => self.leave_recent(cx),
                "enter" => {
                    let Some(entry) = entries.get(browser.recent_index) else {
                        return;
                    };
                    let id = entry.id().to_owned();
                    self.open_library_entry(&id, cx);
                }
                _ => return,
            }
        } else {
            return;
        }
        cx.stop_propagation();
        cx.notify();
    }

    fn render_recent(&self, nav: &Navigation, entries: &[ProjectEntry], cx: &Context<Self>) -> Div {
        let list = div()
            .id("recent-list")
            .track_scroll(&self.project_browser.recent_scroll)
            .flex()
            .flex_col()
            .flex_1()
            .min_h_0()
            .overflow_y_scroll()
            .gap(px(6.))
            .when(entries.is_empty(), |list| {
                list.child(nav.frame.status(Key::ChooseRecentEmpty))
            })
            .children(entries.iter().enumerate().map(|(index, entry)| {
                let id = entry.id().to_owned();
                let open = self
                    .editor
                    .as_ref()
                    .is_ok_and(|editor| entry.is_open(editor));
                let label = if open {
                    format!("✓ {}", entry.name())
                } else {
                    entry.name().to_owned()
                };
                nav.bind(
                    button(format!("recent-{id}"), label.clone())
                        .border_2()
                        .border_color(crate::gpui::rgba(
                            if self.project_browser.recent_index == index {
                                (palette().accent << 8) | 0xff
                            } else {
                                0
                            },
                        ))
                        .flex_none()
                        .min_h(px(44.)),
                    (1 << 26) + index,
                    &label,
                    self.project_browser.recent_index == index,
                    cx,
                    move |view, cx| view.open_library_entry(&id, cx),
                )
            }));
        div()
            .track_focus(&self.roll_focus)
            .on_key_down(cx.listener(Self::recent_key))
            .flex()
            .flex_col()
            .flex_1()
            .min_h_0()
            .gap(px(8.))
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .gap(px(6.))
                    .child(project_action(
                        nav,
                        "recent-back",
                        Key::WorkshopBack,
                        cx,
                        |view, cx| view.leave_recent(cx),
                    ))
                    .child(nav.frame.status(Key::ChooseRecent)),
            )
            .child(list)
            .when(!entries.is_empty(), |panel| {
                panel.child(project_action(
                    nav,
                    "forget-recent",
                    Key::MenuForgetRecent,
                    cx,
                    |view, cx| {
                        view.report_project_operation(cx, |view, _| {
                            view.project_library()?.forget_recent()?;
                            view.project_browser.recent = Some(Vec::new());
                            Ok(())
                        });
                    },
                ))
            })
    }

    pub(super) fn render_projects(&mut self, wide: bool, cx: &Context<Self>) -> Div {
        if let Some(entries) = &self.project_browser.recent {
            let nav = Navigation {
                frame: self
                    .accessibility
                    .recent(self.project_browser.recent_scroll.clone(), cx),
            };
            return nav.finish(self.render_recent(&nav, entries, cx));
        }
        if let Some(about) = &self.project_browser.about {
            return self.render_about(about, cx);
        }
        if let Some(review) = &self.project_browser.archive {
            return self.archive_review(review, cx);
        }
        if let Some(folder) = &self.project_browser.workspace {
            return self.workspace_panel(folder, cx);
        }
        let nav = &Navigation {
            frame: self
                .accessibility
                .projects(wide, self.project_browser.deleted, cx),
        };
        let rows = &Navigation {
            frame: if wide {
                nav.frame.list_frame()
            } else {
                nav.frame.clone()
            },
        };
        let open = self.editor.as_ref().ok();
        let mut heading = div().flex().gap(px(6.)).flex_wrap().items_center();
        if self.startup_open || open.is_some() {
            heading = heading.child(project_action(
                nav,
                "project-back",
                Key::WorkshopBack,
                cx,
                |view, cx| view.close_projects(cx),
            ));
        }
        let mut actions = div().flex().gap(px(6.)).flex_wrap().items_center();
        if open.is_some() {
            actions = actions.child(project_action(
                nav,
                "project-workspace",
                Key::MobileWorkspace,
                cx,
                |v, cx| v.open_workspace(String::new(), cx),
            ));
            actions = actions.child(nav.bind(
                button("project-history", Panel::History.label()),
                1 << 24,
                Panel::History.label(),
                false,
                cx,
                |view, cx| {
                    view.close_projects(cx);
                    view.show_panel(Panel::History, cx);
                },
            ));
        }
        let deleted = self.project_browser.deleted;
        let page = project_action(
            nav,
            "project-page",
            if deleted {
                Key::MobileProjects
            } else {
                Key::MobileRecentlyDeleted
            },
            cx,
            |view, cx| {
                view.project_browser.deleted = !view.project_browser.deleted;
                view.project_browser.selected = None;
                view.project_browser.confirm_delete = false;
                view.message = None;
                cx.notify();
            },
        );
        let heading = heading
            .flex_shrink_0()
            .child(div().flex_1().child(if deleted {
                auris_i18n::Key::MobileRecentlyDeleted.get(ui_language())
            } else {
                auris_i18n::Key::MobileProjects.get(ui_language())
            }));
        let content = div().flex().flex_col().flex_shrink_0().gap(px(8.)).child(
            actions
                .when(!deleted, |header| {
                    header.child(project_action(
                        nav,
                        "project-recent",
                        Key::CmdOpenRecent,
                        cx,
                        |view, cx| view.show_recent(cx),
                    ))
                })
                .child(page)
                .child(project_action(
                    nav,
                    "project-about",
                    Key::CmdAbout,
                    cx,
                    |view, cx| view.show_about(cx),
                )),
        );
        let content = content.when(!deleted, |content| {
            content
                .child(
                    div()
                        .flex()
                        .flex_wrap()
                        .gap(px(6.))
                        .child(project_action(
                            nav,
                            "project-new",
                            Key::CmdNewProject,
                            cx,
                            |view, cx| view.new_empty_project(cx),
                        ))
                        .child(project_action(
                            nav,
                            "project-import",
                            Key::MobileImportFolder,
                            cx,
                            |view, cx| {
                                view.report_project_operation(cx, |view, cx| {
                                    view.start_folder_transfer(tempfile::tempdir()?, None, cx)
                                })
                            },
                        ))
                        .children(open.map(|_| {
                            project_action(
                                nav,
                                "project-export",
                                Key::MobileExportFolder,
                                cx,
                                |view, cx| view.review_project_copy(ProjectDestination::Folder, cx),
                            )
                        }))
                        .child(project_action(
                            nav,
                            "import-midi",
                            Key::MobileImportMidi,
                            cx,
                            |view, cx| view.import_media(super::media::ImportMedia::Midi, cx),
                        ))
                        .children(open.map(|_| {
                            project_action(
                                nav,
                                "export-midi",
                                Key::MobileExportMidi,
                                cx,
                                |view, cx| view.export_midi(cx),
                            )
                        }))
                        .children(open.map(|editor| {
                            let suggested = if editor.needs_save_as() {
                                proposed_name(editor.document())
                            } else {
                                copy_name(editor.document())
                            };
                            project_action(
                                nav,
                                "project-save-as",
                                Key::MenuSaveAsItem,
                                cx,
                                move |view, cx| {
                                    view.ask_project_name(NameAction::SaveAs, &suggested, cx)
                                },
                            )
                        })),
                )
                .child(
                    div()
                        .flex()
                        .flex_wrap()
                        .gap(px(6.))
                        .child(project_action(
                            nav,
                            "open-project-file",
                            Key::MobileOpenFile,
                            cx,
                            |view, cx| view.open_project_file(cx),
                        ))
                        .when(open.is_some_and(|editor| !editor.needs_save_as()), |row| {
                            row.child(project_action(
                                nav,
                                "project-collect-assets",
                                Key::MenuCollectAssetsItem,
                                cx,
                                |view, cx| {
                                    view.report_project_operation(cx, |view, cx| {
                                        view.start_collect_assets(cx)
                                    });
                                },
                            ))
                        })
                        .children(
                            open.map(|_| {
                                [
                                    project_action(
                                        nav,
                                        "export-project-zip",
                                        Key::MobileExportZip,
                                        cx,
                                        |view, cx| {
                                            view.review_project_copy(
                                                ProjectDestination::SaveZip,
                                                cx,
                                            )
                                        },
                                    ),
                                    project_action(
                                        nav,
                                        "share-project",
                                        Key::MobileShareProject,
                                        cx,
                                        |view, cx| {
                                            view.review_project_copy(
                                                ProjectDestination::ShareZip,
                                                cx,
                                            )
                                        },
                                    ),
                                    project_action(
                                        nav,
                                        "export-audio",
                                        Key::CmdExportWav,
                                        cx,
                                        |view, cx| {
                                            view.show_audio_export(
                                                AudioExportTarget::Mix,
                                                false,
                                                cx,
                                            )
                                        },
                                    ),
                                    project_action(
                                        nav,
                                        "share-audio",
                                        Key::ShareAudio,
                                        cx,
                                        |view, cx| {
                                            view.show_audio_export(AudioExportTarget::Mix, true, cx)
                                        },
                                    ),
                                    project_action(
                                        nav,
                                        "export-note-roll",
                                        Key::CmdExportVideo,
                                        cx,
                                        |view, cx| view.show_video_export(cx),
                                    ),
                                    project_action(
                                        nav,
                                        "export-cycle",
                                        AudioExportTarget::Cycle.command(),
                                        cx,
                                        |view, cx| {
                                            view.show_audio_export(
                                                AudioExportTarget::Cycle,
                                                false,
                                                cx,
                                            )
                                        },
                                    ),
                                    project_action(
                                        nav,
                                        "export-stems",
                                        AudioExportTarget::Stems.command(),
                                        cx,
                                        |view, cx| {
                                            view.show_audio_export(
                                                AudioExportTarget::Stems,
                                                false,
                                                cx,
                                            )
                                        },
                                    ),
                                    project_action(
                                        nav,
                                        "export-sections",
                                        AudioExportTarget::Sections.command(),
                                        cx,
                                        |view, cx| {
                                            view.show_audio_export(
                                                AudioExportTarget::Sections,
                                                false,
                                                cx,
                                            );
                                        },
                                    ),
                                ]
                            })
                            .into_iter()
                            .flatten(),
                        ),
                )
        });
        let content = content.when(!deleted, |content| {
            let unsaved = open.is_some_and(Editor::needs_save_as);
            if !unsaved && !self.recovery.available() {
                return content;
            }
            content.child(
                div()
                    .flex()
                    .flex_wrap()
                    .gap(px(6.))
                    .when(self.recovery.available(), |actions| {
                        actions.child(project_action(
                            nav,
                            "project-recovery",
                            Key::Recover,
                            cx,
                            |view, cx| {
                                view.recovery.dialog = RecoveryDialog::Snapshot;
                                view.message = None;
                                cx.notify();
                            },
                        ))
                    })
                    .when(unsaved, |actions| {
                        actions.child(project_action(
                            nav,
                            "project-discard-unsaved",
                            Key::DiscardUnsavedProject,
                            cx,
                            |view, cx| {
                                view.recovery.dialog = RecoveryDialog::DiscardCurrent;
                                view.message = None;
                                cx.notify();
                            },
                        ))
                    }),
            )
        });
        // Keep navigation visible even when the actions alone exceed the viewport.
        let layout = |list: Div| {
            let body = div().flex().flex_1().min_h_0().gap(px(8.));
            let scroll = |id: &'static str| {
                div()
                    .id(id)
                    .flex()
                    .flex_col()
                    .flex_1()
                    .min_h_0()
                    .min_w_0()
                    .gap(px(8.))
                    .overflow_y_scroll()
            };
            let body = if wide {
                body.child(
                    scroll("project-actions")
                        .track_scroll(&nav.frame.scroll)
                        .child(content),
                )
                .child(
                    scroll("project-list")
                        .track_scroll(&rows.frame.scroll)
                        .child(list),
                )
            } else {
                body.child(
                    scroll("project-browser")
                        .track_scroll(&nav.frame.scroll)
                        .child(content)
                        .child(list),
                )
            };
            nav.finish(
                div()
                    .flex()
                    .flex_col()
                    .flex_1()
                    .min_h_0()
                    .gap(px(8.))
                    .child(heading)
                    .child(body),
            )
        };
        let Some(library) = &self.projects else {
            return layout(div());
        };
        let entries = match library.entries(deleted) {
            Ok(entries) => entries,
            Err(error) => {
                return layout(rows.frame.readable(
                    div().child(error.to_string()),
                    0,
                    error.to_string(),
                ));
            }
        };
        let list = div().flex().flex_col().flex_shrink_0().gap(px(6.));
        let list = list.when_some(
            open.filter(|editor| !deleted && !editor.missing_assets().is_empty()),
            |list, editor| {
                let missing = editor.missing_assets();
                let lines = super::missing_assets::notice_lines(ui_language(), missing, |id| {
                    editor.project().track(id).map(|t| t.name.clone())
                });
                list.child(
                    div()
                        .flex()
                        .flex_col()
                        .flex_none()
                        .gap(px(4.))
                        .p_2()
                        .when(super::missing_assets::wants_notice(missing), |notice| {
                            notice
                                .bg(rgb(palette().warning_soft()))
                                .text_color(rgb(palette().warning))
                        })
                        .child(rows.frame.status(Key::MissingAudioTitle))
                        .children(lines.into_iter().enumerate().map(|(i, line)| {
                            rows.frame
                                .readable(div().child(line.clone()), i + 1, line.to_string())
                        })),
                )
            },
        );
        let list = list.when_some(open.filter(|_| !deleted), |list, editor| {
            list.children(editor.session().input_projects().map(|(id, title, _)| {
                div()
                    .flex()
                    .flex_col()
                    .flex_none()
                    .gap(px(4.))
                    .child(format!(
                        "{} #{id} · {title}",
                        Key::MobileInputSong.get(ui_language())
                    ))
                    .child(rows.bind(
                        button(
                            ("detach-song", id as usize),
                            Key::MobileInputDetach.get(ui_language()),
                        ),
                        (1 << 25) + id as usize,
                        &format!("{} · {title}", Key::MobileInputDetach.get(ui_language())),
                        false,
                        cx,
                        move |view, cx| {
                            if let Ok(editor) = &mut view.editor {
                                editor.detach_input(id);
                                view.message = None;
                                cx.notify();
                            }
                        },
                    ))
            }))
        });
        if entries.is_empty() {
            return layout(list.child(rows.frame.status(if deleted {
                auris_i18n::Key::MobileNoDeletedProjects
            } else {
                auris_i18n::Key::MobileNoProjects
            })));
        }
        layout(
            list.children(entries.iter().enumerate().map(|(index, entry)| {
                self.project_row(
                    rows,
                    index,
                    entry,
                    open.is_some_and(|editor| entry.is_open(editor)),
                    cx,
                )
            })),
        )
    }

    fn project_row(
        &self,
        nav: &Navigation,
        index: usize,
        entry: &ProjectEntry,
        open: bool,
        cx: &Context<Self>,
    ) -> Div {
        let id = entry.id();
        let selected = self.project_browser.selected.as_deref() == Some(id);
        let name = entry.name();
        let label = if open {
            format!("\u{2713} {name}")
        } else {
            name.to_owned()
        };
        let selected_id = id.to_owned();
        let row = div()
            .flex()
            .flex_col()
            .flex_shrink_0()
            .gap(px(4.))
            .child(nav.bind(
                button(format!("project-{id}"), label.clone()).bg(rgb(if selected {
                    palette().selected
                } else {
                    palette().raised
                })),
                (1 << 26) + index,
                &label,
                selected,
                cx,
                move |view, cx| {
                    view.project_browser.confirm_input = None;
                    view.project_browser.selected = Some(selected_id.clone());
                    view.project_browser.confirm_delete = false;
                    view.message = None;
                    cx.notify();
                },
            ));
        if !selected {
            return row;
        }
        let actions = div().flex().flex_wrap().gap(px(6.));
        if self.project_browser.deleted {
            let id = id.to_owned();
            let name = name.to_owned();
            return row.child(actions.child(project_action(
                nav,
                "project-restore",
                Key::HistoryRestore,
                cx,
                move |view, cx| {
                    view.try_project_name(NameAction::Restore(id.clone()), &name, cx);
                },
            )));
        }
        if self.project_browser.confirm_delete {
            let id = id.to_owned();
            return row
                .child({
                    let warning =
                        auris_i18n::messages::mobile_confirm_project_removal(ui_language(), name);
                    nav.frame.readable(div().child(warning.clone()), 0, warning)
                })
                .child(
                    actions
                        .child(project_action(
                            nav,
                            "project-cancel-delete",
                            Key::Cancel,
                            cx,
                            |view, cx| {
                                view.project_browser.confirm_delete = false;
                                cx.notify();
                            },
                        ))
                        .child(project_action(
                            nav,
                            "project-confirm-delete",
                            Key::MobileDeleteProject,
                            cx,
                            move |view, cx| {
                                view.report_project_operation(cx, |view, _| {
                                    view.delete_project(&id, open)
                                });
                            },
                        )),
                );
        }
        let attached = self
            .editor
            .as_ref()
            .is_ok_and(|editor| entry.input_id(editor).is_some());
        let actions = if !open && !attached && !self.agent.busy && self.editor.is_ok() {
            if self.project_browser.confirm_input.as_deref() == Some(id) {
                let selected = entry.clone();
                return row.child(nav.frame.status(Key::MobileInputWarning)).child(
                    actions
                        .child(project_action(
                            nav,
                            "input-cancel",
                            Key::Cancel,
                            cx,
                            |view, cx| {
                                view.project_browser.confirm_input = None;
                                cx.notify();
                            },
                        ))
                        .child(project_action(
                            nav,
                            "input-confirm",
                            Key::AgentRuleAllow,
                            cx,
                            move |view, cx| {
                                view.report_project_operation(cx, |view, cx| {
                                    view.start_input_song(selected.clone(), cx)
                                });
                            },
                        )),
                );
            }
            let id = id.to_owned();
            actions.child(project_action(
                nav,
                "input-song",
                Key::MobileInputAdd,
                cx,
                move |view, cx| {
                    view.project_browser.confirm_input = Some(id.clone());
                    cx.notify();
                },
            ))
        } else {
            actions
        };
        let open_id = id.to_owned();
        let rename_id = id.to_owned();
        let name = name.to_owned();
        let actions = actions.child(project_action(
            nav,
            "project-open",
            Key::ChooseOpen,
            cx,
            move |view, cx| {
                view.open_library_entry(&open_id, cx);
            },
        ));
        if attached {
            // Keep the source folder stable while the agent can request new excerpts.
            return row
                .child(actions)
                .child(nav.frame.status(Key::MobileInputInUse));
        }
        row.child(
            actions
                .child(project_action(
                    nav,
                    "project-rename",
                    Key::Rename,
                    cx,
                    move |view, cx| {
                        view.ask_project_name(NameAction::Rename(rename_id.clone()), &name, cx);
                    },
                ))
                .child(project_action(
                    nav,
                    "project-delete",
                    Key::MenuDelete,
                    cx,
                    |view, cx| {
                        view.project_browser.confirm_delete = true;
                        cx.notify();
                    },
                )),
        )
    }

    fn start_collect_assets(&mut self, cx: &mut Context<Self>) -> Result<()> {
        self.agent.can_leave_project()?;
        let editor = self
            .editor
            .as_ref()
            .map_err(|_| crate::gpui_roll::open_project_first())?;
        let job = editor.session().begin_collect_assets()?;
        let progress = super::export_progress::ExportProgress::new(Key::CmdCollectAssets);
        self.document_transfer = Some(Key::CmdCollectAssets);
        self.track_export(progress.clone(), cx);
        let executor = cx.background_executor().clone();
        cx.spawn(async move |view, cx| {
            let result = executor.spawn(async move { progress.collect(job) }).await;
            let _ = view.update(cx, |view, cx| {
                view.document_transfer = None;
                view.export_progress = None;
                view.report_project_operation(cx, |view, _| {
                    use auris_i18n::messages;
                    let lang = ui_language();
                    let editor = view
                        .editor
                        .as_mut()
                        .map_err(|_| crate::gpui_roll::open_project_first())?;
                    let message = match result {
                        None => Key::BackgroundCommandCancelled.get(lang).to_owned(),
                        Some(output) => match editor.finish_asset_collection(output)? {
                            None => Key::BackgroundCommandChanged.get(lang).to_owned(),
                            Some(0) if !editor.missing_assets().is_empty() => {
                                Key::MissingAudioTitle.get(lang).to_owned()
                            }
                            Some(0) => messages::assets_already_collected(lang).to_string(),
                            Some(count) => messages::assets_collected(lang, count).to_string(),
                        },
                    };
                    view.message = Some(message.into());
                    Ok(())
                });
            });
        })
        .detach();
        Ok(())
    }

    fn start_input_song(&mut self, entry: ProjectEntry, cx: &mut Context<Self>) -> Result<()> {
        let editor = self
            .editor
            .as_ref()
            .map_err(|_| crate::gpui_roll::open_project_first())?;
        if self.agent.busy
            || self.document_transfer.is_some()
            || entry.is_open(editor)
            || self.project_browser.confirm_input.as_deref() != Some(entry.id())
        {
            return Err(Key::MobileReferenceUnavailable.get(ui_language()).into());
        }
        let document = editor.session().agent_document();
        self.project_browser.confirm_input = None;
        self.document_transfer = Some(Key::MobileInputLoading);
        let executor = cx.background_executor().clone();
        cx.spawn(async move |view, cx| {
            let input = executor.spawn(async move { entry.prepare_input() }).await;
            let _ = view.update(cx, |view, cx| {
                view.document_transfer = None;
                view.report_project_operation(cx, |view, _| {
                    if view.agent.busy {
                        return Err(Key::MobileAgentRequestRunning.get(ui_language()).into());
                    }
                    let editor = view
                        .editor
                        .as_mut()
                        .map_err(|_| crate::gpui_roll::open_project_first())?;
                    editor.attach_input(&document, input?)?;
                    Ok(())
                });
            });
        })
        .detach();
        Ok(())
    }

    fn open_library_entry(&mut self, open_id: &str, cx: &mut Context<Self>) {
        self.report_project_operation(cx, |view, cx| {
            let entry = view.project_library()?.find(open_id, false)?;
            if !view
                .editor
                .as_ref()
                .is_ok_and(|editor| entry.is_open(editor))
            {
                view.prepare_project_switch()?;
                let library = view.project_library()?;
                let editor = library.open(open_id)?;
                library.set_active(open_id)?;
                view.replace_project(Ok(editor));
            }
            view.startup_open = false;
            view.startup_from_editor = false;
            view.close_projects(cx);
            view.message = view
                .editor
                .as_ref()
                .ok()
                .and_then(Editor::opening_notice)
                .map(Into::into);
            Ok(())
        });
    }

    pub(super) fn close_projects(&mut self, cx: &mut Context<Self>) {
        self.watch_signal_flow(!self.startup_open && self.panel == Panel::SignalFlow);
        self.project_browser = ProjectBrowser::default();
        self.message = None;
        cx.notify();
    }

    pub(super) fn save_current_project(&mut self, cx: &mut Context<Self>) {
        if let Ok(editor) = &self.editor
            && editor.needs_save_as()
        {
            let suggested = proposed_name(editor.document());
            self.ask_project_name(NameAction::SaveAs, &suggested, cx);
            return;
        }
        self.report_project_operation(cx, |view, _| {
            let editor = view
                .editor
                .as_mut()
                .map_err(|_| crate::gpui_roll::open_project_first())?;
            editor.save()?;
            view.autosave.reset();
            Ok(())
        });
    }

    pub(super) fn new_empty_project(&mut self, cx: &mut Context<Self>) {
        self.ask_project_name(NameAction::Create, "", cx);
    }

    fn ask_project_name(&mut self, action: NameAction, initial: &str, cx: &mut Context<Self>) {
        self.prompt_project_name(action, initial, None, cx);
    }

    fn prompt_project_name(
        &mut self,
        action: NameAction,
        initial: &str,
        issue: Option<crate::projects::NameIssue>,
        cx: &mut Context<Self>,
    ) {
        let title = match action {
            NameAction::Create => Key::CmdNewProject,
            NameAction::SaveAs => Key::CmdSaveAs,
            NameAction::Rename(_) => Key::MobileRenameProject,
            NameAction::Restore(_) => Key::MobileRestoreProjectAs,
        };
        let title = crate::gpui_text_input::DialogTitle::new(|lang| {
            let mut label = title.get(lang).to_owned();
            if let Some(issue) = issue {
                label.push('\n');
                label.push_str(issue.key().get(lang));
            }
            label
        });
        self.request_text(
            title,
            initial,
            move |view, name, cx| {
                view.try_project_name(action, name, cx);
            },
            cx,
        );
    }

    fn try_project_name(&mut self, action: NameAction, name: &str, cx: &mut Context<Self>) {
        self.report_project_operation(cx, |view, cx| {
            if let Err(error) = view.apply_project_name(&action, name, cx) {
                if let Some(issue) = error.downcast_ref::<crate::projects::NameIssue>() {
                    view.prompt_project_name(action, name, Some(*issue), cx);
                } else {
                    return Err(error);
                }
            }
            Ok(())
        });
    }

    fn apply_project_name(
        &mut self,
        action: &NameAction,
        name: &str,
        cx: &mut Context<Self>,
    ) -> Result<()> {
        // Check before stopping playback or saving the current document. The library
        // still checks again when reserving the destination.
        let name = match action {
            NameAction::Create | NameAction::SaveAs => {
                self.project_library()?.available_name(name, None)?
            }
            NameAction::Rename(_) | NameAction::Restore(_) => name,
        };
        match action {
            NameAction::Create => {
                self.prepare_project_switch()?;
                let editor = self.project_library()?.create(name)?;
                self.replace_project(Ok(editor));
                self.close_projects(cx);
            }
            NameAction::SaveAs => {
                self.agent.can_leave_project()?;
                self.suspend_audio()?;
                let library = self.projects.as_ref().ok_or(
                    auris_i18n::Key::MobileStorageUnavailable.get(crate::gpui_roll::ui_language()),
                )?;
                let editor = self
                    .editor
                    .as_mut()
                    .map_err(|_| crate::gpui_roll::open_project_first())?;
                let missing = library.save_as(editor, name)?;
                self.autosave.reset();
                self.disconnect_project_agent();
                if self.panel == Panel::Agent {
                    self.open_agent_history(cx);
                }
                self.close_projects(cx);
                if missing != 0 {
                    self.message = Some(
                        auris_i18n::messages::saved_uncollected(ui_language(), name, missing)
                            .into(),
                    );
                }
            }
            NameAction::Restore(id) => {
                self.project_library()?.restore(id, Some(name))?;
                self.project_browser.selected = None;
            }
            NameAction::Rename(id) => {
                let library = self.projects.as_ref().ok_or(
                    auris_i18n::Key::MobileStorageUnavailable.get(crate::gpui_roll::ui_language()),
                )?;
                library.rename(id, name, self.editor.as_mut().ok())?;
            }
        }
        Ok(())
    }

    pub(super) fn report_project_operation(
        &mut self,
        cx: &mut Context<Self>,
        action: impl FnOnce(&mut Self, &mut Context<Self>) -> Result<()>,
    ) {
        self.message = None;
        if let Err(error) = action(self, cx) {
            self.message = Some(super::failure_text(error.as_ref()).into());
        }
        cx.notify();
    }

    pub(super) fn project_library(&self) -> Result<&crate::projects::ProjectLibrary> {
        self.projects.as_ref().ok_or_else(|| {
            auris_i18n::Key::MobileStorageUnavailable
                .get(crate::gpui_roll::ui_language())
                .into()
        })
    }

    pub(super) fn start_folder_transfer(
        &mut self,
        staging: tempfile::TempDir,
        copy: Option<super::project_share::ReviewedCopy>,
        cx: &mut Context<Self>,
    ) -> Result<()> {
        let export = copy.is_some();
        let import_folder = staging.path().join("Incoming");
        if !export {
            std::fs::create_dir(&import_folder)?;
        }
        self.document_transfer = Some(Key::MobileTransferringProject);
        let executor = cx.background_executor().clone();
        cx.spawn(async move |view, cx| {
            let completed = async {
                let (folder, missing) = if let Some(copy) = copy {
                    executor.spawn(async move { copy.write() }).await?
                } else {
                    (import_folder, 0)
                };
                let reply = crate::gpui_project_picker::request(&folder, export)?;
                crate::gpui_project_picker::picked_folder(&executor, reply)
                    .await
                    .map(|accepted| accepted.then_some((folder, missing)))
            }
            .await;
            let _ = view.update(cx, |view, cx| {
                view.document_transfer = None;
                view.report_project_operation(cx, |view, cx| {
                    if let Some((folder, missing)) = completed? {
                        view.finish_folder_transfer(export, folder, missing, cx)?;
                    }
                    Ok(())
                });
            });
            drop(staging);
        })
        .detach();
        Ok(())
    }

    fn finish_folder_transfer(
        &mut self,
        export: bool,
        folder: PathBuf,
        missing: usize,
        cx: &mut Context<Self>,
    ) -> Result<()> {
        if export {
            self.message = Some(if missing == 0 {
                Key::MobileFolderExported.get(ui_language()).into()
            } else {
                auris_i18n::messages::mobile_export_missing(ui_language(), missing).into()
            });
        } else {
            self.message = self.open_project_folder(&folder, cx)?.map(Into::into);
        }
        Ok(())
    }

    pub(super) fn open_project_folder(
        &mut self,
        folder: &Path,
        cx: &mut Context<Self>,
    ) -> Result<Option<String>> {
        self.prepare_project_switch()?;
        let editor = self.project_library()?.install_import(folder)?;
        let notice = editor.opening_notice();
        self.replace_project(Ok(editor));
        self.close_projects(cx);
        Ok(notice)
    }

    pub(super) fn prepare_project_switch(&mut self) -> Result<()> {
        self.agent.can_leave_project()?;
        self.suspend_audio()?;
        if let Ok(editor) = &mut self.editor {
            if editor.needs_save_as() {
                return Err(Key::MobileResolveRecovery.get(ui_language()).into());
            }
            editor.save()?;
        }
        Ok(())
    }

    fn disconnect_project_agent(&mut self) {
        // A pending approval belongs to its old document, even though track and clip ids may
        // happen to be the same after a switch or Save As.
        self.agent_poll.take();
        self.close_agent_file_preview();
        if let Ok(editor) = &mut self.editor {
            self.agent.stop(editor);
        }
        self.agent = crate::gpui_agent::AgentPanel::new(
            self.projects
                .as_ref()
                .map(crate::projects::ProjectLibrary::agent_settings_path),
            self.projects
                .as_ref()
                .map(crate::projects::ProjectLibrary::voices_directory),
        );
    }

    pub(super) fn replace_project(&mut self, editor: Result<Editor>) {
        self.autosave.reset();
        self.chord_analysis.clear();
        self.drum_analysis.reset();
        self.timbre_colours = Default::default();
        self.timbre_finder = Default::default();
        self.hum_analysis.cancel();
        self.singer.cancel();
        self.recovery.dialog = RecoveryDialog::Hidden;
        self.disconnect_project_agent();
        self.audio_export.cancel();
        self.video_export.close_dialog();
        self.versions = Default::default();
        self.envelope_drag = None;
        self.performance_added.clear();
        self.chain = Default::default();
        self.parameter_scroll = crate::gpui::ScrollHandle::new();
        self.pad_list = None;
        self.pad_choke = None;
        self.sample_layers = None;
        if editor.is_ok() {
            self.startup_open = false;
            self.startup_from_editor = false;
            self.close_workshop();
        }
        self.editor = editor;
        self.playhead = None;
        self.count_in_beats = 0;
        self.transport_open = false;
        self.panel = if self.editor.as_ref().is_ok_and(Editor::opens_in_arrangement) {
            Panel::Arrangement
        } else {
            Panel::Roll
        };
        self.soundfonts = Default::default();
        self.lane_page = None;
        self.grid.reset_score();
        self.event_list = Default::default();
        self.curve_lane = Default::default();
        self.arrangement = Default::default();
        self.spectrograms.clear();
        self.signal_flow = None;
        self.master_mixer = false;
        self.effect_in_editor = None;
        self.parameter_preview = None;
        self.parameter_choice = None;
        self.part = Default::default();
    }

    fn delete_project(&mut self, id: &str, open: bool) -> Result<()> {
        if open {
            self.prepare_project_switch()?;
        }
        self.project_library()?.delete(id)?;
        self.project_browser.selected = None;
        self.project_browser.confirm_delete = false;
        if open {
            self.replace_project(Err(Key::MobileProjectClosed.get(ui_language()).into()));
            self.project_library()?.set_active("")?;
        }
        Ok(())
    }
}

fn copy_name(document: &Path) -> String {
    document.file_stem().map_or_else(
        || Key::MenuCopy.get(ui_language()).to_owned(),
        |name| auris_i18n::messages::copy_of(ui_language(), &name.to_string_lossy()),
    )
}

fn proposed_name(document: &Path) -> String {
    document.file_stem().map_or_else(
        || Key::RecoveryUntitled.get(ui_language()).to_owned(),
        |name| name.to_string_lossy().into_owned(),
    )
}
