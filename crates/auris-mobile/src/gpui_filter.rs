//! Touch layout for the desktop filter response, including pending slider changes.
use super::{
    filter_plot::{self, DB, HZ},
    graph_paint::{area_under, polyline},
    palette, ui_language,
};
use crate::gpui::{Div, Hsla, canvas, div, point, prelude::*, px, rgb};
use auris_i18n::Key;
use auris_session::{
    ResonanceFrame,
    prelude::{ParamDescriptor, ParamId, ParamTarget},
};

pub(super) fn graph(
    parameters: &[(ParamDescriptor, f32)],
    rate: f64,
    live: Option<&ResonanceFrame>,
    target: impl Fn(ParamId) -> ParamTarget,
    preview: Option<(ParamTarget, f32)>,
) -> Option<Div> {
    let live = live.filter(|frame| frame.kind == auris_session::ResonanceKind::Filter);
    let mut resting = ResonanceFrame::default();
    let frame = live.filter(|_| preview.is_none()).unwrap_or_else(|| {
        let frame = &mut resting;
        filter_plot::response(frame, rate, |key| {
            parameters
                .iter()
                .find(|(d, _)| d.key == key)
                .map_or(0., |(d, stored)| {
                    preview
                        .filter(|(active, _)| *active == target(d.id))
                        .map_or(*stored, |(_, value)| value)
                })
        });
        &*frame
    });
    let cutoff = frame.values[0];
    let curve = &frame.curve[..frame.curve_len];
    let [_, db] = *filter_plot::at_cutoff(curve, cutoff)?;
    let response = db.max(-84.) - frame.values[4];
    let t = |key: Key| key.get(ui_language());
    let samples = curve.to_vec();
    Some(
        div()
            .flex()
            .flex_col()
            .flex_none()
            .gap(px(4.))
            .child(t(Key::EffectFilterGraph))
            .child(format!(
                "{} {}   {} {response:+.1} dB",
                t(Key::SynthCutoff),
                super::frequency::hertz_text(cutoff),
                t(Key::EffectAtCutoff)
            ))
            .child(
                div()
                    .w_full()
                    .h(px(132.))
                    .flex_none()
                    .bg(rgb(palette().sunken))
                    .child(
                        canvas(
                            |_, _, _| {},
                            move |area, _, window, _| {
                                let accent: Hsla = rgb(palette().accent).into();
                                let x = |hz: f32| {
                                    area.origin.x
                                        + area.size.width
                                            * ((hz / HZ.0).ln() / (HZ.1 / HZ.0).ln()).clamp(0., 1.)
                                };
                                let y = |db: f32| {
                                    area.origin.y
                                        + area.size.height
                                            * ((DB.1 - db) / (DB.1 - DB.0)).clamp(0., 1.)
                                };
                                let points: Vec<_> = samples
                                    .iter()
                                    .filter(|[hz, v]| *hz > 0. && hz.is_finite() && v.is_finite())
                                    .map(|[hz, v]| point(x(*hz), y(*v)))
                                    .collect();
                                for level in [-36., -24., -12., 0., 12.] {
                                    polyline(
                                        window,
                                        &[point(x(HZ.0), y(level)), point(x(HZ.1), y(level))],
                                        px(1.),
                                        accent.opacity(if level == 0. { 0.65 } else { 0.2 }),
                                    );
                                }
                                for hz in [200., 2000., cutoff] {
                                    polyline(
                                        window,
                                        &[point(x(hz), y(DB.0)), point(x(hz), y(DB.1))],
                                        px(1.),
                                        accent.opacity(if hz == cutoff { 0.85 } else { 0.2 }),
                                    );
                                }
                                area_under(window, &points, y(DB.0), accent.opacity(0.15));
                                polyline(window, &points, px(2.), accent);
                                polyline(
                                    window,
                                    &[
                                        point(x(cutoff) - px(3.), y(db)),
                                        point(x(cutoff) + px(3.), y(db)),
                                    ],
                                    px(6.),
                                    accent,
                                );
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
            .children(live.map(history)),
    )
}

fn history(frame: &ResonanceFrame) -> Div {
    use auris_session::RESONANCE_HISTORY_SECONDS as SECONDS;
    let lines = [1, 0].map(|reading| filter_plot::history(frame, reading).collect::<Vec<_>>());
    let t = |key: Key| key.get(ui_language());
    let colors = [palette().muted, palette().accent];
    div()
        .flex()
        .flex_col()
        .gap(px(4.))
        .flex_none()
        .child(t(Key::EffectCutoffGraph))
        .child(
            div().flex().flex_wrap().gap(px(8.)).children(
                [Key::SynthCutoffSet, Key::SynthCutoff]
                    .into_iter()
                    .zip(colors)
                    .map(|(key, color)| div().text_color(rgb(color)).child(t(key))),
            ),
        )
        .child(
            div()
                .w_full()
                .h(px(104.))
                .flex_none()
                .bg(rgb(palette().sunken))
                .child(
                    canvas(
                        |_, _, _| {},
                        move |area, _, window, _| {
                            let x = |time: f32| {
                                area.origin.x
                                    + area.size.width * (1. + time / SECONDS).clamp(0., 1.)
                            };
                            let y = |hz: f32| {
                                area.origin.y
                                    + area.size.height
                                        * ((HZ.1 / hz).ln() / (HZ.1 / HZ.0).ln()).clamp(0., 1.)
                            };
                            let ink: Hsla = rgb(colors[0]).into();
                            for hz in [200., 2000.] {
                                polyline(
                                    window,
                                    &[point(x(-SECONDS), y(hz)), point(x(0.), y(hz))],
                                    px(1.),
                                    ink.opacity(0.3),
                                );
                            }
                            for (line, color) in lines.iter().zip(colors) {
                                let points: Vec<_> = line
                                    .iter()
                                    .map(|&(time, hz)| point(x(time), y(hz)))
                                    .collect();
                                if points.len() > 1 {
                                    polyline(window, &points, px(2.), rgb(color).into());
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
                .child(format!("-{SECONDS} s"))
                .child("0 s"),
        )
}
