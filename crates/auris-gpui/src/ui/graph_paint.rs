//! Graph coordinate conversion and paths shared by desktop and touch controls.
#[cfg(target_os = "android")]
use crate::gpui;
use gpui::{Bounds, Hsla, Pixels, Point, Window, point};
/// A window position as a point in a graph's unit box, x rightwards and y *upwards* from 0.
///
/// Upwards because that is what the numbers under a graph mean — a sustain level is a level and a
/// band's gain is a boost — and turning it the way a screen wants is the last thing done before
/// the pixels. Shared by the envelope and the analyser so a press and the thing it is aimed at
/// cannot be measured two different ways.
pub fn unit_of(bounds: Bounds<Pixels>, at: Point<Pixels>) -> (f32, f32) {
    let width = f32::from(bounds.size.width).max(1.0);
    let height = f32::from(bounds.size.height).max(1.0);
    (
        (f32::from(at.x - bounds.origin.x) / width).clamp(0.0, 1.0),
        1.0 - (f32::from(at.y - bounds.origin.y) / height).clamp(0.0, 1.0),
    )
}

/// Strokes a connected run of points.
///
/// Nothing is drawn for fewer than two points, and a path that fails to build is dropped rather
/// than panicked on — a curve is a picture of something the document already holds, so failing to
/// draw it must never be worse than the picture being missing.
pub fn polyline(window: &mut Window, points: &[Point<Pixels>], width: Pixels, color: Hsla) {
    let Some((first, rest)) = points.split_first() else {
        return;
    };
    if rest.is_empty() {
        return;
    }
    let mut path = gpui::PathBuilder::stroke(width);
    path.move_to(*first);
    for at in rest {
        path.line_to(*at);
    }
    if let Ok(built) = path.build() {
        window.paint_path(built, color);
    }
}

/// Fills the area between a run of points and a baseline.
///
/// The companion to [`polyline`], for a curve that is a *quantity* rather than a path: a spectrum
/// or an envelope reads as a shape, and the same figure drawn as a bare line over a dark panel is
/// a thread. Nothing is drawn for fewer than two points, on [`polyline`]'s reasoning.
pub fn area_under(window: &mut Window, points: &[Point<Pixels>], baseline: Pixels, color: Hsla) {
    let Some((first, rest)) = points.split_first() else {
        return;
    };
    let Some(last) = rest.last() else {
        return;
    };
    let mut path = gpui::PathBuilder::fill();
    path.move_to(point(first.x, baseline));
    path.line_to(*first);
    for at in rest {
        path.line_to(*at);
    }
    path.line_to(point(last.x, baseline));
    path.close();
    if let Ok(built) = path.build() {
        window.paint_path(built, color);
    }
}
