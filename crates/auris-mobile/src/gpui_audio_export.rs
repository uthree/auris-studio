use crate::gpui_roll::ui_language;
use auris_i18n::Key;
use auris_session::{
    DeliveryShaping, ExportNormalize, ExportPreferences, RenderJob, intro_loop_possible,
    prelude::{AudioExportFormat, AudioExportSettings, OfflineOptions, SilentTrack},
    settings::{read_config_text, write_config_bytes},
};

use crate::{
    editor::Result,
    gpui::{Context, Div, ElementId, SharedString, Stateful, div, prelude::*, px, rgb},
    gpui_project_picker,
    projects::ProjectLibrary,
};

use super::{
    PianoRoll,
    audio_export_ui::{self, AudioExportTarget},
    button,
    export_progress::ExportProgress,
    silent_export_ui::silence_body,
};

#[derive(Clone, Copy)]
struct AudioExport {
    target: AudioExportTarget,
    share: bool,
    settings: ExportPreferences,
    intro_loop: bool,
}

enum ExportPrompt {
    Options(AudioExport),
    SilentTracks(AudioExport, Vec<SilentTrack>),
}

pub(super) struct AudioExportState {
    preferences: ExportPreferences,
    prompt: Option<ExportPrompt>,
    pub(super) credit_status: Option<String>,
}

impl AudioExportState {
    pub(super) fn dialog_open(&self) -> bool {
        self.prompt.is_some()
    }

    pub(super) fn new(projects: Option<&ProjectLibrary>) -> Self {
        let preferences = projects
            .and_then(|projects| read_config_text(&projects.export_settings_path()).ok())
            .and_then(|text| serde_json::from_str(&text).ok())
            .unwrap_or_default();
        Self {
            preferences,
            prompt: None,
            credit_status: None,
        }
    }

    pub(super) fn cancel(&mut self) {
        self.prompt = None;
    }
}

impl PianoRoll {
    pub(super) fn export_voice_credits(
        &self,
        target: AudioExportTarget,
        format: Option<AudioExportFormat>,
        cx: &Context<Self>,
    ) -> Option<Div> {
        audio_export_ui::voice_credits(
            self.editor.as_ref().ok()?.session(),
            target,
            format,
            ui_language(),
            |id, key, text| Self::copy_credit_button(id, key, text, cx),
        )
    }

    pub(super) fn copy_credit_button(
        id: &'static str,
        key: Key,
        text: String,
        cx: &Context<Self>,
    ) -> Stateful<Div> {
        button(id, key.get(ui_language()))
            .min_h(px(44.))
            .h_auto()
            .block()
            .py_2()
            .on_click(cx.listener(move |v, _, _, cx| {
                v.audio_export.credit_status =
                    Some(match crate::gpui_android::copy_private_text(&text) {
                        Ok(()) => Key::CopiedToClipboard.get(ui_language()).into(),
                        Err(err) => err,
                    });
                cx.notify();
            }))
    }

    pub(super) fn show_audio_export(
        &mut self,
        target: AudioExportTarget,
        share: bool,
        cx: &mut Context<Self>,
    ) {
        let Ok(editor) = &self.editor else { return };
        if let Some(reason) = target.unavailable(editor.project()) {
            let reason = if target == AudioExportTarget::Cycle {
                Key::NoCycleToExportTouch
            } else {
                reason
            };
            self.message = Some(reason.get(ui_language()).into());
            cx.notify();
            return;
        }
        let mut settings = self.audio_export.preferences;
        settings.normalize_for_project_rate(editor.project().sample_rate);
        self.audio_export.credit_status = None;
        self.audio_export.prompt = Some(ExportPrompt::Options(AudioExport {
            target,
            share,
            settings,
            intro_loop: false,
        }));
        self.message = None;
        cx.notify();
    }

    fn confirm_audio_export(&mut self, cx: &mut Context<Self>) {
        self.report_project_operation(cx, |view, cx| {
            match view.audio_export.prompt.take() {
                Some(ExportPrompt::Options(request)) => {
                    view.remember_export_preferences(request.settings);
                    let editor = view
                        .editor
                        .as_ref()
                        .map_err(|_| crate::gpui_roll::open_project_first())?;
                    let silent = editor.silent_tracks();
                    if silent.is_empty() {
                        view.start_audio_export(request, cx)?;
                    } else {
                        view.audio_export.prompt =
                            Some(ExportPrompt::SilentTracks(request, silent));
                    }
                }
                Some(ExportPrompt::SilentTracks(request, _)) => {
                    view.start_audio_export(request, cx)?;
                }
                None => {}
            }
            Ok(())
        });
    }

    fn remember_export_preferences(&mut self, preferences: ExportPreferences) {
        if self.audio_export.preferences == preferences {
            return;
        }
        self.audio_export.preferences = preferences;
        if let Some(projects) = &self.projects
            && let Err(error) = serde_json::to_vec(&preferences)
                .map_err(std::io::Error::other)
                .and_then(|bytes| write_config_bytes(&projects.export_settings_path(), &bytes))
        {
            eprintln!("Could not remember export preferences: {error}");
        }
    }

    fn start_audio_export(&mut self, request: AudioExport, cx: &mut Context<Self>) -> Result<()> {
        let editor = self
            .editor
            .as_mut()
            .map_err(|_| crate::gpui_roll::open_project_first())?;
        let title = editor
            .document()
            .file_stem()
            .and_then(|name| name.to_str())
            .unwrap_or("Project")
            .to_owned();
        let mut job = editor.prepare_audio_export(request.settings.sample_rate);
        let options = request
            .target
            .options(&job, request.settings)
            .ok_or_else(|| Key::NoCycleToExportTouch.get(ui_language()))?;
        let settings = request
            .settings
            .audio_settings(options.sample_rate.unwrap_or(job.project().sample_rate));
        let shaping = request.settings.shaping();
        if matches!(
            request.target,
            AudioExportTarget::Stems | AudioExportTarget::Sections
        ) {
            return self.start_audio_folder_export(title, job, settings, options, request, cx);
        }
        let format = request.settings.format;
        let intro_loop = request.intro_loop
            && format.carries_loop_points()
            && intro_loop_possible(job.project());
        let name = if intro_loop {
            format!("{title} (intro-loop).{}", format.extension())
        } else {
            request.target.file_name(&title, format)
        };
        let mime_type = match format {
            AudioExportFormat::Wav => "audio/wav",
            AudioExportFormat::Flac => "audio/flac",
            AudioExportFormat::Mp3 => "audio/mpeg",
            AudioExportFormat::Ogg => "audio/ogg",
        };
        let progress = ExportProgress::new(request.target.command());
        let worker = progress.clone();
        self.start_file_export(
            name,
            mime_type,
            request.share,
            move |output| {
                worker
                    .render(|progress| {
                        if intro_loop || shaping != DeliveryShaping::default() {
                            job.render_delivery(
                                output, &settings, &options, &shaping, intro_loop, progress,
                            )
                            .map(|file| {
                                super::export_report::ExportReport::Audio {
                                    seconds: file.seconds,
                                    peak_db: file.shaping.peak_db,
                                }
                            })
                        } else {
                            job.render_to_audio(output, &settings, &options, progress)
                                .map(|summary| super::export_report::ExportReport::Audio {
                                    seconds: summary.seconds,
                                    peak_db: summary.peak_db,
                                })
                        }
                    })
                    .map(super::project_share::FileReport::Media)
            },
            cx,
        )?;
        self.track_export(progress, cx);
        Ok(())
    }

    fn start_audio_folder_export(
        &mut self,
        title: String,
        mut job: RenderJob,
        settings: AudioExportSettings,
        options: OfflineOptions,
        request: AudioExport,
        cx: &mut Context<Self>,
    ) -> Result<()> {
        let staging = tempfile::tempdir()?;
        let sections = request.target == AudioExportTarget::Sections;
        let (suffix, picker, written) = if sections {
            (
                "sections",
                Key::DialogExportSections,
                Key::SectionsFolderExported,
            )
        } else {
            ("stems", Key::DialogExportStems, Key::StemsFolderExported)
        };
        let folder = staging.path().join(format!("{title} ({suffix})"));
        std::fs::create_dir(&folder)?;
        let shaping = request.settings.shaping();
        let progress = ExportProgress::new(request.target.command());
        let worker = progress.clone();
        let executor = cx.background_executor().clone();
        self.document_transfer = Some(picker.get(ui_language()));
        cx.spawn(async move |view, cx| {
            let completed: Result<Option<String>> = async {
                let render_folder = folder.clone();
                let count = executor
                    .spawn(async move {
                        worker.render(|progress| {
                            if sections {
                                job.render_sections(
                                    &render_folder,
                                    &settings,
                                    &options,
                                    &shaping,
                                    progress,
                                )
                                .map(|files| files.len())
                            } else {
                                job.render_audio_stems(
                                    &render_folder,
                                    &settings,
                                    &options,
                                    progress,
                                )
                                .map(|files| files.len())
                            }
                        })
                    })
                    .await?;
                let reply = gpui_project_picker::export_audio_folder(&folder)?;
                let saved = gpui_project_picker::picked_folder(&executor, reply).await?;
                Ok(saved.then(|| format!("{} · {count}", written.get(ui_language()))))
            }
            .await;
            let _ = view.update(cx, |view, cx| view.finish_media_transfer(completed, cx));
            drop(staging);
        })
        .detach();
        self.track_export(progress, cx);
        Ok(())
    }

    pub(super) fn render_audio_export(&self, cx: &Context<Self>) -> Option<Div> {
        let (title, confirm, body) = match self.audio_export.prompt.as_ref()? {
            ExportPrompt::Options(request) => {
                let project = self.editor.as_ref().ok()?.project();
                let (title, confirm) = if request.share {
                    (
                        Key::ShareAudio.get(ui_language()),
                        Key::Share.get(ui_language()),
                    )
                } else {
                    (
                        request.target.command().get(ui_language()),
                        Key::Export.get(ui_language()),
                    )
                };
                (
                    title,
                    confirm,
                    self.render_export_options(*request, project, cx)
                        .children(self.export_voice_credits(
                            request.target,
                            Some(request.settings.format),
                            cx,
                        ))
                        .children(self.audio_export.credit_status.clone()),
                )
            }
            ExportPrompt::SilentTracks(_, silent) => (
                Key::SilentExportTitle.get(ui_language()),
                Key::SilentExportConfirm.get(ui_language()),
                div().child(silence_body(ui_language(), silent)),
            ),
        };
        Some(
            div()
                .w_full()
                .max_w(px(520.))
                .max_h_full()
                .flex()
                .flex_col()
                .gap(px(12.))
                .rounded_lg()
                .bg(rgb(0x222733))
                .p(px(14.))
                .child(div().flex_none().text_lg().child(title))
                .child(
                    div()
                        .id("audio-export-scroll")
                        .min_h_0()
                        .overflow_y_scroll()
                        .child(body),
                )
                .child(
                    div()
                        .flex()
                        .flex_none()
                        .flex_wrap()
                        .justify_end()
                        .gap(px(6.))
                        .child(
                            button("audio-export-cancel", Key::Cancel.get(ui_language())).on_click(
                                cx.listener(|view, _, _, cx| {
                                    view.audio_export.cancel();
                                    cx.notify();
                                }),
                            ),
                        )
                        .child(
                            button("audio-export-confirm", confirm)
                                .bg(rgb(0x26635f))
                                .on_click(
                                    cx.listener(|view, _, _, cx| view.confirm_audio_export(cx)),
                                ),
                        ),
                ),
        )
    }

    fn render_export_options(
        &self,
        request: AudioExport,
        project: &auris_session::prelude::Project,
        cx: &Context<Self>,
    ) -> Div {
        let settings = request.settings;
        let project_rate = project.sample_rate;
        let formats = audio_export_ui::FORMATS.map(|format| {
            export_choice(
                ("export-format", format as usize),
                audio_export_ui::format_key(format).get(ui_language()),
                settings.format == format,
                move |settings| settings.format = format,
                cx,
            )
        });
        let depths = audio_export_ui::depths(settings.format)
            .iter()
            .copied()
            .map(|depth| {
                export_choice(
                    ("export-depth", u64::from(depth.bits())),
                    audio_export_ui::depth_key(depth).get(ui_language()),
                    settings.bit_depth == depth,
                    move |settings| settings.bit_depth = depth,
                    cx,
                )
            });
        let rates = audio_export_ui::rates(settings, project_rate)
            .into_iter()
            .map(|rate| {
                export_choice(
                    ("export-rate", u64::from(rate.unwrap_or(0))),
                    audio_export_ui::rate_label(ui_language(), rate, project_rate),
                    settings.sample_rate == rate,
                    move |settings| settings.sample_rate = rate,
                    cx,
                )
            });
        let mp3 = settings.format == AudioExportFormat::Mp3;
        let options = div()
            .flex()
            .flex_col()
            .gap(px(12.))
            .child(export_group(Key::ExportFormat, formats))
            .when(settings.format.has_bit_depth(), |options| {
                options.child(export_group(Key::ExportBitDepth, depths))
            })
            .child(export_group(Key::ExportRate, rates));
        let options = if mp3 {
            let bitrates = audio_export_ui::MP3_BITRATES.map(|bitrate| {
                export_choice(
                    ("export-bitrate", u64::from(bitrate.kbps())),
                    format!("{} kbps", bitrate.kbps()),
                    settings.mp3_bitrate == bitrate,
                    move |settings| settings.mp3_bitrate = bitrate,
                    cx,
                )
            });
            options.child(export_group(Key::ExportBitrate, bitrates))
        } else if settings.format == AudioExportFormat::Ogg {
            let quality = audio_export_ui::VORBIS_QUALITIES.map(|quality| {
                export_choice(
                    ("export-vorbis-quality", u64::from(quality.level())),
                    audio_export_ui::vorbis_quality_label(quality),
                    settings.vorbis_quality == quality,
                    move |settings| settings.vorbis_quality = quality,
                    cx,
                )
            });
            options.child(export_group(Key::ExportVorbisQuality, quality))
        } else {
            let dither = if settings.dither_applies() {
                export_choice(
                    "export-dither",
                    if settings.dither {
                        Key::ValueOn
                    } else {
                        Key::ValueOff
                    }
                    .get(ui_language()),
                    settings.dither,
                    |settings| settings.dither = !settings.dither,
                    cx,
                )
            } else {
                button("export-dither-disabled", Key::ValueOff.get(ui_language())).opacity(0.5)
            };
            options.child(
                export_group(Key::ExportDither, [dither]).child(
                    div()
                        .text_sm()
                        .text_color(rgb(0xa7b3c6))
                        .child(Key::ExportDitherNote.get(ui_language())),
                ),
            )
        };
        if request.target == AudioExportTarget::Stems {
            return options;
        }
        let offers_loop = request.target == AudioExportTarget::Mix;
        let loop_allowed =
            offers_loop && settings.format.carries_loop_points() && intro_loop_possible(project);
        let loops = loop_allowed && request.intro_loop;
        let intro_loop = button("export-intro-loop", Key::ExportIntroLoop.get(ui_language()))
            .when(loops, |button| button.bg(rgb(0x26635f)));
        let intro_loop = if loop_allowed {
            intro_loop.on_click(cx.listener(|view, _, _, cx| {
                if let Some(ExportPrompt::Options(request)) = &mut view.audio_export.prompt {
                    request.intro_loop = !request.intro_loop;
                    cx.notify();
                }
            }))
        } else {
            intro_loop.opacity(0.5)
        };
        let trim = if loops {
            button(
                "export-trim-disabled",
                Key::ExportTrimSilence.get(ui_language()),
            )
            .opacity(0.5)
        } else {
            export_choice(
                "export-trim",
                Key::ExportTrimSilence.get(ui_language()),
                settings.trim_silence,
                |settings| settings.trim_silence = !settings.trim_silence,
                cx,
            )
        };
        let mono = export_choice(
            "export-mono",
            Key::ExportMono.get(ui_language()),
            settings.mono,
            |settings| settings.mono = !settings.mono,
            cx,
        );
        let normalizations =
            ExportNormalize::CHOICES
                .into_iter()
                .enumerate()
                .map(|(index, preset)| {
                    let key = audio_export_ui::normalize_key(preset);
                    export_choice(
                        ("export-normalize", index),
                        key.get(ui_language()),
                        settings.normalize == preset,
                        move |settings| settings.normalize = preset,
                        cx,
                    )
                });
        options
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .gap(px(6.))
                    .children(offers_loop.then_some(intro_loop))
                    .child(trim)
                    .child(mono),
            )
            .children(offers_loop.then(|| {
                let note = if loop_allowed {
                    Key::ExportIntroLoopNote
                } else {
                    Key::ExportIntroLoopUnavailable
                };
                div()
                    .text_sm()
                    .text_color(rgb(0xa7b3c6))
                    .child(note.get(ui_language()))
            }))
            .child(export_group(Key::ExportNormalize, normalizations))
            .child(
                div()
                    .text_sm()
                    .text_color(rgb(0xa7b3c6))
                    .child(Key::ExportShapingNote.get(ui_language())),
            )
    }
}

fn export_group(label: Key, buttons: impl IntoIterator<Item = Stateful<Div>>) -> Div {
    div()
        .flex()
        .flex_col()
        .gap(px(6.))
        .child(
            div()
                .text_sm()
                .text_color(rgb(0xa7b3c6))
                .child(label.get(ui_language())),
        )
        .child(div().flex().flex_wrap().gap(px(6.)).children(buttons))
}

fn export_choice(
    id: impl Into<ElementId>,
    label: impl Into<SharedString>,
    selected: bool,
    change: impl Fn(&mut ExportPreferences) + 'static,
    cx: &Context<PianoRoll>,
) -> Stateful<Div> {
    button(id, label)
        .when(selected, |choice| choice.bg(rgb(0x26635f)))
        .on_click(cx.listener(move |view, _, _, cx| {
            let Ok(editor) = &view.editor else { return };
            if let Some(ExportPrompt::Options(request)) = &mut view.audio_export.prompt {
                change(&mut request.settings);
                request
                    .settings
                    .normalize_for_project_rate(editor.project().sample_rate);
                if !request.settings.format.carries_loop_points() {
                    request.intro_loop = false;
                }
                cx.notify();
            }
        }))
}
