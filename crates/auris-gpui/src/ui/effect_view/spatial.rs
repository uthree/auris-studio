//! 3D spatial position around the listener: top-down X/Y map and height Z gauge.

use super::effect_picture::spatial_position::{self, RANGE_M};
use super::plot::{Axis, Graph};
use super::{Knobs, Scene, number};
use auris_i18n::Key;
use auris_session::ResonanceFrame;
use gpui::AnyElement;

pub(super) fn at_rest(frame: &mut ResonanceFrame, knobs: &Knobs) {
    spatial_position::at_rest(frame, |key| knobs.get(key));
}

impl Scene<'_> {
    pub(super) fn spatial(&self) -> Vec<AnyElement> {
        let [x, y, z, distance, signed_az, elevation] = spatial_position::readings(self.frame);
        let colors = self.colors();
        let origin = (0.0, 0.0);
        let source = (x, y);

        let top_down = Graph::new(
            self.theme,
            Axis::named(
                -RANGE_M,
                RANGE_M,
                [(-RANGE_M, "L"), (0.0, "0"), (RANGE_M, "R")],
            ),
            Axis::named(
                -RANGE_M,
                RANGE_M,
                [(-RANGE_M, "B"), (0.0, "0"), (RANGE_M, "F")],
            ),
        )
        .square()
        .thin_line([(-RANGE_M, 0.0), (RANGE_M, 0.0)], colors.grid)
        .thin_line([(0.0, -RANGE_M), (0.0, RANGE_M)], colors.grid)
        .line([origin, source], colors.accent)
        .dots([origin], 3.0, colors.text_muted)
        .dots([source], 5.0, colors.accent);

        let height_bar = Graph::new(
            self.theme,
            Axis::named::<&str>(0.0, 1.0, [(0.5, "")]),
            Axis::named(
                -RANGE_M,
                RANGE_M,
                [(-RANGE_M, "−10"), (0.0, "0"), (RANGE_M, "+10")],
            ),
        )
        .thin_line([(0.0, 0.0), (1.0, 0.0)], colors.grid)
        .block((0.25, 0.0), (0.75, z), colors.accent);

        vec![
            self.figures([
                self.figure(
                    Key::EffectSpatialDistance,
                    distance.is_finite().then(|| number(distance, 2)),
                    "m",
                ),
                self.figure(
                    Key::EffectSpatialAzimuth,
                    signed_az.is_finite().then(|| number(signed_az, 0)),
                    "°",
                ),
                self.figure(
                    Key::EffectSpatialElevation,
                    elevation.is_finite().then(|| number(elevation, 0)),
                    "°",
                ),
            ]),
            self.beside([
                self.panel(Key::EffectSpatialTopDown, &[], 16.0, top_down),
                self.panel(Key::EffectSpatialHeight, &[], 6.0, height_bar),
            ]),
        ]
    }
}
