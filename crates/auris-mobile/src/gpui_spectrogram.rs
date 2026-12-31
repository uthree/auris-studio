//! Arrangement spectrograms use shared analysis and textures with a single Android worker.

use crate::gpui_roll::palette;
use crate::gpui_roll::ui_language;
use std::{
    collections::{HashMap, HashSet, VecDeque},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
};

use auris_i18n::Key;
use auris_session::prelude::{Session, SourceId, SpectrogramJob, Ticks, TrackId};

use crate::gpui::{
    Bounds, ContentMask, Context, Div, Pixels, RenderImage, Stateful, Window, canvas, div, point,
    prelude::*, px, rgb, size,
};

use super::{
    Panel, PianoRoll,
    arrangement::Range,
    button,
    spectrogram_ui::{
        SpectrogramImage, clip_display_key, make_image, paint_texture, rendered_segments,
    },
};

const CACHE_LIMIT: usize = 32;

struct SourceEntry {
    job: SpectrogramJob,
    image: Option<Arc<SpectrogramImage>>,
}

pub(super) struct RenderedImage {
    image: Arc<SpectrogramImage>,
    segments: Vec<(Ticks, Ticks, u64, u64)>,
}

pub(super) enum RenderedSpectrum {
    Loading,
    Failed,
    Empty,
    Ready(Arc<RenderedImage>),
}

impl RenderedSpectrum {
    pub(super) fn status(&self) -> Option<&'static str> {
        match self {
            Self::Loading => Some(Key::SpectrogramLoading.get(ui_language())),
            Self::Failed => Some(Key::SpectrogramFailed.get(ui_language())),
            Self::Empty => Some(Key::SpectrogramEmpty.get(ui_language())),
            Self::Ready(_) => None,
        }
    }

    pub(super) fn paint(&self, window: &mut Window, bounds: Bounds<Pixels>, range: Range) {
        let Self::Ready(rendered) = self else { return };
        for &(start, end, offset, frames) in &rendered.segments {
            let left = range.x(bounds, start);
            let segment = Bounds {
                origin: point(left, bounds.origin.y),
                size: size(range.x(bounds, end) - left, bounds.size.height),
            };
            let visible = segment.intersect(&bounds);
            if visible.size.width > px(0.) {
                window.with_content_mask(Some(ContentMask { bounds: visible }), |window| {
                    paint_texture(window, segment, &rendered.image, offset, frames, false);
                });
            }
        }
    }
}

enum Pending {
    Source,
    Render {
        track: Option<TrackId>,
        revision: u64,
        cancel: Arc<AtomicBool>,
    },
}

#[derive(Default)]
pub(super) struct Spectrograms {
    tracks: HashSet<TrackId>,
    project: bool,
    menu: bool,
    generation: u64,
    revision: Option<u64>,
    sources: VecDeque<SourceEntry>,
    rendered: HashMap<Option<TrackId>, Result<Option<Arc<RenderedImage>>, ()>>,
    pending: Option<Pending>,
    retired: Vec<Arc<RenderImage>>,
}

impl Spectrograms {
    pub(super) fn enabled(&self, track: TrackId) -> bool {
        self.tracks.contains(&track)
    }

    pub(super) fn source(&self, source: SourceId) -> Option<&Arc<SpectrogramImage>> {
        self.sources
            .iter()
            .find(|entry| entry.job.source() == source)
            .and_then(|entry| entry.image.as_ref())
    }

    pub(super) fn source_pending(&self, source: SourceId) -> bool {
        !self
            .sources
            .iter()
            .any(|entry| entry.job.source() == source)
    }

    pub(super) fn rendered(&self, track: Option<TrackId>) -> RenderedSpectrum {
        match self.rendered.get(&track) {
            None => RenderedSpectrum::Loading,
            Some(Err(())) => RenderedSpectrum::Failed,
            Some(Ok(None)) => RenderedSpectrum::Empty,
            Some(Ok(Some(image))) => RenderedSpectrum::Ready(image.clone()),
        }
    }

    pub(super) fn cancel_render(&self) {
        if let Some(Pending::Render { cancel, .. }) = &self.pending {
            cancel.store(true, Ordering::Relaxed);
        }
    }

    pub(super) fn clear(&mut self) {
        self.cancel_render();
        self.generation = self.generation.wrapping_add(1);
        self.revision = None;
        self.menu = false;
        self.project = false;
        self.tracks.clear();
        for entry in self.sources.drain(..) {
            if let Some(image) = entry.image {
                self.retired.push(Arc::clone(&image.image));
            }
        }
        self.retire_rendered();
    }

    fn retire_rendered(&mut self) {
        for (_, entry) in self.rendered.drain() {
            if let Ok(Some(rendered)) = entry {
                self.retired.push(Arc::clone(&rendered.image.image));
            }
        }
    }

    pub(super) fn release_images(&mut self, window: &mut Window) {
        for image in self.retired.drain(..) {
            if let Err(error) = window.drop_image(image) {
                log::debug!("could not release spectrogram: {error}");
            }
        }
    }

    fn prune_sources(&mut self, session: &Session, wanted: &[SourceId]) {
        let mut index = 0;
        while index < self.sources.len() {
            let entry = &self.sources[index];
            if !session.spectrogram_job_is_current(&entry.job)
                || (self.sources.len() > CACHE_LIMIT && !wanted.contains(&entry.job.source()))
            {
                if let Some(entry) = self.sources.remove(index)
                    && let Some(image) = entry.image
                {
                    self.retired.push(Arc::clone(&image.image));
                }
            } else {
                index += 1;
            }
        }
    }
}

impl PianoRoll {
    pub(super) fn poll_spectrograms(&mut self, start: Ticks, end: Ticks, cx: &mut Context<Self>) {
        let Ok(editor) = &mut self.editor else { return };
        let cache = &mut self.spectrograms;
        let session = editor.session();
        cache
            .tracks
            .retain(|track| session.project().track(*track).is_some());
        if cache.tracks.is_empty()
            && !cache.project
            && cache.rendered.is_empty()
            && cache.sources.is_empty()
            && cache.pending.is_none()
        {
            return;
        }
        let revision = session.revision();
        if cache.revision != Some(revision) {
            cache.retire_rendered();
            cache.revision = Some(revision);
        }
        let mut sources = Vec::new();
        let mut rendered: Vec<_> = cache.project.then_some(None).into_iter().collect();
        for track in &session.project().tracks {
            if !cache.enabled(track.id) {
                continue;
            }
            if track.kind.as_audio().is_some() {
                for clip in editor.clip_rows(track.id) {
                    if let Some(audio) = clip.audio
                        && clip.start < end
                        && clip.start + clip.length > start
                        && !sources.contains(&audio.source)
                    {
                        sources.push(audio.source);
                    }
                }
            } else {
                rendered.push(Some(track.id));
            }
        }
        cache.prune_sources(session, &sources);
        cache.rendered.retain(|track, item| {
            if rendered.contains(track) {
                return true;
            }
            if let Ok(Some(rendered)) = item {
                cache.retired.push(Arc::clone(&rendered.image.image));
            }
            false
        });
        if let Some(Pending::Render {
            track,
            revision: captured,
            cancel,
        }) = &cache.pending
            && (*captured != revision || !rendered.contains(track))
        {
            cancel.store(true, Ordering::Relaxed);
        }
        if cache.pending.is_some() {
            return;
        }

        let generation = cache.generation;
        if let Some(job) = sources
            .into_iter()
            .filter(|source| cache.source_pending(*source))
            .find_map(|source| session.spectrogram_job(source))
        {
            cache.pending = Some(Pending::Source);
            cx.spawn(async move |view, cx| {
                let (job, image) = cx
                    .background_executor()
                    .spawn(async move {
                        let image = make_image(&job.run());
                        (job, image)
                    })
                    .await;
                let _ = view.update(cx, |view, cx| {
                    let cache = &mut view.spectrograms;
                    cache.pending = None;
                    if cache.generation == generation
                        && view
                            .editor
                            .as_ref()
                            .is_ok_and(|editor| editor.session().spectrogram_job_is_current(&job))
                    {
                        cache.sources.push_back(SourceEntry { job, image });
                    }
                    cx.notify();
                });
            })
            .detach();
            return;
        }

        let Some(track) = rendered
            .into_iter()
            .find(|track| !cache.rendered.contains_key(track))
        else {
            return;
        };
        let tempo = session.project().tempo_map.clone();
        let rate = session.project().sample_rate;
        let Some(job) = editor.mixer_session().rendered_spectrogram_job(track) else {
            return;
        };
        let cancel = Arc::new(AtomicBool::new(false));
        cache.pending = Some(Pending::Render {
            track,
            revision,
            cancel: cancel.clone(),
        });
        cx.spawn(async move |view, cx| {
            let result = cx
                .background_executor()
                .spawn({
                    let cancel = cancel.clone();
                    async move {
                        job.run(&cancel).map(|spectrum| {
                            make_image(&spectrum).map(|image| {
                                let segments = rendered_segments(&tempo, rate, image.frames);
                                Arc::new(RenderedImage { image, segments })
                            })
                        })
                    }
                })
                .await;
            let _ = view.update(cx, |view, cx| {
                let cache = &mut view.spectrograms;
                cache.pending = None;
                if cache.generation == generation
                    && !cancel.load(Ordering::Relaxed)
                    && view
                        .editor
                        .as_ref()
                        .is_ok_and(|editor| editor.session().revision() == revision)
                {
                    cache.rendered.insert(
                        track,
                        result.map_err(|error| {
                            log::warn!("could not analyse spectrum: {error}");
                        }),
                    );
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub(super) fn audio_display_choices(
        &self,
        track: TrackId,
        cx: &Context<Self>,
    ) -> Option<[Stateful<Div>; 2]> {
        let entry = self.editor.as_ref().ok()?.project().track(track)?;
        let waveform = clip_display_key(entry.kind.as_audio().is_some());
        Some(
            [(false, waveform), (true, Key::MenuSpectrogram)].map(|(enabled, label)| {
                button(
                    ("audio-display-choice", usize::from(enabled)),
                    label.get(ui_language()),
                )
                .flex_shrink_0()
                .when(self.spectrograms.enabled(track) == enabled, |row| {
                    row.bg(rgb(palette().selected))
                })
                .on_click(cx.listener(move |view, _, _, cx| {
                    if enabled {
                        view.spectrograms.tracks.insert(track);
                    } else {
                        view.spectrograms.tracks.remove(&track);
                    }
                    view.spectrograms.menu = false;
                    if view.panel == Panel::SignalFlow {
                        if let Some(flow) = &mut view.signal_flow {
                            flow.close_menu();
                        }
                        if let Ok(editor) = &mut view.editor
                            && let Some(index) = editor.project().track_index(track)
                        {
                            let _ = editor.select(index as i32);
                        }
                        view.show_panel(Panel::Arrangement, cx);
                    }
                    cx.notify();
                }))
            }),
        )
    }

    pub(super) fn arrangement_spectrum_controls(
        &self,
        track: TrackId,
        pane_width: Pixels,
        window: &Window,
        cx: &Context<Self>,
    ) -> Div {
        let title = Key::MenuProjectSpectrogram.get(ui_language());
        let font = window.rem_size();
        // Reserve button padding, split borders and a small shaping margin.
        let width = super::canvas_text::measure_label(window, title, font);
        let scale = (f32::from(pane_width - px(36.)) / f32::from(width.max(px(1.)))).clamp(0.7, 1.);
        div()
            .flex()
            .flex_wrap()
            .gap(px(6.))
            .child(
                button("audio-display", Key::MenuAudioDisplay.get(ui_language())).on_click(
                    cx.listener(|view, _, _, cx| {
                        view.spectrograms.menu = !view.spectrograms.menu;
                        cx.notify();
                    }),
                ),
            )
            .child(
                button("project-spectrum", title)
                    .text_size(font * scale)
                    .when(self.spectrograms.project, |row| {
                        row.bg(rgb(palette().selected))
                    })
                    .on_click(cx.listener(|view, _, _, cx| {
                        view.spectrograms.project = !view.spectrograms.project;
                        cx.notify();
                    })),
            )
            .children(self.spectrograms.menu.then(|| {
                div()
                    .w_full()
                    .flex()
                    .flex_wrap()
                    .gap(px(6.))
                    .children(self.audio_display_choices(track, cx).into_iter().flatten())
            }))
    }

    pub(super) fn project_spectrum_lane(
        &self,
        range: Range,
        key_width: Pixels,
        window: &Window,
    ) -> Option<Div> {
        if !self.spectrograms.project {
            return None;
        }
        let spectrum = self.spectrograms.rendered(None);
        let status = spectrum.status();
        let scale = match &spectrum {
            RenderedSpectrum::Ready(entry) => Some(format!(
                "{}–{} Hz",
                entry.image.low_hz.round() as u32,
                entry.image.high_hz.round() as u32,
            )),
            _ => None,
        };
        let title = Key::MenuProjectSpectrogram.get(ui_language());
        let title_size = window.rem_size() * 0.75;
        let scale_size = window.rem_size() * 0.625;
        let above = super::ruler_labels::spectrum_header_above(
            f32::from(key_width),
            f32::from(super::canvas_text::measure_label(window, title, title_size)),
            scale.as_ref().map_or(0., |s| {
                f32::from(super::canvas_text::measure_label(
                    window,
                    s.clone(),
                    scale_size,
                ))
            }),
        );
        let header = || {
            div()
                .pr(px(4.))
                .text_size(title_size)
                .child(div().child(title))
                .children(scale.map(|label| div().text_size(scale_size).child(label)))
        };
        let mut gutter = div().w(key_width).flex_shrink_0();
        let mut lane = div().flex().flex_col().flex_shrink_0();
        if above {
            lane = lane.child(header().flex().flex_wrap().gap_x(px(8.)));
        } else {
            gutter = gutter.child(header());
        }
        Some(
            lane.child(
                div()
                    .flex()
                    .h(px(110.))
                    .flex_shrink_0()
                    .child(gutter)
                    .child(
                        div()
                            .relative()
                            .flex_1()
                            .overflow_hidden()
                            .bg(rgb(palette().background))
                            .child(
                                canvas(
                                    |_, _, _| {},
                                    move |area, (), window, _| spectrum.paint(window, area, range),
                                )
                                .absolute()
                                .size_full(),
                            )
                            .children(status.map(|label| {
                                div()
                                    .p(px(4.))
                                    .text_size(crate::gpui::rems(11. / 16.))
                                    .child(label)
                            })),
                    ),
            ),
        )
    }
}
