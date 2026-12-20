//! The rectangle and overlap used by desktop and mobile range selection.

#[cfg(target_os = "android")]
use crate::gpui;
use auris_session::prelude::Ticks;
use gpui::{Bounds, Pixels, Point, point, size};

/// The rectangle between two corners.
///
/// Built from a min/max pair rather than from "start plus delta" so a band swept in any
/// direction is the same rectangle.
pub fn band_bounds(anchor: Point<Pixels>, current: Point<Pixels>) -> Bounds<Pixels> {
    let left = anchor.x.min(current.x);
    let top = anchor.y.min(current.y);
    Bounds {
        origin: point(left, top),
        size: size(
            anchor.x.max(current.x) - left,
            anchor.y.max(current.y) - top,
        ),
    }
}

/// Whether something occupying `start..start + length` overlaps `span`.
///
/// Touching counts as overlapping only where there is width to touch: a band swept to zero
/// width selects nothing, which is what makes a click on empty space a deselect.
pub fn spans_overlap(start: Ticks, length: Ticks, span: (Ticks, Ticks)) -> bool {
    let (from, to) = (span.0.min(span.1), span.0.max(span.1));
    from < to && start < to && start + length > from
}
