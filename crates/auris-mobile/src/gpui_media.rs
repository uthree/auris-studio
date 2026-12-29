use crate::gpui_roll::ui_language;
use std::{
    path::{Path, PathBuf},
    sync::{
        atomic::AtomicBool,
        mpsc::{Receiver, TryRecvError},
    },
    time::Duration,
};

use auris_i18n::{Key, messages};
use auris_session::{MidiImportResult, Session, prelude::Ticks};

use crate::{
    editor::Result,
    gpui::{BackgroundExecutor, Context, Div, Stateful, prelude::*},
    gpui_document_picker::{self, PickResult},
};

use super::{Panel, PianoRoll, button};

pub(super) fn clap_import_button(cx: &Context<PianoRoll>) -> Stateful<Div> {
    button(
        "import-clap",
        auris_i18n::Key::MobileImportClap.get(ui_language()),
    )
    .on_click(cx.listener(|view, _, _, cx| {
        view.report_project_operation(cx, PianoRoll::start_clap_import);
    }))
}

#[derive(Clone, Copy)]
pub(super) enum ImportMedia {
    Audio,
    Sample { replace: bool },
    Pads { target: Option<(u8, bool)> },
    Midi,
}

impl ImportMedia {
    fn extensions(self) -> &'static [&'static str] {
        match self {
            Self::Audio | Self::Pads { .. } | Self::Sample { .. } => {
                auris_session::supported_audio_extensions()
            }
            Self::Midi => auris_session::midi_extensions(),
        }
    }

    fn status(self) -> auris_i18n::Key {
        match self {
            Self::Audio => auris_i18n::Key::MobileImportingAudio,
            Self::Pads { .. } | Self::Sample { .. } => auris_i18n::Key::MobileLoadingSample,
            Self::Midi => auris_i18n::Key::MobileImportingMidi,
        }
    }
}

pub(super) async fn picked_file(
    executor: &BackgroundExecutor,
    receiver: Receiver<PickResult>,
) -> Result<Option<PathBuf>> {
    loop {
        match receiver.try_recv() {
            Ok(result) => return Ok(result?),
            Err(TryRecvError::Empty) => executor.timer(Duration::from_millis(55)).await,
            Err(TryRecvError::Disconnected) => {
                return Err(auris_i18n::Key::MobileFilePickerClosed
                    .get(crate::gpui_roll::ui_language())
                    .into());
            }
        }
    }
}

impl PianoRoll {
    pub(super) fn start_wave_import(
        &mut self,
        track: auris_session::prelude::TrackId,
        revision: u64,
        osc: usize,
        cx: &mut Context<Self>,
    ) -> Result<()> {
        if self.document_transfer.is_some() {
            return Ok(());
        }
        let editor = self
            .editor
            .as_mut()
            .map_err(|_| super::open_project_first())?;
        editor.prism_session(track, revision)?;
        let document = editor.document().to_owned();
        let staging = tempfile::tempdir()?;
        let reply = gpui_document_picker::pick_import(
            staging.path(),
            auris_session::supported_audio_extensions(),
            None,
        )?;
        self.document_transfer = Some(Key::MobileImportingAudio);
        let executor = cx.background_executor().clone();
        cx.spawn(async move |view, cx| {
            let completed: Result<Option<String>> = async {
                let Some(path) = picked_file(&executor, reply).await? else {
                    return Ok(None);
                };
                let data = executor
                    .spawn(async move {
                        let _staging = staging;
                        auris_session::prism::decode_wavetable(&path, None)
                            .map_err(|e| e.to_string())
                    })
                    .await?;
                view.update(cx, |view, _| -> Result<()> {
                    let editor = view
                        .editor
                        .as_mut()
                        .map_err(|_| super::open_project_first())?;
                    if editor.document() != document {
                        return Err(Key::BackgroundCommandChanged.get(ui_language()).into());
                    }
                    editor
                        .prism_session(track, revision)?
                        .replace_prism_wavetable(track, osc, Some(data))?;
                    Ok(())
                })
                .map_err(|e| e.to_string())??;
                Ok(None)
            }
            .await;
            let _ = view.update(cx, |view, cx| view.finish_media_transfer(completed, cx));
        })
        .detach();
        Ok(())
    }

    fn start_clap_import(&mut self, cx: &mut Context<Self>) -> Result<()> {
        let staging = self.project_library()?.stage_clap_import()?;
        let reply = gpui_document_picker::pick_import(staging.path(), &["clap", "so"], None)?;
        self.document_transfer = Some(auris_i18n::Key::MobileImportingClap);
        let executor = cx.background_executor().clone();
        cx.spawn(async move |view, cx| {
            let completed: Result<Option<String>> = async {
                let Some(source) = picked_file(&executor, reply).await? else {
                    return Ok(None);
                };
                let name = display_name(&source).into_owned();
                let count = view
                    .update(cx, |view, _| {
                        let library = view
                            .projects
                            .as_mut()
                            .ok_or(Key::MobileStorageUnavailable.get(ui_language()))?;
                        let editor = view
                            .editor
                            .as_mut()
                            .map_err(|_| crate::gpui_roll::open_project_first())?;
                        library.import_clap(staging, source, editor)
                    })
                    .map_err(|error| error.to_string())??;
                Ok(Some(messages::mobile_clap_imported(
                    ui_language(),
                    &name,
                    count,
                )))
            }
            .await;
            let _ = view.update(cx, |view, cx| view.finish_media_transfer(completed, cx));
        })
        .detach();
        Ok(())
    }

    pub(super) fn import_media(&mut self, kind: ImportMedia, cx: &mut Context<Self>) {
        self.report_project_operation(cx, |view, cx| view.start_media_import(kind, cx));
    }

    pub(super) fn export_midi(&mut self, cx: &mut Context<Self>) {
        self.report_project_operation(cx, Self::start_midi_export);
    }

    fn start_media_import(&mut self, kind: ImportMedia, cx: &mut Context<Self>) -> Result<()> {
        let staging = tempfile::tempdir()?;
        let placement = match kind {
            ImportMedia::Audio | ImportMedia::Pads { .. } | ImportMedia::Sample { .. } => {
                let editor = self
                    .editor
                    .as_ref()
                    .map_err(|_| crate::gpui_roll::open_project_first())?;
                Some((
                    self.playhead.unwrap_or(Ticks::ZERO),
                    editor.project().sample_rate,
                    editor.track(),
                    editor.session().revision(),
                    editor.document().to_path_buf(),
                ))
            }
            ImportMedia::Midi => None,
        };
        let reply = if matches!(
            kind,
            ImportMedia::Sample { .. } | ImportMedia::Pads { target: None }
        ) {
            gpui_document_picker::pick_samples(staging.path(), kind.extensions())?
        } else {
            gpui_document_picker::pick_import(staging.path(), kind.extensions(), None)?
        };
        self.document_transfer = Some(kind.status());
        let executor = cx.background_executor().clone();
        cx.spawn(async move |view, cx| {
            let completed: Result<Option<String>> = async {
                let Some(path) = picked_file(&executor, reply).await? else {
                    return Ok(None);
                };
                let notice = if let Some((at, sample_rate, track, revision, document)) = placement {
                    let source = path.clone();
                    let mut decoded = executor
                        .spawn(async move {
                            let paths = if matches!(
                                kind,
                                ImportMedia::Sample { .. } | ImportMedia::Pads { target: None }
                            ) && source.is_dir()
                            {
                                crate::editor::sample_paths(&source).map_err(|e| e.to_string())?
                            } else {
                                vec![source]
                            };
                            paths
                                .into_iter()
                                .map(|file| {
                                    auris_session::decode_audio(&file, sample_rate)
                                        .map(|audio| (file, audio))
                                        .map_err(|e| e.to_string())
                                })
                                .collect::<std::result::Result<Vec<_>, String>>()
                        })
                        .await?;
                    view.update(cx, |view, cx| {
                        let editor = view
                            .editor
                            .as_mut()
                            .map_err(|_| crate::gpui_roll::open_project_first())?;
                        if !matches!(kind, ImportMedia::Audio) {
                            if editor.document() != document
                                || editor.session().revision() != revision
                                || editor.track() != track
                            {
                                return Err(Key::BackgroundCommandChanged
                                    .get(ui_language())
                                    .into());
                            }
                            let count = decoded.len();
                            let language = ui_language();
                            let notice = match (kind, decoded.as_slice()) {
                                (_, []) => {
                                    return Err(Key::MobileMissingAudio.get(language).into());
                                }
                                (ImportMedia::Sample { .. }, [(file, _)]) => {
                                    messages::sample_loaded(language, display_name(file).as_ref())
                                }
                                (ImportMedia::Sample { .. }, _) => {
                                    messages::samples_loaded(language, count)
                                }
                                (_, [(file, _)]) => {
                                    messages::imported(language, display_name(file).as_ref())
                                }
                                _ => messages::imported_files(language, count),
                            };
                            match kind {
                                ImportMedia::Sample { replace } => {
                                    editor.place_recordings(track, decoded, replace)?
                                }
                                ImportMedia::Pads { target } => {
                                    editor.place_pads(track, decoded, target)?
                                }
                                _ => unreachable!(),
                            }
                            view.show_panel(Panel::Parameters, cx);
                            return Ok(notice);
                        }
                        let (_, audio) = decoded
                            .pop()
                            .ok_or(Key::MobileMissingAudio.get(ui_language()))?;
                        editor.place_imported_audio(&path, audio, at)?;
                        let bar = editor.signatures().bar_of(at);
                        view.show_panel(Panel::Arrangement, cx);
                        view.arrangement.reveal_bar(bar);
                        Ok::<_, Box<dyn std::error::Error>>(messages::imported(
                            ui_language(),
                            display_name(&path).as_ref(),
                        ))
                    })
                    .map_err(|error| error.to_string())??
                } else {
                    let (session, job) = view
                        .update(cx, |view, _| {
                            view.project_library()?.prepare_midi_import(&path)
                        })
                        .map_err(|error| error.to_string())??;
                    let parsed = executor
                        .spawn(async move {
                            job.run(&AtomicBool::new(false))
                                .map_err(|error| error.to_string())
                        })
                        .await?
                        .ok_or(Key::BackgroundCommandCancelled.get(ui_language()))?;
                    view.update(cx, |view, cx| {
                        view.open_imported_midi(session, parsed, &path, cx)
                    })
                    .map_err(|error| error.to_string())??
                };
                Ok(Some(notice))
            }
            .await;
            let _ = view.update(cx, |view, cx| view.finish_media_transfer(completed, cx));
            drop(staging);
        })
        .detach();
        Ok(())
    }

    fn open_imported_midi(
        &mut self,
        session: Session,
        parsed: MidiImportResult,
        path: &Path,
        cx: &mut Context<Self>,
    ) -> Result<String> {
        self.prepare_project_switch()?;
        let (editor, report) = self
            .project_library()?
            .install_midi_import(session, parsed, path)?;
        self.replace_project(Ok(editor));
        self.close_projects(cx);
        Ok(messages::midi_imported(
            ui_language(),
            report.tracks,
            report.notes,
        ))
    }

    fn start_midi_export(&mut self, cx: &mut Context<Self>) -> Result<()> {
        let staging = tempfile::tempdir()?;
        let editor = self
            .editor
            .as_ref()
            .map_err(|_| crate::gpui_roll::open_project_first())?;
        let name = editor.document().file_stem().map_or_else(
            || "Project.mid".to_owned(),
            |name| format!("{}.mid", name.to_string_lossy()),
        );
        let job = editor.prepare_midi_export(&staging.path().join("score.mid"));
        self.document_transfer = Some(Key::MobileExportingMidi);
        let executor = cx.background_executor().clone();
        cx.spawn(async move |view, cx| {
            let completed: Result<Option<String>> = async {
                let encoded = executor
                    .spawn(async move {
                        job.run(&AtomicBool::new(false))
                            .map_err(|error| error.to_string())
                    })
                    .await?
                    .ok_or(Key::ExportCancelled.get(ui_language()))?;
                let report = view
                    .update(cx, |view, _| {
                        view.editor
                            .as_ref()
                            .map_err(|_| crate::gpui_roll::open_project_first())?
                            .publish_midi_export(encoded)
                    })
                    .map_err(|error| error.to_string())??;
                let reply = gpui_document_picker::export_file(&report.path, &name, "audio/midi")?;
                let written = picked_file(&executor, reply).await?;
                Ok(written.map(|destination| {
                    messages::midi_exported(
                        ui_language(),
                        display_name(&destination).as_ref(),
                        report.notes,
                    )
                }))
            }
            .await;
            let _ = view.update(cx, |view, cx| view.finish_media_transfer(completed, cx));
            drop(staging);
        })
        .detach();
        Ok(())
    }

    pub(super) fn finish_media_transfer(
        &mut self,
        status: Result<Option<String>>,
        cx: &mut Context<Self>,
    ) {
        self.document_transfer = None;
        self.export_progress = None;
        self.message = match status {
            Ok(notice) => notice.map(Into::into),
            Err(error) => Some(super::failure_text(error.as_ref()).into()),
        };
        cx.notify();
    }
}

fn display_name(path: &Path) -> std::borrow::Cow<'_, str> {
    path.file_name()
        .map_or("audio".into(), |name| name.to_string_lossy())
}
