//! Shared artwork loading, cache lifetime and fitted singer card.
use super::gpui;
use auris_session::{SingerPortraitSource, load_singer_icon, load_singer_portrait};
use gpui::{AnyElement, ObjectFit, RenderImage, Window, div, img, prelude::*, px};
use std::{collections::VecDeque, sync::Arc};

#[path = "portrait_image.rs"]
mod portrait_image;
use portrait_image::decode_portrait;

/// The sound card's artwork height, a little taller than its 120 px mark: a figure is tall.
const PORTRAIT_HEIGHT: f32 = 180.0;
pub(super) type PortraitResult = Result<Option<Arc<RenderImage>>, String>;

pub(super) fn load(worker_source: &SingerPortraitSource) -> PortraitResult {
    load_singer_portrait(worker_source)
        .map_err(|error| error.to_string())
        .and_then(|portrait| {
            portrait
                .map(|portrait| decode_portrait(portrait.bytes()))
                .transpose()
        })
}

#[cfg(target_os = "android")]
pub(super) fn confirmed(connection: &auris_session::VoicevoxConnection) -> PortraitResult {
    connection
        .fetch_confirmed_portrait()
        .map_err(|error| error.to_string())
        .and_then(|portrait| {
            portrait
                .map(|portrait| decode_portrait(portrait.bytes()))
                .transpose()
        })
}

pub(super) fn icon(worker_source: &SingerPortraitSource) -> PortraitResult {
    load_singer_icon(worker_source)
        .map_err(|error| error.to_string())
        .and_then(|icon| {
            icon.map(|icon| portrait_image::decode_icon(icon.bytes()))
                .transpose()
        })
}

/// No image, including a failed request, is retried on each repaint.
#[derive(Default)]
pub(crate) struct ArtworkCache<const LIMIT: usize> {
    pub(super) entries: VecDeque<(SingerPortraitSource, PortraitResult)>,
    pub(super) pending: Option<(SingerPortraitSource, u64)>,
    pub(super) generation: u64,
    pub(super) retired: Vec<Arc<RenderImage>>,
}

impl<const LIMIT: usize> ArtworkCache<LIMIT> {
    /// A voice file may have been replaced without changing its path.
    pub(crate) fn invalidate(&mut self) {
        for (_, result) in self.entries.drain(..) {
            if let Ok(Some(image)) = result {
                self.retired.push(image);
            }
        }
        self.generation = self.generation.wrapping_add(1);
        // Keep the worker occupied until it finishes, so rapid edits cannot queue unbounded IO.
    }

    pub(crate) fn get(&self, source: &SingerPortraitSource) -> Option<&PortraitResult> {
        self.entries
            .iter()
            .find(|(key, _)| key == source)
            .map(|(_, result)| result)
    }

    pub(super) fn forget(&mut self, source: &SingerPortraitSource) {
        if let Some(index) = self.entries.iter().position(|(key, _)| key == source)
            && let Some((_, Ok(Some(image)))) = self.entries.remove(index)
        {
            self.retired.push(image);
        }
    }

    /// GPUI retains uploaded atlas tiles even after the last image Arc is dropped.
    pub(crate) fn release_images(&mut self, window: &mut Window) {
        for image in self.retired.drain(..) {
            if let Err(error) = window.drop_image(image) {
                log::debug!("could not release singer portrait: {error}");
            }
        }
    }

    pub(super) fn finish(
        &mut self,
        source: SingerPortraitSource,
        generation: u64,
        result: PortraitResult,
    ) {
        if self.pending.as_ref() != Some(&(source.clone(), generation)) {
            return;
        }
        self.pending = None;
        if generation != self.generation {
            return;
        }
        self.forget(&source);
        self.entries.push_back((source, result));
        while self.entries.len() > LIMIT {
            if let Some((_, Ok(Some(image)))) = self.entries.pop_front() {
                self.retired.push(image);
            }
        }
    }
}

impl<const LIMIT: usize> ArtworkCache<LIMIT> {
    pub(super) fn card(&self, source: &SingerPortraitSource) -> Option<AnyElement> {
        let Ok(Some(image)) = self.get(source)? else {
            return None;
        };
        Some(
            div()
                .debug_selector(|| "singer-portrait".into())
                .w_full()
                .h(px(PORTRAIT_HEIGHT))
                .flex_shrink_0()
                .min_w_0()
                .overflow_hidden()
                .child(
                    // GPUI assigns the image's intrinsic aspect ratio during layout. A block
                    // can grow from its width even with a requested height, so cap the image
                    // itself before Contain fits the complete figure inside it.
                    img(Arc::clone(image))
                        .debug_selector(|| "singer-portrait-image".into())
                        .w_full()
                        .h(px(PORTRAIT_HEIGHT))
                        .max_h(px(PORTRAIT_HEIGHT))
                        .min_w_0()
                        .min_h_0()
                        .object_fit(ObjectFit::Contain),
                )
                .into_any_element(),
        )
    }
}
