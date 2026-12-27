//! Stereo geometry and readings shared by both effect editors.
use super::numbers::change;
use auris_session::{ResonanceFrame, prelude::stereo_matrix};
type Place = (f32, f32);
pub(crate) const AUDIBLE: f32 = 1.0e-4;
pub(crate) fn at_rest(frame: &mut ResonanceFrame, get: impl Fn(&str) -> f32) {
    let [gain, pan, width, invert] = ["gain_db", "pan", "width", "invert"].map(get);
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
pub(crate) fn pan_text(pan: f32) -> Option<String> {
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

pub(crate) fn side(gain: f32, share: f32, floor: f32) -> Option<String> {
    let db = gain + 20.0 * share.log10();
    let text = if db > floor {
        change(db, 1)
    } else {
        "−∞".into()
    };
    (!db.is_nan()).then_some(text)
}
pub(crate) fn warn(correlation: f32) -> bool {
    correlation < -0.2
}

pub(crate) struct Field {
    pub(crate) before: Vec<Place>,
    pub(crate) after: Vec<Place>,
    pub(crate) arms: [Place; 2],
}

/// A pending parameter edit changes the arms but cannot change already measured samples.
pub(crate) fn field(settings: &ResonanceFrame, frame: &ResonanceFrame) -> Field {
    let [gain, pan, width, invert, ..] = settings.values;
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
        points[..len.min(points.len())]
            .iter()
            .map(|sample| stands(sample.map(|side| side * zoom)))
            .collect()
    };
    let matrix = stereo_matrix(gain, pan, width, invert >= 0.5);

    Field {
        before: cloud(&frame.curve, frame.curve_len),
        after: cloud(&frame.trace, frame.trace_len),
        arms: [arm(matrix, 0), arm(matrix, 1)],
    }
}
#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn loudest_side_scales_both_clouds_and_silence_hides_old_samples() {
        let mut frame = ResonanceFrame::default();
        at_rest(&mut frame, |key| if key == "width" { 1. } else { 0. });
        frame.curve_len = 1;
        frame.trace_len = 1;
        frame.curve[0] = [0.25, 0.25];
        frame.trace[0] = [0.5, -0.5];
        assert!(field(&frame, &frame).before.is_empty());
        frame.input = 0.25;
        frame.output = 0.5;
        let data = field(&frame, &frame);
        assert!(near(data.before[0], (0., 0.475)));
        assert!(near(data.after[0], (-0.95, 0.)));
        assert!(near(data.arms[0], (-0.5, 0.5)));
        assert!(warn(-0.21) && !warn(-0.2));
        assert_eq!(side(3., 1., -84.).as_deref(), Some("+3.0"));
    }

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
