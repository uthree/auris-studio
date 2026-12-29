//! Touch layout for the gain effect's stereo field and correlation meters.
use super::{graph_paint::polyline, numbers::number, palette, stereo_field, ui_language};
use crate::{
    editor::transfer::SILENT_DB,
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
        stereo_field::at_rest(&mut resting, |key| {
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
    let measured = live.unwrap_or(settings);
    let field = stereo_field::field(settings, measured);
    let [gain, pan, width, _, _, _, left, right] = settings.values;
    let [_, _, _, _, before, after, ..] = measured.values;
    let t = |key: Key| key.get(ui_language());
    let side = |share| stereo_field::side(gain, share, SILENT_DB).map(|db| format!("{db} dB"));
    let labels = [
        (Key::EffectGainLeft, side(left)),
        (Key::EffectGainRight, side(right)),
        (Key::Pan, stereo_field::pan_text(pan)),
        (
            Key::SynthWidth,
            width
                .is_finite()
                .then(|| format!("{} %", number(width * 100., 0))),
        ),
    ];
    let input = palette().muted;
    let output = palette().accent;
    let arms = [palette().text, palette().warning];
    div()
        .flex()
        .flex_col()
        .flex_none()
        .gap(px(5.))
        .child(
            div()
                .flex()
                .flex_wrap()
                .gap(px(8.))
                .children(labels.map(|(key, value)| {
                    div().child(format!(
                        "{} {}",
                        t(key),
                        value.unwrap_or_else(|| "–".into())
                    ))
                })),
        )
        .child(t(Key::EffectField))
        .child(
            div().flex().flex_wrap().gap(px(8.)).children(
                [
                    (Key::ResonanceInput, input),
                    (Key::EffectOutput, output),
                    (Key::VisualizerSpectrumLeft, arms[0]),
                    (Key::VisualizerSpectrumRight, arms[1]),
                ]
                .map(|(key, color)| div().text_color(rgb(color)).child(t(key))),
            ),
        )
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
                            let radius = area.size.width.min(area.size.height) / 2.1;
                            let origin =
                                area.origin + point(area.size.width / 2., area.size.height / 2.);
                            let at = |(x, y): (f32, f32)| origin + point(radius * x, radius * (-y));
                            let grid: Hsla = rgb(input).into();
                            for (x, y) in [(1., 0.), (0., 1.), (1., 1.), (1., -1.)] {
                                polyline(
                                    window,
                                    &[at((-x, -y)), at((x, y))],
                                    px(1.),
                                    grid.opacity(0.3),
                                );
                            }
                            for (cloud, color, r) in
                                [(&field.before, input, 1.), (&field.after, output, 1.4)]
                            {
                                let r = px(r);
                                for &(x, y) in cloud {
                                    if !x.is_finite() || !y.is_finite() {
                                        continue;
                                    }
                                    window.paint_quad(
                                        fill(
                                            Bounds::new(
                                                at((x, y)) - point(r, r),
                                                size(r * 2., r * 2.),
                                            ),
                                            rgb(color),
                                        )
                                        .corner_radii(Corners::all(r)),
                                    );
                                }
                            }
                            for (arm, color) in field.arms.into_iter().zip(arms) {
                                let end = at(arm);
                                polyline(window, &[origin, end], px(1.5), rgb(color).into());
                                window.paint_quad(
                                    fill(
                                        Bounds::new(
                                            end - point(px(3.), px(3.)),
                                            size(px(6.), px(6.)),
                                        ),
                                        rgb(color),
                                    )
                                    .corner_radii(Corners::all(px(3.))),
                                );
                            }
                        },
                    )
                    .size_full(),
                ),
        )
        .child(t(Key::EffectLikeness))
        .child(meter(t(Key::ResonanceInput), before, input))
        .child(meter(
            t(Key::EffectOutput),
            after,
            if stereo_field::warn(after) {
                palette().warning
            } else {
                output
            },
        ))
        .child(
            div()
                .flex()
                .justify_between()
                .children(["−1", "0", "+1"].map(|label| div().child(label))),
        )
}

fn meter(label: &'static str, value: f32, color: u32) -> Div {
    let value = if value.is_finite() {
        value.clamp(-1., 1.)
    } else {
        0.
    };
    div()
        .flex()
        .flex_col()
        .flex_none()
        .child(format!("{label}  {}", number(value, 2)))
        .child(
            div().w_full().h(px(12.)).bg(rgb(palette().sunken)).child(
                canvas(
                    |_, _, _| {},
                    move |area, _, window, _| {
                        let mid = area.origin.x + area.size.width / 2.;
                        let width = area.size.width * value.abs() / 2.;
                        let start = if value < 0. { mid - width } else { mid };
                        if width > px(0.) {
                            window.paint_quad(fill(
                                Bounds::new(
                                    point(start, area.origin.y),
                                    size(width, area.size.height),
                                ),
                                rgb(color),
                            ));
                        }
                        window.paint_quad(fill(
                            Bounds::new(point(mid, area.origin.y), size(px(1.), area.size.height)),
                            rgb(palette().text),
                        ));
                    },
                )
                .size_full(),
            ),
        )
}
