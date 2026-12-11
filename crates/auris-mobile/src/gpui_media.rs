use std::{
    path::{Path, PathBuf},
    sync::{
        atomic::AtomicBool,
        mpsc::{Receiver, TryRecvError},
    },
    time::Duration,
};

use auris_session::{MidiImportResult, Session, prelude::Ticks};

use crate::{
    editor::Result,
    gpui::{BackgroundExecutor, Context},
    gpui_document_picker::{self, PickResult},
};

use super::{Panel, PianoRoll};

#[derive(Clone, Copy)]
pub(super) enum ImportMedia {
    Audio,
    Midi,
}

impl ImportMedia {
    fn extensions(self) -> &'static [&'static str] {
        match self {
            Self::Audio => auris_session::supported_audio_extensions(),
            Self::Midi => auris_session::midi_extensions(),
        }
    }

    fn status(self) -> &'static str {
        match self {
            Self::Audio => "Importing audio…",
            Self::Midi => "Importing MIDI…",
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
                return Err("The file picker closed unexpectedly".into());
            }
        }
    }
}

impl PianoRoll {
    pub(super) fn import_media(&mut self, kind: ImportMedia, cx: &mut Context<Self>) {
        self.report_project_operation(cx, |view, cx| view.start_media_import(kind, cx));
    }

    pub(super) fn export_midi(&mut self, cx: &mut Context<Self>) {
        self.report_project_operation(cx, Self::start_midi_export);
    }

    fn start_media_import(&mut self, kind: ImportMedia, cx: &mut Context<Self>) -> Result<()> {
        let staging = tempfile::tempdir()?;
        let placement = match kind {
            ImportMedia::Audio => {
                let editor = self.editor.as_ref().map_err(|_| "Open a project first")?;
                Some((
                    self.playhead.unwrap_or(Ticks::ZERO),
                    editor.project().sample_rate,
                ))
            }
            ImportMedia::Midi => None,
        };
        let reply = gpui_document_picker::pick_import(staging.path(), kind.extensions(), None)?;
        self.document_transfer = Some(kind.status());
        let executor = cx.background_executor().clone();
        cx.spawn(async move |view, cx| {
            let completed: Result<Option<String>> = async {
                let Some(path) = picked_file(&executor, reply).await? else {
                    return Ok(None);
                };
                let notice = if let Some((at, sample_rate)) = placement {
                    let source = path.clone();
                    let audio = executor
                        .spawn(async move {
                            auris_session::decode_audio(&source, sample_rate)
                                .map_err(|error| error.to_string())
                        })
                        .await?;
                    view.update(cx, |view, cx| {
                        let editor = view.editor.as_mut().map_err(|_| "Open a project first")?;
                        editor.place_imported_audio(&path, audio, at)?;
                        let bar = editor.signatures().bar_of(at);
                        view.show_panel(Panel::Arrangement, cx);
                        view.arrangement.reveal_bar(bar);
                        Ok::<_, Box<dyn std::error::Error>>(format!(
                            "Imported {}",
                            display_name(&path)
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
                        .ok_or("MIDI import was cancelled")?;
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
        Ok(format!(
            "Imported {} MIDI notes on {} tracks",
            report.notes, report.tracks
        ))
    }

    fn start_midi_export(&mut self, cx: &mut Context<Self>) -> Result<()> {
        let staging = tempfile::tempdir()?;
        let editor = self.editor.as_ref().map_err(|_| "Open a project first")?;
        let name = editor.document().file_stem().map_or_else(
            || "Project.mid".to_owned(),
            |name| format!("{}.mid", name.to_string_lossy()),
        );
        let job = editor.prepare_midi_export(&staging.path().join("score.mid"));
        self.document_transfer = Some("Exporting MIDI…");
        let executor = cx.background_executor().clone();
        cx.spawn(async move |view, cx| {
            let completed: Result<Option<String>> = async {
                let encoded = executor
                    .spawn(async move {
                        job.run(&AtomicBool::new(false))
                            .map_err(|error| error.to_string())
                    })
                    .await?
                    .ok_or("MIDI export was cancelled")?;
                let report = view
                    .update(cx, |view, _| {
                        view.editor
                            .as_ref()
                            .map_err(|_| "Open a project first")?
                            .publish_midi_export(encoded)
                    })
                    .map_err(|error| error.to_string())??;
                let reply = gpui_document_picker::export_file(&report.path, &name, "audio/midi")?;
                let written = picked_file(&executor, reply).await?;
                Ok(written.map(|_| format!("Exported {} MIDI notes", report.notes)))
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
        self.video_export.finish_transfer();
        self.message = match status {
            Ok(notice) => notice.map(Into::into),
            Err(error) => Some(error.to_string().into()),
        };
        cx.notify();
    }
}

fn display_name(path: &Path) -> std::borrow::Cow<'_, str> {
    path.file_name()
        .map_or("audio".into(), |name| name.to_string_lossy())
}
