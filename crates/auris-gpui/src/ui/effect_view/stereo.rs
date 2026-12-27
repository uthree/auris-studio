//! Gain, pan and width: where a sound stands before the effect and after it.
//!
//! A sample is a point, as far up as the two sides agree on and as far to one side as that side
//! has more of. A sound in the middle is an upright line, one on the left leans left, and one
//! whose sides are opposite lies flat — and vanishes when somebody listens in mono.

use super::plot::{Axis, Graph};
use super::{
    Knobs, SILENT_DB, Scene, number,
    stereo_field::{self, pan_text},
};
use auris_i18n::Key;
use auris_session::ResonanceFrame;
use gpui::AnyElement;

pub(super) fn at_rest(frame: &mut ResonanceFrame, knobs: &Knobs) {
    stereo_field::at_rest(frame, |key| knobs.get(key));
}

impl Scene<'_> {
    pub(super) fn stereo(&self) -> Vec<AnyElement> {
        let frame = self.frame;
        let [gain, pan, width, _, going_in, coming_out, left, right] = frame.values;
        let colors = self.colors();
        let field_data = stereo_field::field(frame, frame);
        let [left_color, right_color] = self.sides();
        let [to_left, to_right] = field_data.arms;
        let nowhere = (0.0, 0.0);
        let field = Graph::new(
            self.theme,
            Axis::named::<&str>(-1.05, 1.05, [(0.0, "")]),
            Axis::named::<&str>(-1.05, 1.05, [(0.0, "")]),
        )
        .square()
        .thin_line([(-1.0, 1.0), (1.0, -1.0)], colors.grid)
        .thin_line([(-1.0, -1.0), (1.0, 1.0)], colors.grid)
        .words(
            (-0.96, 0.8),
            0.5,
            self.t(Key::VisualizerSpectrumLeft),
            colors.text_faint,
        )
        .words(
            (0.96, 0.8),
            0.5,
            self.t(Key::VisualizerSpectrumRight),
            colors.text_faint,
        )
        .dots(field_data.before, 1.5, colors.text_muted.opacity(0.7))
        .dots(field_data.after, 2.0, colors.accent)
        .line([nowhere, to_left], left_color)
        .line([nowhere, to_right], right_color)
        .dots([to_left], 4.0, left_color)
        .dots([to_right], 4.0, right_color);

        // Two bars, the sound going in over the one coming out.
        let bar = |row: f32, likeness: f32| {
            let likeness = if likeness.is_finite() { likeness } else { 0.0 };
            ((0.0, row - 0.22), (likeness, row + 0.22))
        };
        let (before, after) = (bar(1.5, going_in), bar(0.5, coming_out));
        let likeness = Graph::new(
            self.theme,
            Axis::named(-1.0, 1.0, [(-1.0, "−1"), (0.0, "0"), (1.0, "+1")]),
            Axis::named(
                0.0,
                2.0,
                [
                    (1.5, self.t(Key::ResonanceInput)),
                    (0.5, self.t(Key::EffectOutput)),
                ],
            ),
        )
        .block(before.0, before.1, colors.text_muted)
        .block(
            after.0,
            after.1,
            // Opposite sides are gone in mono, which is worth a warning.
            if stereo_field::warn(coming_out) {
                colors.warning
            } else {
                colors.accent
            },
        );
        let side = |share| stereo_field::side(gain, share, SILENT_DB);
        vec![
            self.figures([
                self.figure(Key::EffectGainLeft, side(left), "dB"),
                self.figure(Key::EffectGainRight, side(right), "dB"),
                self.figure(Key::Pan, pan_text(pan), ""),
                self.figure(
                    Key::SynthWidth,
                    width.is_finite().then(|| number(100.0 * width, 0)),
                    "%",
                ),
            ]),
            self.beside([
                self.panel(
                    Key::EffectField,
                    &[
                        (Key::ResonanceInput, colors.text_muted),
                        (Key::EffectOutput, colors.accent),
                    ],
                    16.0,
                    field,
                ),
                self.panel(Key::EffectLikeness, &[], 6.0, likeness),
            ]),
        ]
    }
}
