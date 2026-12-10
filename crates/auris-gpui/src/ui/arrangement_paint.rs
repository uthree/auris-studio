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
