//! Coordinates and view controls shared by the desktop and touch timbre plots.

/// The current view angles and selected preset for the timbre map.
#[derive(Clone, Copy, Debug)]
pub(crate) struct TimbreView {
    pub azimuth: f32,
    pub elevation: f32,
    pub preset: Option<usize>,
}

/// Labels follow the same order as the projection angles on both platforms.
pub(crate) const VIEW_LABELS: [auris_i18n::Key; 4] = [
    auris_i18n::Key::TimbreMapView3d,
    auris_i18n::Key::TimbreMapViewTop,
    auris_i18n::Key::TimbreMapViewFront,
    auris_i18n::Key::TimbreMapViewSide,
];

/// Button labels and angular steps for both voice and instrument maps.
pub(crate) const TURNS: [(auris_i18n::Key, f32, f32); 4] = [
    (auris_i18n::Key::TimbreMapTurnLeft, -15., 0.),
    (auris_i18n::Key::TimbreMapTurnRight, 15., 0.),
    (auris_i18n::Key::TimbreMapTiltUp, 0., 15.),
    (auris_i18n::Key::TimbreMapTiltDown, 0., -15.),
];

/// View angles in the order of the controls: 3-D, top, front, side.
const VIEWS: [(f32, f32); 4] = [(-37.5, 30.), (0., 90.), (0., 0.), (90., 0.)];

impl Default for TimbreView {
    fn default() -> Self {
        let (azimuth, elevation) = VIEWS[0];
        Self {
            azimuth,
            elevation,
            preset: Some(0),
        }
    }
}

impl TimbreView {
    pub fn set_view(&mut self, preset: usize) {
        let preset = preset.min(VIEWS.len() - 1);
        (self.azimuth, self.elevation) = VIEWS[preset];
        self.preset = Some(preset);
    }

    pub fn turn(&mut self, azimuth: f32, elevation: f32) {
        self.azimuth = (self.azimuth + azimuth + 180.).rem_euclid(360.) - 180.;
        self.elevation = (self.elevation + elevation).clamp(-90., 90.);
        self.preset = None;
    }
}

pub(crate) fn plot_data(positions: &[[f64; 3]]) -> (Vec<[f32; 3]>, f32) {
    let points: Vec<_> = positions.iter().map(|p| p.map(|v| v as f32)).collect();
    let extent = points.iter().flatten().fold(1f32, |a, b| a.max(b.abs())) * 1.1;
    (points, extent)
}

// The touch renderer uses the same axes, box proportions and view as Atelier's desktop plot.
#[cfg(any(target_os = "android", test))]
pub(crate) struct Projection {
    azimuth: (f32, f32),
    elevation: (f32, f32),
    extent: f32,
    scale: f32,
    origin: [f32; 2],
}

#[cfg(any(target_os = "android", test))]
impl Projection {
    const Z_ASPECT: f32 = 0.75;
    const MARGIN: f32 = 44.;

    pub(crate) fn new(view: TimbreView, extent: f32, width: f32, height: f32) -> Self {
        let mut camera = Self {
            azimuth: view.azimuth.to_radians().sin_cos(),
            elevation: view.elevation.to_radians().sin_cos(),
            extent,
            scale: 1.,
            origin: [0.; 2],
        };
        let mut min = [f32::INFINITY; 2];
        let mut max = [f32::NEG_INFINITY; 2];
        for [x, y, _] in camera.corners().map(|corner| camera.view(corner)) {
            min[0] = min[0].min(x);
            min[1] = min[1].min(y);
            max[0] = max[0].max(x);
            max[1] = max[1].max(y);
        }
        // Keep the desktop margin on full plots. On short touch surfaces, leave
        // enough space for the dots without collapsing the entire projection.
        let margin = ((width.min(height) - 100.) / 3.).clamp(8., Self::MARGIN);
        camera.scale = ((width - 2. * margin).max(1.) / (max[0] - min[0]))
            .min((height - 2. * margin).max(1.) / (max[1] - min[1]));
        camera.origin = [
            width / 2. - (max[0] + min[0]) / 2. * camera.scale,
            height / 2. + (max[1] + min[1]) / 2. * camera.scale,
        ];
        camera
    }

    pub(crate) fn corners(&self) -> [[f32; 3]; 8] {
        std::array::from_fn(|i| {
            std::array::from_fn(|axis| {
                if i & (1 << axis) == 0 {
                    -self.extent
                } else {
                    self.extent
                }
            })
        })
    }

    fn view(&self, [x, y, z]: [f32; 3]) -> [f32; 3] {
        let [x, y, z] = [
            x / self.extent,
            y / self.extent,
            z / self.extent * Self::Z_ASPECT,
        ];
        let (sin_a, cos_a) = self.azimuth;
        let (sin_e, cos_e) = self.elevation;
        let away = -x * sin_a + y * cos_a;
        [
            x * cos_a + y * sin_a,
            z * cos_e + away * sin_e,
            away * cos_e - z * sin_e,
        ]
    }

    /// Keep the chosen point at the center as the touch camera rotates.
    pub(crate) fn focused(mut self, focus: Option<[f32; 3]>) -> Self {
        if let Some(at) = focus {
            let [x, y, _] = self.view(at);
            self.scale *= 3.;
            self.origin[0] -= x * self.scale;
            self.origin[1] += y * self.scale;
        }
        self
    }

    pub(crate) fn project(&self, at: [f32; 3]) -> [f32; 3] {
        let [x, y, depth] = self.view(at);
        [
            self.origin[0] + x * self.scale,
            self.origin[1] - y * self.scale,
            depth,
        ]
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use atelier::plot::{Plot3d, ViewPreset};
    use gpui::{Bounds, point, px, size};

    #[test]
    fn zoom_centers_the_selected_sound_and_preserves_depth() {
        let mut view = TimbreView::default();
        let anchor = [0.45, -0.38, 0.15];
        for preset in 0..VIEW_LABELS.len() {
            view.set_view(preset);
            let base = Projection::new(view, 1.1, 360., 300.);
            let before = base.project(anchor);
            let near = base.project([0.48, -0.35, 0.18]);
            let zoom = base.focused(Some(anchor));
            let at = zoom.project(anchor);
            let next = zoom.project([0.48, -0.35, 0.18]);
            assert!((at[0] - 180.).abs() < 0.001 && (at[1] - 150.).abs() < 0.001);
            assert_eq!(before[2], at[2]);
            for axis in 0..2 {
                assert!((next[axis] - at[axis] - 3. * (near[axis] - before[axis])).abs() < 0.001);
            }
        }
    }

    #[test]
    fn turn_buttons_leave_presets_and_respect_the_camera_limits() {
        for ((_, dx, dy), expected) in
            TURNS
                .into_iter()
                .zip([(-15., 0.), (15., 0.), (0., 15.), (0., -15.)])
        {
            let mut view = TimbreView::default();
            view.set_view(2);
            view.turn(dx, dy);
            assert_eq!((view.azimuth, view.elevation), expected);
            assert_eq!(view.preset, None);
            for _ in 1..24 {
                view.turn(dx, dy);
            }
            assert_eq!(view.azimuth, 0.);
            assert_eq!(view.elevation, expected.1 * 6.);
            view.set_view(0);
            assert_eq!(view.preset, Some(0));
        }
    }

    #[test]
    fn compact_touch_projection_keeps_markers_visible_and_separated() {
        for (width, height) in [(600., 92.), (110., 260.), (600., 120.)] {
            for index in 0..4 {
                let mut view = TimbreView::default();
                view.set_view(index);
                let projection = Projection::new(view, 1.1, width, height);
                let mut span = 0.0_f32;
                for [x, y, _] in projection.corners().map(|p| projection.project(p)) {
                    assert!((7.9..=width - 7.9).contains(&x));
                    assert!((7.9..=height - 7.9).contains(&y));
                    span = span
                        .max((x - width / 2.).abs())
                        .max((y - height / 2.).abs());
                }
                assert!(span * 2. >= width.min(height) * 0.75);
            }
        }
    }

    #[test]
    fn touch_projection_agrees_with_desktop_plots() {
        let bounds = Bounds::new(point(px(0.), px(0.)), size(px(320.), px(246.)));
        for (index, preset) in [
            ViewPreset::Oblique,
            ViewPreset::Top,
            ViewPreset::Front,
            ViewPreset::Side,
        ]
        .into_iter()
        .enumerate()
        {
            let mut view = TimbreView::default();
            view.set_view(index);
            assert_eq!((view.azimuth, view.elevation), preset.angles());
            let (a, e) = preset.angles();
            let desktop = Plot3d::new()
                .x_range(-1.1, 1.1)
                .y_range(-1.1, 1.1)
                .z_range(-1.1, 1.1)
                .view(a, e);
            let touch = Projection::new(view, 1.1, 320., 246.);
            for at in [[0.1, -0.6, 0.2], [1.1, -1.1, 0.9]] {
                let (position, depth) = desktop.project(bounds, at);
                for (touch, desktop) in touch.project(at).into_iter().zip([
                    f32::from(position.x),
                    f32::from(position.y),
                    depth,
                ]) {
                    assert!(
                        (touch - desktop).abs() < 1e-4,
                        "{preset:?} {at:?}: {touch} != {desktop}"
                    );
                }
            }
        }
    }
}
