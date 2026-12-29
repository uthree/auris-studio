//! Shared interpretation of the spatializer's live and preview frames.
use auris_session::{ResonanceFrame, prelude::cartesian_to_spherical};

/// Maximum absolute position on each axis in metres.
pub(crate) const RANGE_M: f32 = 10.;

/// Populate the same slots as the DSP monitor while stopped or dragging.
pub(crate) fn at_rest(frame: &mut ResonanceFrame, knob: impl Fn(&str) -> f32) {
    let x = knob("x");
    let y = knob("y");
    let z = knob("z");
    let dir = cartesian_to_spherical(x, y, z);
    frame.values = [
        x,
        y,
        z,
        dir.distance_m,
        0.0,
        0.0,
        dir.azimuth_deg,
        dir.elevation_deg,
    ];
}

/// Bounded plot coordinates followed by distance, right-positive azimuth and elevation.
pub(crate) fn readings(frame: &ResonanceFrame) -> [f32; 6] {
    let [x, y, z, distance, _, _, azimuth, elevation] = frame.values;
    let axis = |v: f32| {
        if v.is_finite() {
            v.clamp(-RANGE_M, RANGE_M)
        } else {
            0.
        }
    };
    // Display azimuth in [-180, 180] where positive is right (+X) and negative is left (-X)
    // for intuitive reading alongside the X/Y plot.
    let signed_az = if azimuth.is_finite() {
        let wrapped = azimuth.rem_euclid(360.0);
        if wrapped > 180.0 {
            360.0 - wrapped
        } else {
            -wrapped
        }
    } else {
        f32::NAN
    };

    [axis(x), axis(y), axis(z), distance, signed_az, elevation]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn preview_and_live_use_right_positive_angles_and_bounded_axes() {
        let mut frame = ResonanceFrame::default();
        for x in [-2., 2.] {
            at_rest(&mut frame, |key| if key == "x" { x } else { 0. });
            let [right, front, height, distance, az, el] = readings(&frame);
            assert_eq!([right, front, height], [x, 0., 0.]);
            assert!((distance - 2.).abs() < 1e-4 && el.abs() < 1e-4);
            assert!((az - x.signum() * 90.).abs() < 1e-4);
        }
        frame.values = [f32::NAN, 20., -20., 7., 0.9, 0.8, 315., 30.];
        assert_eq!(readings(&frame), [0., 10., -10., 7., 45., 30.]);
        frame.values[6] = f32::INFINITY;
        assert!(readings(&frame)[4].is_nan());
    }
}
