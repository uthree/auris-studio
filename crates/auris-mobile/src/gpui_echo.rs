//! Stacked time plots for the delay and reverb editors.
use super::{
    echo,
    graph_paint::{area_under, polyline},
    numbers::number,
    palette,
    transfer_ui::series,
    ui_language,
};
use crate::gpui::{Div, Hsla, canvas, div, point, prelude::*, px, rgb};
use auris_i18n::Key;
use auris_session::{
    ResonanceFrame, ResonanceKind,
    prelude::{ParamDescriptor, ParamId, ParamTarget, Session},
};

pub(super) fn graph(
    id: &str,
    parameters: &[(ParamDescriptor, f32)],
    session: &Session,
    live: Option<&ResonanceFrame>,
    target: impl Fn(ParamId) -> ParamTarget,
    preview: Option<(ParamTarget, f32)>,
) -> Div {
    let delay = id == "auris.fx.delay";
    let kind = if delay {
        ResonanceKind::Echo
    } else {
        ResonanceKind::Space
    };
    let live = live.filter(|f| f.kind == kind);
    let mut resting = ResonanceFrame::default();
    let frame = live.filter(|_| preview.is_none()).unwrap_or_else(|| {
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
        if delay {
            echo::delay(
                &mut resting,
                session.project().tempo_map.bpm_at(session.playhead()),
                get,
            );
        } else {
            echo::reverb(&mut resting, session.sample_rate(), get);
        }
        &resting
    });
    if delay {
        reflections(frame)
    } else {
        room(frame, live.unwrap_or(frame))
    }
}

fn t(key: Key) -> &'static str {
    key.get(ui_language())
}

pub(super) fn legend(entries: [(Key, u32); 2]) -> Div {
    div()
        .flex()
        .flex_wrap()
        .gap(px(8.))
        .children(entries.map(|(key, color)| div().text_color(rgb(color)).child(t(key))))
}

fn reflections(frame: &ResonanceFrame) -> Div {
    let [seconds, feedback, _, _, ping, ..] = frame.values;
    let echo::Echoes {
        taps,
        last,
        echoes,
        end,
    } = echo::echoes(frame);
    let colors = [palette().accent, palette().warning];
    let channels = [0, 1].map(|i| {
        let pending =
            echo::still_to_come(&frame.response, [seconds, feedback], ping >= 0.5, i, end);
        (pending, taps[i].to_vec())
    });
    let count = if echoes >= 100 {
        "100+".into()
    } else {
        echoes.to_string()
    };
    div()
        .flex()
        .flex_col()
        .flex_none()
        .gap(px(5.))
        .child(t(Key::EffectEchoGraph))
        .child(
            div()
                .flex()
                .flex_wrap()
                .gap(px(8.))
                .child(format!(
                    "{} {} ms",
                    t(Key::EffectTime),
                    number(seconds * 1000., 0)
                ))
                .when(last > 0., |row| {
                    row.child(format!("{} {count}", t(Key::EffectEchoes)))
                        .child(format!("{} {} s", t(Key::EffectGoneAfter), number(last, 1)))
                }),
        )
        .child(legend([
            (Key::VisualizerSpectrumLeft, colors[0]),
            (Key::VisualizerSpectrumRight, colors[1]),
        ]))
        .child(
            div()
                .w_full()
                .h(px(156.))
                .flex_none()
                .bg(rgb(palette().sunken))
                .child(
                    canvas(
                        |_, _, _| {},
                        move |area, _, window, _| {
                            let x = |time: f32| {
                                area.origin.x + area.size.width * (time / end).clamp(0., 1.)
                            };
                            let y = |v: f32| {
                                area.origin.y + area.size.height * (0.5 - v / 2.3).clamp(0., 1.)
                            };
                            let grid: Hsla = rgb(palette().muted).into();
                            for level in [-1., -0.5, 0., 0.5, 1.] {
                                polyline(
                                    window,
                                    &[point(x(0.), y(level)), point(x(end), y(level))],
                                    px(1.),
                                    grid.opacity(if level == 0. { 0.7 } else { 0.2 }),
                                );
                            }
                            for (i, (pending, taps)) in channels.iter().enumerate() {
                                let sign = if i == 0 { 1. } else { -1. };
                                let ink: Hsla = rgb(colors[i]).into();
                                let line: Vec<_> = pending
                                    .iter()
                                    .take_while(|(time, _)| *time <= end)
                                    .map(|(time, v)| point(x(*time), y(sign * v)))
                                    .collect();
                                area_under(window, &line, y(0.), ink.opacity(0.35));
                                for &[time, level] in taps.iter().take_while(|p| p[0] <= end) {
                                    polyline(
                                        window,
                                        &[point(x(time), y(0.)), point(x(time), y(sign * level))],
                                        px(2.),
                                        ink,
                                    );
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
                .child("0 s")
                .child(format!("{} s", end / 2.))
                .child(format!("{end} s")),
        )
}

fn room(frame: &ResonanceFrame, measured: &ResonanceFrame) -> Div {
    let decay = frame.curve[..frame.curve_len.min(frame.curve.len())].to_vec();
    let longest = echo::round_up(decay.iter().map(|p| p[1]).fold(0.5, f32::max).min(100.));
    let rings = |hz| {
        echo::height_at(&decay, hz)
            .filter(|v| v.is_finite())
            .map_or_else(|| "–".into(), |v| format!("{} s", number(v, 2)))
    };
    let readings = format!(
        "{} {}   {} {}",
        t(Key::EffectDecayMiddle),
        rings(1000.),
        t(Key::EffectDecayHigh),
        rings(8000.)
    );
    let combs = measured.strings[..measured.string_count.min(measured.strings.len())].to_vec();
    let levels = |side: usize| {
        measured
            .trace
            .iter()
            .take(measured.trace_len)
            .map(|p| p[side])
            .collect()
    };
    let dry = palette().muted;
    let wet = palette().accent;
    div()
        .flex()
        .flex_col()
        .flex_none()
        .gap(px(5.))
        .child(readings)
        .child(t(Key::EffectCombs))
        .child(
            div()
                .w_full()
                .h(px(128.))
                .flex_none()
                .bg(rgb(palette().sunken))
                .child(
                    canvas(
                        |_, _, _| {},
                        move |area, _, window, _| {
                            let x = |ms: f32| {
                                area.origin.x
                                    + area.size.width * (ms / echo::LONGEST_COMB_MS).clamp(0., 1.)
                            };
                            let row = area.size.height / combs.len().max(1) as f32;
                            for (i, comb) in combs.iter().enumerate() {
                                let center = area.origin.y + row * (i as f32 + 0.5);
                                let end = x(comb.pitch);
                                polyline(
                                    window,
                                    &[point(x(0.), center), point(end, center)],
                                    px(1.),
                                    rgb(dry).into(),
                                );
                                polyline(
                                    window,
                                    &[
                                        point(end, center - row * 0.35),
                                        point(end, center + row * 0.35),
                                    ],
                                    px(1.),
                                    rgb(dry).into(),
                                );
                                for sign in [-1., 1.] {
                                    let points: Vec<_> = comb
                                        .points
                                        .iter()
                                        .enumerate()
                                        .map(|(step, level)| {
                                            let at = (step as f32 + 0.5) / comb.points.len() as f32
                                                * comb.pitch;
                                            point(
                                                x(at),
                                                center + row * (sign * 0.42 * echo::height(*level)),
                                            )
                                        })
                                        .collect();
                                    area_under(window, &points, center, rgb(wet).into());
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
                .child("0 ms")
                .child("20 ms")
                .child("40 ms"),
        )
        .child(format!("{}   0–{longest} s", t(Key::EffectDecayGraph)))
        .child(
            div()
                .w_full()
                .h(px(105.))
                .flex_none()
                .bg(rgb(palette().sunken))
                .child(
                    canvas(
                        |_, _, _| {},
                        move |area, _, window, _| {
                            let points: Vec<_> = decay
                                .iter()
                                .filter(|p| p[0] > 0. && p[1].is_finite())
                                .map(|[hz, seconds]| {
                                    point(
                                        area.origin.x
                                            + area.size.width
                                                * ((hz / 40.).ln() / 400f32.ln()).clamp(0., 1.),
                                        area.origin.y
                                            + area.size.height
                                                * (1. - seconds / longest).clamp(0., 1.),
                                    )
                                })
                                .collect();
                            let ink: Hsla = rgb(wet).into();
                            area_under(
                                window,
                                &points,
                                area.origin.y + area.size.height,
                                ink.opacity(0.15),
                            );
                            polyline(window, &points, px(2.), ink);
                        },
                    )
                    .size_full(),
                ),
        )
        .child(
            div()
                .flex()
                .justify_between()
                .child("40 Hz")
                .child("800 Hz")
                .child("16 kHz"),
        )
        .child(t(Key::EffectLastSeconds))
        .child(legend([(Key::EffectDry, dry), (Key::EffectRoom, wet)]))
        .child(series(
            (-60., 6.),
            vec![(wet, levels(1)), (dry, levels(0))],
            vec![],
        ))
}
