use std::{
    fs,
    path::{Path, PathBuf},
    sync::{
        Arc,
        atomic::{AtomicBool, AtomicU32, Ordering},
    },
    time::Duration,
};

use auris_i18n::{Key, Language};
use auris_session::{
    BackgroundImage, FrameRenderer, NoteColoring, NoteRollStyle, NoteScore, VideoSize,
    prelude::{Color, RenderProgress, SilentTrack},
    settings::{read_config_text, write_config_bytes},
};

use crate::{
    editor::Result,
    gpui::{
        Context, Div, ElementId, RenderImage, ScrollHandle, SharedString, Stateful, Window, div,
        prelude::*, px, rgb,
    },
    gpui_document_picker,
    projects::ProjectLibrary,
};

use super::{
    PianoRoll, button,
    media::picked_file,
    project_share::export_name,
    silent_export_ui::silence_body,
    video_export_ui::{
        self as common, BACKGROUNDS, CAPTIONS, COLOR_MODES, VIVID, VideoColourSlot, VideoStep,
        VideoToggle, preview_frame, preview_panel, preview_size, size_label,
    },
};

#[path = "gpui_video_background.rs"]
mod background;
#[path = "gpui_video_colour.rs"]
mod colour;
use colour::ColourPicker;

const LANGUAGE: Language = Language::English;

struct VideoDialog {
    score: NoteScore,
    seconds: f64,
    preview: Option<Arc<RenderImage>>,
    silent: Option<Vec<SilentTrack>>,
    picker: Option<ColourPicker>,
    error: Option<String>,
    scroll: ScrollHandle,
}

#[derive(Default)]
struct RunningVideo {
    cancelled: AtomicBool,
    finished: AtomicBool,
    percent: AtomicU32,
}

pub(super) struct VideoExportState {
    style: NoteRollStyle,
    dialog: Option<VideoDialog>,
    retired: Vec<Arc<RenderImage>>,
    run: Option<Arc<RunningVideo>>,
    background: Option<(PathBuf, std::result::Result<BackgroundImage, String>)>,
}

impl VideoExportState {
    pub(super) fn new(projects: Option<&ProjectLibrary>) -> Self {
        let style = projects
            .and_then(|library| read_config_text(&library.video_settings_path()).ok())
            .and_then(|value| serde_json::from_str(&value).ok())
            .unwrap_or_else(|| NoteRollStyle {
                size: VideoSize::CHOICES[0], // A reasonable first export on a phone.
                ..NoteRollStyle::default()
            });
        Self {
            style,
            dialog: None,
            retired: Vec::new(),
            run: None,
            background: None,
        }
    }

    pub(super) fn close_dialog(&mut self) {
        if let Some(dialog) = self.dialog.take() {
            self.retired.extend(dialog.preview);
        }
    }

    pub(super) fn finish_transfer(&mut self) {
        self.run = None;
    }

    pub(super) fn release_previews(&mut self, window: &mut Window) {
        for preview in self.retired.drain(..) {
            if let Err(error) = window.drop_image(preview) {
                log::debug!("could not release a video preview: {error}");
            }
        }
    }

    fn redraw(&mut self) {
        let Some(dialog) = &mut self.dialog else {
            return;
        };
        dialog.picker = dialog.picker.filter(|picker| picker.shown(&self.style));
        self.retired.extend(dialog.preview.take());
        if dialog.score.notes.is_empty() {
            return;
        }
        if let Some(path) = &self.style.background_image
            && self
                .background
                .as_ref()
                .is_none_or(|(cached, _)| cached != path)
        {
            self.background = Some((
                path.clone(),
                BackgroundImage::load(path).map_err(|error| error.to_string()),
            ));
        }
        let style = NoteRollStyle {
            size: preview_size(self.style.size),
            ..self.style.clone()
        };
        let background = self.background.as_ref().and_then(|(path, image)| {
            (style.background_image.as_ref() == Some(path))
                .then_some(image.as_ref().ok())
                .flatten()
        });
        let renderer = FrameRenderer::with_background(&dialog.score, &style, background);
        dialog.preview = preview_frame(&renderer, dialog.seconds);
    }
}

impl PianoRoll {
    pub(super) fn show_video_export(&mut self, cx: &mut Context<Self>) {
        let Ok(editor) = &self.editor else { return };
        let seconds = editor
            .project()
            .tempo_map
            .ticks_to_seconds(
                self.playhead
                    .unwrap_or_else(|| editor.playhead())
                    .max_zero(),
            )
            .0;
        self.video_export.dialog = Some(VideoDialog {
            score: editor.session().note_score(),
            seconds,
            preview: None,
            silent: None,
            picker: None,
            error: None,
            scroll: ScrollHandle::new(),
        });
        self.message = None;
        self.video_export.redraw();
        cx.notify();
    }

    fn confirm_video_export(&mut self, cx: &mut Context<Self>) {
        self.report_project_operation(cx, |view, cx| {
            let Some(dialog) = &mut view.video_export.dialog else {
                return Ok(());
            };
            if dialog.score.notes.is_empty() {
                return Ok(());
            }
            let editor = view.editor.as_mut().map_err(|_| "Open a project first")?;
            if dialog.silent.is_none() {
                let silent = editor.silent_tracks();
                if !silent.is_empty() {
                    dialog.silent = Some(silent);
                    return Ok(());
                }
            }
            let style = view.video_export.style.clone();
            if let Some(library) = &view.projects
                && let Err(error) = write_style(library, &style)
            {
                log::warn!("could not remember video style: {error}");
            }
            let name = export_name(editor.document(), "mp4");
            let mut job = editor.prepare_video(style);
            let run = Arc::new(RunningVideo::default());
            let worker = run.clone();
            view.start_file_export(
                name,
                "video/mp4",
                false,
                move |destination| {
                    let mut report = |fraction: f32| {
                        worker
                            .percent
                            .store((fraction * 100.0).round() as u32, Ordering::Relaxed);
                    };
                    let result = job.render_android(
                        destination,
                        &mut RenderProgress::reporting(&mut report).cancelled_by(&worker.cancelled),
                    );
                    worker.finished.store(true, Ordering::Relaxed);
                    result.map(|_| 0).map_err(|error| {
                        if error.is_cancellation() {
                            Key::ExportCancelled.get(LANGUAGE).to_owned()
                        } else {
                            error.to_string()
                        }
                    })
                },
                cx,
            )?;
            view.video_export.close_dialog();
            view.video_export.run = Some(run.clone());
            let executor = cx.background_executor().clone();
            cx.spawn(async move |view, cx| {
                while !run.finished.load(Ordering::Relaxed) {
                    executor.timer(Duration::from_millis(100)).await;
                    if view.update(cx, |_, cx| cx.notify()).is_err() {
                        return;
                    }
                }
            })
            .detach();
            Ok(())
        });
    }

    pub(super) fn render_video_progress(&self, cx: &Context<Self>) -> Option<Div> {
        let run = self.video_export.run.as_ref()?;
        if run.finished.load(Ordering::Relaxed) {
            return None;
        }
        let percent = run.percent.load(Ordering::Relaxed);
        let cancelling = run.cancelled.load(Ordering::Relaxed);
        let cancel = run.clone();
        Some(
            div()
                .w_full()
                .flex()
                .flex_col()
                .gap(px(10.))
                .items_center()
                .child(format!(
                    "{} {percent}%",
                    Key::VideoExportTitle.get(LANGUAGE)
                ))
                .when(!cancelling, |panel| {
                    panel.child(button("video-stop", Key::Cancel.get(LANGUAGE)).on_click(
                        cx.listener(move |_, _, _, cx| {
                            cancel.cancelled.store(true, Ordering::Relaxed);
                            cx.notify();
                        }),
                    ))
                }),
        )
    }

    pub(super) fn render_video_dialog(&self, cx: &Context<Self>) -> Option<Div> {
        let dialog = self.video_export.dialog.as_ref()?;
        let empty = dialog.score.notes.is_empty();
        let (title, confirm, contents) = if let Some(silent) = &dialog.silent {
            (
                Key::SilentExportTitle,
                Key::SilentExportConfirm,
                div().child(silence_body(LANGUAGE, silent)),
            )
        } else if empty {
            (
                Key::VideoExportTitle,
                Key::VideoExportButton,
                div().child(Key::VideoNoNotes.get(LANGUAGE)),
            )
        } else {
            (
                Key::VideoExportTitle,
                Key::VideoExportButton,
                self.video_options(cx),
            )
        };
        Some(
            div()
                .w_full()
                .max_w(px(550.))
                .max_h_full()
                .flex()
                .flex_col()
                .gap(px(10.))
                .rounded_lg()
                .p(px(14.))
                .bg(rgb(0x222733))
                .child(div().text_lg().flex_none().child(title.get(LANGUAGE)))
                .children(dialog.error.as_ref().map(|error| {
                    div()
                        .flex_none()
                        .text_sm()
                        .text_color(rgb(0xf0b47d))
                        .child(error.clone())
                }))
                .when(!empty && dialog.silent.is_none(), |panel| {
                    panel.child(preview_panel(dialog.preview.clone(), 140.))
                })
                .child(
                    div()
                        .id("video-settings")
                        .min_h_0()
                        .overflow_y_scroll()
                        .track_scroll(&dialog.scroll)
                        .child(contents),
                )
                .child(
                    div()
                        .flex()
                        .flex_none()
                        .justify_end()
                        .gap(px(6.))
                        .child(button("video-cancel", Key::Cancel.get(LANGUAGE)).on_click(
                            cx.listener(|view, _, _, cx| {
                                view.video_export.close_dialog();
                                cx.notify();
                            }),
                        ))
                        .when(!empty, |footer| {
                            footer.child(
                                button("video-export", confirm.get(LANGUAGE))
                                    .bg(rgb(0x26635f))
                                    .on_click(
                                        cx.listener(|view, _, _, cx| view.confirm_video_export(cx)),
                                    ),
                            )
                        }),
                ),
        )
    }

    fn video_options(&self, cx: &Context<Self>) -> Div {
        let style = &self.video_export.style;
        let sizes = VideoSize::CHOICES.into_iter().enumerate().map(|(i, size)| {
            choice(
                ("video-size", i),
                size_label(size),
                style.size == size,
                move |style| style.size = size,
                cx,
            )
        });
        let rates = NoteRollStyle::FPS_CHOICES.into_iter().map(|fps| {
            choice(
                ("video-fps", fps as usize),
                format!("{fps} fps"),
                style.fps == fps,
                move |style| style.fps = fps,
                cx,
            )
        });
        let colours = COLOR_MODES
            .into_iter()
            .enumerate()
            .map(|(i, (color, key))| {
                choice(
                    ("video-color", i),
                    key.get(LANGUAGE),
                    style.coloring == color,
                    move |style| style.coloring = color,
                    cx,
                )
            });
        div()
            .flex()
            .flex_col()
            .gap(px(14.))
            .child(
                section(Key::VideoSize)
                    .child(choices().children(sizes))
                    .child(Key::VideoFps.get(LANGUAGE))
                    .child(choices().children(rates)),
            )
            .child(
                section(Key::VideoColors)
                    .child(choices().children(colours))
                    .child(self.video_note_colours(cx))
                    .child(video_switch("video-drums", common::DRUMS, style, cx)),
            )
            .child(self.video_background_options(cx))
            .child(
                section(Key::VideoMotion)
                    .child(style_step(common::SPEED, style, cx))
                    .child(style_step(common::POSITION, style, cx))
                    .child(video_switch(
                        "video-playhead-line",
                        common::PLAYHEAD,
                        style,
                        cx,
                    ))
                    .child(video_switch("video-flash", common::FLASH, style, cx))
                    .children(
                        [common::SINK, common::PARTICLES, common::PARALLAX]
                            .map(|control| style_step(control, style, cx)),
                    )
                    .child(Key::VideoNotes.get(LANGUAGE))
                    .children(
                        [common::THICKNESS, common::ROUNDNESS, common::PLAYED]
                            .map(|control| style_step(control, style, cx)),
                    ),
            )
            .child(
                section(Key::VideoChordSection)
                    .child(video_switch("video-chords", common::CHORDS, style, cx))
                    .children(self.video_caption_colour(
                        VideoColourSlot::Chords,
                        Key::VideoChordColour,
                        cx,
                    )),
            )
            .child(
                section(Key::VideoLyricSection)
                    .child(video_switch("video-lyrics", common::LYRICS, style, cx))
                    .children(self.video_caption_colour(
                        VideoColourSlot::Lyrics,
                        Key::VideoLyricColour,
                        cx,
                    )),
            )
            .child(
                section(Key::VideoMeterSection)
                    .child(video_switch("video-tempo", common::TEMPO, style, cx))
                    .child(video_switch(
                        "video-beat-counter",
                        common::BEAT_COUNTER,
                        style,
                        cx,
                    ))
                    .children(self.video_caption_colour(
                        VideoColourSlot::Meter,
                        Key::VideoChordColour,
                        cx,
                    )),
            )
            .child(
                section(Key::VideoPadding)
                    .child(style_step(common::LEAD_IN, style, cx))
                    .child(style_step(common::TAIL, style, cx)),
            )
    }

    fn video_note_colours(&self, cx: &Context<Self>) -> Div {
        let style = &self.video_export.style;
        match style.coloring {
            NoteColoring::Palette => {
                let mut slots = (0..style.palette.len()).map(VideoColourSlot::Palette);
                let row = choices()
                    .children(slots.clone().filter_map(|slot| self.video_swatch(slot, cx)));
                div()
                    .child(row)
                    .children(slots.find_map(|slot| self.render_colour_picker(slot, &VIVID, cx)))
            }
            NoteColoring::Single => div()
                .children(self.video_swatch(VideoColourSlot::Single, cx))
                .children(self.render_colour_picker(VideoColourSlot::Single, &VIVID, cx)),
            NoteColoring::Pitch => div()
                .child(style_step(common::LOW_HUE, style, cx))
                .child(style_step(common::HIGH_HUE, style, cx)),
            NoteColoring::Track => div(),
        }
    }

    fn video_background_options(&self, cx: &Context<Self>) -> Div {
        let style = &self.video_export.style;
        let controls = choices()
            .child(
                button("video-choose-image", Key::VideoChooseImage.get(LANGUAGE))
                    .on_click(cx.listener(|view, _, _, cx| view.choose_video_background(cx))),
            )
            .when(style.background_image.is_some(), |row| {
                row.child(
                    button("video-clear-image", Key::VideoClearImage.get(LANGUAGE))
                        .on_click(cx.listener(|view, _, _, cx| view.clear_video_background(cx))),
                )
            });
        let slot = VideoColourSlot::Background;
        section(Key::VideoBackground)
            .child(self.video_presets("video-background", slot, &BACKGROUNDS, cx))
            .child(
                choices().child(
                    button(
                        "video-background-custom",
                        Key::VideoCustomColour.get(LANGUAGE),
                    )
                    .on_click(cx.listener(move |view, _, _, cx| view.toggle_colour(slot, cx))),
                ),
            )
            .children(self.render_colour_picker(slot, &[], cx))
            .child(controls)
            .when_some(style.background_image.as_ref(), |section, path| {
                let name = path
                    .file_name()
                    .unwrap_or(path.as_os_str())
                    .to_string_lossy()
                    .into_owned();
                section
                    .child(div().text_sm().child(name))
                    .children(
                        self.video_export
                            .background
                            .as_ref()
                            .and_then(|(cached, result)| {
                                (cached == path)
                                    .then(|| result.as_ref().err().cloned())
                                    .flatten()
                            })
                            .map(|error| div().text_sm().text_color(rgb(0xf0b47d)).child(error)),
                    )
                    .child(style_step(common::DIM, style, cx))
            })
    }

    fn video_caption_colour(
        &self,
        slot: VideoColourSlot,
        label: Key,
        cx: &Context<Self>,
    ) -> Option<Div> {
        if !slot.shown(&self.video_export.style) {
            return None;
        }
        Some(
            div()
                .child(
                    choices()
                        .items_center()
                        .children(self.video_swatch(slot, cx))
                        .child(label.get(LANGUAGE)),
                )
                .children(self.render_colour_picker(slot, &CAPTIONS, cx)),
        )
    }

    fn video_dialog_error(&mut self, error: String, cx: &mut Context<Self>) {
        if let Some(dialog) = &mut self.video_export.dialog {
            dialog.error = Some(error);
        }
        cx.notify();
    }
}

fn write_style(library: &ProjectLibrary, style: &NoteRollStyle) -> std::io::Result<()> {
    let data = serde_json::to_vec(style).map_err(std::io::Error::other)?;
    write_config_bytes(&library.video_settings_path(), &data)
}

fn section(title: Key) -> Div {
    div()
        .flex()
        .flex_col()
        .gap(px(6.))
        .child(div().text_color(rgb(0xc2d1e5)).child(title.get(LANGUAGE)))
}

fn style_step(control: VideoStep, style: &NoteRollStyle, cx: &Context<PianoRoll>) -> Div {
    step_row(
        control.id,
        control.label,
        control.value(style, LANGUAGE),
        move |view, direction, cx| {
            control.step(&mut view.video_export.style, direction);
            view.video_export.redraw();
            cx.notify();
        },
        cx,
    )
}

fn video_switch(
    id: &'static str,
    control: VideoToggle,
    style: &NoteRollStyle,
    cx: &Context<PianoRoll>,
) -> Stateful<Div> {
    choice(
        id,
        control.label.get(LANGUAGE),
        (control.on)(style),
        control.toggle,
        cx,
    )
}

fn step_row(
    id: &'static str,
    label: Key,
    value: String,
    step: impl Fn(&mut PianoRoll, f32, &mut Context<PianoRoll>) + Clone + 'static,
    cx: &Context<PianoRoll>,
) -> Div {
    let side = |index: u32, label, direction| {
        let step = step.clone();
        button((id, index), label)
            .on_click(cx.listener(move |view, _, _, cx| step(view, direction, cx)))
    };
    div()
        .flex()
        .items_center()
        .gap(px(6.))
        .child(div().flex_1().min_w_0().child(label.get(LANGUAGE)))
        .child(side(0, "−", -1.0))
        .child(div().w(px(46.)).text_center().child(value))
        .child(side(1, "+", 1.0))
}

fn choices() -> Div {
    div().flex().flex_wrap().gap(px(6.))
}

fn choice(
    id: impl Into<ElementId>,
    label: impl Into<SharedString>,
    selected: bool,
    edit: impl Fn(&mut NoteRollStyle) + 'static,
    cx: &Context<PianoRoll>,
) -> Stateful<Div> {
    button(id, label)
        .when(selected, |button| button.bg(rgb(0x26635f)))
        .on_click(cx.listener(move |view, _, _, cx| {
            edit(&mut view.video_export.style);
            view.video_export.redraw();
            cx.notify();
        }))
}
