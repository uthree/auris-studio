//! Channel meter shared by the desktop mixer and the mobile sketch.

use auris_session::prelude::gain_to_db;

#[cfg(target_os = "android")]
use crate::gpui;
use gpui::{Axis, Div, Hsla, Pixels, canvas, div, fill, point, prelude::*, px, size};

/// The engine's linear peaks, grouped when the programme is mono.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct MeterReading {
    /// Left and right linear peaks.
    pub peaks: [f32; 2],
    /// Whether the two sides have recently carried different signals.
    pub stereo: bool,
}

impl MeterReading {
    /// The louder side, which is what a mono meter shows.
    pub fn peak(&self) -> f32 {
        self.peaks[0].max(self.peaks[1])
    }
}

#[derive(Clone, Copy)]
pub(super) struct MeterLook {
    pub(super) background: Hsla,
    pub(super) levels: [Hsla; 3],
    pub(super) clip: Hsla,
}

const SCALE: [(f32, f32); 4] = [(-60., 0.), (-6., 0.7), (0., 0.9), (6., 1.)];

fn meter_position(db: f32) -> f32 {
    if db.is_nan() || db <= SCALE[0].0 {
        return 0.;
    }
    for pair in SCALE.windows(2) {
        let [(lo, left), (hi, right)] = [pair[0], pair[1]];
        if db <= hi {
            return left + (right - left) * (db - lo) / (hi - lo);
        }
    }
    1.
}

pub(super) fn channel_meter(
    reading: MeterReading,
    clipped: bool,
    axis: Axis,
    breadth: Pixels,
    look: MeterLook,
) -> Div {
    let gap = px(1.);
    let mono = [reading.peak()];
    let channels: &[f32] = if reading.stereo {
        &reading.peaks
    } else {
        &mono
    };
    let thickness =
        ((breadth - gap * (channels.len() - 1) as f32) / channels.len() as f32).max(px(1.));
    let vertical = axis == Axis::Vertical;
    div()
        .flex()
        .size_full()
        .gap(gap)
        .when(!vertical, |view| view.flex_col())
        .children(channels.iter().map(|gain| {
            let level = meter_position(gain_to_db(*gain));
            let bar = canvas(
                |_, _, _| {},
                move |area, (), window, _| {
                    window.paint_quad(fill(area, look.background).corner_radii(px(2.)));
                    let length = if vertical {
                        area.size.height
                    } else {
                        area.size.width
                    };
                    if length <= px(0.) {
                        return;
                    }
                    let mut segment = |start: f32, end: f32, color: Hsla| {
                        let extent = length * (end - start);
                        let mut bounds = area;
                        if vertical {
                            bounds.origin =
                                point(area.origin.x, area.origin.y + length * (1. - end));
                            bounds.size = size(area.size.width, extent);
                        } else {
                            bounds.origin = point(area.origin.x + length * start, area.origin.y);
                            bounds.size = size(extent, area.size.height);
                        }
                        window.paint_quad(fill(bounds, color));
                    };
                    for (index, color) in look.levels.into_iter().enumerate() {
                        let start = SCALE[index].1;
                        let end = level.min(SCALE[index + 1].1);
                        if end > start {
                            segment(start, end, color);
                        }
                    }
                    if clipped {
                        segment((1. - px(3.) / length).max(0.), 1., look.clip);
                    }
                },
            )
            .absolute()
            .top_0()
            .bottom_0()
            .left_0()
            .right_0();
            div()
                .relative()
                .flex_none()
                .when(vertical, |view| view.w(thickness).h_full().min_h(px(16.)))
                .when(!vertical, |view| view.h(thickness).w_full().min_w(px(16.)))
                .child(bar)
        }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn meter_scale_marks_headroom_and_silence() {
        assert_eq!(meter_position(f32::NAN), 0.);
        assert_eq!(meter_position(f32::NEG_INFINITY), 0.);
        assert_eq!(meter_position(-72.), 0.);
        for (db, expected) in [(-60., 0.), (-6., 0.7), (0., 0.9), (3., 0.95), (9., 1.)] {
            assert!((meter_position(db) - expected).abs() < 1e-6);
        }
        let mono = MeterReading {
            peaks: [0.1, 0.4],
            stereo: false,
        };
        assert_eq!(mono.peak(), 0.4);
    }
}
