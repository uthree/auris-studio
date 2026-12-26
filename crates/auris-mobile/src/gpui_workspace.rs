//! Android document picker and share sheet for the agent workspace.
use super::{PianoRoll, button, media::picked_file, project_share::FileReport, ui_language};
use crate::gpui_roll::palette;
use crate::{
    editor::Result,
    gpui::{Context, Div, div, prelude::*, px, rgb},
    gpui_document_picker,
    workspace_files::{self, Folder},
};
use auris_i18n::Key;

const PAGE: usize = 32;

impl PianoRoll {
    pub(super) fn workspace_back(&mut self, cx: &mut Context<Self>) {
        if let Some(parent) = self
            .project_browser
            .workspace
            .as_ref()
            .and_then(Folder::parent)
        {
            self.open_workspace(parent, cx);
        } else {
            self.project_browser.workspace = None;
            self.message = None;
            cx.notify();
        }
    }

    pub(super) fn open_workspace(&mut self, folder: String, cx: &mut Context<Self>) {
        self.report_project_operation(cx, move |view, cx| view.workspace_read(folder, false, cx));
    }

    fn workspace_read(
        &mut self,
        folder: String,
        import: bool,
        cx: &mut Context<Self>,
    ) -> Result<()> {
        let root = self
            .editor
            .as_ref()
            .map_err(|e| e.to_string())?
            .session()
            .workspace_folder();
        let request = if import {
            let staging = tempfile::tempdir()?;
            let reply = gpui_document_picker::pick_import(
                staging.path(),
                &workspace_files::media(),
                Some(512 * 1024 * 1024),
            )?;
            Some((staging, reply))
        } else {
            None
        };
        self.document_transfer = Some(Key::MobileWorkspace);
        let executor = cx.background_executor().clone();
        cx.spawn(async move |view, cx| {
            let result: Result<Option<String>> = async {
                let selected = if let Some((staging, reply)) = request {
                    let Some(path) = picked_file(&executor, reply).await? else {
                        return Ok(None);
                    };
                    Some((staging, path))
                } else {
                    None
                };
                let dir = root.clone();
                let (listing, added) = executor
                    .spawn(async move {
                        let added = if let Some((_staging, path)) = selected {
                            Some(workspace_files::import(&dir, &folder, &path)?)
                        } else {
                            None
                        };
                        Ok::<_, std::io::Error>((Folder::read(&dir, folder)?, added))
                    })
                    .await?;
                view.update(cx, |v, _| {
                    if v.project_browser.open
                        && v.editor
                            .as_ref()
                            .is_ok_and(|e| e.session().workspace_folder() == root)
                    {
                        v.project_browser.workspace = Some(listing);
                    }
                })
                .map_err(|err| err.to_string())?;
                Ok(added.map(|name| auris_i18n::messages::saved(ui_language(), &name)))
            }
            .await;
            let _ = view.update(cx, |v, cx| v.finish_media_transfer(result, cx));
        })
        .detach();
        Ok(())
    }

    fn send_workspace_file(
        &mut self,
        index: usize,
        selection: &workspace_files::Selection,
        share: bool,
        cx: &mut Context<Self>,
    ) -> Result<()> {
        let session = self.editor.as_ref().map_err(|e| e.to_string())?.session();
        let (entry, source) = self
            .project_browser
            .workspace
            .as_ref()
            .ok_or_else(|| Key::MobileWorkspaceChanged.get(ui_language()))?
            .selected_file(index, selection, session)?
            .ok_or_else(|| Key::MobileWorkspaceChanged.get(ui_language()))?;
        self.start_file_export(
            entry.name.clone(),
            entry.mime(),
            share,
            move |destination| {
                std::fs::copy(source, destination).map_err(|e| e.to_string())?;
                Ok(FileReport::Workspace)
            },
            cx,
        )?;
        self.document_transfer = Some(Key::MobileWorkspace);
        Ok(())
    }

    pub(super) fn workspace_panel(&self, folder: &Folder, cx: &Context<Self>) -> Div {
        let t = |key: Key| key.get(ui_language());
        let refresh = folder.relative.clone();
        let add = refresh.clone();
        let mut header = div()
            .flex()
            .flex_wrap()
            .gap(px(6.))
            .child(
                button("workspace-back", t(Key::WorkshopBack))
                    .on_click(cx.listener(|v, _, _, cx| v.workspace_back(cx))),
            )
            .child(
                button("workspace-add", t(Key::MobileWorkspaceAdd)).on_click(cx.listener(
                    move |v, _, _, cx| {
                        v.report_project_operation(cx, |v, cx| {
                            v.workspace_read(add.clone(), true, cx)
                        })
                    },
                )),
            )
            .child(
                button("workspace-refresh", t(Key::MobileWorkspaceRefresh)).on_click(
                    cx.listener(move |v, _, _, cx| v.open_workspace(refresh.clone(), cx)),
                ),
            );
        let pages = folder.entries.len().div_ceil(PAGE);
        if pages > 1 {
            for (next, key) in [(false, Key::MobilePrevious), (true, Key::MobileNext)] {
                if (next && folder.page + 1 < pages) || (!next && folder.page > 0) {
                    header = header.child(
                        button(("workspace-page", usize::from(next)), t(key)).on_click(
                            cx.listener(move |v, _, _, cx| {
                                if let Some(folder) = &mut v.project_browser.workspace {
                                    folder.page = if next {
                                        folder.page + 1
                                    } else {
                                        folder.page.saturating_sub(1)
                                    };
                                    cx.notify();
                                }
                            }),
                        ),
                    );
                }
            }
        }
        let list =
            div()
                .id(("workspace-files", folder.page))
                .flex()
                .flex_col()
                .flex_1()
                .min_h_0()
                .overflow_y_scroll()
                .gap(px(7.))
                .when(folder.entries.is_empty(), |list| {
                    list.child(t(Key::MobileWorkspaceEmpty))
                })
                .children(
                    folder
                        .entries
                        .iter()
                        .enumerate()
                        .skip(folder.page * PAGE)
                        .take(PAGE)
                        .map(|(index, entry)| {
                            let mut row = div()
                                .flex_none()
                                .flex()
                                .flex_col()
                                .rounded(px(8.))
                                .p_2()
                                .gap(px(5.))
                                .bg(rgb(palette().surface));
                            if entry.directory {
                                let path = workspace_files::child(&folder.relative, &entry.name)
                                    .expect("validated workspace entry");
                                return row.child(
                                    button(("workspace-folder", index), format!("{}/", entry.name))
                                        .on_click(cx.listener(move |v, _, _, cx| {
                                            v.open_workspace(path.clone(), cx)
                                        })),
                                );
                            }
                            row = row.child(entry.name.clone());
                            row.child(
                                div()
                                    .flex()
                                    .items_center()
                                    .flex_wrap()
                                    .gap(px(6.))
                                    .child(
                                        div()
                                            .text_sm()
                                            .text_color(rgb(palette().muted))
                                            .child(format!("{} B", entry.bytes)),
                                    )
                                    .children(
                                        [(false, Key::CmdSaveAs), (true, Key::Share)]
                                            .into_iter()
                                            .map(|(share, key)| {
                                                let selection = folder.selection(entry);
                                                button(
                                                    (
                                                        if share {
                                                            "workspace-share"
                                                        } else {
                                                            "workspace-save"
                                                        },
                                                        index,
                                                    ),
                                                    t(key),
                                                )
                                                .on_click(cx.listener(move |v, _, _, cx| {
                                                    v.report_project_operation(cx, |v, cx| {
                                                        v.send_workspace_file(
                                                            index, &selection, share, cx,
                                                        )
                                                    })
                                                }))
                                            }),
                                    ),
                            )
                        }),
                );
        div()
            .flex()
            .flex_col()
            .flex_1()
            .min_h_0()
            .gap(px(8.))
            .child(header)
            .child(format!(
                "{} /{}  ({})",
                t(Key::MobileWorkspace),
                folder.relative,
                folder.entries.len()
            ))
            .child(list)
    }
}
