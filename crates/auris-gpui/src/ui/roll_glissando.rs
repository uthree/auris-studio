//! Glissando overlay shared by both piano rolls.

#[cfg(target_os = "android")]
use crate::gpui;
use auris_session::prelude::{CurvePoint, Glissando, GlissandoId, Ticks};
use gpui::{Bounds, Corners, Edges, Hsla, Pixels, Point, Window, fill, point, px, size};

/// Colours and optional edit handles for the run overlay.
pub(super) struct RunStyle {
    pub(super) accent: Hsla,
    pub(super) handles: Option<(Pixels, Hsla)>,
}

/// Project clip-relative time and fractional MIDI pitch into window coordinates.
pub(super) fn paint_runs(
    window: &mut Window,
    lines: &[Glissando],
    length: Ticks,
    row: Pixels,
    style: RunStyle,
    x: impl Fn(Ticks) -> Pixels,
    y: impl Fn(f32) -> Pixels,
) {
    let accent = style.accent;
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
    if let Some((side, outline)) = style.handles {
        for p in lines.iter().flat_map(|line| &line.path) {
            let square = Bounds {
                origin: point(x(p.at) - side / 2., y(p.value) - side / 2.),
                size: size(side, side),
            };
            window.paint_quad(
                fill(square, accent)
                    .corner_radii(Corners::all(px(1.)))
                    .border_widths(Edges::all(px(1.)))
                    .border_color(outline),
            );
        }
    }
}

/// What a press in the roll landed on.
#[derive(Copy, Clone, Debug, PartialEq)]
pub(crate) enum GlissandoHit {
    /// One of a line's points.
    Point {
        /// The line it belongs to.
        id: GlissandoId,
        /// Which point, counted from the start.
        index: usize,
    },
    /// Somewhere along a line, between two of its points.
    Line {
        /// The line.
        id: GlissandoId,
        /// The point the stretch begins at; the press is between it and the next.
        after: usize,
    },
}

impl GlissandoHit {
    /// The line the press landed on.
    pub(crate) fn id(self) -> GlissandoId {
        match self {
            GlissandoHit::Point { id, .. } | GlissandoHit::Line { id, .. } => id,
        }
    }
}

/// Test points before segments in the same coordinate system as the pointer.
pub(crate) fn hit_at(
    lines: &[Glissando],
    at: Point<Pixels>,
    project: impl Fn(&CurvePoint) -> Point<Pixels>,
    handle_reach: f32,
    line_reach: f32,
) -> Option<GlissandoHit> {
    let drawn =
        |line: &Glissando| -> Vec<Point<Pixels>> { line.path.iter().map(&project).collect() };
    let mut nearest: Option<(f32, GlissandoHit)> = None;
    for line in lines {
        for (index, spot) in drawn(line).into_iter().enumerate() {
            let distance = distance(spot, at);
            if distance <= handle_reach && nearest.is_none_or(|(best, _)| distance < best) {
                nearest = Some((distance, GlissandoHit::Point { id: line.id, index }));
            }
        }
    }
    if let Some((_, hit)) = nearest {
        return Some(hit);
    }
    for line in lines {
        for (after, pair) in drawn(line).windows(2).enumerate() {
            let distance = distance_to_segment(at, pair[0], pair[1]);
            if distance <= line_reach && nearest.is_none_or(|(best, _)| distance < best) {
                nearest = Some((distance, GlissandoHit::Line { id: line.id, after }));
            }
        }
    }
    nearest.map(|(_, hit)| hit)
}

fn distance(a: Point<Pixels>, b: Point<Pixels>) -> f32 {
    let (dx, dy) = (f32::from(a.x - b.x), f32::from(a.y - b.y));
    (dx * dx + dy * dy).sqrt()
}

fn distance_to_segment(at: Point<Pixels>, from: Point<Pixels>, to: Point<Pixels>) -> f32 {
    let (dx, dy) = (f32::from(to.x - from.x), f32::from(to.y - from.y));
    let length = dx * dx + dy * dy;
    if length <= f32::EPSILON {
        return distance(at, from);
    }
    let through =
        ((f32::from(at.x - from.x) * dx + f32::from(at.y - from.y) * dy) / length).clamp(0.0, 1.0);
    distance(
        at,
        point(from.x + px(dx * through), from.y + px(dy * through)),
    )
}

/// The line with point `index` moved to `at` and `pitch`, and the index the point has now.
///
/// A point may pass its neighbours. A line goes forward in time, so the points are taken in
/// the order of their ticks again and the dragged one changes places: carrying the end of a
/// rising line back past its start makes it the start of a falling one, as the line drawn on
/// screen shows. Two points never share a tick, since a line keeps only one of them, so a
/// point carried onto another's tick stays a tick to the side it came from.
pub(crate) fn moved_point(
    line: &Glissando,
    index: usize,
    at: Ticks,
    pitch: f32,
) -> (Glissando, usize) {
    let mut moved = line.clone();
    if index >= moved.path.len() {
        return (moved, index);
    }
    let was = moved.path.remove(index).at;
    let mut at = at;
    let step = if at < was { Ticks(1) } else { Ticks(-1) };
    while moved.path.iter().any(|p| p.at == at) {
        at += step;
    }
    let index = moved.path.partition_point(|p| p.at < at);
    moved.path.insert(
        index,
        CurvePoint {
            at,
            value: pitch.clamp(0.0, 127.0),
        },
    );
    (moved, index)
}

/// The line with a new point at `at` and `pitch` between point `after` and the next, and the new
/// point's index; `None` when there is no room between them.
pub(crate) fn with_point_inserted(
    line: &Glissando,
    after: usize,
    at: Ticks,
    pitch: f32,
) -> Option<(Glissando, usize)> {
    let (before, next) = (line.path.get(after)?, line.path.get(after + 1)?);
    if next.at - before.at < Ticks(2) {
        return None;
    }
    let at = at.clamp(before.at + Ticks(1), next.at - Ticks(1));
    let mut bent = line.clone();
    bent.path.insert(
        after + 1,
        CurvePoint {
            at,
            value: pitch.clamp(0.0, 127.0),
        },
    );
    Some((bent, after + 1))
}

/// The line without point `index`, or `None` when that would leave fewer than two points — the
/// line is then taken off rather than left as a point that strikes nothing.
pub(crate) fn without_point(line: &Glissando, index: usize) -> Option<Glissando> {
    if line.path.len() <= 2 || index >= line.path.len() {
        return None;
    }
    let mut shorter = line.clone();
    shorter.path.remove(index);
    Some(shorter)
}

/// Whether a line strikes nothing and has nothing to shape: two points at one pitch.
///
/// What a click with the tool leaves behind when it was not dragged anywhere. Kept, it would be a
/// line on the roll that is never heard.
pub(crate) fn is_silent_stub(line: &Glissando) -> bool {
    line.path.len() == 2 && line.path[0].value == line.path[1].value
}

use auris_i18n::Key;
use auris_session::prelude::PitchClasses;

/// The choices of struck keys in menu order, including the chord (when one sounds at the first
/// point) and the key at the first point.
pub(crate) fn step_choices(
    key: PitchClasses,
    chord: Option<PitchClasses>,
) -> Vec<(Key, PitchClasses)> {
    let mut choices = Vec::with_capacity(5);
    if let Some(chord) = chord {
        choices.push((Key::MenuGlissandoChord, chord));
    }
    choices.push((Key::MenuGlissandoKey, key));
    choices.push((Key::MenuGlissandoWhiteKeys, PitchClasses::WHITE));
    choices.push((Key::MenuGlissandoBlackKeys, PitchClasses::BLACK));
    choices.push((Key::MenuGlissandoChromatic, PitchClasses::CHROMATIC));
    choices
}

/// The velocities the menu offers, first and last.
pub(crate) const DYNAMICS: [(Key, f32, f32); 5] = [
    (Key::MenuGlissandoSoft, 0.45, 0.45),
    (Key::MenuGlissandoMedium, 0.7, 0.7),
    (Key::MenuGlissandoStrong, 0.95, 0.95),
    (Key::MenuGlissandoCrescendo, 0.4, 0.95),
    (Key::MenuGlissandoDiminuendo, 0.95, 0.4),
];

/// How long each struck key is held, as the menu offers it.
pub(crate) const HOLDS: [(Key, f32); 3] = [
    (Key::MenuGlissandoDetached, 0.5),
    (Key::MenuGlissandoLegato, 1.0),
    (Key::MenuGlissandoRing, 3.0),
];
