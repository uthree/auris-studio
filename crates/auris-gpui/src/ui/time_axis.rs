//! Horizontal tick and pixel geometry shared by the timeline editors.

#[cfg(target_os = "android")]
use crate::gpui;
use auris_session::prelude::*;
use gpui::{Pixels, px};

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
        Self {
            pixels_per_beat: 48.0,
            scroll_ticks: Ticks::ZERO,
        }
    }
}

impl TimelineView {
    /// Apply one zoom command while keeping the timeline's left edge fixed.
    pub fn zoom_step(&mut self, zoom_in: bool) {
        self.zoom_by(if zoom_in { 1.3 } else { 1.0 / 1.3 }, px(0.0));
    }

    /// Narrowest a quarter note may be drawn.
    pub const MIN_PIXELS_PER_BEAT: f32 = 6.0;
    /// Widest a quarter note may be drawn.
    pub const MAX_PIXELS_PER_BEAT: f32 = 720.0;

    /// Pixels per tick at the current zoom.
    pub fn pixels_per_tick(&self) -> f32 {
        self.pixels_per_beat / TICKS_PER_QUARTER as f32
    }

    /// Screen x of `tick`, relative to the left edge of the timeline body.
    pub fn tick_to_x(&self, tick: Ticks) -> Pixels {
        px((tick.0 - self.scroll_ticks.0) as f32 * self.pixels_per_tick())
    }

    /// Tick at screen x, relative to the left edge of the timeline body.
    pub fn x_to_tick(&self, x: Pixels) -> Ticks {
        let per_tick = self.pixels_per_tick();
        if per_tick <= 0.0 {
            return self.scroll_ticks;
        }
        Ticks(self.scroll_ticks.0 + (f32::from(x) / per_tick).round() as i64)
    }

    /// Width in pixels of a `duration`-long span.
    pub fn duration_to_width(&self, duration: Ticks) -> Pixels {
        px(duration.0 as f32 * self.pixels_per_tick())
    }

    /// Duration covered by `width` pixels.
    pub fn width_to_duration(&self, width: Pixels) -> Ticks {
        let per_tick = self.pixels_per_tick();
        if per_tick <= 0.0 {
            return Ticks::ZERO;
        }
        Ticks((f32::from(width) / per_tick).round() as i64)
    }

    /// Tick range visible in a body `width` pixels wide.
    pub fn visible_range(&self, width: Pixels) -> (Ticks, Ticks) {
        (
            self.scroll_ticks,
            self.scroll_ticks + self.width_to_duration(width),
        )
    }

    /// Zooms by `factor` while keeping the tick under `anchor_x` in place.
    ///
    /// Anchoring on the pointer is what makes wheel-zoom feel right: without it, zooming in
    /// walks the region of interest off the side of the view.
    pub fn zoom_by(&mut self, factor: f32, anchor_x: Pixels) {
        let anchor_tick = self.x_to_tick(anchor_x);
        self.pixels_per_beat = (self.pixels_per_beat * factor)
            .clamp(Self::MIN_PIXELS_PER_BEAT, Self::MAX_PIXELS_PER_BEAT);
        let per_tick = self.pixels_per_tick();
        if per_tick > 0.0 {
            let ticks_before_anchor = (f32::from(anchor_x) / per_tick) as i64;
            self.scroll_ticks = Ticks((anchor_tick.0 - ticks_before_anchor).max(0));
        }
    }

    /// The zoom as a position from 0 to 1, for a slider to show and set.
    ///
    /// Logarithmic. The useful range spans two orders of magnitude, and on a linear slider the
    /// whole zoomed-out half — where a piece is actually laid out — would live in the first two
    /// per cent of the travel.
    pub fn zoom_fraction(&self) -> f32 {
        let span = (Self::MAX_PIXELS_PER_BEAT / Self::MIN_PIXELS_PER_BEAT).ln();
        ((self.pixels_per_beat / Self::MIN_PIXELS_PER_BEAT).ln() / span).clamp(0.0, 1.0)
    }

    /// Sets the zoom from a slider position, keeping the left edge of the view where it is.
    ///
    /// The left edge rather than the pointer, which is what [`Self::zoom_by`] anchors on: a
    /// slider is nowhere near the thing being zoomed, so there is no position under it to hold
    /// still, and holding the left edge keeps the view somewhere the eye already is.
    pub fn set_zoom_fraction(&mut self, fraction: f32) {
        let span = (Self::MAX_PIXELS_PER_BEAT / Self::MIN_PIXELS_PER_BEAT).ln();
        let scale = Self::MIN_PIXELS_PER_BEAT * (fraction.clamp(0.0, 1.0) * span).exp();
        self.pixels_per_beat = scale.clamp(Self::MIN_PIXELS_PER_BEAT, Self::MAX_PIXELS_PER_BEAT);
    }

    /// Scrolls by a pixel delta, clamping at the timeline start.
    pub fn scroll_by(&mut self, delta_x: Pixels) {
        let ticks = self.width_to_duration(delta_x);
        self.scroll_ticks = Ticks((self.scroll_ticks.0 + ticks.0).max(0));
    }

    /// Scrolls so `tick` is visible in a body `width` pixels wide, with a small margin.
    pub fn scroll_to_reveal(&mut self, tick: Ticks, width: Pixels) {
        let (start, end) = self.visible_range(width);
        let margin = Ticks(self.width_to_duration(width).0 / 8);
        if tick < start {
            self.scroll_ticks = Ticks((tick.0 - margin.0).max(0));
        } else if tick > end {
            self.scroll_ticks = Ticks((tick.0 - self.width_to_duration(width).0 + margin.0).max(0));
        }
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
