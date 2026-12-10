//! Shared painting primitives for the arrangement canvas.

use auris_session::prelude::{Note, Ticks};

#[cfg(target_os = "android")]
use crate::gpui;
use gpui::{Bounds, ContentMask, Corners, Hsla, Pixels, Window, fill, point, px, size};

/// Paints a range clipped horizontally to the visible timeline.
pub(super) fn region_tint(
    window: &mut Window,
    bounds: Bounds<Pixels>,
    start: Pixels,
    end: Pixels,
    tint: Hsla,
) {
    let left = start.max(bounds.origin.x);
    let right = end.min(bounds.origin.x + bounds.size.width);
    if right > left && bounds.size.height > px(0.) {
        window.paint_quad(fill(
            Bounds {
                origin: point(left, bounds.origin.y),
                size: size(right - left, bounds.size.height),
            },
            tint,
        ));
    }
}

/// Paints the clip name strip with the same top corners as its body.
pub(super) fn clip_title_strip(
    window: &mut Window,
    bounds: Bounds<Pixels>,
    radius: Pixels,
    height: Pixels,
    color: Hsla,
) {
    if bounds.size.width <= px(0.) || bounds.size.height <= px(0.) {
        return;
    }
    let radius = radius.min(bounds.size.width.min(bounds.size.height) / 2.);
    window.with_content_mask(
        Some(ContentMask {
            bounds: Bounds {
                origin: bounds.origin,
                size: size(bounds.size.width, height),
            },
        }),
        |window| {
            window.paint_quad(fill(bounds, color).corner_radii(Corners::all(radius)));
        },
    );
}

/// Paints the MIDI thumbnail inside a clip, below its title strip.
pub(super) fn clip_notes(
    window: &mut Window,
    bounds: Bounds<Pixels>,
    notes: &[Note],
    clip_length: Ticks,
    color: Hsla,
) {
    if notes.is_empty() || clip_length.0 <= 0 || bounds.size.height <= px(6.0) {
        return;
    }

    let (lowest, highest) = notes.iter().fold((u8::MAX, u8::MIN), |(lo, hi), note| {
        (lo.min(note.pitch), hi.max(note.pitch))
    });
    // Give a single-pitch clip a nominal range so its notes land mid-height instead of at 0/0.
    let span = (highest.saturating_sub(lowest)).max(1) as f32;
    let usable = f32::from(bounds.size.height) - 4.0;
    let note_height = (usable / (span + 1.0)).clamp(1.0, 6.0);
    let x_scale = f32::from(bounds.size.width) / clip_length.0 as f32;

    for note in notes {
        if note.start >= clip_length {
            continue;
        }
        let visible_length = (note.length.0).min(clip_length.0 - note.start.0).max(1);
        let x = f32::from(bounds.origin.x) + note.start.0 as f32 * x_scale;
        let width = (visible_length as f32 * x_scale).max(1.5);
        let from_top = (highest - note.pitch) as f32 / span;
        let y = f32::from(bounds.origin.y) + 2.0 + from_top * (usable - note_height);
        window.paint_quad(fill(
            Bounds {
                origin: point(px(x), px(y)),
                size: size(px(width), px(note_height)),
            },
            color,
        ));
    }
}

/// Paints the first audio channel from the same precomputed peaks on desktop and mobile.
pub(super) fn clip_waveform(
    window: &mut Window,
    bounds: Bounds<Pixels>,
    peaks: &auris_session::prelude::WaveformPeaks,
    offset_frames: u64,
    length_frames: u64,
    color: Hsla,
) {
    let count = peaks.bucket_count();
    let width = f32::from(bounds.size.width);
    if count == 0 || width < 1.0 || bounds.size.height <= px(2.) {
        return;
    }
    let per_bucket = peaks.samples_per_bucket.max(1) as f64;
    let first = (offset_frames as f64 / per_bucket) as usize;
    let buckets_per_pixel = ((length_frames as f64 / per_bucket).max(1.) / f64::from(width)) as f32;
    let mask = window.content_mask().bounds;
    let left = f32::from(mask.origin.x - bounds.origin.x).floor().max(0.) as usize;
    let right = f32::from(mask.origin.x + mask.size.width - bounds.origin.x)
        .min(width)
        .max(0.) as usize;
    let min = &peaks.min[..count];
    let max = &peaks.max[..count];
    let mid = f32::from(bounds.origin.y) + f32::from(bounds.size.height) / 2.;
    let half = f32::from(bounds.size.height) / 2. - 1.;
    for column in left..right {
        // A column can span several buckets when zoomed out. Use their extremes so narrow
        // transients still appear in the thumbnail.
        let from = first.saturating_add((column as f32 * buckets_per_pixel) as usize);
        if from >= count {
            break;
        }
        let to = first
            .saturating_add(((column + 1) as f32 * buckets_per_pixel) as usize)
            .max(from + 1)
            .min(count);
        let low = min[from..to].iter().copied().fold(f32::MAX, f32::min);
        let high = max[from..to].iter().copied().fold(f32::MIN, f32::max);
        if !low.is_finite() || !high.is_finite() {
            continue;
        }
        let top = mid - high.clamp(-1., 1.) * half;
        let bottom = mid - low.clamp(-1., 1.) * half;
        window.paint_quad(fill(
            Bounds {
                origin: point(bounds.origin.x + px(column as f32), px(top)),
                size: size(px(1.), px((bottom - top).max(1.))),
            },
            color,
        ));
    }
}
