//! Gain, pan and width: where a sound stands before the effect and after it.
//!
//! A sample is a point, as far up as the two sides agree on and as far to one side as that side
//! has more of. A sound in the middle is an upright line, one on the left leans left, and one
//! whose sides are opposite lies flat — and vanishes when somebody listens in mono.

use auris_i18n::Key;
use auris_session::prelude::*;
use auris_session::{RESONANCE_CURVE, ResonanceFrame};
use gpui::AnyElement;

use super::plot::{Axis, Graph, Place};
use super::{AUDIBLE, Knobs, SILENT_DB, Scene, change, number, used};

pub(super) fn at_rest(frame: &mut ResonanceFrame, knobs: &Knobs) {
    let [gain, pan, width, invert] =
        ["gain_db", "pan", "width", "invert"].map(|key| knobs.get(key));
    let [left, right] = side_gains(pan);
    frame.values = [gain, pan, width, invert, 0.0, 0.0, left, right];
}

/// What the pan makes of a sound that is on the left alone, and of one on the right.
fn side_gains(pan: f32) -> [f32; 2] {
    let [[left, _], [_, right]] = stereo_matrix(0.0, pan, 1.0, false);
    [left, right]
}

/// Where a pair of samples is drawn.
fn stands([left, right]: [f32; 2]) -> Place {
    ((right - left) / 2.0, (left + right) / 2.0)
}

/// Where a sound that was on one side alone comes out, brought inside the graph if it is louder
/// than the graph is large: this is about where it is, and there is a number for how loud.
fn arm(matrix: [[f32; 2]; 2], side: usize) -> Place {
    let (across, up) = stands([matrix[0][side], matrix[1][side]]);
    let length = f32::hypot(across, up);
    let most = std::f32::consts::FRAC_1_SQRT_2;
    let scale = if length > most { most / length } else { 1.0 };
    (across * scale, up * scale)
}

/// A pan as it is said: how far, and to which side.
fn pan_text(pan: f32) -> Option<String> {
    if !pan.is_finite() {
        return None;
    }
    let far = (100.0 * pan.abs()).round();
    Some(match pan {
        _ if far == 0.0 => "C".into(),
        _ if pan < 0.0 => format!("L {far}"),
        _ => format!("R {far}"),
    })
}

impl Scene<'_> {
    pub(super) fn stereo(&self) -> Vec<AnyElement> {
        let frame = self.frame;
        let [gain, pan, width, invert, going_in, coming_out, left, right] = frame.values;
        let colors = self.colors();
        // Drawn as large as the louder of the two is, so that the shape of a quiet sound is seen
        // and the difference between before and after is too.
        let loudest = frame.input.max(frame.output);
        let zoom = if loudest > AUDIBLE {
            0.95 / loudest
        } else {
            0.0
        };
        let cloud = |points: &[[f32; 2]], len: usize| -> Vec<Place> {
            let len = if zoom > 0.0 { len } else { 0 };
            used(points, len.min(RESONANCE_CURVE))
                .iter()
                .map(|sample| stands(sample.map(|side| side * zoom)))
                .collect()
        };
        let matrix = stereo_matrix(gain, pan, width, invert >= 0.5);
        let [left_color, right_color] = self.sides();
        let (to_left, to_right) = (arm(matrix, 0), arm(matrix, 1));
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
        .dots(
            cloud(&frame.curve, frame.curve_len),
            1.5,
            colors.text_muted.opacity(0.7),
        )
        .dots(cloud(&frame.trace, frame.trace_len), 2.0, colors.accent)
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
            if coming_out < -0.2 {
                colors.warning
            } else {
                colors.accent
            },
        );
        let side = |share: f32| {
            let db = gain + 20.0 * share.log10();
            let text = if db > SILENT_DB {
                change(db, 1)
            } else {
                "−∞".into()
            };
            (!db.is_nan()).then_some(text)
        };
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

#[cfg(test)]
mod tests {
    use super::*;

    fn near(one: Place, other: Place) -> bool {
        (one.0 - other.0).abs() < 1.0e-5 && (one.1 - other.1).abs() < 1.0e-5
    }

    #[test]
    fn a_sound_stands_where_it_is_heard() {
        // The same on both sides is the middle, and louder is further up.
        assert_eq!(stands([1.0, 1.0]), (0.0, 1.0));
        assert_eq!(stands([0.5, 0.5]), (0.0, 0.5));
        // On one side alone it leans that way, and opposite sides lie flat.
        assert_eq!(stands([1.0, 0.0]), (-0.5, 0.5));
        assert_eq!(stands([0.0, 1.0]), (0.5, 0.5));
        assert_eq!(stands([1.0, -1.0]), (-1.0, 0.0));
    }

    #[test]
    fn the_arms_follow_the_pan_and_the_width() {
        let arms = |gain, pan, width, invert| {
            let matrix = stereo_matrix(gain, pan, width, invert);
            [arm(matrix, 0), arm(matrix, 1)]
        };
        // Left alone, each side is on its own diagonal.
        let [left, right] = arms(0.0, 0.0, 1.0, false);
        assert!(near(left, (-0.5, 0.5)) && near(right, (0.5, 0.5)));
        // Without width both are in the middle, and with twice of it they are outside the sides.
        let [left, right] = arms(0.0, 0.0, 0.0, false);
        assert!(near(left, right) && left.0.abs() < 1.0e-5);
        let [left, _] = arms(0.0, 0.0, 2.0, false);
        assert!(left.0 < -0.5 && left.1 < 0.5);
        // Panned right there is nothing left of the left side, and upside down is upside down.
        let [left, right] = arms(0.0, 1.0, 1.0, false);
        assert!(near(left, (0.0, 0.0)) && right.0 > 0.4);
        let [left, _] = arms(0.0, 0.0, 1.0, true);
        assert!(near(left, (0.5, -0.5)));
        // However loud it is, it is on the graph.
        for (across, up) in arms(12.0, 0.4, 2.0, false) {
            assert!(across.abs() <= 1.0 && up.abs() <= 1.0);
        }
    }

    #[test]
    fn a_pan_is_said_by_its_side() {
        assert_eq!(pan_text(0.0).as_deref(), Some("C"));
        assert_eq!(pan_text(-0.004).as_deref(), Some("C"));
        assert_eq!(pan_text(-0.3).as_deref(), Some("L 30"));
        assert_eq!(pan_text(1.0).as_deref(), Some("R 100"));
        assert_eq!(pan_text(f32::NAN), None);
    }
}
