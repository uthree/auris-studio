//! Filter response shared by the desktop and touch effect editors.
use auris_session::{RESONANCE_CURVE, ResonanceFrame, prelude::filter_response_db};

pub(crate) const HZ: (f32, f32) = (20., 20_000.);
pub(crate) const DB: (f32, f32) = (-48., 24.);

pub(crate) fn response(frame: &mut ResonanceFrame, sample_rate: f64, get: impl Fn(&str) -> f32) {
    let [mode, cutoff, resonance, output] = ["mode", "cutoff", "resonance", "output_db"].map(get);
    frame.curve = filter_response_db(mode, cutoff, resonance, output, sample_rate);
    frame.curve_len = RESONANCE_CURVE;
    frame.values[..5].copy_from_slice(&[cutoff, cutoff, resonance, mode, output]);
}

pub(crate) fn at_cutoff(points: &[[f32; 2]], cutoff: f32) -> Option<&[f32; 2]> {
    // One of the points of the curve is on the cutoff, so that the marker is on the curve.
    points
        .iter()
        .filter(|[hz, db]| hz.is_finite() && db.is_finite())
        .min_by(|one, other| {
            (one[0] - cutoff)
                .abs()
                .total_cmp(&(other[0] - cutoff).abs())
        })
}

/// Measured and requested cutoffs, in seconds relative to the newest sample.
pub(crate) fn history(
    frame: &ResonanceFrame,
    reading: usize,
) -> impl Iterator<Item = (f32, f32)> + '_ {
    let points = &frame.trace[..frame.trace_len.min(frame.trace.len())];
    points.iter().enumerate().filter_map(move |(index, point)| {
        let hz = *point.get(reading)?;
        (hz.is_finite() && hz > 0.)
            .then(|| (auris_session::history_seconds(index, points.len()), hz))
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn history_keeps_both_readings_on_the_same_clock() {
        let mut frame = ResonanceFrame::default();
        frame.trace[..3].copy_from_slice(&[[200., 300.], [f32::NAN, 400.], [500., 600.]]);
        frame.trace_len = 3;
        let measured: Vec<_> = history(&frame, 0).collect();
        let target: Vec<_> = history(&frame, 1).collect();
        assert_eq!(measured, [(target[0].0, 200.), (0., 500.)]);
        assert!(target[0].0 < target[1].0 && target[1].0 < 0.);
        assert_eq!(target[2], (0., 600.));
    }
    #[test]
    fn moving_cutoff_moves_the_marker_and_output_moves_the_curve() {
        let mut frame = ResonanceFrame::default();
        let mut read = |hz, gain| {
            response(&mut frame, 48000., |key| match key {
                "cutoff" => hz,
                "output_db" => gain,
                "resonance" => 0.7,
                "mode" => 0.,
                _ => panic!(),
            });
            let [x, y] = *at_cutoff(&frame.curve[..frame.curve_len], hz).unwrap();
            assert!((x - hz).abs() < 0.01 && (HZ.0..=HZ.1).contains(&x));
            assert!((DB.0..=DB.1).contains(&y));
            y
        };
        read(300., 0.);
        assert!((read(3000., 6.) - read(3000., 0.) - 6.).abs() < 0.001);
        assert!(at_cutoff(&[[f32::NAN, 0.], [1., f32::INFINITY]], 100.).is_none());
    }
}
