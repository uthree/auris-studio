use crate::gpui_roll::palette;
use crate::gpui_roll::ui_language;
use auris_i18n::Key;
use auris_session::{
    ExportNormalize, ExportPreferences, RenderJob, intro_loop_possible,
    prelude::{AudioExportFormat, AudioExportSettings, OfflineOptions, SilentTrack},
    settings::{read_config_text, write_config_bytes},
};

use crate::{
    editor::Result,
    gpui::{
        Context, Div, ElementId, ScrollAnchor, ScrollHandle, SharedString, Stateful, div,
        prelude::*, px, rgb,
    },
    gpui_project_picker,
    projects::ProjectLibrary,
};

use super::{
    PianoRoll,
    audio_export_ui::{self, AudioExportTarget, ExportDialogControl as Control},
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

#[derive(Clone, Copy, PartialEq, Eq)]
enum Focus {
    Option(Control),
    Cancel,
    Confirm,
}

pub(super) struct AudioExportState {
    focus: Option<Focus>,
    scroll: ScrollHandle,
    controls: Vec<(Control, ScrollAnchor)>,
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
            focus: None,
            scroll: ScrollHandle::new(),
            controls: Vec::new(),
            credit_status: None,
        }
    }

    fn refresh_controls(&mut self, project: &auris_session::prelude::Project) {
        let Some(ExportPrompt::Options(request)) = self.prompt.as_ref() else {
            return;
        };
        self.controls = audio_export_ui::export_dialog_controls(
            request.target,
            request.settings,
            intro_loop_possible(project).then_some(request.intro_loop),
            project.sample_rate,
        )
        .into_iter()
        .map(|control| (control, ScrollAnchor::for_handle(self.scroll.clone())))
        .collect();
    }

    fn reset_navigation(&mut self) {
        self.focus = None;
        self.controls.clear();
        self.scroll = ScrollHandle::new();
    }

    pub(super) fn cancel(&mut self) {
        self.reset_navigation();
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
        self.audio_export.reset_navigation();
        self.audio_export.refresh_controls(editor.project());
        self.message = None;
        cx.notify();
    }

    fn confirm_audio_export(&mut self, cx: &mut Context<Self>) {
        self.audio_export.reset_navigation();
        self.report_project_operation(cx, |view, cx| {
            match view.audio_export.prompt.take() {
                Some(ExportPrompt::Options(request)) => {
                    view.remember_export_preferences(request.settings);
                    let editor = view
                        .editor
                        .as_ref()
                        .map_err(|_| crate::gpui_roll::open_project_first())?;
                    let silent = request
                        .target
                        .silent_tracks(editor.session(), request.settings.sample_rate);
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
        if matches!(
            request.target,
            AudioExportTarget::Stems | AudioExportTarget::Sections
        ) {
            let settings = request
                .settings
                .audio_settings(options.sample_rate.unwrap_or(job.project().sample_rate));
            return self.start_audio_folder_export(title, job, settings, options, request, cx);
        }
        let format = request.settings.format;
        let intro_loop = request.target.offers_intro_loop(format)
            && request.intro_loop
            && intro_loop_possible(job.project());
        let name = request.target.file_name(&title, format, intro_loop);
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
                        audio_export_ui::render_audio_file(
                            &mut job,
                            output,
                            request.settings,
                            &options,
                            intro_loop,
                            progress,
                        )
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
        self.document_transfer = Some(picker);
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

    fn change_export_option(&mut self, control: Control, cx: &mut Context<Self>) {
        let Ok(editor) = &self.editor else { return };
        let state = &mut self.audio_export;
        if !state
            .controls
            .iter()
            .any(|(enabled, _)| *enabled == control)
        {
            return;
        }
        if let Some(ExportPrompt::Options(request)) = &mut state.prompt {
            control.apply(
                &mut request.settings,
                Some(&mut request.intro_loop),
                editor.project().sample_rate,
            );
            state.refresh_controls(editor.project());
            cx.notify();
        }
    }

    fn export_key(
        &mut self,
        event: &crate::gpui::KeyDownEvent,
        window: &mut crate::gpui::Window,
        cx: &mut Context<Self>,
    ) {
        let key = event.keystroke.key.as_str();
        let mods = event.keystroke.modifiers;
        if mods.number_of_modifiers() != u8::from(key == "tab" && mods.shift) {
            return;
        }
        let state = &mut self.audio_export;
        match key {
            "escape" => state.cancel(),
            "tab" => {
                let order = state
                    .controls
                    .iter()
                    .map(|(control, _)| Focus::Option(*control))
                    .chain([Focus::Cancel, Focus::Confirm])
                    .collect::<Vec<_>>();
                let current = order
                    .iter()
                    .position(|focus| Some(*focus) == state.focus)
                    .unwrap_or(order.len() - 1);
                let next = if mods.shift {
                    (current + order.len() - 1) % order.len()
                } else {
                    (current + 1) % order.len()
                };
                state.focus = Some(order[next]);
                if let Some((_, anchor)) = state.controls.get(next) {
                    anchor.scroll_to(window, cx);
                    // The anchor updates the offset on the next frame. Paint that
                    // offset even if the keyboard stops sending events now.
                    window.on_next_frame(|window, _| window.refresh());
                }
            }
            "enter" | "space" | " " if !event.is_held => match state.focus {
                Some(Focus::Option(control)) => self.change_export_option(control, cx),
                Some(Focus::Cancel) => state.cancel(),
                Some(Focus::Confirm) => self.confirm_audio_export(cx),
                // Require an explicit selection before accepting a silent-track warning.
                None if matches!(state.prompt, Some(ExportPrompt::Options(_))) => {
                    self.confirm_audio_export(cx)
                }
                None => {}
            },
            _ if audio_export_ui::scroll_export(&state.scroll, key) => {}
            _ => return,
        }
        cx.stop_propagation();
        cx.notify();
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
                .track_focus(&self.roll_focus)
                .on_key_down(cx.listener(Self::export_key))
                .max_w(px(520.))
                .max_h_full()
                .flex()
                .flex_col()
                .gap(px(12.))
                .rounded_lg()
                .bg(rgb(palette().background))
                .p(px(14.))
                .child(div().flex_none().text_lg().child(title))
                .child(
                    div()
                        .id("audio-export-scroll")
                        .track_scroll(&self.audio_export.scroll)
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
                            button("audio-export-cancel", Key::Cancel.get(ui_language()))
                                .when(self.audio_export.focus == Some(Focus::Cancel), focus_ring)
                                .on_click(cx.listener(|view, _, _, cx| {
                                    view.audio_export.cancel();
                                    cx.notify();
                                })),
                        )
                        .child(
                            button("audio-export-confirm", confirm)
                                .bg(rgb(palette().selected))
                                .when(self.audio_export.focus == Some(Focus::Confirm), focus_ring)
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
            self.export_choice(
                ("export-format", format as usize),
                audio_export_ui::format_key(format).get(ui_language()),
                settings.format == format,
                Control::Format(format),
                cx,
            )
        });
        let depths = audio_export_ui::depths(settings.format)
            .iter()
            .copied()
            .map(|depth| {
                self.export_choice(
                    ("export-depth", u64::from(depth.bits())),
                    audio_export_ui::depth_key(depth).get(ui_language()),
                    settings.bit_depth == depth,
                    Control::Depth(depth),
                    cx,
                )
            });
        let rates = audio_export_ui::rates(settings, project_rate)
            .into_iter()
            .map(|rate| {
                self.export_choice(
                    ("export-rate", u64::from(rate.unwrap_or(0))),
                    audio_export_ui::rate_label(ui_language(), rate, project_rate),
                    settings.sample_rate == rate,
                    Control::Rate(rate),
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
                self.export_choice(
                    ("export-bitrate", u64::from(bitrate.kbps())),
                    format!("{} kbps", bitrate.kbps()),
                    settings.mp3_bitrate == bitrate,
                    Control::Bitrate(bitrate),
                    cx,
                )
            });
            options.child(export_group(Key::ExportBitrate, bitrates))
        } else if settings.format == AudioExportFormat::Ogg {
            let quality = audio_export_ui::VORBIS_QUALITIES.map(|quality| {
                self.export_choice(
                    ("export-vorbis-quality", u64::from(quality.level())),
                    audio_export_ui::vorbis_quality_label(quality),
                    settings.vorbis_quality == quality,
                    Control::VorbisQuality(quality),
                    cx,
                )
            });
            options.child(export_group(Key::ExportVorbisQuality, quality))
        } else {
            let dither = if settings.dither_applies() {
                self.export_choice(
                    "export-dither",
                    if settings.dither {
                        Key::ValueOn
                    } else {
                        Key::ValueOff
                    }
                    .get(ui_language()),
                    settings.dither,
                    Control::Dither,
                    cx,
                )
            } else {
                button("export-dither-disabled", Key::ValueOff.get(ui_language())).opacity(0.5)
            };
            options.child(
                export_group(Key::ExportDither, [dither]).child(
                    div()
                        .text_sm()
                        .text_color(rgb(palette().muted))
                        .child(Key::ExportDitherNote.get(ui_language())),
                ),
            )
        };
        if !audio_export_ui::export_dialog_shapes(request.target) {
            return options;
        }
        let offers_loop = request.target.offers_intro_loop(settings.format);
        let loop_allowed = offers_loop && intro_loop_possible(project);
        let loops = loop_allowed && request.intro_loop;
        let intro_loop = if loop_allowed {
            self.export_choice(
                "export-intro-loop",
                Key::ExportIntroLoop.get(ui_language()),
                loops,
                Control::IntroLoop,
                cx,
            )
        } else {
            button("export-intro-loop", Key::ExportIntroLoop.get(ui_language())).opacity(0.5)
        };
        let trim = if loops {
            button(
                "export-trim-disabled",
                Key::ExportTrimSilence.get(ui_language()),
            )
            .opacity(0.5)
        } else {
            self.export_choice(
                "export-trim",
                Key::ExportTrimSilence.get(ui_language()),
                settings.trim_silence,
                Control::TrimSilence,
                cx,
            )
        };
        let mono = self.export_choice(
            "export-mono",
            Key::ExportMono.get(ui_language()),
            settings.mono,
            Control::Mono,
            cx,
        );
        let normalizations =
            ExportNormalize::CHOICES
                .into_iter()
                .enumerate()
                .map(|(index, preset)| {
                    let key = audio_export_ui::normalize_key(preset);
                    self.export_choice(
                        ("export-normalize", index),
                        key.get(ui_language()),
                        settings.normalize == preset,
                        Control::Normalize(preset),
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
                    .text_color(rgb(palette().muted))
                    .child(note.get(ui_language()))
            }))
            .child(export_group(Key::ExportNormalize, normalizations))
            .child(
                div()
                    .text_sm()
                    .text_color(rgb(palette().muted))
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
                .text_color(rgb(palette().muted))
                .child(label.get(ui_language())),
        )
        .child(div().flex().flex_wrap().gap(px(6.)).children(buttons))
}

fn focus_ring(button: Stateful<Div>) -> Stateful<Div> {
    button.border_2().border_color(rgb(palette().accent_text))
}

impl PianoRoll {
    fn export_choice(
        &self,
        id: impl Into<ElementId>,
        label: impl Into<SharedString>,
        selected: bool,
        control: Control,
        cx: &Context<PianoRoll>,
    ) -> Stateful<Div> {
        let state = &self.audio_export;
        let anchor = state
            .controls
            .iter()
            .find(|(item, _)| *item == control)
            .map(|(_, anchor)| anchor.clone());
        button(id, label)
            .anchor_scroll(anchor)
            .when(selected, |choice| choice.bg(rgb(palette().selected)))
            .when(state.focus == Some(Focus::Option(control)), focus_ring)
            .on_click(cx.listener(move |view, _, _, cx| {
                view.audio_export.focus = None;
                view.change_export_option(control, cx);
            }))
    }
}
