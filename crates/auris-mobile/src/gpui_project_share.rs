use std::{fs, path::Path, sync::atomic::AtomicBool, time::Duration};

use crate::{
    editor::Result, gpui::Context, gpui::Task, gpui_document_picker, gpui_file_exchange,
    projects::archive_project_folder,
};

use super::{PianoRoll, button, media::picked_file, ui_language};
use crate::gpui::{Div, div, prelude::*, px};
use auris_i18n::Key;

use super::audio_export_ui::CreditDraft;

pub(super) struct ArchiveReview {
    credits: Option<CreditDraft>,
    share: bool,
    name: String,
    copy_dir: tempfile::TempDir,
    job: auris_session::SaveJob,
    confirming: bool,
    connections: bool,
    notices: std::collections::BTreeMap<std::path::PathBuf, Option<String>>,
}

pub(super) enum FileReport {
    Workspace,
    Archive(usize),
    Media(super::export_report::ExportReport),
}

impl FileReport {
    fn notice(self, name: &str, saved: bool) -> Option<String> {
        match self {
            Self::Archive(count) if count > 0 => Some(
                Key::MobileZipIncomplete
                    .get(ui_language())
                    .replace("{count}", &count.to_string()),
            ),
            Self::Workspace | Self::Archive(_) if saved => {
                Some(auris_i18n::messages::saved(ui_language(), name))
            }
            Self::Media(report) if saved => Some(report.saved(ui_language(), name)),
            _ => None,
        }
    }
}

const ZIP: &str = "application/zip";

enum OpenProject {
    Picker,
    Viewed(String),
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
            let editor = view
                .editor
                .as_mut()
                .map_err(|_| crate::gpui_roll::open_project_first())?;
            let name = export_name(editor.document(), "auris.zip");
            let copy_dir = tempfile::tempdir()?;
            let job = editor.prepare_project_copy(copy_dir.path())?;
            let credits = CreditDraft::archive(editor.project());
            view.audio_export.credit_status = None;
            let review = ArchiveReview {
                credits,
                share,
                name,
                copy_dir,
                job,
                notices: Default::default(),
                confirming: false,
                connections: false,
            };
            if !review.job.voice_bank_entries().is_empty()
                || !review.job.voice_connection_entries().is_empty()
            {
                view.document_transfer = Some(Key::MobileZipReading.get(ui_language()));
                cx.spawn(async move |view, cx| {
                    let review = cx
                        .background_executor()
                        .spawn(async move {
                            let mut review = review;
                            review.notices = review.job.voice_bank_notices();
                            review
                        })
                        .await;
                    let _ = view.update(cx, |v, cx| {
                        v.document_transfer = None;
                        v.project_browser.archive = Some(review);
                        cx.notify();
                    });
                })
                .detach();
                return Ok(());
            }
            if review.credits.is_some() {
                view.project_browser.archive = Some(review);
                cx.notify();
                return Ok(());
            }
            view.package_archive(review, false, cx)
        });
    }

    pub(super) fn archive_review(&self, review: &ArchiveReview, cx: &Context<Self>) -> Div {
        let lang = ui_language();
        let action = |id: &'static str, key: Key| {
            button(id, key.get(lang))
                .h_auto()
                .block()
                .min_h(px(44.))
                .py_2()
                .flex_shrink_0()
        };
        let mut body = div()
            .id("zip-review")
            .flex()
            .flex_col()
            .flex_1()
            .min_h_0()
            .overflow_y_scroll()
            .gap(px(8.))
            .child(
                action("cancel-zip", Key::Cancel).on_click(cx.listener(|v, _, _, cx| {
                    v.project_browser.archive = None;
                    cx.notify();
                })),
            );
        if let Some(credits) = &review.credits {
            body = body
                .child(
                    credits.panel(lang, Key::MobileZipTakeHelp, |id, key, text| {
                        Self::copy_credit_button(id, key, text, cx)
                    }),
                )
                .children(self.audio_export.credit_status.clone());
        }
        let connections = review.job.voice_connection_entries();
        if !connections.is_empty() {
            body = body.child(
                div()
                    .text_sm()
                    .child(Key::MobileZipConnectionHelp.get(lang)),
            );
            for (track, voice, path) in connections {
                let entry = path.resolve(Some(Path::new(""))).unwrap_or_default();
                body = body.child(
                    div()
                        .text_sm()
                        .flex_shrink_0()
                        .child(format!("{track} — {voice} ({})", entry.display())),
                );
            }
            body = body.child(
                action(
                    "zip-connections",
                    if review.connections {
                        Key::MobileZipConnectionOn
                    } else {
                        Key::MobileZipConnectionOff
                    },
                )
                .on_click(cx.listener(|v, _, _, cx| {
                    if let Some(review) = &mut v.project_browser.archive {
                        review.connections = !review.connections;
                        review.confirming = false;
                        cx.notify();
                    }
                })),
            );
        }
        let banks = review.job.voice_bank_entries();
        if banks.is_empty() {
            return div().flex().flex_col().flex_1().min_h_0().child(
                body.child(
                    action("zip-continue", Key::MobileZipContinue)
                        .on_click(cx.listener(|v, _, _, cx| v.finish_archive_review(false, cx))),
                ),
            );
        }
        body = body
            .child(Key::MobileZipVoices.get(lang))
            .child(div().text_sm().child(Key::MobileZipVoiceHelp.get(lang)));
        let mut seen = std::collections::HashSet::new();
        for (track, voice, path) in banks {
            let entry = path.resolve(Some(Path::new(""))).unwrap_or_default();
            body = body.child(
                div()
                    .flex_shrink_0()
                    .text_sm()
                    .child(format!("{track} — {voice}"))
                    .child(div().child(entry.display().to_string())),
            );
            let Some(root) = entry.parent() else {
                continue;
            };
            if !seen.insert(root.to_owned()) {
                continue;
            }
            let mut found = false;
            for (index, (path, text)) in review.notices.iter().enumerate() {
                let Ok(relative) = path.strip_prefix(root) else {
                    continue;
                };
                found = true;
                let label = relative.display().to_string();
                if text.is_some() {
                    let path = path.clone();
                    body = body.child(
                        button(("voice-license", index), label.clone())
                            .h_auto()
                            .min_h(px(44.))
                            .block()
                            .py_2()
                            .flex_shrink_0()
                            .on_click(cx.listener(move |v, _, _, cx| {
                                if let Some(Some(text)) = v
                                    .project_browser
                                    .archive
                                    .as_ref()
                                    .and_then(|review| review.notices.get(&path))
                                {
                                    v.show_voice_notice(label.clone(), text.clone(), cx);
                                }
                            })),
                    );
                } else {
                    body = body.child(
                        div()
                            .flex_shrink_0()
                            .text_sm()
                            .child(format!("{label} — {}", Key::MobileZipUnreadable.get(lang))),
                    );
                }
            }
            if !found {
                body = body.child(
                    div()
                        .flex_shrink_0()
                        .text_sm()
                        .child(Key::MobileZipMissing.get(lang)),
                );
            }
        }
        let confirmed = review.confirming;
        div().flex().flex_col().flex_1().min_h_0().child(
            body.child(
                action("zip-references", Key::MobileZipReferences)
                    .on_click(cx.listener(|v, _, _, cx| v.finish_archive_review(false, cx))),
            )
            .child(
                action(
                    "zip-include",
                    if review.confirming {
                        Key::MobileZipInclude
                    } else {
                        Key::MobileZipReview
                    },
                )
                .on_click(cx.listener(move |v, _, _, cx| {
                    if let Some(review) = &mut v.project_browser.archive {
                        if confirmed && review.confirming {
                            v.finish_archive_review(true, cx);
                        } else {
                            review.confirming = true;
                            cx.notify();
                        }
                    }
                })),
            ),
        )
    }

    fn finish_archive_review(&mut self, include: bool, cx: &mut Context<Self>) {
        if let Some(review) = self.project_browser.archive.take() {
            self.report_project_operation(cx, |v, cx| v.package_archive(review, include, cx));
        }
    }

    fn package_archive(
        &mut self,
        review: ArchiveReview,
        include: bool,
        cx: &mut Context<Self>,
    ) -> Result<()> {
        let ArchiveReview {
            share,
            name,
            copy_dir,
            job,
            connections,
            ..
        } = review;
        let job = if connections {
            job
        } else {
            job.without_voice_connections()
        };
        self.start_file_export(
            name,
            ZIP,
            share,
            move |output| {
                let _copy_dir = copy_dir;
                let cancelled = AtomicBool::new(false);
                let saved = if include {
                    job.write_copy(&cancelled)
                } else {
                    job.write_copy_without_voice_banks(&cancelled)
                }
                .map_err(|error| error.to_string())?
                .ok_or("Project export was cancelled")?;
                let folder = saved.document.parent().ok_or(
                    auris_i18n::Key::MobileNoProjectFolder.get(crate::gpui_roll::ui_language()),
                )?;
                gpui_file_exchange::pack(folder, output)?;
                Ok(FileReport::Archive(saved.uncollected.len()))
            },
            cx,
        )
    }

    pub(super) fn export_singer_frames(
        &mut self,
        track: auris_session::prelude::TrackId,
        cx: &mut Context<Self>,
    ) -> Result<()> {
        if self.document_transfer.is_some() {
            return Ok(());
        }
        let lang = ui_language();
        let editor = self
            .editor
            .as_ref()
            .map_err(|_| Key::ErrorNoSingerTrack.get(lang))?;
        let title = &editor
            .project()
            .track(track)
            .ok_or(Key::ErrorNoSingerTrack.get(lang))?
            .name;
        let name = crate::projects::singer_frames_name(title);
        // Keep the track title out of the staging path. Only Android receives the suggestion.
        let staging = tempfile::tempdir()?;
        let job = editor
            .session()
            .begin_singer_frames_export(track, &staging.path().join("singer.frames.json"))?;
        self.document_transfer = Some(Key::DialogExportFrames.get(lang));
        let executor = cx.background_executor().clone();
        cx.spawn(async move |view, cx| {
            let completed: Result<Option<String>> = async {
                let Some(result) = executor
                    .spawn(async move { job.run(&AtomicBool::new(false)) })
                    .await?
                else {
                    return Ok(None);
                };
                let published = view
                    .update(cx, |v, _| {
                        v.editor
                            .as_ref()
                            .ok()?
                            .session()
                            .continue_singer_frames_export(result)
                    })
                    .map_err(|err| err.to_string())?;
                let Some(published) = published else {
                    return Ok(Some(Key::BackgroundCommandChanged.get(lang).to_owned()));
                };
                let (path, count) = published?;
                let reply = gpui_document_picker::export_file(&path, &name, "application/json")?;
                Ok(picked_file(&executor, reply).await?.map(|label| {
                    auris_i18n::messages::frames_exported(lang, &label.to_string_lossy(), count)
                }))
            }
            .await;
            drop(staging);
            let _ = view.update(cx, |v, cx| v.finish_media_transfer(completed, cx));
        })
        .detach();
        Ok(())
    }

    pub(super) fn start_file_export(
        &mut self,
        name: String,
        mime_type: &'static str,
        share: bool,
        write: impl FnOnce(&Path) -> std::result::Result<FileReport, String> + Send + 'static,
        cx: &mut Context<Self>,
    ) -> Result<()> {
        let staging = if share {
            share_stage()?
        } else {
            tempfile::tempdir()?
        };
        let destination = staging.path().join(&name);
        self.document_transfer = Some(match mime_type {
            ZIP => Key::MobileExportZip.get(ui_language()),
            "video/mp4" => Key::VideoExportTitle.get(ui_language()),
            _ => Key::CmdExportWav.get(ui_language()),
        });
        let executor = cx.background_executor().clone();
        cx.spawn(async move |view, cx| {
            let completed: Result<Option<String>> = async {
                let output = destination.clone();
                let report = executor.spawn(async move { write(&output) }).await?;
                if share {
                    gpui_file_exchange::share(&destination, mime_type)?;
                    // The receiver can read the URI after the chooser, or after this app backgrounds.
                    let _ = staging.keep();
                    Ok(report.notice(&name, false))
                } else {
                    let reply = gpui_document_picker::export_file(&destination, &name, mime_type)?;
                    let saved = picked_file(&executor, reply).await?;
                    Ok(saved.and_then(|label| report.notice(&label.to_string_lossy(), true)))
                }
            }
            .await;
            let _ = view.update(cx, |view, cx| view.finish_media_transfer(completed, cx));
        })
        .detach();
        Ok(())
    }
}

pub(super) fn export_name(document: &Path, extension: &str) -> String {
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
