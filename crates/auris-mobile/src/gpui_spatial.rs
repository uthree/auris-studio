//! Touch layout for the spatializer position and height.
use super::{graph_paint::polyline, numbers::number, palette, ui_language};
use crate::{
    effect_picture::spatial_position,
    gpui::{Bounds, Corners, Div, Hsla, canvas, div, fill, point, prelude::*, px, rgb, size},
};
use auris_i18n::Key;
use auris_session::{
    ResonanceFrame, ResonanceKind,
    prelude::{ParamDescriptor, ParamId, ParamTarget},
};

pub(super) fn graph(
    parameters: &[(ParamDescriptor, f32)],
    live: Option<&ResonanceFrame>,
    target: impl Fn(ParamId) -> ParamTarget,
    preview: Option<(ParamTarget, f32)>,
) -> Div {
    let live = live.filter(|f| f.kind == ResonanceKind::Stereo);
    let mut resting = ResonanceFrame::default();
    let settings = live.filter(|_| preview.is_none()).unwrap_or_else(|| {
        spatial_position::at_rest(&mut resting, |key| {
            parameters
                .iter()
                .find(|(d, _)| d.key == key)
                .map_or(0., |(d, value)| {
                    preview
                        .filter(|(active, _)| *active == target(d.id))
                        .map_or(*value, |(_, v)| v)
                })
        });
        &resting
    });

    let [x, y, z, distance, azimuth, elevation] = spatial_position::readings(settings);
    let t = |key: Key| key.get(ui_language());
    let labels = [
        (Key::EffectSpatialDistance, distance, 2, "m"),
        (Key::EffectSpatialAzimuth, azimuth, 0, "°"),
        (Key::EffectSpatialElevation, elevation, 0, "°"),
        (Key::EffectSpatialHeight, z, 2, "m"),
    ];
    let accent: Hsla = rgb(palette().accent).into();
    let grid: Hsla = rgb(palette().muted).into();
    let listener: Hsla = rgb(palette().text).into();
    div()
        .flex()
        .flex_col()
        .flex_none()
        .gap(px(5.))
        .child(div().flex().flex_wrap().gap(px(8.)).children(labels.map(
            |(key, v, digits, unit)| {
                let value = if v.is_finite() {
                    format!("{} {unit}", number(v, digits))
                } else {
                    "–".into()
                };
                div().child(format!("{} {value}", t(key)))
            },
        )))
        .child(t(Key::EffectSpatialTopDown))
        .child(
            div()
                .w_full()
                .h(px(180.))
                .flex_none()
                .bg(rgb(palette().sunken))
                .child(
                    canvas(
                        |_, _, _| {},
                        move |area, _, window, _| {
                            let w = area.size.width;
                            let h = area.size.height;
                            let radius = (w * 0.75).min(h) / 2.2;
                            let origin = area.origin + point(w * 0.375, h / 2.);
                            let at = |x: f32, y: f32| origin + point(radius * x, radius * (-y));
                            let gauge = area.origin + point(w * 0.875, h / 2.);
                            for ends in [
                                [at(-1., 0.), at(1., 0.)],
                                [at(0., -1.), at(0., 1.)],
                                [gauge - point(px(0.), radius), gauge + point(px(0.), radius)],
                                [
                                    gauge - point(w * 0.08, px(0.)),
                                    gauge + point(w * 0.08, px(0.)),
                                ],
                            ] {
                                polyline(window, &ends, px(1.), grid.opacity(0.5));
                            }
                            let range = spatial_position::RANGE_M;
                            let source = at(x / range, y / range);
                            let height = gauge - point(px(0.), radius * (z / range));
                            if origin != source {
                                polyline(window, &[origin, source], px(2.), accent);
                            }
                            if height != gauge {
                                polyline(window, &[gauge, height], px(6.), accent);
                            }
                            for (center, r, color) in [
                                (source, px(5.), accent),
                                (origin, px(3.), listener),
                                (height, px(4.), accent),
                            ] {
                                window.paint_quad(
                                    fill(
                                        Bounds::new(center - point(r, r), size(r * 2., r * 2.)),
                                        color,
                                    )
                                    .corner_radii(Corners::all(r)),
                                );
                            }
                        },
                    )
                    .size_full(),
                ),
        )
}
