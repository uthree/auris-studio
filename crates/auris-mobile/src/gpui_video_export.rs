use std::{
    sync::{
        Arc,
        atomic::{AtomicBool, AtomicU32, Ordering},
    },
    time::Duration,
};

use auris_i18n::{Key, Language};
use auris_session::{
    FrameRenderer, NoteRollStyle, NoteScore, VideoSize,
    prelude::{RenderProgress, SilentTrack},
    settings::{read_config_text, write_config_bytes},
};

use crate::{
    gpui::{
        Context, Div, ElementId, RenderImage, SharedString, Stateful, Window, div, prelude::*, px,
        rgb,
    },
    projects::ProjectLibrary,
};

use super::{
    PianoRoll, button,
    project_share::export_name,
    silent_export_ui::silence_body,
    video_export_ui::{
        self as common, COLOR_MODES, half_second_step, preview_frame, preview_panel, preview_size,
        size_label,
    },
};

const LANGUAGE: Language = Language::English;

struct VideoDialog {
    score: NoteScore,
    seconds: f64,
    preview: Option<Arc<RenderImage>>,
    silent: Option<Vec<SilentTrack>>,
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
        self.retired.extend(dialog.preview.take());
        if dialog.score.notes.is_empty() {
            return;
        }
        let style = NoteRollStyle {
            size: preview_size(self.style.size),
            ..self.style.clone()
        };
        let renderer = FrameRenderer::with_background(&dialog.score, &style, None);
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
                && let Err(error) = serde_json::to_vec(&style)
                    .map_err(std::io::Error::other)
                    .and_then(|bytes| write_config_bytes(&library.video_settings_path(), &bytes))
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
                self.video_options(dialog, cx),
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
                .child(
                    div()
                        .id("video-settings")
                        .min_h_0()
                        .overflow_y_scroll()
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

    fn video_options(&self, dialog: &VideoDialog, cx: &Context<Self>) -> Div {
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
        let colors = COLOR_MODES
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
        let overlays = [
            common::PLAYHEAD,
            common::DRUMS,
            common::CHORDS,
            common::LYRICS,
            common::TEMPO,
            common::BEAT_COUNTER,
            common::FLASH,
        ]
        .into_iter()
        .enumerate()
        .map(|(i, option)| {
            choice(
                ("video-overlay", i),
                option.label.get(LANGUAGE),
                (option.on)(style),
                option.toggle,
                cx,
            )
        });
        div()
            .flex()
            .flex_col()
            .gap(px(8.))
            .child(preview_panel(dialog.preview.clone(), 220.))
            .child(Key::VideoSize.get(LANGUAGE))
            .child(choices().children(sizes))
            .child(Key::VideoFps.get(LANGUAGE))
            .child(choices().children(rates))
            .child(Key::VideoColors.get(LANGUAGE))
            .child(choices().children(colors))
            .child(div().h(px(1.)).bg(rgb(0x354760)))
            .child(choices().children(overlays))
            .child(Key::VideoPadding.get(LANGUAGE))
            .child(padding(
                "video-lead-in",
                Key::VideoLeadIn,
                style.lead_in,
                |style| &mut style.lead_in,
                cx,
            ))
            .child(padding(
                "video-tail",
                Key::VideoTail,
                style.tail,
                |style| &mut style.tail,
                cx,
            ))
    }
}

fn padding(
    id: &'static str,
    title: Key,
    value: f32,
    field: fn(&mut NoteRollStyle) -> &mut f32,
    cx: &Context<PianoRoll>,
) -> Div {
    choices()
        .items_center()
        .child(div().flex_1().child(title.get(LANGUAGE)))
        .child(choice(
            (id, 0u32),
            "−",
            false,
            move |style| {
                let slot = field(style);
                *slot = half_second_step(*slot, -1.0);
            },
            cx,
        ))
        .child(format!("{value:.1} s"))
        .child(choice(
            (id, 1u32),
            "+",
            false,
            move |style| {
                let slot = field(style);
                *slot = half_second_step(*slot, 1.0);
            },
            cx,
        ))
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
