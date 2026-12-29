//! Orthographic projection for a touch-controlled resonant sheet.
type Pair = (f32, f32);
pub(super) fn drag(orbit: Pair, last: Pair, p: Pair) -> Pair {
    (
        (orbit.0 + (p.0 - last.0)).rem_euclid(360.),
        (orbit.1 + (p.1 - last.1)).clamp(-85., 85.),
    )
}
pub(super) fn projection(orbit: Pair, aspect: f32) -> (f32, impl Fn(f32, f32, f32) -> Pair + Copy) {
    let (s, c) = orbit.0.to_radians().sin_cos();
    let (tilt, up) = orbit.1.to_radians().sin_cos();
    let project = move |x: f32, y: f32, z: f32| {
        let (x, y) = ((x - 0.5) * aspect, y - 0.5);
        (x * c - y * s, (x * s + y * c) * tilt + z * 0.38 * up)
    };
    let scale = (aspect.hypot(1.) * 0.5).hypot(0.38) * 1.04;

    (scale, project)
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn turning_past_zero_is_continuous_and_tilt_stops_before_inversion() {
        let a = drag((359., 30.), (20., 0.), (21., 0.));
        assert_eq!(a, (0., 30.));
        assert_eq!(drag(a, (0., 0.), (0., 500.)).1, 85.);
        assert_eq!(drag(a, (0., 500.), (0., 0.)).1, -85.);
        let (_, p) = projection(a, 2.);
        let (_, q) = projection((360., 30.), 2.);
        let (x, y) = p(1., 1., 0.);
        let (u, v) = q(1., 1., 0.);
        assert!((x - u).abs() + (y - v).abs() < 1e-5);
    }
    #[test]
    fn every_corner_and_pickup_fits_at_full_swing() {
        for aspect in [1., 1.25, 1.6, 1.7, 2., 2.2] {
            for yaw in (0..360).step_by(10) {
                for tilt in (-85..=85).step_by(5) {
                    let (scale, p) = projection((yaw as f32, tilt as f32), aspect);
                    for x in [0., 1.] {
                        for y in [0., 1.] {
                            for z in [-1., 0., 1.] {
                                let (u, v) = p(x, y, z);
                                assert!(u.abs() <= scale && v.abs() <= scale);
                            }
                        }
                    }
                }
            }
        }
    }
}
