//! Shared painting primitives for the arrangement canvas.

use auris_session::prelude::{FadeCurve, Note, Ticks};

#[cfg(target_os = "android")]
use crate::gpui;
use gpui::{Bounds, ContentMask, Corners, Hsla, Pixels, Point, Window, fill, point, px, size};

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

/// How many segments a fade's ramp is drawn in.
///
/// A straight line needs one and gets sixteen, which costs nothing; a quarter of a sine over the
/// width of a clip is smooth at this and visibly faceted at four.
const FADE_STEPS: usize = 16;

/// Draws an audio clip's fades over its content: a dimming wedge across what each fade takes
/// away, the ramp itself, and a handle at the top of each ramp where a drag takes hold.
///
/// `widths` are the fade-in and fade-out in pixels, scaled by the caller from frame
/// counts, so this stays a pure painter. The handles are drawn even for a fade of nothing —
/// sitting against the waveform's edges, where a fade is first picked up — while the
/// wedge and the ramp appear only once there is a fade to show.
///
pub(super) fn clip_fades(
    window: &mut Window,
    bounds: Bounds<Pixels>,
    widths: (Option<f32>, Option<f32>),
    curves: (FadeCurve, FadeCurve),
    colors: (Hsla, Hsla, Option<Hsla>),
) {
    let width = f32::from(bounds.size.width);
    let top = bounds.origin.y;
    let bottom = bounds.origin.y + bounds.size.height;
    let left = bounds.origin.x;
    let right = bounds.origin.x + bounds.size.width;
    let (scrim, line_color, handle_color) = colors;
    let height = bottom - top;

    if let Some(fade_in) = widths.0.filter(|width| *width > 0.5) {
        let span = fade_in.min(width);
        // The ramp as a run of points along the curve, and the wedge as the same run closed off
        // above it, so the two cannot disagree about where the line is.
        let ramp: Vec<Point<Pixels>> = (0..=FADE_STEPS)
            .map(|step| {
                let fraction = step as f32 / FADE_STEPS as f32;
                let gain = curves.0.gain_in(fraction);
                point(left + px(span * fraction), bottom - height * gain)
            })
            .collect();
        let mut wedge = gpui::PathBuilder::fill();
        wedge.move_to(ramp[0]);
        for at in &ramp[1..] {
            wedge.line_to(*at);
        }
        wedge.line_to(point(left + px(span), top));
        wedge.line_to(point(left, top));
        wedge.close();
        if let Ok(path) = wedge.build() {
            window.paint_path(path, scrim);
        }
        let mut line = gpui::PathBuilder::stroke(px(1.0));
        line.move_to(ramp[0]);
        for at in &ramp[1..] {
            line.line_to(*at);
        }
        if let Ok(path) = line.build() {
            window.paint_path(path, line_color);
        }
    }
    if let Some(fade_out) = widths.1.filter(|width| *width > 0.5) {
        let span = fade_out.min(width);
        let start = right - px(span);
        let ramp: Vec<Point<Pixels>> = (0..=FADE_STEPS)
            .map(|step| {
                let fraction = step as f32 / FADE_STEPS as f32;
                let gain = curves.1.gain_out(fraction);
                point(start + px(span * fraction), bottom - height * gain)
            })
            .collect();
        let mut wedge = gpui::PathBuilder::fill();
        wedge.move_to(ramp[0]);
        for at in &ramp[1..] {
            wedge.line_to(*at);
        }
        wedge.line_to(point(right, top));
        wedge.line_to(point(start, top));
        wedge.close();
        if let Ok(path) = wedge.build() {
            window.paint_path(path, scrim);
        }
        let mut line = gpui::PathBuilder::stroke(px(1.0));
        line.move_to(ramp[0]);
        for at in &ramp[1..] {
            line.line_to(*at);
        }
        if let Ok(path) = line.build() {
            window.paint_path(path, line_color);
        }
    }

    let Some(handle_color) = handle_color else {
        return;
    };
    let handle = px(7.0);
    let handle_positions = [
        widths.0.map(|fade| left + px(fade.clamp(0.0, width))),
        widths.1.map(|fade| right - px(fade.clamp(0.0, width))),
    ];
    for x in handle_positions.into_iter().flatten() {
        window.paint_quad(
            fill(
                Bounds {
                    origin: point(x - handle / 2.0, top + px(1.0)),
                    size: size(handle, handle),
                },
                handle_color,
            )
            .corner_radii(Corners::all(handle / 2.0)),
        );
    }
}
