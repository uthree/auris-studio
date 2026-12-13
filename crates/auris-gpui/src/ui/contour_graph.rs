//! Shared drawing and point constraints for normalized long-note volume curves.
#[cfg(target_os = "android")]
use crate::gpui;
use auris_i18n::Key;
use auris_session::prelude::*;
use gpui::{Bounds, Corners, Hsla, Pixels, Point, Window, fill, point, px, size};

pub(super) fn preset_key(preset: VolumeContourPreset) -> Key {
    match preset {
        VolumeContourPreset::Bowed => Key::VolumeContourBowed,
        VolumeContourPreset::Swell => Key::VolumeContourSwell,
        VolumeContourPreset::Crescendo => Key::VolumeContourCrescendo,
        VolumeContourPreset::Decrescendo => Key::VolumeContourDecrescendo,
        VolumeContourPreset::SoftAttack => Key::VolumeContourSoftAttack,
        VolumeContourPreset::Flat => Key::VolumeContourFlat,
    }
}

fn location(bounds: Bounds<Pixels>, p: CurvePoint) -> Point<Pixels> {
    point(
        bounds.left() + bounds.size.width * (p.at.raw() as f32 / VolumeContour::END.raw() as f32),
        bounds.bottom() - bounds.size.height * p.value,
    )
}

pub(super) fn point_at(bounds: Bounds<Pixels>, position: Point<Pixels>) -> CurvePoint {
    let x = (f32::from(position.x - bounds.left()) / f32::from(bounds.size.width).max(1.0))
        .clamp(0.0, 1.0);
    let y = (f32::from(bounds.bottom() - position.y) / f32::from(bounds.size.height).max(1.0))
        .clamp(0.0, 1.0);
    CurvePoint {
        at: Ticks((x * VolumeContour::END.raw() as f32).round() as i64),
        value: y,
    }
}

pub(super) fn nearest(
    points: &[CurvePoint],
    bounds: Bounds<Pixels>,
    position: Point<Pixels>,
    radius: f32,
) -> Option<usize> {
    points
        .iter()
        .enumerate()
        .filter_map(|(i, p)| {
            let at = location(bounds, *p);
            let distance =
                f32::from(at.x - position.x).powi(2) + f32::from(at.y - position.y).powi(2);
            (distance <= radius * radius).then_some((i, distance))
        })
        .min_by(|a, b| a.1.total_cmp(&b.1))
        .map(|(i, _)| i)
}

pub(super) fn move_point(
    points: &mut [CurvePoint],
    index: usize,
    bounds: Bounds<Pixels>,
    position: Point<Pixels>,
) {
    let mut point = point_at(bounds, position);
    point.at = if index == 0 || index + 1 == points.len() {
        points[index].at
    } else {
        point.at.clamp(
            points[index - 1].at + Ticks(1),
            points[index + 1].at - Ticks(1),
        )
    };
    points[index] = point;
}

pub(super) struct Colors {
    pub grid: Hsla,
    pub accent: Hsla,
    pub active: Hsla,
}

pub(super) fn paint(
    window: &mut Window,
    area: Bounds<Pixels>,
    contour: &VolumeContour,
    active: Option<usize>,
    colors: Colors,
    radius: f32,
) {
    use super::graph_paint::polyline;
    for fraction in [0., 0.25, 0.5, 0.75, 1.] {
        let x = area.left() + area.size.width * fraction;
        let y = area.top() + area.size.height * fraction;
        window.paint_quad(fill(
            Bounds::new(point(x, area.top()), size(px(1.), area.size.height)),
            colors.grid,
        ));
        window.paint_quad(fill(
            Bounds::new(point(area.left(), y), size(area.size.width, px(1.))),
            colors.grid,
        ));
    }
    let points: Vec<_> = contour
        .points()
        .iter()
        .map(|p| location(area, *p))
        .collect();
    polyline(window, &points, px(2.), colors.accent);
    let r = px(radius);
    for (i, at) in points.into_iter().enumerate() {
        let color = if active == Some(i) {
            colors.active
        } else {
            colors.accent
        };
        window.paint_quad(
            fill(Bounds::new(at - point(r, r), size(r * 2., r * 2.)), color)
                .corner_radii(Corners::all(px(2.))),
        );
    }
}
