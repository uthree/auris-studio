//! Compact input/output and gain history plots for the touch effect editor.
use super::{graph_paint::polyline, palette, ui_language};
use crate::editor::{Dynamics, transfer};
use crate::{
    editor::transfer::{Door, LOUD, QUIET, SILENT_DB, Transfer},
    gpui::{Div, Hsla, canvas, div, point, prelude::*, px, rgb},
};
use auris_i18n::Key;
use auris_session::{
    RESONANCE_HISTORY_SECONDS, ResonanceFrame, ResonanceKind, history_seconds,
    prelude::{ParamDescriptor, ParamId, ParamTarget},
};

pub(super) fn graph(
    effect: Dynamics,
    parameters: &[(ParamDescriptor, f32)],
    live: Option<&ResonanceFrame>,
    target: impl Fn(ParamId) -> ParamTarget,
    preview: Option<(ParamTarget, f32)>,
) -> Div {
    let live = live.filter(|f| f.kind == ResonanceKind::Dynamics);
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
        match effect {
            Dynamics::Level(kind) => kind.at_rest(&mut resting, get),
            Dynamics::Pattern => transfer::trance_gate_at_rest(&mut resting, get),
            Dynamics::Transient => transfer::transient_at_rest(&mut resting, get),
        }
        &resting
    });
    let t = |key: Key| key.get(ui_language());
    let (mut panel, range) = match effect {
        Dynamics::Transient => return transient(frame, live),
        Dynamics::Pattern => (pattern(frame, live), QUIET),
        Dynamics::Level(kind) => {
            let range = if kind == Transfer::Gate { QUIET } else { LOUD };
            let threshold = frame.values[2];
            let limiter = kind == Transfer::Limiter;
            let rule = if limiter {
                Key::EffectCeiling
            } else {
                Key::EffectThreshold
            };

            let signal = live
                .map(|f| kind.point(f))
                .filter(|(x, y)| x.is_finite() && *x > SILENT_DB && y.is_finite());
            let curve = frame.curve[..frame.curve_len.min(frame.curve.len())].to_vec();
            let panel = div()
                .flex()
                .flex_col()
                .flex_none()
                .gap(px(4.))
                .child(t(Key::EffectTransfer))
                .child(format!("{} {threshold:.1} dB", t(rule)))
                .child(plot(range, Some((limiter, threshold)), signal, curve));
            (panel, range)
        }
    };
    if let Some(f) = live {
        let status = match effect {
            Dynamics::Level(Transfer::Gate) => {
                let door = Door::now(f.values[4]);
                let name = t(door.name());
                Some(if door == Door::Held {
                    format!("{name} {:.0} %", 100. * f.values[5])
                } else {
                    name.to_owned()
                })
            }
            Dynamics::Level(Transfer::Compressor) if f.values[7] > 0.5 => {
                Some(t(Key::EffectKeyed).to_owned())
            }
            _ => None,
        };
        let level = f.values[0];
        let level = if level > SILENT_DB {
            format!("{level:.1} dB")
        } else {
            "—".to_owned()
        };
        panel = panel
            .children(status)
            .child(t(Key::EffectLastSeconds))
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .gap(px(8.))
                    .child(
                        div()
                            .text_color(rgb(palette().muted))
                            .child(format!("{} {level}", t(Key::EffectLevel))),
                    )
                    .child(div().text_color(rgb(palette().warning)).child(format!(
                        "{} {:+.1} dB",
                        t(Key::EffectGain),
                        f.values[1]
                    ))),
            )
            .child(plot(
                range,
                None,
                None,
                f.trace[..f.trace_len.min(f.trace.len())].to_vec(),
            ));
    }
    panel
}

fn plot(
    (low, high): (f32, f32),
    rule: Option<(bool, f32)>,
    signal: Option<(f32, f32)>,
    samples: Vec<[f32; 2]>,
) -> Div {
    let labels = if rule.is_some() {
        [
            format!("{low} dB"),
            format!("{} dB", (low + high) / 2.),
            format!("+{high} dB"),
        ]
    } else {
        [
            format!("-{RESONANCE_HISTORY_SECONDS} s"),
            "-2 s".into(),
            "0 s".into(),
        ]
    };
    div()
        .flex()
        .flex_col()
        .flex_none()
        .child(
            div()
                .w_full()
                .h(px(if rule.is_some() { 156. } else { 98. }))
                .flex_none()
                .bg(rgb(palette().sunken))
                .child(
                    canvas(
                        |_, _, _| {},
                        move |area, _, window, _| {
                            let accent: Hsla = rgb(palette().accent).into();
                            let muted: Hsla = rgb(palette().muted).into();
                            let warning: Hsla = rgb(palette().warning).into();
                            let unit = |v: f32| ((v - low) / (high - low)).clamp(0., 1.);
                            let x = |v| area.origin.x + area.size.width * unit(v);
                            let y = |v| area.origin.y + area.size.height * (1. - unit(v));
                            let mut line =
                                |a, b, width, color| polyline(window, &[a, b], px(width), color);
                            for db in (low as i32..=0).step_by(12) {
                                let v = db as f32;
                                line(
                                    point(x(low), y(v)),
                                    point(x(high), y(v)),
                                    1.,
                                    muted.opacity(0.25),
                                );
                            }
                            if let Some((horizontal, limit)) = rule {
                                line(point(x(low), y(low)), point(x(high), y(high)), 1., muted);
                                if horizontal {
                                    line(
                                        point(x(low), y(limit)),
                                        point(x(high), y(limit)),
                                        1.,
                                        muted,
                                    );
                                } else {
                                    line(
                                        point(x(limit), y(low)),
                                        point(x(limit), y(high)),
                                        1.,
                                        muted,
                                    );
                                }
                                let points: Vec<_> = samples
                                    .iter()
                                    .filter(|p| p.iter().all(|v| v.is_finite()))
                                    .map(|p| point(x(p[0]), y(p[1])))
                                    .collect();
                                if points.len() > 1 {
                                    polyline(window, &points, px(2.), accent);
                                }
                                if let Some((from, to)) = signal {
                                    polyline(
                                        window,
                                        &[point(x(from), y(from)), point(x(from), y(to))],
                                        px(2.),
                                        warning,
                                    );
                                    polyline(
                                        window,
                                        &[
                                            point(x(from) - px(3.), y(to)),
                                            point(x(from) + px(3.), y(to)),
                                        ],
                                        px(6.),
                                        accent,
                                    );
                                }
                            } else {
                                for (index, color) in [muted, warning].into_iter().enumerate() {
                                    let points: Vec<_> = samples
                                        .iter()
                                        .enumerate()
                                        .filter(|(_, p)| p[index].is_finite())
                                        .map(|(i, p)| {
                                            let t = history_seconds(i, samples.len());
                                            point(
                                                area.origin.x
                                                    + area.size.width
                                                        * (1. + t / RESONANCE_HISTORY_SECONDS),
                                                y(p[index]),
                                            )
                                        })
                                        .collect();
                                    if points.len() > 1 {
                                        polyline(window, &points, px(2.), color);
                                    }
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
                .children(labels.map(|s| div().child(s))),
        )
}

fn pattern(frame: &ResonanceFrame, live: Option<&ResonanceFrame>) -> Div {
    let (step, number) = transfer::position(live.unwrap_or(frame).values[2]);
    let samples = frame.curve[..frame.curve_len.min(frame.curve.len())].to_vec();
    div()
        .flex()
        .flex_col()
        .flex_none()
        .gap(px(4.))
        .child(Key::EffectPatternGraph.get(ui_language()))
        .child(format!(
            "{} {number} / 16",
            Key::EffectStep.get(ui_language())
        ))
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
                            let accent: Hsla = rgb(palette().accent).into();
                            let muted: Hsla = rgb(palette().muted).into();
                            let x = |step: f32| {
                                area.origin.x + area.size.width * (step / 16.).clamp(0., 1.)
                            };
                            let y = |gain: f32| {
                                area.origin.y
                                    + area.size.height * (1. - (gain / 1.05).clamp(0., 1.))
                            };
                            for i in 1..16 {
                                let at = x(i as f32);
                                polyline(
                                    window,
                                    &[point(at, y(0.)), point(at, y(1.05))],
                                    px(1.),
                                    muted.opacity(if i % 4 == 0 { 0.65 } else { 0.2 }),
                                );
                            }
                            let points: Vec<_> = samples
                                .iter()
                                .filter(|p| p.iter().all(|v| v.is_finite()))
                                .map(|p| point(x(p[0]), y(p[1])))
                                .collect();
                            if points.len() > 1 {
                                super::graph_paint::area_under(
                                    window,
                                    &points,
                                    y(0.),
                                    accent.opacity(0.22),
                                );
                                polyline(window, &points, px(2.), accent);
                            }
                            polyline(
                                window,
                                &[point(x(step), y(0.)), point(x(step), y(1.05))],
                                px(2.),
                                rgb(palette().warning).into(),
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
                .children(["0", "4", "8", "12", "16"].map(|label| div().child(label))),
        )
}

fn transient(frame: &ResonanceFrame, live: Option<&ResonanceFrame>) -> Div {
    let t = |key: Key| key.get(ui_language());
    let [_, _, _, _, attack, sustain, ..] = frame.values;
    let trace = |points: &[[f32; 2]], len: usize, index: usize| {
        points
            .iter()
            .take(len)
            .map(|p| p[index])
            .collect::<Vec<_>>()
    };
    let mut followers = Vec::new();
    let mut gains = Vec::new();
    let colors = [palette().text, palette().accent, palette().muted];
    let mut panel = div()
        .flex()
        .flex_col()
        .flex_none()
        .gap(px(4.))
        .child(t(Key::EffectFollowers));
    if let Some(f) = live {
        followers.push((colors[0], trace(&f.curve, f.curve_len, 0)));
        followers.push((colors[1], trace(&f.curve, f.curve_len, 1)));
        followers.push((colors[2], trace(&f.trace, f.trace_len, 0)));
        gains.push((palette().warning, trace(&f.trace, f.trace_len, 1)));
        let level = if f.values[0] > SILENT_DB {
            format!("{:.1} dB", f.values[0])
        } else {
            "—".to_owned()
        };
        panel = panel.child(format!(
            "{} {level}   {} {:+.1} dB",
            t(Key::EffectLevel),
            t(Key::EffectGain),
            f.values[3]
        ));
    }
    panel
        .child(
            div().flex().flex_wrap().gap(px(8.)).children(
                [Key::EffectLevel, Key::EnvelopeAttack, Key::EnvelopeSustain]
                    .into_iter()
                    .zip(colors)
                    .map(|(key, color)| div().text_color(rgb(color)).child(t(key))),
            ),
        )
        .child(series(LOUD, followers, vec![]))
        .child(t(Key::EffectShapedGain))
        .child(
            div().flex().flex_wrap().gap(px(8.)).children(
                [
                    (Key::EnvelopeAttack, attack, colors[1]),
                    (Key::EnvelopeSustain, sustain, colors[2]),
                ]
                .map(|(key, value, color)| {
                    div()
                        .text_color(rgb(color))
                        .child(format!("{} {value:+.1} dB", t(key)))
                }),
            ),
        )
        .child(series(
            transfer::SHAPED,
            gains,
            vec![(colors[1], attack), (colors[2], sustain)],
        ))
}

pub(super) fn series(
    (low, high): (f32, f32),
    lines: Vec<(u32, Vec<f32>)>,
    rules: Vec<(u32, f32)>,
) -> Div {
    div()
        .flex()
        .flex_col()
        .flex_none()
        .child(
            div()
                .w_full()
                .h(px(108.))
                .flex_none()
                .bg(rgb(palette().sunken))
                .child(
                    canvas(
                        |_, _, _| {},
                        move |area, _, window, _| {
                            let x = |time: f32| {
                                area.origin.x
                                    + area.size.width
                                        * (1. + time / RESONANCE_HISTORY_SECONDS).clamp(0., 1.)
                            };
                            let y = |db: f32| {
                                area.origin.y
                                    + area.size.height * ((high - db) / (high - low)).clamp(0., 1.)
                            };
                            let muted: Hsla = rgb(palette().muted).into();
                            for i in 1..4 {
                                let at = x(-(i as f32));
                                polyline(
                                    window,
                                    &[point(at, y(low)), point(at, y(high))],
                                    px(1.),
                                    muted.opacity(0.25),
                                );
                            }
                            let mut rule = |v, color| {
                                polyline(
                                    window,
                                    &[
                                        point(x(-RESONANCE_HISTORY_SECONDS), y(v)),
                                        point(x(0.), y(v)),
                                    ],
                                    px(1.),
                                    color,
                                )
                            };
                            rule(0., muted.opacity(0.5));
                            for &(color, v) in &rules {
                                rule(v, rgb(color).into());
                            }
                            for (color, samples) in lines.iter().rev() {
                                let points: Vec<_> = samples
                                    .iter()
                                    .enumerate()
                                    .filter(|(_, v)| v.is_finite())
                                    .map(|(i, v)| {
                                        point(x(history_seconds(i, samples.len())), y(*v))
                                    })
                                    .collect();
                                if points.len() > 1 {
                                    let ink: Hsla = rgb(*color).into();
                                    if !rules.is_empty() {
                                        super::graph_paint::area_under(
                                            window,
                                            &points,
                                            y(0.),
                                            ink.opacity(0.22),
                                        );
                                    }
                                    polyline(window, &points, px(2.), ink);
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
                .child(format!("-{RESONANCE_HISTORY_SECONDS} s"))
                .child("0 s"),
        )
}
