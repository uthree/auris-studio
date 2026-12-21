//! Horizontal tick and pixel geometry shared by the timeline editors.
//!
//! Delegates core scroll, zoom, and unit/pixel math to [`atelier::timeline::TimeAxis`] while
//! preserving Auris Studio's exact integer [`Ticks`] rounding (`1.0` beat = [`TICKS_PER_QUARTER`]
//! ticks) and variable-meter [`TimeSignature`] grid subdivision.

use atelier::timeline::TimeAxis;
use auris_session::prelude::*;
use gpui::Pixels;

/// Horizontal scroll and zoom of a timeline view.
#[derive(Clone, Debug, PartialEq)]
pub struct TimelineView {
    /// Width of one quarter note in pixels.
    pub pixels_per_beat: f32,
    /// Tick at the left edge of the visible area.
    pub scroll_ticks: Ticks,
}

impl Default for TimelineView {
    fn default() -> Self {
        let axis = TimeAxis::default();
        Self {
            pixels_per_beat: axis.pixels_per_unit,
            scroll_ticks: Ticks::ZERO,
        }
    }
}

impl TimelineView {
    /// Narrowest a quarter note may be drawn.
    pub const MIN_PIXELS_PER_BEAT: f32 = TimeAxis::DEFAULT_MIN_PIXELS_PER_UNIT;
    /// Widest a quarter note may be drawn.
    pub const MAX_PIXELS_PER_BEAT: f32 = TimeAxis::DEFAULT_MAX_PIXELS_PER_UNIT;

    /// Converts this view into an [`atelier::timeline::TimeAxis`] measured in quarter-note beats.
    pub fn as_axis(&self) -> TimeAxis {
        TimeAxis {
            pixels_per_unit: self.pixels_per_beat,
            scroll_units: self.scroll_ticks.0 as f64 / TICKS_PER_QUARTER as f64,
            min_pixels_per_unit: Self::MIN_PIXELS_PER_BEAT,
            max_pixels_per_unit: Self::MAX_PIXELS_PER_BEAT,
        }
    }

    fn sync_from_axis(&mut self, axis: TimeAxis) {
        self.pixels_per_beat = axis.pixels_per_unit;
        self.scroll_ticks = Ticks(
            (axis.scroll_units * TICKS_PER_QUARTER as f64)
                .round()
                .max(0.0) as i64,
        );
    }

    /// Apply one zoom command while keeping the timeline's left edge fixed.
    pub fn zoom_step(&mut self, zoom_in: bool) {
        let mut axis = self.as_axis();
        axis.zoom_step(zoom_in);
        self.sync_from_axis(axis);
    }

    /// Pixels per tick at the current zoom.
    pub fn pixels_per_tick(&self) -> f32 {
        self.pixels_per_beat / TICKS_PER_QUARTER as f32
    }

    /// Screen x of `tick`, relative to the left edge of the timeline body.
    pub fn tick_to_x(&self, tick: Ticks) -> Pixels {
        self.as_axis()
            .unit_to_x(tick.0 as f64 / TICKS_PER_QUARTER as f64)
    }

    /// Tick at screen x, relative to the left edge of the timeline body.
    pub fn x_to_tick(&self, x: Pixels) -> Ticks {
        let unit = self.as_axis().x_to_unit(x);
        Ticks((unit * TICKS_PER_QUARTER as f64).round() as i64)
    }

    /// Width in pixels of a `duration`-long span.
    pub fn duration_to_width(&self, duration: Ticks) -> Pixels {
        self.as_axis()
            .span_to_width(duration.0 as f64 / TICKS_PER_QUARTER as f64)
    }

    /// Duration covered by `width` pixels.
    pub fn width_to_duration(&self, width: Pixels) -> Ticks {
        let span = self.as_axis().width_to_span(width);
        Ticks((span * TICKS_PER_QUARTER as f64).round() as i64)
    }

    /// Tick range visible in a body `width` pixels wide.
    pub fn visible_range(&self, width: Pixels) -> (Ticks, Ticks) {
        let (start, end) = self.as_axis().visible_range(width);
        (
            Ticks((start * TICKS_PER_QUARTER as f64).round() as i64),
            Ticks((end * TICKS_PER_QUARTER as f64).round() as i64),
        )
    }

    /// Zooms by `factor` while keeping the tick under `anchor_x` in place.
    ///
    /// Anchoring on the pointer is what makes wheel-zoom feel right: without it, zooming in
    /// walks the region of interest off the side of the view.
    pub fn zoom_by(&mut self, factor: f32, anchor_x: Pixels) {
        let mut axis = self.as_axis();
        axis.zoom_by(factor, anchor_x);
        self.sync_from_axis(axis);
    }

    /// The zoom as a position from 0 to 1, for a slider to show and set.
    pub fn zoom_fraction(&self) -> f32 {
        self.as_axis().zoom_fraction()
    }

    /// Sets the zoom from a slider position, keeping the left edge of the view where it is.
    pub fn set_zoom_fraction(&mut self, fraction: f32) {
        let mut axis = self.as_axis();
        axis.set_zoom_fraction(fraction);
        self.sync_from_axis(axis);
    }

    /// Scrolls by a pixel delta, clamping at the timeline start.
    pub fn scroll_by(&mut self, delta_x: Pixels) {
        let mut axis = self.as_axis();
        axis.scroll_by(delta_x);
        self.sync_from_axis(axis);
    }

    /// Scrolls so `tick` is visible in a body `width` pixels wide, with a small margin.
    pub fn scroll_to_reveal(&mut self, tick: Ticks, width: Pixels) {
        let mut axis = self.as_axis();
        axis.scroll_to_reveal(tick.0 as f64 / TICKS_PER_QUARTER as f64, width);
        self.sync_from_axis(axis);
    }

    /// Finest grid subdivision that still leaves at least `min_spacing` pixels between lines.
    ///
    /// Drawing every 16th note at low zoom produces a grey smear, so the grid coarsens as the
    /// view zooms out, stepping through the musically meaningful divisions only.
    pub fn grid_step(&self, signature: TimeSignature, min_spacing: Pixels) -> Ticks {
        const DIVISIONS: [i64; 7] = [
            TICKS_PER_QUARTER / 8,
            TICKS_PER_QUARTER / 4,
            TICKS_PER_QUARTER / 2,
            TICKS_PER_QUARTER,
            TICKS_PER_QUARTER * 2,
            TICKS_PER_QUARTER * 4,
            TICKS_PER_QUARTER * 8,
        ];
        let min = f32::from(min_spacing);
        for step in DIVISIONS {
            if step as f32 * self.pixels_per_tick() >= min {
                return Ticks(step);
            }
        }
        // Past the largest fixed division, fall back to whole bars and keep doubling.
        let mut step = signature.ticks_per_bar().0.max(1);
        while (step as f32) * self.pixels_per_tick() < min {
            step *= 2;
        }
        Ticks(step)
    }
}
