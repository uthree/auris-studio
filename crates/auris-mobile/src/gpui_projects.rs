use std::path::Path;

use crate::{
    editor::{Editor, Result},
    gpui::{Context, Div, div, prelude::*, px, rgb},
    projects::ProjectEntry,
};

use super::{Panel, PianoRoll, button};

#[derive(Default)]
pub(super) struct ProjectBrowser {
    pub(super) open: bool,
    deleted: bool,
    selected: Option<String>,
    confirm_delete: bool,
}

enum NameAction {
    Create,
    SaveAs,
    Rename(String),
}

impl PianoRoll {
    pub(super) fn show_projects(&mut self, cx: &mut Context<Self>) {
        self.project_browser = ProjectBrowser {
            open: true,
            ..ProjectBrowser::default()
        };
        self.grid.cancel_paste();
        self.message = None;
        cx.notify();
    }

    pub(super) fn render_projects(&self, cx: &Context<Self>) -> Div {
        let open = self.editor.as_ref().ok();
        let mut heading = div().flex().gap(px(6.)).flex_wrap().items_center();
        if open.is_some() {
            heading = heading.child(
                button("project-back", "Back")
                    .on_click(cx.listener(|view, _, _, cx| view.close_projects(cx))),
            );
        }
        let deleted = self.project_browser.deleted;
        let page = button(
            "project-page",
            if deleted {
                "Projects"
            } else {
                "Recently Deleted"
            },
        )
        .on_click(cx.listener(|view, _, _, cx| {
            view.project_browser.deleted = !view.project_browser.deleted;
            view.project_browser.selected = None;
            view.project_browser.confirm_delete = false;
            view.message = None;
            cx.notify();
        }));
        let content = div()
            .flex()
            .flex_col()
            .flex_1()
            .min_h_0()
            .gap(px(8.))
            .child(
                heading
                    .child(div().flex_1().child(if deleted {
                        "Recently Deleted"
                    } else {
                        "Projects"
                    }))
                    .child(page),
            );
        let content = content.when(!deleted, |content| {
            content.child(
                div()
                    .flex()
                    .flex_wrap()
                    .gap(px(6.))
                    .child(button("project-new", "New Project").on_click(cx.listener(
                        |view, _, _, cx| view.ask_project_name(NameAction::Create, "", cx),
                    )))
                    .children(open.map(|editor| {
                        let suggested = copy_name(editor.document());
                        button("project-save-as", "Save As\u{2026}").on_click(cx.listener(
                            move |view, _, _, cx| {
                                view.ask_project_name(NameAction::SaveAs, &suggested, cx)
                            },
                        ))
                    })),
            )
        });
        let Some(library) = &self.projects else {
            return content;
        };
        let entries = match library.entries(deleted) {
            Ok(entries) => entries,
            Err(error) => return content.child(error.to_string()),
        };
        if entries.is_empty() {
            return content.child(if deleted {
                "No deleted projects"
            } else {
                "No projects"
            });
        }
        let list = div()
            .id("project-list")
            .flex()
            .flex_col()
            .flex_1()
            .min_h_0()
            .overflow_y_scroll()
            .gap(px(6.));
        content.child(list.children(entries.iter().map(|entry| {
            self.project_row(entry, open.is_some_and(|editor| entry.is_open(editor)), cx)
        })))
    }

    fn project_row(&self, entry: &ProjectEntry, open: bool, cx: &Context<Self>) -> Div {
        let id = entry.id();
        let selected = self.project_browser.selected.as_deref() == Some(id);
        let name = entry.name();
        let label = if open {
            format!("{name} (Open)")
        } else {
            name.to_owned()
        };
        let selected_id = id.to_owned();
        let row = div().flex().flex_col().flex_shrink_0().gap(px(4.)).child(
            button(format!("project-{id}"), label)
                .bg(rgb(if selected { 0x26635f } else { 0x354760 }))
                .on_click(cx.listener(move |view, _, _, cx| {
                    view.project_browser.selected = Some(selected_id.clone());
                    view.project_browser.confirm_delete = false;
                    view.message = None;
                    cx.notify();
                })),
        );
        if !selected {
            return row;
        }
        let actions = div().flex().flex_wrap().gap(px(6.));
        if self.project_browser.deleted {
            let id = id.to_owned();
            return row.child(actions.child(button("project-restore", "Restore").on_click(
                cx.listener(move |view, _, _, cx| {
                    view.report_project_operation(cx, |view, _| {
                        view.project_library()?.restore(&id)?;
                        view.project_browser.selected = None;
                        Ok(())
                    });
                }),
            )));
        }
        if self.project_browser.confirm_delete {
            let id = id.to_owned();
            return row
                .child(format!("Move {name} to Recently Deleted?"))
                .child(
                    actions
                        .child(
                            button("project-cancel-delete", "Cancel").on_click(cx.listener(
                                |view, _, _, cx| {
                                    view.project_browser.confirm_delete = false;
                                    cx.notify();
                                },
                            )),
                        )
                        .child(
                            button("project-confirm-delete", "Delete Project")
                                .bg(rgb(0x654454))
                                .on_click(cx.listener(move |view, _, _, cx| {
                                    view.report_project_operation(cx, |view, _| {
                                        view.delete_project(&id, open)
                                    });
                                })),
                        ),
                );
        }
        let open_id = id.to_owned();
        let rename_id = id.to_owned();
        let name = name.to_owned();
        row.child(
            actions
                .child(button("project-open", "Open").on_click(cx.listener(
                    move |view, _, _, cx| {
                        view.report_project_operation(cx, |view, cx| {
                            if !open {
                                view.prepare_project_switch()?;
                                let library = view.project_library()?;
                                let editor = library.open(&open_id)?;
                                library.set_active(&open_id)?;
                                view.replace_project(Ok(editor));
                            }
                            view.close_projects(cx);
                            Ok(())
                        });
                    },
                )))
                .child(button("project-rename", "Rename").on_click(cx.listener(
                    move |view, _, _, cx| {
                        view.ask_project_name(NameAction::Rename(rename_id.clone()), &name, cx);
                    },
                )))
                .child(button("project-delete", "Delete").on_click(cx.listener(
                    |view, _, _, cx| {
                        view.project_browser.confirm_delete = true;
                        cx.notify();
                    },
                ))),
        )
    }

    fn close_projects(&mut self, cx: &mut Context<Self>) {
        self.project_browser = ProjectBrowser::default();
        self.message = None;
        cx.notify();
    }

    fn ask_project_name(&mut self, action: NameAction, initial: &str, cx: &mut Context<Self>) {
        let title = match action {
            NameAction::Create => "New Project",
            NameAction::SaveAs => "Save Project As",
            NameAction::Rename(_) => "Rename Project",
        };
        self.request_text(
            title,
            initial,
            move |view, name, cx| {
                view.report_project_operation(cx, |view, cx| {
                    view.apply_project_name(action, name, cx)
                });
            },
            cx,
        );
    }

    fn apply_project_name(
        &mut self,
        action: NameAction,
        name: &str,
        cx: &mut Context<Self>,
    ) -> Result<()> {
        match action {
            NameAction::Create => {
                self.prepare_project_switch()?;
                let editor = self.project_library()?.create(name)?;
                self.replace_project(Ok(editor));
                self.close_projects(cx);
            }
            NameAction::SaveAs => {
                self.prepare_project_switch()?;
                let library = self
                    .projects
                    .as_ref()
                    .ok_or("Project storage is unavailable")?;
                let editor = self.editor.as_mut().map_err(|_| "Open a project first")?;
                let missing = library.save_as(editor, name)?;
                self.disconnect_project_agent();
                self.close_projects(cx);
                if missing != 0 {
                    self.message = Some(
                        format!("Saved with {missing} assets that could not be copied").into(),
                    );
                }
            }
            NameAction::Rename(id) => {
                let library = self
                    .projects
                    .as_ref()
                    .ok_or("Project storage is unavailable")?;
                library.rename(&id, name, self.editor.as_mut().ok())?;
            }
        }
        Ok(())
    }

    fn report_project_operation(
        &mut self,
        cx: &mut Context<Self>,
        action: impl FnOnce(&mut Self, &mut Context<Self>) -> Result<()>,
    ) {
        self.message = None;
        if let Err(error) = action(self, cx) {
            self.message = Some(error.to_string().into());
        }
        cx.notify();
    }

    fn project_library(&self) -> Result<&crate::projects::ProjectLibrary> {
        self.projects
            .as_ref()
            .ok_or_else(|| "Project storage is unavailable".into())
    }

    fn prepare_project_switch(&mut self) -> Result<()> {
        self.suspend_audio()?;
        if let Ok(editor) = &mut self.editor {
            editor.save()?;
        }
        Ok(())
    }

    fn disconnect_project_agent(&mut self) {
        // A pending approval belongs to its old document, even though track and clip ids may
        // happen to be the same after a switch or Save As.
        self.agent_poll.take();
        if let Ok(editor) = &mut self.editor {
            self.agent.stop(editor);
        }
        self.agent = crate::gpui_agent::AgentPanel::new(
            self.projects
                .as_ref()
                .map(crate::projects::ProjectLibrary::agent_settings_path),
        );
    }

    fn replace_project(&mut self, editor: Result<Editor>) {
        self.disconnect_project_agent();
        self.editor = editor;
        self.audio = Default::default();
        self.playhead = None;
        self.count_in_beats = 0;
        self.transport_open = false;
        self.panel = Panel::Roll;
        self.soundfonts = Default::default();
        self.lane_page = None;
        self.grid = Default::default();
        self.arrangement = Default::default();
        self.master_mixer = false;
        self.effect_in_editor = None;
        self.parameter_preview = None;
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
            self.replace_project(Err("No project is open".into()));
            self.project_library()?.set_active("")?;
        }
        Ok(())
    }
}

fn copy_name(document: &Path) -> String {
    document.file_stem().map_or_else(
        || "Copy".to_owned(),
        |name| format!("{} Copy", name.to_string_lossy()),
    )
}
