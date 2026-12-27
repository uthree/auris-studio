//! Compact input/output and gain history plots for the touch effect editor.
use super::{graph_paint::polyline, palette, ui_language};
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
    kind: Transfer,
    parameters: &[(ParamDescriptor, f32)],
    live: Option<&ResonanceFrame>,
    target: impl Fn(ParamId) -> ParamTarget,
    preview: Option<(ParamTarget, f32)>,
) -> Div {
    let live = live.filter(|f| f.kind == ResonanceKind::Dynamics);
    let mut resting = ResonanceFrame::default();
    let frame = live.filter(|_| preview.is_none()).unwrap_or_else(|| {
        kind.at_rest(&mut resting, |key| {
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
    let range = if kind == Transfer::Gate { QUIET } else { LOUD };
    let threshold = frame.values[2];
    let limiter = kind == Transfer::Limiter;
    let rule = if limiter {
        Key::EffectCeiling
    } else {
        Key::EffectThreshold
    };
    let t = |key: Key| key.get(ui_language());
    let signal = live
        .map(|f| kind.point(f))
        .filter(|(x, y)| x.is_finite() && *x > SILENT_DB && y.is_finite());
    let curve = frame.curve[..frame.curve_len.min(frame.curve.len())].to_vec();
    let mut panel = div()
        .flex()
        .flex_col()
        .flex_none()
        .gap(px(4.))
        .child(t(Key::EffectTransfer))
        .child(format!("{} {threshold:.1} dB", t(rule)))
        .child(plot(range, Some((limiter, threshold)), signal, curve));
    if let Some(f) = live {
        let status = match kind {
            Transfer::Gate => {
                let door = Door::now(f.values[4]);
                let name = t(door.name());
                Some(if door == Door::Held {
                    format!("{name} {:.0} %", 100. * f.values[5])
                } else {
                    name.to_owned()
                })
            }
            Transfer::Compressor if f.values[7] > 0.5 => Some(t(Key::EffectKeyed).to_owned()),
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
