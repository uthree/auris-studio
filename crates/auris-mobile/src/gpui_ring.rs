//! Stacked carrier and sideband plots for the touch effect editor.
use super::{
    frequency::hertz_text,
    graph_paint::polyline,
    palette,
    ring::{self, HZ},
    ui_language,
};
use crate::gpui::{Div, Hsla, canvas, div, point, prelude::*, px, rgb};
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
    let live = live.filter(|f| f.kind == ResonanceKind::Carrier);
    let mut resting = ResonanceFrame::default();
    let frame = live.filter(|_| preview.is_none()).unwrap_or_else(|| {
        ring::preview(&mut resting, |key| {
            parameters
                .iter()
                .find(|(d, _)| d.key == key)
                .map_or(0., |(d, value)| {
                    preview
                        .filter(|(active, _)| *active == target(d.id))
                        .map_or(*value, |(_, v)| v)
                })
        });
        if let Some(f) = live {
            resting.values[4] = f.values[4];
        }
        &resting
    });
    let [carrier, phase, factor, ..] = frame.values;
    let bands = ring::bands(frame);
    let cycle = frame.curve[..frame.curve_len.min(frame.curve.len())].to_vec();
    let t = |key: Key| key.get(ui_language());
    let readings = [
        (Key::SynthCarrier, Some(carrier)),
        (Key::EffectHeard, bands.map(|b| b.heard)),
        (Key::EffectDifference, bands.map(|b| b.sidebands[0])),
        (Key::EffectSum, bands.map(|b| b.sidebands[1])),
    ];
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
                .children(readings.map(|(key, hz)| {
                    let value = hz
                        .filter(|hz| hz.is_finite() && *hz > 0.)
                        .map_or_else(|| "–".into(), hertz_text);
                    div().child(format!("{} {value}", t(key)))
                })),
        )
        .child(t(Key::EffectMultiplier))
        .child(
            div()
                .w_full()
                .h(px(112.))
                .flex_none()
                .bg(rgb(palette().sunken))
                .child(
                    canvas(
                        |_, _, _| {},
                        move |area, _, window, _| {
                            let accent: Hsla = rgb(palette().accent).into();
                            let muted: Hsla = rgb(palette().muted).into();
                            let x = |v: f32| area.origin.x + area.size.width * v.clamp(0., 1.);
                            let y = |v: f32| {
                                area.origin.y
                                    + px(3.)
                                    + (area.size.height - px(6.)) * ((1. - v) * 0.5).clamp(0., 1.)
                            };
                            for level in [-1., -0.5, 0., 0.5, 1.] {
                                polyline(
                                    window,
                                    &[point(x(0.), y(level)), point(x(1.), y(level))],
                                    px(1.),
                                    muted.opacity(if level == 0. { 0.6 } else { 0.2 }),
                                );
                            }
                            let points: Vec<_> = cycle
                                .iter()
                                .filter(|p| p.iter().all(|v| v.is_finite()))
                                .map(|p| point(x(p[0]), y(p[1])))
                                .collect();
                            polyline(window, &points, px(2.), accent);
                            if phase.is_finite() && factor.is_finite() {
                                let at = x(phase);
                                polyline(
                                    window,
                                    &[point(at - px(3.), y(factor)), point(at + px(3.), y(factor))],
                                    px(6.),
                                    rgb(palette().warning).into(),
                                );
                            }
                        },
                    )
                    .size_full(),
                ),
        )
        .child(
            div()
                .flex()
                .justify_between()
                .children(["0°", "90°", "180°", "270°", "360°"].map(|s| div().child(s))),
        )
        .child(t(Key::EffectSidebands))
        .child(
            div().flex().flex_wrap().gap(px(8.)).children(
                [
                    (Key::SynthCarrier, palette().warning),
                    (Key::ResonanceInput, palette().muted),
                    (Key::EffectOutput, palette().accent),
                ]
                .map(|(key, color)| div().text_color(rgb(color)).child(t(key))),
            ),
        )
        .child(
            div()
                .w_full()
                .h(px(112.))
                .flex_none()
                .bg(rgb(palette().sunken))
                .child(
                    canvas(
                        |_, _, _| {},
                        move |area, _, window, _| {
                            let x = |hz: f32| {
                                area.origin.x
                                    + area.size.width * ((hz / HZ.0).ln() / (HZ.1 / HZ.0).ln())
                            };
                            let y = |v: f32| area.origin.y + area.size.height * (1. - v / 1.5);
                            let mut stem = |hz: f32, v: f32, width: f32, color: Hsla| {
                                if (HZ.0..=HZ.1).contains(&hz) && v.is_finite() && v > 0. {
                                    polyline(
                                        window,
                                        &[point(x(hz), y(0.)), point(x(hz), y(v))],
                                        px(width),
                                        color,
                                    );
                                }
                            };
                            let muted: Hsla = rgb(palette().muted).into();
                            let accent: Hsla = rgb(palette().accent).into();
                            for hz in [200., 2000.] {
                                stem(hz, 1.5, 1., muted.opacity(0.25));
                            }
                            stem(carrier, 1.5, 1.5, rgb(palette().warning).into());
                            if let Some(b) = bands {
                                stem(b.heard, 1., 6., muted);
                                stem(b.heard, b.dry, 3., accent);
                                for hz in b.sidebands {
                                    stem(hz, b.wet, 3., accent);
                                }
                            }
                        },
                    )
                    .size_full(),
                ),
        )
        .child(
            div()
                .flex()
                .justify_between()
                .children(["20 Hz", "200 Hz", "2 kHz", "20 kHz"].map(|s| div().child(s))),
        )
}
