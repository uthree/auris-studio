//! Device-wide VOICEVOX resources. The picker and network only write to private staging.
use super::{PianoRoll, button, picked_voice_folder, ui_language};
use crate::gpui::{Context, Div, div, prelude::*, px};
use crate::gpui_roll::access::{Frame, control};
use crate::voice_import;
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
    repair_dictionary: bool,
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

fn removal_prompt(library: &Library) -> Key {
    if library.models.len() == 1 {
        Key::SingerCoreDeletePrompt
    } else {
        Key::MobileModelDelete
    }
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
            .filter(|p| voice_import::is_model(&p.path()))
            .map(|p| p.file_name().to_string_lossy().into_owned())
            .collect();
        models.sort();
        self.singer.library.models = models;
        let cache = root.with_file_name("VoicevoxDictionary");
        self.singer.library.dictionary =
            voice_import::dictionary_ready(&root, &cache, !self.singer.library.models.is_empty());
        self.singer.library.repair_dictionary = !self.singer.library.dictionary
            && (cache.exists() || !self.singer.library.models.is_empty());
        self.singer.library.deleting = None;
    }

    pub(super) fn model_controls(&self, mut panel: Div, access: &Frame, cx: &Context<Self>) -> Div {
        let lang = ui_language();
        let library = &self.singer.library;
        if !library.bundled {
            return panel.child(access.status(Key::MobileNoCore));
        }
        let action = |id: &'static str, key: Key, job: Action| {
            let label = key.get(lang);
            let description = match &job {
                Action::Remove(name) => {
                    let prompt = removal_prompt(library).get(lang);
                    format!("{label} · {name} · {prompt}")
                }
                Action::Official => format!("{label} · {}", Key::MobileModelHelp.get(lang)),
                _ => label.to_owned(),
            };
            control(
                Some(access),
                button(id, label).min_h(px(44.)),
                key as usize,
                description,
                false,
                cx,
                move |v, cx| {
                    if let Action::Remove(name) = &job {
                        if v.singer.library.deleting.as_ref() != Some(name) {
                            return;
                        }
                    }
                    if let Err(e) = v.start_model_job(job.clone(), cx) {
                        v.report_singer_error(e, cx);
                    }
                },
            )
        };
        if let Some(name) = &library.deleting {
            return panel
                .child(name.clone())
                .child(removal_prompt(library).get(lang))
                .child(action(
                    "confirm-remove-model",
                    Key::MenuDelete,
                    Action::Remove(name.clone()),
                ))
                .child(control(
                    Some(access),
                    button("cancel-remove-model", Key::Cancel.get(lang)).min_h(px(44.)),
                    Key::Cancel as usize,
                    Key::Cancel.get(lang).to_owned(),
                    false,
                    cx,
                    |v, cx| {
                        v.singer.library.deleting = None;
                        cx.notify();
                    },
                ));
        }
        panel = panel
            .child("VOICEVOX CORE · 0.16.4")
            .child(Key::MobileModelHelp.get(lang))
            .child(control(
                Some(access),
                button("core-terms", Key::MobileModelTerms.get(lang)).min_h(px(44.)),
                Key::MobileModelTerms as usize,
                Key::MobileModelTerms.get(lang).to_owned(),
                false,
                cx,
                |_, _| {
                    crate::gpui_android::markdown_action(
                        "https://github.com/VOICEVOX/voicevox_vvm/blob/0.16.4/README.md",
                        true,
                    );
                },
            ));
        if !library.dictionary {
            if library.repair_dictionary {
                panel = panel.child(access.status(Key::MobileVvmRepair));
            }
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
                panel = panel.child(access.status(Key::MobileCoreAvailable));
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
                    .child(control(
                        Some(access),
                        button(("remove-vvm", i), Key::MenuDelete.get(lang)).min_h(px(44.)),
                        (4 << 28) + i,
                        format!("{} · {name}", Key::MenuDelete.get(lang)),
                        false,
                        cx,
                        move |v, cx| {
                            v.singer.library.deleting = Some(name.clone());
                            cx.notify();
                        },
                    )),
            );
        }
        panel.when(library.dictionary && !library.models.is_empty(), |p| {
            p.child(control(
                Some(access),
                button("settings-local", Key::BrowserSetupVoicevox.get(lang)).min_h(px(44.)),
                Key::BrowserSetupVoicevox as usize,
                format!("VOICEVOX CORE · {}", Key::BrowserSetupVoicevox.get(lang)),
                false,
                cx,
                |v, cx| v.settings_setup(true, cx),
            ))
        })
    }

    pub(crate) fn core_progress(&mut self, cx: &Context<Self>) -> Option<Div> {
        let tr = self.singer.library.progress.clone()?;
        let access = self
            .accessibility
            .frame(self.settings_page, Default::default(), cx);
        let (done, total) = tr.progress();
        let lang = ui_language();
        let mut panel = div().flex().flex_col().gap(px(12.)).child("VOICEVOX CORE");
        if tr.cancelled() {
            panel = panel.child(access.status(Key::SingerCancelling));
        } else if total > 0 && done == total {
            panel = panel.child(access.status(Key::VoiceSetupRegisteringVoice));
        } else {
            panel = panel
                .child(access.progress(format!(
                    "{:.1} / {:.1} MB",
                    done as f64 / 1e6,
                    total as f64 / 1e6
                )))
                .child(control(
                    Some(&access),
                    button("core-cancel-download", Key::Cancel.get(lang)).min_h(px(44.)),
                    5 << 28,
                    format!("VOICEVOX CORE · {}", Key::Cancel.get(lang)),
                    false,
                    cx,
                    move |_, cx| {
                        tr.cancel();
                        cx.notify();
                    },
                ));
        }
        Some(panel.relative().child(access.publish()))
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
    let lang = ui_language();
    let install_dictionary = |source: &Path| {
        voice_import::install_dictionary(source, root, cache, lang, |folder| {
            Ok(voice_setup::amend_voicevox_core_models(folder, None)?)
        })
    };
    let candidate = stage.join("candidate");
    let folder = if matches!(job, Action::Folder) {
        picked_voice_folder(stage)?
    } else {
        if matches!(job, Action::ImportDictionary) {
            let source = picked_voice_folder(stage)?;
            return install_dictionary(&source);
        }
        fs::create_dir(&candidate)?;
        candidate
    };
    match job {
        Action::Official | Action::Dictionary => {
            tr.download(&folder, !dictionary, matches!(job, Action::Official))?;
            if matches!(job, Action::Dictionary) {
                return install_dictionary(&folder.join("open_jtalk_dic"));
            }
        }
        Action::Files => {
            voice_import::stage_files(batch, &folder, root, lang)?;
        }
        Action::Remove(name) => {
            let mut models = fs::read_dir(root)?.flatten().filter(|p| {
                p.path()
                    .extension()
                    .is_some_and(|e| e.eq_ignore_ascii_case("vvm"))
            });
            if !models.any(|p| p.file_name() == name.as_str()) {
                return Err(Key::MobileVvmChanged.get(lang).into());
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
            if voice_import::dictionary(&root.join("open_jtalk_dic"), lang).is_ok() && dict.is_dir()
            {
                let ignored = tempfile::tempdir_in(stage)?;
                fs::rename(dict, ignored.path().join("open_jtalk_dic"))?;
            }
        }
        Action::ImportDictionary => unreachable!(),
    }
    voice_import::check_folder(&folder, root, lang)?;
    if folder.join("open_jtalk_dic").is_dir() {
        voice_import::dictionary(&folder.join("open_jtalk_dic"), lang)?;
    } else if voice_import::dictionary(&root.join("open_jtalk_dic"), lang).is_err() {
        if !cache.is_dir() {
            return Err(Key::MobileVvmNeedDict.get(lang).into());
        }
        voice_import::dictionary(cache, lang)?;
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
