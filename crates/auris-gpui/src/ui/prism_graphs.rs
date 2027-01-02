//! Shared Prism oscillator, filter and envelope displays.
use super::graph_paint::{area_under, polyline};
#[cfg(target_os = "android")]
use crate::gpui;
use auris_session::{
    SynthFrame,
    prism::{PrismPatch, sample_cycle_preview, shape_curve},
};
use gpui::{Bounds, Hsla, Pixels, Point, canvas, fill, point, prelude::*, px, size};

#[derive(Clone, Copy)]
pub(super) struct Colors {
    pub(super) accent: Hsla,
    pub(super) muted: Hsla,
}

pub(super) fn oscillator(
    osc: usize,
    patch: &PrismPatch,
    frame: Option<&SynthFrame>,
    colors: Colors,
    read: &dyn Fn(&str) -> f32,
) -> impl IntoElement + use<> {
    let p = |suffix: &str| format!("osc{}_{suffix}", osc + 1);
    let enabled = read(&p("enable")) >= 0.5;
    let table_idx = read(&p("table")).round().max(0.0) as usize;
    let base_pos = read(&p("position"));
    let display_pos = frame
        .filter(|f| f.active_voices > 0)
        .map_or(base_pos, |f| f.osc_position[osc]);
    let custom_table = patch.custom_tables[osc].as_ref();
    let cycle = sample_cycle_preview(table_idx, display_pos, custom_table, 96);

    let wave_color = if enabled { colors.accent } else { colors.muted };
    let fill_color = Hsla {
        a: 0.16,
        ..wave_color
    };

    canvas(
        |_, _, _| (),
        move |bounds, (), window, _| {
            let n = cycle.len().max(2);
            let mid = bounds.origin.y + bounds.size.height * 0.5;
            let amp = bounds.size.height * 0.42;
            let pts: Vec<Point<Pixels>> = cycle
                .iter()
                .enumerate()
                .map(|(i, &s)| {
                    let x = bounds.origin.x + bounds.size.width * (i as f32 / (n - 1) as f32);
                    let y = mid - amp * s.clamp(-1.0, 1.0);
                    point(x, y)
                })
                .collect();
            area_under(window, &pts, mid, fill_color);
            polyline(window, &pts, px(1.6), wave_color);
        },
    )
    .size_full()
}

pub(super) fn filter(
    filter_idx: usize,
    frame: Option<&SynthFrame>,
    colors: Colors,
    read: &dyn Fn(&str) -> f32,
) -> impl IntoElement + use<> {
    let f = |suffix: &str| format!("filter{}_{suffix}", filter_idx + 1);
    let enabled = read(&f("enable")) >= 0.5;
    let cutoff = frame
        .filter(|fr| fr.active_voices > 0)
        .map_or_else(|| read(&f("cutoff")), |fr| fr.filter_cutoff_hz[filter_idx]);
    let res = read(&f("resonance"));
    let morph = read(&f("morph"));
    let curve_color = if enabled { colors.accent } else { colors.muted };
    let fill_color = Hsla {
        a: 0.14,
        ..curve_color
    };

    canvas(
        |_, _, _| (),
        move |bounds, (), window, _| {
            let n = 64usize;
            let fc_norm =
                ((cutoff.clamp(20.0, 20_000.0) / 20.0).ln() / 1_000.0f32.ln()).clamp(0.0, 1.0);
            let q = 0.6 + res.clamp(0.0, 1.0) * 6.0;
            let pts: Vec<Point<Pixels>> = (0..n)
                .map(|i| {
                    let u = i as f32 / (n - 1) as f32;
                    let ratio = (2.0f32).powf((u - fc_norm) * 10.0);
                    let denom = ((1.0 - ratio * ratio).powi(2) + (ratio / q).powi(2))
                        .sqrt()
                        .max(0.08);
                    let lp = 1.0 / denom;
                    let bp = (ratio / q) / denom;
                    let hp = (ratio * ratio) / denom;
                    let m = morph.clamp(0.0, 1.0);
                    let gain = if m < 0.5 {
                        lp * (1.0 - 2.0 * m) + bp * (2.0 * m)
                    } else {
                        bp * (2.0 - 2.0 * m) + hp * (2.0 * m - 1.0)
                    };
                    let y_norm = (0.5 + 0.35 * (gain.max(1e-3).log10())).clamp(0.04, 0.96);
                    let x = bounds.origin.x + bounds.size.width * u;
                    let y = bounds.origin.y + bounds.size.height * (1.0 - y_norm);
                    point(x, y)
                })
                .collect();
            area_under(window, &pts, bounds.bottom(), fill_color);
            polyline(window, &pts, px(1.6), curve_color);
        },
    )
    .size_full()
}

pub(super) fn envelope(
    env: usize,
    frame: Option<&SynthFrame>,
    colors: Colors,
    read: &dyn Fn(&str) -> f32,
) -> impl IntoElement + use<> {
    let e = |suffix: &str| format!("env{}_{suffix}", env + 1);
    let delay = read(&e("delay"));
    let release_curve = read(&e("release_curve"));
    let attack = read(&e("attack"));
    let hold = read(&e("hold"));
    let decay = read(&e("decay"));
    let sustain = read(&e("sustain"));
    let release = read(&e("release"));
    let attack_curve = read(&e("attack_curve"));
    let decay_curve = read(&e("decay_curve"));
    let live_lvl = frame.map_or(0.0, |f| f.env_level[env]);
    let stroke = colors.accent;
    let fill_c = Hsla { a: 0.16, ..stroke };

    canvas(
        |_, _, _| (),
        move |bounds, (), window, _| {
            let norm = |t: f32| (t.max(0.0) / 10.0).clamp(0.0, 1.0).cbrt();
            let start = 0.12 * norm(delay);
            let xa = start + 0.22 * norm(attack);
            let xh = xa + 0.12 * norm(hold);
            let xd = xh + 0.26 * norm(decay);
            let xs = xd + 0.18 - start;
            let xr = (xs + 0.22 * norm(release)).min(1.0);
            let s = sustain.clamp(0.0, 1.0);
            let to_pt = |ux: f32, uy: f32| {
                point(
                    bounds.origin.x + bounds.size.width * ux,
                    bounds.origin.y + bounds.size.height * (1.0 - uy * 0.88 - 0.06),
                )
            };
            let mut pts = Vec::with_capacity(48);
            if start > 0. {
                pts.push(to_pt(0., 0.));
            }
            for step in 0..=12 {
                let t = step as f32 / 12.0;
                pts.push(to_pt(
                    start + t * (xa - start),
                    shape_curve(t, attack_curve),
                ));
            }
            pts.push(to_pt(xh, 1.0));
            for step in 1..=12 {
                let t = step as f32 / 12.0;
                let y = 1.0 + (s - 1.0) * shape_curve(t, -decay_curve);
                pts.push(to_pt(xh + t * (xd - xh), y));
            }
            pts.push(to_pt(xs, s));
            for step in 1..=12 {
                let t = step as f32 / 12.0;
                let y = s * (1.0 - shape_curve(t, -release_curve));
                pts.push(to_pt(xs + t * (xr - xs), y));
            }
            area_under(window, &pts, bounds.bottom(), fill_c);
            polyline(window, &pts, px(1.6), stroke);
            if live_lvl > 1e-3 {
                let y = bounds.origin.y
                    + bounds.size.height * (1.0 - live_lvl.clamp(0.0, 1.0) * 0.88 - 0.06);
                window.paint_quad(fill(
                    Bounds::new(
                        point(bounds.origin.x + px(4.0), y - px(3.0)),
                        size(px(6.0), px(6.0)),
                    ),
                    stroke,
                ));
            }
        },
    )
    .size_full()
}
