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

#[cfg(test)]
mod tests {
    use super::*;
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
