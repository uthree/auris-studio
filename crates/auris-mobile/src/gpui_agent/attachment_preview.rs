//! Local previews of files selected in the agent composer and stored in a transcript.

use super::{Frame, control};
use crate::gpui_roll::palette;
use crate::gpui_roll::ui_language;
use std::{
    path::PathBuf,
    sync::{
        Arc,
        atomic::{AtomicU64, Ordering},
    },
};

use auris_agent::{AttachmentPreview, load_attachment_preview};
use auris_i18n::Key;
use auris_session::{
    OutputPreviewOptions, OutputPreviewStatus, conversations::ConversationStore,
    midi_reference::MidiReference, prelude::AudioBuffer,
};

use crate::{
    gpui::{
        AnyElement, Bounds, Context, Div, RenderImage, Stateful, canvas, div, fill, img, point,
        prelude::*, px, relative, rgb, size,
    },
    gpui_roll::pointer_input::{Pointer, pointer_input},
};

use super::{
    PianoRoll,
    attachments::{StagedAttachment, file_name},
    button,
};

#[derive(Clone)]
pub(super) enum Source {
    Audition(Arc<auris_session::audio_audition::AuditionClip>),
    Spectrum(String),
    Inspection(String),
    Rendered(super::agent_analysis::RenderedPreview),
    Draft(StagedAttachment),
    Workshop {
        store: auris_session::workshop::Store,
        path: PathBuf,
    },
    Archive {
        store: ConversationStore,
        conversation: String,
        path: PathBuf,
    },
}

impl Source {
    fn title(&self) -> String {
        match self {
            Self::Audition(clip) => super::agent_transcript::audition_label(&clip.label)
                .unwrap_or(Key::HistoryListen)
                .get(ui_language())
                .to_owned(),
            Self::Spectrum(_) => Key::VisualizerSpectrum.get(ui_language()).to_owned(),
            Self::Inspection(_) => Key::VisualizerSpectrogram.get(ui_language()).to_owned(),
            Self::Rendered(_) => Key::HistoryListen.get(ui_language()).to_owned(),
            Self::Draft(file) => file_name(&file.path),
            Self::Workshop { path, .. } | Self::Archive { path, .. } => file_name(path),
        }
    }

    fn original_path(&self) -> Result<&std::path::Path, String> {
        // Recheck ownership when saving, even if preview succeeded earlier.
        match self {
            Self::Draft(file) => Ok(&file.path),
            Self::Workshop { store, path }
                if !store
                    .owned_attachments(std::slice::from_ref(path))
                    .is_empty() =>
            {
                Ok(path)
            }
            Self::Archive {
                store,
                conversation,
                path,
            } if store.owns_attachment(conversation, path) => Ok(path),
            _ => Err(Key::AgentAttachmentUnavailable
                .get(ui_language())
                .replace("{path}", &self.title())),
        }
    }

    fn load(self, rate: f64) -> Result<Content, String> {
        let path = match &self {
            Self::Audition(clip) => {
                return clip
                    .audio(rate)
                    .map(|audio| Content::Audio(Arc::new(audio)));
            }
            Self::Spectrum(detail) | Self::Inspection(detail) => {
                let failed = || Key::SpectrogramFailed.get(ui_language()).to_owned();
                let picture = if matches!(self, Self::Inspection(_)) {
                    let report = serde_json::from_str(detail).map_err(|_| failed())?;
                    auris_toolbox::audio_inspection::picture(&report)
                } else {
                    let report = serde_json::from_str(detail).map_err(|_| failed())?;
                    auris_toolbox::modulation::picture(&report)
                }
                .map_err(|_| failed())?;
                // RenderImage reads BGRA bytes, as in decode_preview_picture.
                let pixels =
                    image::RgbaImage::from_fn(picture.width(), picture.height(), |x, y| {
                        let [red, green, blue] = picture.get_pixel(x, y).0;
                        image::Rgba([blue, green, red, 255])
                    });
                return Ok(Content::Image(Arc::new(RenderImage::new(vec![
                    image::Frame::new(pixels),
                ]))));
            }
            Self::Rendered(file) => file.checked_path().ok_or_else(|| {
                Key::AgentAttachmentUnavailable
                    .get(ui_language())
                    .replace("{path}", "preview.wav")
            })?,
            _ => self.original_path()?,
        };
        Ok(match load_attachment_preview(path, rate)? {
            AttachmentPreview::Text(text) => Content::Text(text),
            AttachmentPreview::Picture(pixels) => {
                Content::Image(Arc::new(RenderImage::new(vec![image::Frame::new(pixels)])))
            }
            AttachmentPreview::Midi(score) => Content::Midi(notes(&score)),
            AttachmentPreview::Audio(audio) => Content::Audio(audio),
        })
    }
}

pub(super) struct PreviewPane {
    serial: u64,
    title: String,
    original: Option<Source>,
    save_result: Option<String>,
    content: Option<Result<Content, String>>,
    audio: OutputPreviewOptions,
    muted: bool,
}

enum Content {
    Text(String),
    Image(Arc<RenderImage>),
    Midi(Arc<[RollNote]>),
    Audio(Arc<AudioBuffer>),
}

#[derive(Clone, Copy)]
struct RollNote {
    start: f32,
    length: f32,
    row: f32,
    height: f32,
    part: usize,
}

fn notes(score: &MidiReference) -> Arc<[RollNote]> {
    let notes = score.tracks.iter().flat_map(|track| &track.notes);
    let end = notes
        .clone()
        .map(|n| n.start.raw().saturating_add(n.length.raw()))
        .max()
        .unwrap_or(0)
        .max(1) as f32;
    let low = notes.clone().map(|n| n.pitch).min().unwrap_or(0);
    let high = notes.map(|n| n.pitch).max().unwrap_or(0);
    let rows = f32::from(high - low).max(11.) + 1.;
    score
        .tracks
        .iter()
        .enumerate()
        .flat_map(|(part, track)| {
            track.notes.iter().map(move |note| RollNote {
                start: note.start.raw() as f32 / end,
                length: note.length.raw() as f32 / end,
                row: (f32::from(high - note.pitch) + (rows - f32::from(high - low) - 1.) / 2.)
                    / rows,
                height: 1. / rows,
                part,
            })
        })
        .collect()
}

fn midi_roll(notes: Arc<[RollNote]>) -> impl IntoElement {
    const COLORS: [u32; 5] = [0x58c9bf, 0xffbe63, 0x92a9fa, 0xec91ac, 0xaed179];
    div()
        .rounded(px(4.))
        .overflow_hidden()
        .bg(rgb(palette().background))
        .child(
            canvas(
                |_, _, _| {},
                move |area, (), window, _| {
                    for note in notes.iter() {
                        let x = area.size.width * note.start;
                        let y = area.size.height * note.row;
                        let w = (area.size.width * note.length)
                            .max(px(1.))
                            .min(area.size.width - x);
                        let h = (area.size.height * note.height - px(1.)).max(px(1.));
                        window.paint_quad(fill(
                            Bounds::new(area.origin + point(x, y), size(w, h)),
                            rgb(COLORS[note.part % COLORS.len()]),
                        ));
                    }
                },
            )
            .w_full()
            .h(px(120.)),
        )
}

pub(crate) fn audio_slider(
    id: impl Into<crate::gpui::ElementId>,
    fraction: f32,
    label: String,
    cx: &Context<PianoRoll>,
    on_change: impl Fn(&mut PianoRoll, f32) + 'static,
) -> Stateful<Div> {
    let surface = div()
        .id(id)
        .relative()
        .flex()
        .items_center()
        .h(px(36.))
        .w_full()
        .rounded(px(4.))
        .overflow_hidden()
        .bg(rgb(palette().background))
        .child(
            div()
                .absolute()
                .left_0()
                .top_0()
                .h_full()
                .w(relative(fraction.clamp(0., 1.)))
                .bg(rgb(palette().selected)),
        )
        .child(div().relative().px(px(8.)).text_ellipsis().child(label));
    pointer_input(surface, cx, move |view, area, phase, position, cx| {
        if matches!(phase, Pointer::End) && area.size.width > px(0.) {
            on_change(
                view,
                ((position.x - area.origin.x) / area.size.width).clamp(0., 1.),
            );
            cx.notify();
        }
    })
}

impl PianoRoll {
    pub(super) fn open_agent_file_preview(&mut self, source: Source, cx: &mut Context<Self>) {
        let Ok(editor) = &self.editor else { return };
        let rate = editor.session().sample_rate();
        self.close_agent_file_preview();
        static NEXT: AtomicU64 = AtomicU64::new(1);
        let serial = NEXT.fetch_add(1, Ordering::Relaxed);
        self.agent.file_preview = Some(PreviewPane {
            serial,
            title: source.title(),
            save_result: None,
            original: matches!(
                &source,
                Source::Draft(_) | Source::Workshop { .. } | Source::Archive { .. }
            )
            .then(|| source.clone()),
            content: None,
            audio: OutputPreviewOptions::default(),
            muted: false,
        });
        cx.spawn(async move |view, cx| {
            let loaded = cx
                .background_executor()
                .spawn(async move { source.load(rate) })
                .await;
            let _ = view.update(cx, |view, cx| {
                if let Some(pane) = &mut view.agent.file_preview
                    && pane.serial == serial
                {
                    pane.content = Some(loaded);
                    cx.notify();
                }
            });
        })
        .detach();
        cx.notify();
    }

    pub(crate) fn show_reference_save_result(&mut self, serial: u64, notice: Option<String>) {
        if let Some(pane) = self
            .agent
            .file_preview
            .as_mut()
            .filter(|pane| pane.serial == serial)
        {
            pane.save_result = notice;
        }
    }

    pub(crate) fn close_agent_file_preview(&mut self) {
        self.stop_reference_audio();
        if let Some(PreviewPane {
            content: Some(Ok(Content::Image(image))),
            ..
        }) = self.agent.file_preview.take()
        {
            self.retired_agent_images.push(image);
        }
    }

    pub(crate) fn open_workshop_reference(
        &mut self,
        thread: &str,
        path: PathBuf,
        cx: &mut Context<Self>,
    ) -> Result<(), String> {
        let store = self.agent.workshop_store()?.thread(thread)?;
        self.open_agent_file_preview(Source::Workshop { store, path }, cx);
        Ok(())
    }

    pub(crate) fn render_agent_file_preview(
        &self,
        access: Option<&Frame>,
        cx: &Context<Self>,
    ) -> Option<Stateful<Div>> {
        let pane = self.agent.file_preview.as_ref()?;
        let readable = |text: String| {
            div()
                .child(text.clone())
                .when_some(access, |body, frame| frame.readable(body, 2, text))
                .into_any_element()
        };
        let body: AnyElement = match pane.content.as_ref() {
            None => readable(Key::AttachmentPreviewLoading.get(ui_language()).into()),
            Some(Err(error)) => readable(error.clone()),
            Some(Ok(Content::Text(text))) => readable(text.clone()),
            Some(Ok(Content::Midi(notes))) if notes.is_empty() => {
                readable(Key::AttachmentNoNotes.get(ui_language()).into())
            }
            Some(Ok(Content::Midi(notes))) => midi_roll(Arc::clone(notes)).into_any_element(),
            Some(Ok(Content::Image(image))) => {
                let natural = image.size(0);
                let scale = (320. / natural.width.0 as f32)
                    .min(200. / natural.height.0 as f32)
                    .min(1.);
                div()
                    .flex()
                    .min_w_0()
                    .child(
                        img(Arc::clone(image))
                            .w(px(natural.width.0 as f32 * scale))
                            .h(px(natural.height.0 as f32 * scale))
                            .max_w_full()
                            .object_fit(crate::gpui::ObjectFit::Contain),
                    )
                    .into_any_element()
            }
            Some(Ok(Content::Audio(audio))) => self
                .render_preview_player(access, pane, Arc::clone(audio), cx)
                .into_any_element(),
        };
        Some(
            div()
                .id("agent-file-preview")
                .flex()
                .flex_col()
                .flex_shrink_0()
                .min_w_0()
                .gap(px(6.))
                .p(px(8.))
                .rounded(px(4.))
                .bg(rgb(palette().surface))
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(6.))
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .text_ellipsis()
                                .child(pane.title.clone()),
                        )
                        .child(control(
                            access,
                            button(
                                "agent-close-file-preview",
                                Key::AttachmentClosePreview.get(ui_language()),
                            ),
                            (1 << 22) + 0,
                            format!(
                                "{} · {}",
                                Key::AttachmentClosePreview.get(ui_language()),
                                pane.title
                            ),
                            false,
                            cx,
                            |view, cx| {
                                view.close_agent_file_preview();
                                cx.notify();
                            },
                        )),
                )
                .child(
                    div()
                        .id(("agent-file-preview-content", pane.serial as usize))
                        .overflow_y_scroll()
                        .max_h(px(200.))
                        .children(pane.save_result.clone())
                        .child(body),
                ),
        )
    }

    fn render_preview_player(
        &self,
        access: Option<&Frame>,
        pane: &PreviewPane,
        audio: Arc<AudioBuffer>,
        cx: &Context<Self>,
    ) -> Div {
        let serial = pane.serial;
        let duration = audio.duration_seconds();
        let position = self
            .reference_audio()
            .map_or(
                pane.audio.position_seconds,
                OutputPreviewStatus::position_seconds,
            )
            .min(duration);
        let playing = self
            .reference_audio()
            .is_some_and(OutputPreviewStatus::is_playing);
        let muted = pane.muted;
        let volume = pane.audio.volume;
        div()
            .flex()
            .flex_col()
            .gap(px(4.))
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .gap(px(6.))
                    .children(pane.original.as_ref().map(|_| {
                        control(
                            access,
                            button(
                                "agent-save-original-audio",
                                Key::MobileSaveOriginalAudio.get(ui_language()),
                            ),
                            (1 << 22) + 1,
                            format!(
                                "{} · {}",
                                Key::MobileSaveOriginalAudio.get(ui_language()),
                                pane.title
                            ),
                            false,
                            cx,
                            move |view, cx| {
                                let Some(source) = view
                                    .agent
                                    .file_preview
                                    .as_ref()
                                    .filter(|current| current.serial == serial)
                                    .and_then(|current| current.original.clone())
                                else {
                                    return;
                                };
                                view.save_original_reference(
                                    serial,
                                    source.title(),
                                    move |target| {
                                        let path = source.original_path()?;
                                        crate::workspace_files::stage_reference(path, target)
                                            .map_err(|error| error.to_string())
                                    },
                                    cx,
                                );
                            },
                        )
                    }))
                    .child(control(
                        access,
                        button(
                            "agent-file-preview-play",
                            if playing {
                                Key::PreviewPause
                            } else {
                                Key::PreviewPlay
                            }
                            .get(ui_language()),
                        ),
                        (1 << 22) + 2,
                        format!(
                            "{} · {}",
                            (if playing {
                                Key::PreviewPause
                            } else {
                                Key::PreviewPlay
                            })
                            .get(ui_language()),
                            pane.title
                        ),
                        false,
                        cx,
                        move |view, cx| {
                            if let Some(pane) = view
                                .agent
                                .file_preview
                                .as_ref()
                                .filter(|pane| pane.serial == serial)
                            {
                                let mut options = pane.audio;
                                if pane.muted {
                                    options.volume = 0.;
                                }
                                if options.position_seconds >= duration {
                                    options.position_seconds = 0.;
                                }
                                if view.toggle_reference_audio(Arc::clone(&audio), options, cx)
                                    && let Some(pane) = &mut view.agent.file_preview
                                {
                                    pane.audio.position_seconds = 0.;
                                }
                            }
                        },
                    ))
                    .child(control(
                        access,
                        button(
                            "agent-file-preview-mute",
                            if muted {
                                Key::PreviewUnmute
                            } else {
                                Key::PreviewMute
                            }
                            .get(ui_language()),
                        ),
                        (1 << 22) + 3,
                        format!(
                            "{} · {}",
                            (if muted {
                                Key::PreviewUnmute
                            } else {
                                Key::PreviewMute
                            })
                            .get(ui_language()),
                            pane.title
                        ),
                        false,
                        cx,
                        move |view, cx| {
                            if let Some(pane) = view
                                .agent
                                .file_preview
                                .as_mut()
                                .filter(|pane| pane.serial == serial)
                            {
                                pane.muted = !pane.muted;
                                let volume = if pane.muted { 0. } else { pane.audio.volume };
                                if let Some(request) = view.reference_audio() {
                                    request.set_volume(volume);
                                }
                                cx.notify();
                            }
                        },
                    )),
            )
            .child(audio_slider(
                "agent-file-preview-seek",
                if duration > 0. {
                    (position / duration) as f32
                } else {
                    0.
                },
                format!(
                    "{} · {position:.1} / {duration:.1} s",
                    Key::PreviewSeek.get(ui_language())
                ),
                cx,
                move |view, fraction| {
                    if view
                        .agent
                        .file_preview
                        .as_ref()
                        .is_some_and(|pane| pane.serial == serial)
                    {
                        let position = f64::from(fraction) * duration;
                        if let Some(request) = view.reference_audio() {
                            request.seek_seconds(position);
                        } else if let Some(pane) = &mut view.agent.file_preview {
                            pane.audio.position_seconds = position;
                        }
                    }
                },
            ))
            .child(audio_slider(
                "agent-file-preview-volume",
                volume,
                format!(
                    "{} · {:.0}%",
                    Key::PreviewVolume.get(ui_language()),
                    100. * volume
                ),
                cx,
                move |view, volume| {
                    if let Some(pane) = view
                        .agent
                        .file_preview
                        .as_mut()
                        .filter(|pane| pane.serial == serial)
                    {
                        pane.audio.volume = volume;
                        let volume = if pane.muted { 0. } else { volume };
                        if let Some(request) = view.reference_audio() {
                            request.set_volume(volume);
                        }
                    }
                },
            ))
    }
}
