//! Stacked grain cloud, recording and stereo spread for a narrow effect editor.
use super::{
    echo_ui::legend,
    grains::{self, GRAIN_PITCHES},
    graph_paint::{area_under, polyline},
    numbers::{change, number},
    palette, ui_language,
};
use crate::gpui::{
    Bounds, Corners, Div, Hsla, canvas, div, fill, point, prelude::*, px, rgb, size,
};
use auris_i18n::Key;
use auris_session::{
    ResonanceFrame, ResonanceKind,
    prelude::{ParamDescriptor, ParamId, ParamTarget},
};

pub(super) fn graph(
    parameters: &[(ParamDescriptor, f32)],
    bpm: f64,
    live: Option<&ResonanceFrame>,
    target: impl Fn(ParamId) -> ParamTarget,
    preview: Option<(ParamTarget, f32)>,
) -> Div {
    let live = live.filter(|f| f.kind == ResonanceKind::Grains);
    let mut resting = ResonanceFrame::default();
    let settings = live.filter(|_| preview.is_none()).unwrap_or_else(|| {
        grains::preview(&mut resting, bpm, |key| {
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
    let [length, rate, _, mode, _, _, pitch, shimmer] = settings.values;
    let long = grains::duration(measured.values[2]);
    let pitches = grains::cloud_pitches(mode, pitch, shimmer);
    let dots: Vec<_> = grains::points(measured).collect();
    let stems: Vec<_> = dots.iter().map(|g| (g.pan, g.level)).collect();
    let recording: Vec<_> = grains::recorded(measured).collect();
    let t = |key: Key| key.get(ui_language());
    let forward = palette().accent;
    let backward = palette().warning;
    let bg = palette().sunken;
    let grid: Hsla = rgb(palette().muted).into();
    let time_axis = || {
        div()
            .flex()
            .justify_between()
            .child(format!("−{} s", number(long, 1)))
            .child("0 s")
    };
    let stats = [
        (Key::EffectGrainsSounding, measured.values[4], ""),
        (Key::EffectGrainLength, length * 1000., "ms"),
        (Key::EffectGrainRate, rate, "/s"),
    ];
    let shares = div()
        .flex()
        .flex_wrap()
        .gap(px(8.))
        .children(pitches.iter().map(|[semitones, share]| {
            div().child(format!(
                "{} st  {} %",
                change(*semitones, 1),
                number(share * 100., 0)
            ))
        }));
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
                .children(stats.map(|(key, value, unit)| {
                    div().child(format!("{} {} {unit}", t(key), number(value, 0)))
                })),
        )
        .child(t(Key::EffectGrainCloud))
        .child(legend([
            (Key::EffectForwards, forward),
            (Key::EffectBackwards, backward),
        ]))
        .child(shares)
        .child(
            div().w_full().h(px(150.)).flex_none().bg(rgb(bg)).child(
                canvas(
                    |_, _, _| {},
                    move |area, _, window, _| {
                        let x = |time: f32| {
                            area.origin.x
                                + px(8.)
                                + (area.size.width - px(16.)).max(px(0.))
                                    * (1. + time / long).clamp(0., 1.)
                        };
                        let (low, high) = GRAIN_PITCHES;
                        let y = |st: f32| {
                            area.origin.y
                                + px(8.)
                                + (area.size.height - px(16.))
                                    * ((high - st) / (high - low)).clamp(0., 1.)
                        };
                        for st in [-12., 0., 12., 24., 36.] {
                            polyline(
                                window,
                                &[point(x(-long), y(st)), point(x(0.), y(st))],
                                px(1.),
                                grid.opacity(0.22),
                            );
                        }
                        for [st, _] in &pitches {
                            polyline(
                                window,
                                &[point(x(-long), y(*st)), point(x(0.), y(*st))],
                                px(1.),
                                grid,
                            );
                        }
                        for g in &dots {
                            let center = point(x(g.time), y(g.pitch));
                            let mut disk = |r, color| {
                                let r = px(r);
                                window.paint_quad(
                                    fill(
                                        Bounds::new(center - point(r, r), size(r * 2., r * 2.)),
                                        rgb(color),
                                    )
                                    .corner_radii(Corners::all(r)),
                                );
                            };
                            if g.level < 0. {
                                disk(g.radius, backward);
                                disk(g.radius - 1.5, bg);
                            } else {
                                disk(g.radius, forward);
                            }
                        }
                    },
                )
                .size_full(),
            ),
        )
        .child(time_axis())
        .child(t(Key::EffectRecording))
        .child(
            div().w_full().h(px(68.)).flex_none().bg(rgb(bg)).child(
                canvas(
                    |_, _, _| {},
                    move |area, _, window, _| {
                        let bottom = area.origin.y + area.size.height;
                        let points: Vec<_> = recording
                            .iter()
                            .rev()
                            .map(|&(time, level)| {
                                point(
                                    area.origin.x
                                        + px(8.)
                                        + (area.size.width - px(16.)).max(px(0.))
                                            * (1. + time / long),
                                    bottom - area.size.height * (level / 1.05),
                                )
                            })
                            .collect();
                        area_under(window, &points, bottom, grid.opacity(0.35));
                        polyline(window, &points, px(1.), grid);
                    },
                )
                .size_full(),
            ),
        )
        .child(time_axis())
        .child(t(Key::EffectGrainSides))
        .child(
            div().w_full().h(px(80.)).flex_none().bg(rgb(bg)).child(
                canvas(
                    |_, _, _| {},
                    move |area, _, window, _| {
                        let bottom = area.origin.y + area.size.height;
                        let x = |pan: f32| {
                            area.origin.x
                                + px(2.)
                                + (area.size.width - px(4.)) * ((pan + 1.) * 0.5).clamp(0., 1.)
                        };
                        polyline(
                            window,
                            &[point(x(0.), area.origin.y), point(x(0.), bottom)],
                            px(1.),
                            grid,
                        );
                        for &(pan, level) in &stems {
                            let ink = if level < 0. { backward } else { forward };
                            polyline(
                                window,
                                &[
                                    point(x(pan), bottom),
                                    point(x(pan), bottom - area.size.height * level.abs().min(1.)),
                                ],
                                px(3.),
                                rgb(ink).into(),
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
                .children(["L", "C", "R"].map(|v| div().child(v))),
        )
}
