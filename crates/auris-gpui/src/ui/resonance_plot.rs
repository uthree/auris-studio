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

/// The rotary cabinet from above, listener at the bottom: the horn as a line through the
/// centre, the drum as a shorter one with its opening at one end, and the two microphones.
/// An angle of zero faces the listener.
pub(crate) fn rotary_top(values: &[f32]) -> [Vec<(f32, f32)>; 3] {
    let at = |angle: f32, radius: f32| (radius * angle.sin(), -radius * angle.cos());
    let (horn, drum) = (values[0], values[1]);
    let spread = values[6].to_radians();
    let horn_line = vec![
        at(horn + std::f32::consts::PI, 0.75),
        (0., 0.),
        at(horn, 1.),
    ];
    let drum_line = vec![(0., 0.), at(drum, 0.6)];
    let mics = vec![at(-0.5 * spread, 1.45), at(0.5 * spread, 1.45)];
    [horn_line, drum_line, mics]
}

/// The outline of a circle of `radius` about the centre, as a closed line.
pub(super) fn circle(radius: f32) -> Vec<(f32, f32)> {
    (0..=48)
        .map(|step| {
            let angle = std::f32::consts::TAU * step as f32 / 48.;
            (radius * angle.cos(), radius * angle.sin())
        })
        .collect()
}

pub(super) struct Rotary {
    pub(super) horn: Vec<(f32, f32)>,
    pub(super) drum: Vec<(f32, f32)>,
    pub(super) mics: Vec<(f32, f32)>,
    pub(super) horn_speeds: Vec<(f32, f32)>,
    pub(super) drum_speeds: Vec<(f32, f32)>,
    pub(super) start: f32,
    pub(super) status: String,
}
pub(super) fn rotary(frame: &ResonanceFrame, template: &str) -> Rotary {
    let [horn, drum, mics] = rotary_top(&frame.values);
    let horn_speeds = curve_points(&frame.curve, frame.curve_len);
    let drum_speeds = curve_points(&frame.trace, frame.trace_len);
    let start = horn_speeds.first().map_or(-6., |(time, _)| *time);
    let status = template
        .replace("{horn}", &number(frame.values[2], 2))
        .replace("{horn_target}", &number(frame.values[4], 2))
        .replace("{drum}", &number(frame.values[3], 2))
        .replace("{drum_target}", &number(frame.values[5], 2));
    Rotary {
        horn,
        drum,
        mics,
        horn_speeds,
        drum_speeds,
        start,
        status,
    }
}
#[cfg(test)]
mod tests {
    #[test]
    fn rotary_keeps_two_histories_and_the_listener_orientation() {
        let mut f = ResonanceFrame::default();
        f.values[6] = 90.;
        f.curve[0] = [-3., 4.];
        f.curve_len = 1;
        f.trace[0] = [-3., 2.];
        f.trace_len = 1;
        let r = rotary(&f, "{horn}");
        assert_eq!(r.start, -3.);
        assert_eq!(r.status, "0.00");
        assert_eq!(r.horn[2], (0., -1.));
        assert_eq!(r.drum[1], (0., -0.6));
        assert!(r.mics[0].0 < 0. && r.mics[1].0 > 0.);
        assert_eq!(r.horn_speeds[0].1, 4.);
        assert_eq!(r.drum_speeds[0].1, 2.);
        assert_eq!(circle(1.).len(), 49);
    }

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
