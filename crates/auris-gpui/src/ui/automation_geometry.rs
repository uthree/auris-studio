//! Geometry shared by the desktop and mobile automation lanes.

#[cfg(target_os = "android")]
use crate::gpui;
use auris_session::prelude::{AutomationCurve, AutomationLane, Ticks, TrackId};
use gpui::{Bounds, Hsla, PathBuilder, Pixels, Point, Window, fill, point, px, size, white};

/// Destination after removal, using the midpoint of each track and its automation rows.
pub(super) fn reorder_target(
    blocks: &[(TrackId, Pixels, Pixels)],
    dragged: TrackId,
    y: Pixels,
) -> Option<usize> {
    let from = blocks.iter().position(|(track, ..)| *track == dragged)?;
    // Gaps run 0..=len: one before the first track, one after the last, and one between each pair.
    let gap = blocks
        .iter()
        .position(|(_, top, height)| y < *top + *height * 0.5)
        .unwrap_or(blocks.len());
    // `Project::move_track` removes before it inserts, so a gap below the track's own position has
    // already closed up by one frame by the time the insert happens.
    let to = if gap > from { gap - 1 } else { gap };
    (to != from).then_some(to)
}

/// Height of an automation row, in pixels.
pub const ROW_HEIGHT: Pixels = px(56.0);

/// Where `value` sits vertically inside a row spanning `min` to `max`.
///
/// The maximum is at the top, the way a fader reads and the way every automation lane in every
/// DAW draws. A range with no width puts everything on the centre line rather than dividing by
/// zero — that is a parameter that cannot be automated meaningfully, and a flat line says so.
pub fn value_to_y(value: f32, min: f32, max: f32, top: Pixels, height: Pixels) -> Pixels {
    let span = max - min;
    let fraction = match span.abs() < f32::EPSILON {
        true => 0.5,
        false => ((value - min) / span).clamp(0.0, 1.0),
    };
    top + height * (1.0 - fraction)
}

/// The value a vertical position inside a row means.
///
/// The inverse of [`value_to_y`], and it has to stay one: a point dropped where the pointer is
/// has to read back as the value that was drawn there, or a drag walks the curve away from the
/// hand every time it is picked up again.
pub fn y_to_value(y: Pixels, min: f32, max: f32, top: Pixels, height: Pixels) -> f32 {
    if height <= px(0.0) {
        return min;
    }
    let fraction = 1.0 - (f32::from(y - top) / f32::from(height)).clamp(0.0, 1.0);
    min + (max - min) * fraction
}

/// Where each of a lane's points is drawn, in window coordinates.
pub fn point_positions(
    lane: &AutomationLane,
    range: (f32, f32),
    tick_x: impl Fn(Ticks) -> Pixels,
    row: Bounds<Pixels>,
) -> Vec<Point<Pixels>> {
    lane.points()
        .iter()
        .map(|written| {
            point(
                row.origin.x + tick_x(written.tick),
                value_to_y(
                    written.value,
                    range.0,
                    range.1,
                    row.origin.y,
                    row.size.height,
                ),
            )
        })
        .collect()
}

/// The polyline a lane draws, in window coordinates.
///
/// A held lane gets the corner it needs: the value stays where it was until the next point and
/// then steps, so the line is drawn as an L rather than a diagonal. Drawing a slope over a lane
/// that holds would promise a sweep that is not going to happen.
///
/// Both ends run out to the edges of the row, because a lane holds its nearest value flat outside
/// the stretch it was written over — and a curve that stopped at its last point would look like a
/// parameter that stops being driven there.
pub fn curve_polyline(
    lane: &AutomationLane,
    range: (f32, f32),
    tick_x: impl Fn(Ticks) -> Pixels,
    row: Bounds<Pixels>,
) -> Vec<Point<Pixels>> {
    let written = point_positions(lane, range, tick_x, row);
    let Some(first) = written.first().copied() else {
        return Vec::new();
    };
    let last = written[written.len() - 1];
    let mut line = Vec::with_capacity(written.len() * 2 + 2);
    line.push(point(row.origin.x, first.y));
    for (index, at) in written.iter().copied().enumerate() {
        if lane.curve == AutomationCurve::Hold && index > 0 {
            line.push(point(at.x, line[line.len() - 1].y));
        }
        line.push(at);
    }
    line.push(point(row.origin.x + row.size.width, last.y));
    line
}

/// The point under the pointer, if the pointer is on one.
///
/// Returns the point's tick, which is what every command addresses a point by. Compared in pixels
/// rather than in ticks so the grab is the same size at every zoom — at two bars to the screen a
/// tick-wide tolerance would be untouchable, and at two beats it would swallow the whole lane.
pub fn point_at(
    positions: &[Point<Pixels>],
    lane: &AutomationLane,
    pointer: Point<Pixels>,
    grab: Pixels,
) -> Option<Ticks> {
    positions
        .iter()
        .enumerate()
        .filter(|(_, at)| (at.x - pointer.x).abs() <= grab && (at.y - pointer.y).abs() <= grab)
        // The nearest, so overlapping points at a zoomed-out view still resolve to one of them
        // rather than always to the earliest.
        .min_by(|(_, a), (_, b)| {
            let distance = |at: &Point<Pixels>| {
                let (dx, dy) = (f32::from(at.x - pointer.x), f32::from(at.y - pointer.y));
                dx * dx + dy * dy
            };
            distance(a).total_cmp(&distance(b))
        })
        .map(|(index, _)| lane.points()[index].tick)
}

/// Draws a lane's curve and the handles at its written points.
pub fn paint_curve(
    window: &mut Window,
    lane: &AutomationLane,
    range: (f32, f32),
    tick_x: impl Fn(Ticks) -> Pixels,
    bounds: Bounds<Pixels>,
    color: Hsla,
    selected: Option<Ticks>,
) {
    let line = curve_polyline(lane, range, &tick_x, bounds);
    if let Some(first) = line.first() {
        let mut path = PathBuilder::stroke(px(1.5));
        path.move_to(*first);
        for at in line.iter().skip(1) {
            path.line_to(*at);
        }
        if let Ok(path) = path.build() {
            window.paint_path(path, color);
        }
    }
    let handles = point_positions(lane, range, tick_x, bounds);
    for (at, written) in handles.into_iter().zip(lane.points()) {
        let radius = px(3.0);
        let color = if selected == Some(written.tick) {
            white()
        } else {
            color
        };
        window.paint_quad(fill(
            Bounds {
                origin: point(at.x - radius, at.y - radius),
                size: size(radius * 2.0, radius * 2.0),
            },
            color,
        ));
    }
}
