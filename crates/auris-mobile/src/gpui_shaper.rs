//! Touch layout for the shared distortion and guitar amplifier plots.
use super::{
    graph_paint::{area_under, polyline},
    palette, ui_language,
};
use crate::{
    editor::shaper::{self, HARMONIC_FLOOR_DB, HARMONICS, Shaper},
    gpui::{Div, Hsla, canvas, div, point, prelude::*, px, rgb},
};
use auris_i18n::Key;
use auris_session::{
    RESONANCE_HIGH_HZ, RESONANCE_LOW_HZ, ResonanceFrame, ResonanceKind,
    prelude::{ParamDescriptor, ParamId, ParamTarget, guitar_amp_response_db},
    response_hz,
};

pub(super) fn graph(
    kind: Shaper,
    parameters: &[(ParamDescriptor, f32)],
    rate: f64,
    live: Option<&ResonanceFrame>,
    target: impl Fn(ParamId) -> ParamTarget,
    preview: Option<(ParamTarget, f32)>,
) -> Div {
    let live = live.filter(|f| f.kind == ResonanceKind::Shaper);
    let mut resting = ResonanceFrame::default();
    let frame = live.filter(|_| preview.is_none()).unwrap_or_else(|| {
        kind.preview(&mut resting, rate, |key| {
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
    let samples = live.map_or(&[][..], |f| &f.trace[..f.trace_len.min(f.trace.len())]);
    let peak = shaper::peak(samples);
    let curve = &frame.curve[..frame.curve_len.min(frame.curve.len())];
    let (bars, ratio) = shaper::spectrum(curve, peak);
    let t = |key: Key| key.get(ui_language());
    let amp = kind == Shaper::Amp;
    let heard = peak.map_or_else(|| "—".to_owned(), |p| format!("{:.1} dB", 20. * p.log10()));
    let added = ratio.map_or_else(|| "—".to_owned(), |r| format!("{:.1} %", 100. * r));
    let mut panel = div()
        .flex()
        .flex_col()
        .flex_none()
        .gap(px(5.))
        .child(format!(
            "{} {heard}   {} {added}",
            t(Key::EffectPeak),
            t(Key::EffectAdded)
        ))
        .child(t(if amp {
            Key::EffectPreampGraph
        } else {
            Key::EffectShaperGraph
        }))
        .child(plot(Plot::Shape(curve.to_vec(), samples.to_vec(), peak)))
        .child(t(Key::EffectHarmonicsGraph))
        .child(plot(Plot::Bars(bars.collect())))
        .child(div().flex().children(
            (1..=HARMONICS).map(|i| div().flex_1().flex().justify_center().child(i.to_string())),
        ));
    if amp {
        let [_, bass, mid, treble, cabinet, ..] = frame.values;
        let knobs = (cabinet >= 0.5)
            .then(|| guitar_amp_response_db(bass, mid, treble, 0., 48000.).to_vec());
        panel = panel.child(t(Key::EffectToneGraph));
        if knobs.is_some() {
            panel = panel.child(
                div()
                    .flex()
                    .flex_wrap()
                    .gap(px(8.))
                    .child(
                        div()
                            .text_color(rgb(palette().muted))
                            .child(t(Key::EffectToneKnobs)),
                    )
                    .child(
                        div()
                            .text_color(rgb(palette().accent))
                            .child(t(Key::EffectWholeAmp)),
                    ),
            );
        }
        panel = panel
            .child(plot(Plot::Tone(frame.response.to_vec(), knobs)))
            .child(
                div()
                    .flex()
                    .justify_between()
                    .child(format!("{RESONANCE_LOW_HZ} Hz"))
                    .child(format!("{} kHz", RESONANCE_HIGH_HZ / 1000.)),
            );
    }
    panel
}

enum Plot {
    Shape(Vec<[f32; 2]>, Vec<[f32; 2]>, Option<f32>),
    Bars(Vec<(f32, f32)>),
    Tone(Vec<f32>, Option<Vec<f32>>),
}

fn plot(data: Plot) -> Div {
    div()
        .w_full()
        .h(px(128.))
        .flex_none()
        .bg(rgb(palette().sunken))
        .child(
            canvas(
                |_, _, _| {},
                move |area, _, window, _| {
                    let accent: Hsla = rgb(palette().accent).into();
                    let muted: Hsla = rgb(palette().muted).into();
                    let x = |v: f32| area.origin.x + area.size.width * v.clamp(0., 1.);
                    let y = |v: f32| area.origin.y + area.size.height * (1. - v.clamp(0., 1.));
                    match &data {
                        Plot::Shape(curve, samples, peak) => {
                            let at = |[a, b]: [f32; 2]| point(x((a + 1.) * 0.5), y((b + 1.) * 0.5));
                            let finite = |p: &&[f32; 2]| p[0].is_finite() && p[1].is_finite();
                            polyline(
                                window,
                                &[at([-1., -1.]), at([1., 1.])],
                                px(1.),
                                muted.opacity(0.5),
                            );
                            let points: Vec<_> =
                                curve.iter().filter(finite).copied().map(at).collect();
                            polyline(
                                window,
                                &points,
                                px(2.),
                                if peak.is_some() {
                                    accent.opacity(0.4)
                                } else {
                                    accent
                                },
                            );
                            if let Some(reach) = peak {
                                let active: Vec<_> = curve
                                    .iter()
                                    .filter(finite)
                                    .filter(|p| p[0].abs() <= *reach)
                                    .copied()
                                    .map(at)
                                    .collect();
                                if active.len() > 1 {
                                    polyline(window, &active, px(2.), accent);
                                }
                            }
                            let ink: Hsla = rgb(palette().text).into();
                            for p in samples.iter().filter(finite).copied().map(at) {
                                polyline(
                                    window,
                                    &[p, point(p.x + px(1.5), p.y)],
                                    px(1.5),
                                    ink.opacity(0.6),
                                );
                            }
                        }
                        Plot::Bars(bars) => {
                            let level =
                                |db: f32| y((db - HARMONIC_FLOOR_DB) / (12. - HARMONIC_FLOOR_DB));
                            for db in [-60., -48., -36., -24., -12., 0.] {
                                polyline(
                                    window,
                                    &[point(x(0.), level(db)), point(x(1.), level(db))],
                                    px(1.),
                                    muted.opacity(0.25),
                                );
                            }
                            for &(n, db) in bars {
                                let at = x((n - 0.5) / HARMONICS as f32);
                                polyline(
                                    window,
                                    &[point(at, y(0.)), point(at, level(db))],
                                    px(4.),
                                    if n == 1. { muted } else { accent },
                                );
                            }
                        }
                        Plot::Tone(all, knobs) => {
                            let level = |db: f32| y((db + 36.) / 54.);
                            let points = |values: &[f32]| {
                                values
                                    .iter()
                                    .enumerate()
                                    .filter(|(_, v)| v.is_finite())
                                    .map(|(i, v)| {
                                        let hz = response_hz(i);
                                        point(
                                            x((hz / RESONANCE_LOW_HZ).ln()
                                                / (RESONANCE_HIGH_HZ / RESONANCE_LOW_HZ).ln()),
                                            level(*v),
                                        )
                                    })
                                    .collect::<Vec<_>>()
                            };
                            polyline(
                                window,
                                &[point(x(0.), level(0.)), point(x(1.), level(0.))],
                                px(1.),
                                muted.opacity(0.45),
                            );
                            if let Some(knobs) = knobs {
                                polyline(window, &points(knobs), px(1.), muted);
                            }
                            let line = points(all);
                            area_under(window, &line, level(0.), accent.opacity(0.12));
                            polyline(window, &line, px(2.), accent);
                        }
                    }
                },
            )
            .size_full(),
        )
}
