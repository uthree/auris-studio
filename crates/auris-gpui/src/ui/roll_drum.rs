//! Drum marker geometry and stroke snapping for both piano rolls.

#[cfg(target_os = "android")]
use crate::gpui;
use auris_session::prelude::Ticks;
use gpui::{Bounds, Corners, Edges, Hsla, Pixels, Window, fill, point, px, size};

/// Keep the reason and the way back to playable rows together on narrow screens.
pub(super) fn empty_rows(message: &'static str, actions: impl gpui::IntoElement) -> gpui::Div {
    use gpui::prelude::*;
    gpui::div()
        .flex()
        .flex_col()
        .items_center()
        .justify_center()
        .gap_2()
        .p_2()
        .text_sm()
        .child(message)
        .child(actions)
}

/// Width of the visible marker, independent of a drum sample's duration.
pub(super) const HIT_WIDTH: f32 = 12.;

/// How far apart the hits of one painting stroke fall: the snap grid, or the smallest multiple of
/// it that keeps a hit's marker clear of the next.
///
/// The piano roll's Smart grid follows the zoom down to seven pixels, which is fine for where a
/// note *starts* and too fine for a stroke: every line it crossed would take a hit, and the
/// markers would pile on top of one another.
pub(super) fn paint_step(grid: Ticks, pixels_per_tick: f32) -> Ticks {
    let grid = grid.raw().max(1);
    let width = grid as f32 * pixels_per_tick;
    if width.is_nan() || width <= 0.0 {
        return Ticks(grid);
    }
    let multiple = ((HIT_WIDTH + 2.0) / width).ceil().max(1.0) as i64;
    Ticks(grid * multiple)
}

/// The cell of a painting stroke nearest `at`: a whole number of steps from where it began.
pub(super) fn stroke_cell(anchor: Ticks, step: Ticks, at: Ticks) -> Ticks {
    (anchor + (at - anchor).snap_nearest(step)).max_zero()
}

/// The span a stroke has crossed since its last position, in order.
pub(super) fn swept(previous: Option<Ticks>, current: Ticks) -> (Ticks, Ticks) {
    match previous {
        Some(previous) if previous > current => (current, previous),
        Some(previous) => (previous, current),
        None => (current, current),
    }
}

/// Fill gaps in a stroke even when the OS combines pointer events.
pub(super) fn stroke_cells(
    previous: Option<Ticks>,
    current: Ticks,
    step: Ticks,
) -> impl Iterator<Item = Ticks> {
    let (from, to) = swept(previous, current);
    (0..=(to - from).raw() / step.raw().max(1)).map(move |index| from + Ticks(index * step.raw()))
}

/// Draw a fixed-width hit and its velocity meter in the available row.
pub(super) fn paint_hit(
    window: &mut Window,
    row: Bounds<Pixels>,
    velocity: f32,
    selected: bool,
    accent: Hsla,
    text: Hsla,
) {
    let height = (row.size.height - px(8.)).max(px(2.));
    let hit = Bounds {
        origin: row.origin + point(px(1.), (row.size.height - height) / 2.),
        size: size(px(HIT_WIDTH), height),
    };
    let velocity = velocity.clamp(0., 1.);
    let color = if selected {
        accent
    } else {
        accent.opacity(0.4 + 0.6 * velocity)
    };
    let mut marker = fill(hit, color).corner_radii(Corners::all(px(3.)));
    if selected {
        marker = marker.border_widths(Edges::all(px(1.))).border_color(text);
    }
    window.paint_quad(marker);
    let meter = (height - px(4.)).max(px(0.)) * velocity;
    if meter > px(0.) {
        window.paint_quad(fill(
            Bounds {
                origin: hit.origin + point(px(4.), height - px(2.) - meter),
                size: size(px(3.), meter),
            },
            text,
        ));
    }
}
