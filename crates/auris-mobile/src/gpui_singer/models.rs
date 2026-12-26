//! Device-wide VOICEVOX resources. The picker and network only write to private staging.
use super::{PianoRoll, button, picked_voice_folder, ui_language};
use crate::gpui::{Context, Div, div, prelude::*, px};
use auris_i18n::Key;
use auris_session::{voice_download::Transfer, voice_setup};
use std::{
    fs,
    path::{Path, PathBuf},
    sync::Arc,
    time::Duration,
};

#[derive(Default)]
pub(super) struct Library {
    models: Vec<String>,
    dictionary: bool,
    bundled: bool,
    progress: Option<Arc<Transfer>>,
    pub(super) deleting: Option<String>,
}

#[derive(Clone)]
enum Action {
    Official,
    Dictionary,
    ImportDictionary,
    Files,
    Folder,
    Remove(String),
}

impl PianoRoll {
    pub(super) fn refresh_models(&mut self) {
        let Ok(library) = self.project_library() else {
            return;
        };
        let root = library.core_directory();
        // Packaging includes this asset exactly when both native libraries are present.
        self.singer.library.bundled = self
            .android_app
            .asset_manager()
            .open(c"VOICEVOX-NOTICES.txt")
            .is_some();
        let mut models: Vec<_> = fs::read_dir(&root)
            .into_iter()
            .flatten()
            .flatten()
            .filter(|p| {
                p.path()
                    .extension()
                    .is_some_and(|e| e.eq_ignore_ascii_case("vvm"))
            })
            .map(|p| p.file_name().to_string_lossy().into_owned())
            .collect();
        models.sort();
        self.singer.library.models = models;
        self.singer.library.dictionary = root.join("open_jtalk_dic").is_dir()
            || root.with_file_name("VoicevoxDictionary").is_dir();
        self.singer.library.deleting = None;
    }

    pub(super) fn model_controls(&self, mut panel: Div, cx: &Context<Self>) -> Div {
        let lang = ui_language();
        let library = &self.singer.library;
        if !library.bundled {
            return panel.child(Key::MobileNoCore.get(lang));
        }
        let action = |id: &'static str, key: Key, job: Action| {
            button(id, key.get(lang))
                .min_h(px(44.))
                .on_click(cx.listener(move |v, _, _, cx| {
                    if let Err(e) = v.start_model_job(job.clone(), cx) {
                        v.report_singer_error(e, cx);
                    }
                }))
        };
        if let Some(name) = &library.deleting {
            let last = library.models.len() == 1;
            return panel
                .child(name.clone())
                .child(
                    if last {
                        Key::SingerCoreDeletePrompt
                    } else {
                        Key::MobileModelDelete
                    }
                    .get(lang),
                )
                .child(action(
                    "confirm-remove-model",
                    Key::MenuDelete,
                    Action::Remove(name.clone()),
                ))
                .child(
                    button("cancel-remove-model", Key::Cancel.get(lang)).on_click(cx.listener(
                        |v, _, _, cx| {
                            v.singer.library.deleting = None;
                            cx.notify();
                        },
                    )),
                );
        }
        panel = panel
            .child("VOICEVOX CORE · 0.16.4")
            .child(Key::MobileModelHelp.get(lang))
            .child(
                button("core-terms", Key::MobileModelTerms.get(lang))
                    .min_h(px(44.))
                    .on_click(cx.listener(|_, _, _, _| {
                        crate::gpui_android::markdown_action(
                            "https://github.com/VOICEVOX/voicevox_vvm/blob/0.16.4/README.md",
                            true,
                        );
                    })),
            );
        if !library.dictionary {
            panel = panel
                .child(action(
                    "download-dict",
                    Key::MobileDictDownload,
                    Action::Dictionary,
                ))
                .child(action(
                    "import-dict",
                    Key::MobileDictImport,
                    Action::ImportDictionary,
                ));
        } else {
            panel = panel.child("✓ Open JTalk");
            if !library.models.is_empty()
                && self.project_library().is_ok_and(|lib| {
                    lib.voices_directory()
                        .join(voice_setup::CORE_CONNECTION)
                        .is_file()
                })
            {
                panel = panel.child(Key::MobileCoreAvailable.get(lang));
            }
        }
        if !library
            .models
            .iter()
            .any(|m| m.eq_ignore_ascii_case("s0.vvm"))
        {
            panel = panel.child(action(
                "download-core",
                if library.dictionary {
                    Key::MobileModelDownload
                } else {
                    Key::MobileModelBundle
                },
                Action::Official,
            ));
        }
        if library.dictionary {
            panel = panel.child(action("add-files", Key::MobileModelFiles, Action::Files));
        }
        panel = panel
            .child(action("add-folder", Key::MobileModelFolder, Action::Folder))
            .when(!library.dictionary, |p| {
                p.child(Key::MobileVoiceFolder.get(lang))
            });
        for (i, name) in library.models.iter().enumerate() {
            let name = name.clone();
            panel = panel.child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .child(div().flex_1().min_w_0().child(name.clone()))
                    .child(
                        button(("remove-vvm", i), Key::MenuDelete.get(lang))
                            .min_h(px(44.))
                            .on_click(cx.listener(move |v, _, _, cx| {
                                v.singer.library.deleting = Some(name.clone());
                                cx.notify();
                            })),
                    ),
            );
        }
        panel.when(voice_setup::voicevox_core_installed(), |p| {
            p.child(
                button("settings-local", Key::BrowserSetupVoicevox.get(lang))
                    .min_h(px(44.))
                    .on_click(cx.listener(|v, _, _, cx| v.settings_setup(true, cx))),
            )
        })
    }

    pub(crate) fn core_progress(&self, cx: &Context<Self>) -> Option<Div> {
        let tr = self.singer.library.progress.clone()?;
        let (done, total) = tr.progress();
        let lang = ui_language();
        let mut panel = div().flex().flex_col().gap(px(12.)).child("VOICEVOX CORE");
        if tr.cancelled() {
            panel = panel.child(Key::SingerCancelling.get(lang));
        } else if total > 0 && done == total {
            panel = panel.child(Key::VoiceSetupRegisteringVoice.get(lang));
        } else {
            panel = panel
                .child(format!(
                    "{:.1} / {:.1} MB",
                    done as f64 / 1e6,
                    total as f64 / 1e6
                ))
                .child(
                    button("core-cancel-download", Key::Cancel.get(lang))
                        .min_h(px(44.))
                        .on_click(cx.listener(move |_, _, _, cx| {
                            tr.cancel();
                            cx.notify();
                        })),
                );
        }
        Some(panel)
    }

    fn start_model_job(
        &mut self,
        job: Action,
        cx: &mut Context<Self>,
    ) -> crate::editor::Result<()> {
        if self.document_transfer.is_some() || self.singer.work.is_some() {
            return Ok(());
        }
        let shelf = self.project_library()?.voices_directory();
        let root = self.project_library()?.core_directory();
        let cache = root.with_file_name("VoicevoxDictionary");
        let dictionary = self.singer.library.dictionary;
        let staging = tempfile::tempdir()?;
        let folder = if matches!(job, Action::Folder | Action::ImportDictionary) {
            Some(crate::gpui_project_picker::request_voice(staging.path())?)
        } else {
            None
        };
        let files = if matches!(job, Action::Files) {
            Some(crate::gpui_document_picker::pick_models(staging.path())?)
        } else {
            None
        };
        let transfer = Arc::new(Transfer::default());
        let executor = cx.background_executor().clone();
        if matches!(job, Action::Dictionary | Action::Official) {
            self.singer.library.progress = Some(transfer.clone());
            let timer = executor.clone();
            cx.spawn(async move |view, cx| {
                loop {
                    timer.timer(Duration::from_millis(150)).await;
                    if !view
                        .update(cx, |v, cx| {
                            cx.notify();
                            v.singer.library.progress.is_some()
                        })
                        .unwrap_or(false)
                    {
                        break;
                    }
                }
            })
            .detach();
        }
        self.document_transfer = Some(if matches!(job, Action::Remove(_)) {
            Key::SingerCoreRemoving
        } else {
            Key::SingerImportingFolder
        });
        self.message = None;
        cx.notify();
        cx.spawn(async move |view, cx| {
            let result: crate::editor::Result<bool> = async {
                if let Some(reply) = folder
                    && !crate::gpui_project_picker::picked_folder(&executor, reply).await?
                {
                    return Ok(false);
                }
                let batch = if let Some(reply) = files {
                    let Some(p) = super::super::media::picked_file(&executor, reply).await? else {
                        return Ok(false);
                    };
                    Some(p)
                } else {
                    None
                };
                let tr = transfer.clone();
                let open = executor
                    .spawn(async move {
                        let changed = matches!(job, Action::Remove(_));
                        let opened =
                            run(job, staging.path(), batch, &root, &cache, dictionary, &tr)
                                .map_err(|e| e.to_string())?;
                        if changed || opened {
                            voice_setup::sync_core_library(&shelf, true)?;
                        }
                        Ok::<_, String>(opened)
                    })
                    .await?;
                Ok(open)
            }
            .await;
            let _ = view.update(cx, |v, cx| {
                v.document_transfer = None;
                v.singer.library.progress = None;
                v.refresh_models();
                match result {
                    Ok(true) => {
                        v.singer.icons.invalidate();
                        v.singer.portraits.invalidate();
                        v.singer.catalogs.clear();
                        v.settings_setup(true, cx);
                    }
                    Ok(false) => {
                        v.singer.catalogs.clear();
                    }
                    Err(_) if transfer.cancelled() => {
                        v.message = Some(Key::BackgroundCommandCancelled.get(ui_language()).into())
                    }
                    Err(e) => v.report_singer_error(e, cx),
                }
                cx.notify();
            });
        })
        .detach();
        Ok(())
    }
}

fn run(
    job: Action,
    stage: &Path,
    batch: Option<PathBuf>,
    root: &Path,
    cache: &Path,
    dictionary: bool,
    tr: &Transfer,
) -> crate::editor::Result<bool> {
    let candidate = stage.join("candidate");
    let folder = if matches!(job, Action::Folder) {
        picked_voice_folder(stage)?
    } else {
        if matches!(job, Action::ImportDictionary) {
            let source = picked_voice_folder(stage)?;
            for name in ["sys.dic", "char.bin", "unk.dic", "matrix.bin"] {
                if !source.join(name).is_file() {
                    return Err(format!("Open JTalk: {name}").into());
                }
            }
            fs::rename(source, cache)?;
            return Ok(false);
        }
        fs::create_dir(&candidate)?;
        candidate
    };
    match job {
        Action::Official | Action::Dictionary => {
            tr.download(&folder, !dictionary, matches!(job, Action::Official))?;
            if matches!(job, Action::Dictionary) {
                fs::rename(folder.join("open_jtalk_dic"), cache)?;
                return Ok(false);
            }
        }
        Action::Files => {
            let selection = batch.ok_or("Missing VVM selection")?;
            let paths = if selection.is_dir() {
                crate::editor::sample_paths(&selection)?
            } else {
                vec![selection]
            };
            for path in paths {
                let target = folder.join(path.file_name().ok_or("Missing VVM name")?);
                if target.exists() {
                    return Err("Duplicate VVM name".into());
                }
                fs::rename(path, target)?;
            }
        }
        Action::Remove(name) => {
            let mut models = fs::read_dir(root)?.flatten().filter(|p| {
                p.path()
                    .extension()
                    .is_some_and(|e| e.eq_ignore_ascii_case("vvm"))
            });
            if !models.any(|p| p.file_name() == name.as_str()) {
                return Err("Model library changed".into());
            }
            if !fs::read_dir(root)?.flatten().any(|p| {
                p.file_name() != name.as_str()
                    && p.path()
                        .extension()
                        .is_some_and(|e| e.eq_ignore_ascii_case("vvm"))
            }) {
                voice_setup::remove_voicevox_core_models()?;
            } else {
                voice_setup::amend_voicevox_core_models(&folder, Some(&name))?;
            }
            return Ok(false);
        }
        Action::Folder => {
            // An additive import must not silently replace the installed dictionary.
            let dict = folder.join("open_jtalk_dic");
            if root.join("open_jtalk_dic").is_dir() && dict.is_dir() {
                let ignored = tempfile::tempdir_in(stage)?;
                fs::rename(dict, ignored.path().join("open_jtalk_dic"))?;
            }
        }
        Action::ImportDictionary => unreachable!(),
    }
    if !fs::read_dir(&folder)?.flatten().any(|p| {
        p.path()
            .extension()
            .is_some_and(|e| e.eq_ignore_ascii_case("vvm"))
    }) {
        return Err(Key::MobileVoiceFolder.get(ui_language()).into());
    }
    if !root.is_dir() && !folder.join("open_jtalk_dic").is_dir() {
        if !cache.is_dir() {
            return Err(Key::MobileVoiceFolder.get(ui_language()).into());
        }
        let dest = folder.join("open_jtalk_dic");
        fs::create_dir(&dest)?;
        for entry in fs::read_dir(cache)? {
            let entry = entry?;
            if entry.file_type()?.is_file() {
                // Android SELinux denies hard links even inside the app's private directory.
                fs::copy(entry.path(), dest.join(entry.file_name()))?;
            }
        }
    }
    voice_setup::amend_voicevox_core_models(&folder, None)?;
    if cache.is_dir() {
        // The cache is a private, temporary dictionary used until the first successful import.
        let _ = fs::rename(cache, stage.join("consumed-dictionary"));
    }
    Ok(true)
}
