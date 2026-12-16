//! Texture and timeline mapping shared by both GPUI frontends.

use std::sync::Arc;

#[cfg(target_os = "android")]
use crate::gpui;
use auris_i18n::Key;
use auris_session::prelude::{Seconds, Spectrogram, TempoMap, Ticks};
use gpui::{Bounds, Corners, Pixels, RenderImage, Window, point, px, size};
use image::{Frame, Rgba, RgbaImage};

pub(super) const DISPLAY_FLOOR_DB: f32 = -90.0;

/// A source texture with its sample span and frequency scale.
pub(crate) struct SpectrogramImage {
    pub(super) image: Arc<RenderImage>,
    pub(super) frames: u64,
    pub(super) low_hz: f64,
    pub(super) high_hz: f64,
}

pub(super) fn clip_display_key(audio: bool) -> Key {
    if audio {
        Key::MenuWaveform
    } else {
        Key::MenuClipDisplay
    }
}

/// Paint a valid source range under the caller's content mask.
pub(super) fn paint_texture(
    window: &mut Window,
    bounds: Bounds<Pixels>,
    spectrum: &SpectrogramImage,
    offset: u64,
    length: u64,
    muted: bool,
) -> bool {
    let Some(image_bounds) = source_bounds(bounds, spectrum.frames, offset, length) else {
        return false;
    };
    if let Err(error) = window.paint_image(
        #[cfg(target_os = "android")]
        bounds.intersect(&window.content_mask().bounds),
        image_bounds,
        Corners::default(),
        Arc::clone(&spectrum.image),
        0,
        muted,
    ) {
        log::debug!("could not draw spectrogram: {error}");
    }
    true
}

/// Map elapsed samples onto the musical ruler, splitting at tempo changes.
pub(super) fn rendered_segments(
    tempo: &TempoMap,
    rate: f64,
    frames: u64,
) -> Vec<(Ticks, Ticks, u64, u64)> {
    let end = tempo.seconds_to_ticks(Seconds(frames as f64 / rate));
    let mut ticks = vec![Ticks::ZERO];
    // Each segment is stretched evenly, which only a held tempo is; a glide is cut into
    // sixteenths, short enough that the even stretch inside each cannot be seen.
    ticks.extend(
        tempo
            .stepped(Ticks(Ticks::QUARTER.raw() / 4))
            .iter()
            .map(|point| point.tick)
            .filter(|tick| *tick > Ticks::ZERO && *tick < end),
    );
    ticks.push(end);
    ticks
        .windows(2)
        .filter_map(|pair| {
            let offset = tempo.ticks_to_samples(pair[0], rate).raw().min(frames);
            let limit = if pair[1] == end {
                frames
            } else {
                tempo.ticks_to_samples(pair[1], rate).raw().min(frames)
            };
            (limit > offset && pair[1] > pair[0]).then_some((
                pair[0],
                pair[1],
                offset,
                limit - offset,
            ))
        })
        .collect()
}

/// A fixed, ordered colour scale keeps equal source levels comparable across tracks.
pub(super) fn colour(level: f32) -> [u8; 4] {
    const STOPS: [[f32; 3]; 5] = [
        [9.0, 8.0, 24.0],
        [61.0, 24.0, 110.0],
        [163.0, 42.0, 98.0],
        [239.0, 111.0, 36.0],
        [252.0, 245.0, 164.0],
    ];
    let normalized = if level.is_finite() {
        ((level - DISPLAY_FLOOR_DB) / -DISPLAY_FLOOR_DB).clamp(0.0, 1.0)
    } else {
        0.0
    };
    let position = normalized * (STOPS.len() - 1) as f32;
    let lower = (position as usize).min(STOPS.len() - 2);
    let fraction = position - lower as f32;
    let channel = |index: usize| {
        (STOPS[lower][index] * (1.0 - fraction) + STOPS[lower + 1][index] * fraction).round() as u8
    };
    // RenderImage uses image::RgbaImage storage but GPUI's upload expects BGRA bytes.
    [channel(2), channel(1), channel(0), 255]
}

pub(super) fn make_image(spectrum: &Spectrogram) -> Option<Arc<SpectrogramImage>> {
    if spectrum.columns() == 0 || spectrum.bands() == 0 {
        return None;
    }
    let mut pixels = RgbaImage::new(spectrum.columns() as u32, spectrum.bands() as u32);
    for column in 0..spectrum.columns() {
        for (band, level) in spectrum.column(column)?.iter().enumerate() {
            pixels.put_pixel(
                column as u32,
                (spectrum.bands() - 1 - band) as u32,
                Rgba(colour(*level)),
            );
        }
    }
    Some(Arc::new(SpectrogramImage {
        image: Arc::new(RenderImage::new(vec![Frame::new(pixels)])),
        frames: spectrum.frame_count() as u64,
        low_hz: spectrum.low_hz(),
        high_hz: spectrum.high_hz(),
    }))
}

/// Place the whole source image so a clip-sized mask reveals precisely its source range.
pub(super) fn source_bounds(
    bounds: Bounds<Pixels>,
    source_frames: u64,
    offset: u64,
    length: u64,
) -> Option<Bounds<Pixels>> {
    if source_frames == 0 || length == 0 || offset >= source_frames {
        return None;
    }
    let per_frame = f64::from(f32::from(bounds.size.width)) / length as f64;
    let left = f64::from(f32::from(bounds.origin.x)) - offset as f64 * per_frame;
    let width = source_frames as f64 * per_frame;
    (left.is_finite() && width.is_finite() && width > 0.0).then(|| Bounds {
        origin: point(px(left as f32), bounds.origin.y),
        size: size(px(width as f32), bounds.size.height),
    })
}
