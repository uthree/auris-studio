//! Measurements and labels shared by the desktop and touch resonance plots.
use auris_session::ResonanceFrame;
/// A frame's curve or trace as plot points, leaving out what is not a number.
pub(crate) fn curve_points(points: &[[f32; 2]], len: usize) -> Vec<(f32, f32)> {
    points[..len.min(points.len())]
        .iter()
        .filter(|[x, y]| x.is_finite() && y.is_finite())
        .map(|[x, y]| (*x, *y))
        .collect()
}
/// The smallest range holding every `y`, and at least `floor` either side of the middle.
pub(crate) fn span_of(points: &[(f32, f32)], floor: f32) -> (f32, f32) {
    let (low, high) = points
        .iter()
        .fold((f32::MAX, f32::MIN), |(low, high), (_, y)| {
            (low.min(*y), high.max(*y))
        });
    if low > high {
        return (-floor, floor);
    }
    let middle = 0.5 * (low + high);
    let half = (0.5 * (high - low) * 1.1).max(floor);
    (middle - half, middle + half)
}
/// A number for a status line: one decimal place, and nothing if it is not a number.
pub(super) fn number(value: f32, places: usize) -> String {
    if value.is_finite() {
        format!("{value:.places$}")
    } else {
        "–".into()
    }
}
pub(super) struct Tape {
    pub(super) trace: Vec<(f32, f32)>,
    pub(super) field: f32,
    pub(super) head: (f32, f32),
    pub(super) speed: Vec<(f32, f32)>,
    pub(super) low: f32,
    pub(super) high: f32,
    pub(super) status: String,
}
pub(super) fn tape(frame: &ResonanceFrame, template: &str) -> Tape {
    let trace = curve_points(&frame.trace, frame.trace_len);
    let field = trace.iter().map(|(h, _)| h.abs()).fold(0.5, f32::max) * 1.1;
    let speed = curve_points(&frame.curve, frame.curve_len);
    let (low, high) = span_of(&speed, 0.2);
    let head = (frame.values[7], frame.values[6]);
    let status = template
        .replace("{speed}", &number(frame.values[3], 1))
        .replace("{offset}", &format!("{:+.2}", frame.values[0]));
    Tape {
        trace,
        field,
        head,
        speed,
        low,
        high,
        status,
    }
}
pub(super) struct Tube {
    pub(super) curve: Vec<(f32, f32)>,
    pub(super) trace: Vec<(f32, f32)>,
    pub(super) supply: f32,
    pub(super) bias: f32,
    pub(super) rest: f32,
    pub(super) status: String,
    pub(super) conducting: bool,
}
pub(super) fn tube(frame: &ResonanceFrame, template: &str) -> Tube {
    let curve = curve_points(&frame.curve, frame.curve_len);
    let trace = curve_points(&frame.trace, frame.trace_len);
    let supply = if frame.values[4] > 0. {
        frame.values[4]
    } else {
        300.
    };
    let (bias, rest) = (frame.values[0], frame.values[1]);
    let conducting = frame.values[6] > 0.5;
    let status = template
        .replace("{bias}", &format!("{:>5}", number(bias, 2)))
        .replace("{plate}", &format!("{:>3}", number(rest, 0)))
        .replace("{cathode}", &format!("{:>4}", number(frame.values[2], 2)));
    Tube {
        curve,
        trace,
        supply,
        bias,
        rest,
        status,
        conducting,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn tape_tracks_both_extremes_and_skips_invalid_points() {
        let mut f = ResonanceFrame::default();
        f.trace[..3].copy_from_slice(&[[-2., 0.], [1., 0.], [9., f32::NAN]]);
        f.trace_len = 3;
        f.curve[..2].copy_from_slice(&[[-2., -1.], [0., 1.]]);
        f.curve_len = 2;
        let t = tape(&f, "{speed} {offset}");
        assert_eq!(t.trace.len(), 2);
        assert_eq!((t.field, t.low, t.high), (2.2, -1.1, 1.1));
        assert_eq!(t.status, "0.0 +0.00");
        assert_eq!(t.speed.len(), 2);
        assert_eq!(t.head, (0., 0.));
    }
    #[test]
    fn tube_uses_nominal_supply_until_measured() {
        let mut f = ResonanceFrame::default();
        let t = tube(&f, "{bias}");
        assert_eq!(t.supply, 300.);
        assert!(!t.conducting);
        assert!(t.trace.is_empty() && t.curve.is_empty());
        assert_eq!((t.bias, t.rest), (0., 0.));
        assert_eq!(t.status.trim(), "0.00");
        f.values[4] = 240.;
        f.values[6] = 1.;
        let t = tube(&f, "");
        assert_eq!(t.supply, 240.);
        assert!(t.conducting);
    }
}
