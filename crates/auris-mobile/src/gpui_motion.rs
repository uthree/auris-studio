//! Compact modulation plots for chorus and pitch shifting.
use super::{
    echo::round_up,
    echo_ui::legend,
    graph_paint::{area_under, polyline},
    motion,
    numbers::{change, number},
    palette, ui_language,
};
use crate::gpui::{Div, Hsla, canvas, div, point, prelude::*, px, relative, rgb};
use auris_i18n::Key;
use auris_session::{
    ResonanceFrame, ResonanceKind,
    prelude::{ParamDescriptor, ParamId, ParamTarget},
};

pub(super) fn graph(
    id: &str,
    parameters: &[(ParamDescriptor, f32)],
    live: Option<&ResonanceFrame>,
    target: impl Fn(ParamId) -> ParamTarget,
    preview: Option<(ParamTarget, f32)>,
) -> Div {
    let chorus = id == "auris.fx.chorus";
    let kind = if chorus {
        ResonanceKind::Modulation
    } else {
        ResonanceKind::Heads
    };
    let mut resting = ResonanceFrame::default();
    let frame = live
        .filter(|f| preview.is_none() && f.kind == kind)
        .unwrap_or_else(|| {
            let get = |key: &str| {
                parameters
                    .iter()
                    .find(|(d, _)| d.key == key)
                    .map_or(0., |(d, value)| {
                        preview
                            .filter(|(active, _)| *active == target(d.id))
                            .map_or(*value, |(_, v)| v)
                    })
            };
            if chorus {
                motion::chorus(&mut resting, get);
            } else {
                motion::pitch_shift(&mut resting, get);
            }
            &resting
        });
    let t = |key: Key| key.get(ui_language());
    let colors = [palette().accent, palette().warning];
    let curve = frame
        .curve
        .iter()
        .take(frame.curve_len)
        .map(|p| (p[0], p[1]));
    let trace = frame
        .trace
        .iter()
        .take(frame.trace_len)
        .map(|p| (p[0], p[1]));
    let panel = div().flex().flex_col().flex_none().gap(px(5.));
    if chorus {
        let [turn, left, right, _, _, _, most, ..] = frame.values;
        let most = most.max(0.);
        let end = round_up(most.max(5.));
        let degrees = || {
            div()
                .flex()
                .justify_between()
                .children(["0°", "90°", "180°", "270°", "360°"].map(|s| div().child(s)))
        };
        panel
            .child(
                div().flex().flex_wrap().gap(px(8.)).children(
                    [(Key::EffectDelayLeft, left), (Key::EffectDelayRight, right)]
                        .map(|(key, v)| div().child(format!("{} {} ms", t(key), number(v, 1)))),
                ),
            )
            .child(legend([
                (Key::VisualizerSpectrumLeft, colors[0]),
                (Key::VisualizerSpectrumRight, colors[1]),
            ]))
            .child(t(Key::EffectSweepGraph))
            .child(plot(
                (6., 24.),
                [curve.collect(), trace.collect()],
                vec![(turn, left), (turn, right)],
                Some(turn),
            ))
            .child(degrees())
            .child(format!("{} ±{} ¢", t(Key::EffectDetune), number(most, 0)))
            .child(t(Key::EffectDetuneGraph))
            .child(plot(
                (-end, end),
                [0., 0.25].map(|lead| motion::detune(most, lead).collect()),
                motion::markers(most, turn).to_vec(),
                Some(turn),
            ))
            .child(degrees())
    } else {
        let [shift, ratio, window, ..] = frame.values;
        let window = window.max(1.);
        let end = round_up(window);
        let scaled = |(x, y): (f32, f32)| (x * window / end, y);
        let heads: Vec<_> = trace.take(2).map(scaled).collect();
        let shares = motion::shares(heads.first().map_or(0.5, |p| p.1));
        let readings = [
            (Key::EffectShift, change(shift, 2), "st"),
            (Key::EffectSpeed, number(ratio, 3), "×"),
            (
                Key::EffectJumps,
                number(motion::jumps(ratio, window), 1),
                "/s",
            ),
        ];
        panel
            .child(div().flex().flex_wrap().gap(px(8.)).children(
                readings.map(|(key, v, unit)| div().child(format!("{} {v} {unit}", t(key)))),
            ))
            .child(t(Key::EffectHeadsGraph))
            .child(legend([
                (Key::EffectHeadFirst, colors[0]),
                (Key::EffectHeadSecond, colors[1]),
            ]))
            .child(plot(
                (0., 1.),
                [curve.map(scaled).collect(), vec![]],
                heads,
                None,
            ))
            .child(
                div()
                    .flex()
                    .justify_between()
                    .child("0 ms")
                    .child(format!("{} ms", end / 2.))
                    .child(format!("{end} ms")),
            )
            .child(
                div().flex().h(px(10.)).w_full().children(
                    shares
                        .into_iter()
                        .zip(colors)
                        .map(|(share, color)| div().h_full().w(relative(share)).bg(rgb(color))),
                ),
            )
            .child(div().flex().justify_between().children(
                shares.map(|share| div().child(format!("{} %", number(share * 100., 0)))),
            ))
    }
}

type Place = (f32, f32);

fn plot(
    (low, high): (f32, f32),
    lines: [Vec<Place>; 2],
    markers: Vec<Place>,
    phase: Option<f32>,
) -> Div {
    div()
        .w_full()
        .h(px(116.))
        .flex_none()
        .bg(rgb(palette().sunken))
        .child(
            canvas(
                |_, _, _| {},
                move |area, _, window, _| {
                    let colors = [palette().accent, palette().warning];
                    let muted: Hsla = rgb(palette().muted).into();
                    let x = |v: f32| {
                        area.origin.x + px(3.) + (area.size.width - px(6.)) * v.clamp(0., 1.)
                    };
                    let y = |v: f32| {
                        area.origin.y
                            + px(3.)
                            + (area.size.height - px(6.))
                                * ((high - v) / (high - low)).clamp(0., 1.)
                    };
                    for i in 1..4 {
                        let at = x(i as f32 / 4.);
                        polyline(
                            window,
                            &[point(at, y(low)), point(at, y(high))],
                            px(1.),
                            muted.opacity(0.25),
                        );
                    }
                    if let Some(turn) = phase {
                        polyline(
                            window,
                            &[point(x(turn), y(low)), point(x(turn), y(high))],
                            px(1.),
                            muted,
                        );
                    }
                    for (line, color) in lines.iter().zip(colors) {
                        let points: Vec<_> = line
                            .iter()
                            .filter(|(a, b)| a.is_finite() && b.is_finite())
                            .map(|&(a, b)| point(x(a), y(b)))
                            .collect();
                        if phase.is_none() {
                            area_under(window, &points, y(low), muted.opacity(0.12));
                            polyline(window, &points, px(1.), muted);
                        } else {
                            polyline(window, &points, px(2.), rgb(color).into());
                        }
                    }
                    for (&(a, b), color) in markers.iter().zip(colors) {
                        if !a.is_finite() || !b.is_finite() {
                            continue;
                        }
                        if phase.is_none() {
                            polyline(
                                window,
                                &[point(x(a), y(low)), point(x(a), y(b))],
                                px(2.),
                                rgb(color).into(),
                            );
                        }
                        polyline(
                            window,
                            &[point(x(a) - px(3.), y(b)), point(x(a) + px(3.), y(b))],
                            px(6.),
                            rgb(color).into(),
                        );
                    }
                },
            )
            .size_full(),
        )
}
