use std::{fs, path::Path, sync::atomic::AtomicBool, time::Duration};

use auris_i18n::{Key, Language};
use auris_session::prelude::SilentTrack;

use crate::{
    editor::Result,
    gpui::{Context, Div, Task, div, prelude::*, px, rgb},
    gpui_document_picker, gpui_file_exchange,
    projects::archive_project_folder,
};

use super::{PianoRoll, button, media::picked_file, silent_export_ui::silence_body};

const ZIP: &str = "application/zip";
const WAVE: &str = "audio/wav";

enum OpenProject {
    Picker,
    Viewed(String),
}

pub(super) struct PendingWaveExport {
    share: bool,
    silent: Vec<SilentTrack>,
}

impl PianoRoll {
    pub(super) fn watch_viewed_projects(cx: &mut Context<Self>) -> Task<()> {
        let incoming = gpui_file_exchange::viewed_files();
        let executor = cx.background_executor().clone();
        cx.spawn(async move |view, cx| {
            while let Ok(uri) = incoming.recv().await {
                let mut uri = Some(uri);
                loop {
                    match view.update(cx, |view, cx| {
                        if view.document_transfer.is_some() {
                            return false;
                        }
                        let source = OpenProject::Viewed(uri.take().expect("unopened URI"));
                        view.report_project_operation(cx, |view, cx| {
                            view.start_open_project(source, cx)
                        });
                        true
                    }) {
                        Ok(true) => break,
                        Ok(false) => executor.timer(Duration::from_millis(100)).await,
                        Err(_) => return,
                    }
                }
            }
        })
    }

    pub(super) fn open_project_file(&mut self, cx: &mut Context<Self>) {
        self.report_project_operation(cx, |view, cx| {
            view.start_open_project(OpenProject::Picker, cx)
        });
    }

    fn start_open_project(&mut self, source: OpenProject, cx: &mut Context<Self>) -> Result<()> {
        self.project_library()?;
        let staging = tempfile::tempdir()?;
        let received = staging.path().join("Received");
        fs::create_dir(&received)?;
        let reply = match &source {
            OpenProject::Picker => Some(gpui_document_picker::pick_import(
                &received,
                &["auris", "zip"],
                None,
            )?),
            OpenProject::Viewed(_) => None,
        };
        self.document_transfer = Some("Opening project…");
        let executor = cx.background_executor().clone();
        cx.spawn(async move |view, cx| {
            let completed: Result<Option<String>> = async {
                let file = if let Some(reply) = reply {
                    let Some(file) = picked_file(&executor, reply).await? else {
                        return Ok(None);
                    };
                    file
                } else if let OpenProject::Viewed(uri) = source {
                    let directory = received.clone();
                    executor
                        .spawn(async move {
                            gpui_file_exchange::stage_viewed(&uri, &directory)?;
                            let entry = fs::read_dir(&directory)
                                .map_err(|error| error.to_string())?
                                .next()
                                .ok_or("Android did not provide a project file")?;
                            entry
                                .map(|entry| entry.path())
                                .map_err(|error| error.to_string())
                        })
                        .await?
                } else {
                    return Err("The project picker was unavailable".into());
                };
                let folder = if file
                    .extension()
                    .is_some_and(|ext| ext.eq_ignore_ascii_case("zip"))
                {
                    let contents = staging.path().join("Contents");
                    executor
                        .spawn(async move {
                            fs::create_dir(&contents).map_err(|error| error.to_string())?;
                            gpui_file_exchange::unpack(&file, &contents)?;
                            archive_project_folder(&contents).map_err(|error| error.to_string())
                        })
                        .await?
                } else {
                    received
                };
                view.update(cx, |view, cx| view.open_project_folder(&folder, cx))
                    .map_err(|error| error.to_string())?
            }
            .await;
            let _ = view.update(cx, |view, cx| view.finish_media_transfer(completed, cx));
            drop(staging);
        })
        .detach();
        Ok(())
    }

    pub(super) fn export_project_archive(&mut self, share: bool, cx: &mut Context<Self>) {
        self.report_project_operation(cx, |view, cx| {
            let editor = view.editor.as_mut().map_err(|_| "Open a project first")?;
            let name = export_name(editor.document(), "auris.zip");
            let copy_dir = tempfile::tempdir()?;
            let job = editor.prepare_project_copy(copy_dir.path())?;
            view.start_file_export(
                name,
                ZIP,
                share,
                move |output| {
                    let _copy_dir = copy_dir;
                    let saved = job
                        .write_copy(&AtomicBool::new(false))
                        .map_err(|error| error.to_string())?
                        .ok_or("Project export was cancelled")?;
                    let folder = saved.document.parent().ok_or("The project has no folder")?;
                    gpui_file_exchange::pack(folder, output)?;
                    Ok(saved.uncollected.len())
                },
                cx,
            )
        });
    }

    pub(super) fn export_wave(&mut self, share: bool, cx: &mut Context<Self>) {
        self.report_project_operation(cx, |view, cx| {
            let editor = view.editor.as_ref().map_err(|_| "Open a project first")?;
            let silent = editor.silent_tracks();
            if silent.is_empty() {
                return view.start_wave_export(share, cx);
            }
            view.pending_wave_export = Some(PendingWaveExport { share, silent });
            Ok(())
        });
    }

    pub(super) fn render_wave_warning(&self, cx: &Context<Self>) -> Option<Div> {
        let pending = self.pending_wave_export.as_ref()?;
        let language = Language::English;
        Some(
            div()
                .w_full()
                .max_w(px(500.))
                .max_h_full()
                .flex()
                .flex_col()
                .gap(px(12.))
                .rounded_lg()
                .bg(rgb(0x222733))
                .p(px(14.))
                .child(
                    div()
                        .flex_none()
                        .text_lg()
                        .child(Key::SilentExportTitle.get(language)),
                )
                .child(
                    div()
                        .id("silent-export-tracks")
                        .min_h_0()
                        .overflow_y_scroll()
                        .child(silence_body(language, &pending.silent)),
                )
                .child(
                    div()
                        .flex()
                        .flex_none()
                        .flex_wrap()
                        .justify_end()
                        .gap(px(6.))
                        .child(
                            button("silent-export-cancel", Key::Cancel.get(language)).on_click(
                                cx.listener(|view, _, _, cx| {
                                    view.pending_wave_export = None;
                                    cx.notify();
                                }),
                            ),
                        )
                        .child(
                            button(
                                "silent-export-confirm",
                                Key::SilentExportConfirm.get(language),
                            )
                            .bg(rgb(0x26635f))
                            .on_click(cx.listener(|view, _, _, cx| {
                                if let Some(pending) = view.pending_wave_export.take() {
                                    view.report_project_operation(cx, |view, cx| {
                                        view.start_wave_export(pending.share, cx)
                                    });
                                }
                            })),
                        ),
                ),
        )
    }

    fn start_wave_export(&mut self, share: bool, cx: &mut Context<Self>) -> Result<()> {
        let editor = self.editor.as_mut().map_err(|_| "Open a project first")?;
        let name = export_name(editor.document(), "wav");
        let (mut job, options) = editor.prepare_wave_export();
        self.start_file_export(
            name,
            WAVE,
            share,
            move |output| {
                job.render_to_wav(
                    output,
                    &Default::default(),
                    &options,
                    &mut Default::default(),
                )
                .map_err(|error| error.to_string())?;
                Ok(0)
            },
            cx,
        )
    }

    fn start_file_export(
        &mut self,
        name: String,
        mime_type: &'static str,
        share: bool,
        write: impl FnOnce(&Path) -> std::result::Result<usize, String> + Send + 'static,
        cx: &mut Context<Self>,
    ) -> Result<()> {
        let staging = if share {
            share_stage()?
        } else {
            tempfile::tempdir()?
        };
        let destination = staging.path().join(&name);
        self.document_transfer = Some(if mime_type == WAVE {
            "Rendering WAV…"
        } else {
            "Packaging project…"
        });
        let executor = cx.background_executor().clone();
        cx.spawn(async move |view, cx| {
            let completed: Result<Option<String>> = async {
                let output = destination.clone();
                let missing = executor.spawn(async move { write(&output) }).await?;
                let warning = (missing > 0)
                    .then(|| format!("{missing} project assets could not be included"));
                if share {
                    gpui_file_exchange::share(&destination, mime_type)?;
                    // The receiver can read the URI after the chooser, or after this app backgrounds.
                    let _ = staging.keep();
                    Ok(warning)
                } else {
                    let reply = gpui_document_picker::export_file(&destination, &name, mime_type)?;
                    let saved = picked_file(&executor, reply).await?;
                    let success = if mime_type == WAVE {
                        "WAV exported"
                    } else {
                        "Project archive exported"
                    };
                    Ok(saved.map(|_| warning.unwrap_or_else(|| success.into())))
                }
            }
            .await;
            let _ = view.update(cx, |view, cx| view.finish_media_transfer(completed, cx));
        })
        .detach();
        Ok(())
    }
}

fn export_name(document: &Path, extension: &str) -> String {
    let name = document
        .file_stem()
        .and_then(|name| name.to_str())
        .unwrap_or("Project");
    format!("{name}.{extension}")
}

fn share_stage() -> Result<tempfile::TempDir> {
    let cache = gpui_mobile::packages::path_provider::cache_directory()?.join("auris-share");
    fs::create_dir_all(&cache)?;
    // Keep recent exports available to recipients and reclaim older staging files on the next share.
    for entry in fs::read_dir(&cache)?.flatten() {
        if entry.file_name().to_string_lossy().starts_with("export-")
            && entry.file_type().is_ok_and(|kind| kind.is_dir())
            && entry
                .metadata()
                .and_then(|meta| meta.modified())
                .ok()
                .is_some_and(|date| {
                    date.elapsed()
                        .is_ok_and(|age| age > Duration::from_secs(7 * 24 * 60 * 60))
                })
        {
            let _ = fs::remove_dir_all(entry.path());
        }
    }
    Ok(tempfile::Builder::new()
        .prefix("export-")
        .tempdir_in(cache)?)
}
