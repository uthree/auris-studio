//! Glissando overlay shared by both piano rolls.

#[cfg(target_os = "android")]
use crate::gpui;
use auris_session::prelude::{Glissando, Ticks};
use gpui::{Bounds, Hsla, Pixels, Window, fill, point, px, size};

/// Project clip-relative time and fractional MIDI pitch into window coordinates.
pub(super) fn paint_runs(
    window: &mut Window,
    lines: &[Glissando],
    length: Ticks,
    row: Pixels,
    accent: Hsla,
    x: impl Fn(Ticks) -> Pixels,
    y: impl Fn(f32) -> Pixels,
) {
    for line in lines {
        for note in line.notes() {
            if note.start < Ticks::ZERO || note.start >= length {
                continue;
            }
            let left = x(note.start);
            let width = (x(note.end().min(length)) - left).max(px(1.0));
            let bounds = Bounds {
                origin: point(left, y(note.pitch as f32) - row * 0.25),
                size: size(width, (row * 0.5).max(px(1.0))),
            };
            window.paint_quad(fill(bounds, accent.opacity(0.35)));
        }
        let mut points = line.path.iter().map(|p| point(x(p.at), y(p.value)));
        let (Some(first), Some(second)) = (points.next(), points.next()) else {
            continue;
        };
        let mut path = gpui::PathBuilder::stroke(px(2.0));
        path.move_to(first);
        path.line_to(second);
        for at in points {
            path.line_to(at);
        }
        if let Ok(built) = path.build() {
            window.paint_path(built, accent);
        }
    }
}
