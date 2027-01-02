//! Shared Prism oscilloscope, MSEG canvas and pointer coordinates.
use super::graph_paint::{area_under, polyline, unit_of};
#[cfg(target_os = "android")]
use crate::gpui;
use auris_session::{
    SynthFrame,
    prism::{MsegPreset, MsegShape},
};
use gpui::{Bounds, Hsla, Pixels, Point, canvas, fill, point, prelude::*, px, size};
use std::{cell::Cell, rc::Rc};

/// All 8 MSEG LFO factory presets with short display labels.
pub(super) const MSEG_PRESETS: [(MsegPreset, &str); 8] = [
    (MsegPreset::Triangle, "Tri"),
    (MsegPreset::Sine, "Sine"),
    (MsegPreset::RampDown, "Saw Dn"),
    (MsegPreset::RampUp, "Saw Up"),
    (MsegPreset::Pluck, "Pluck"),
    (MsegPreset::Wobble, "Wobble"),
    (MsegPreset::StepGate, "Gate"),
    (MsegPreset::Pump, "Pump"),
];

pub(super) fn scope(frame: Option<&SynthFrame>, stroke: Hsla) -> impl IntoElement + use<> {
    let samples: Vec<f32> = frame
        .map(|f| f.wave_preview.to_vec())
        .unwrap_or_else(|| vec![0.0; 32]);
    canvas(
        |_, _, _| (),
        move |bounds, (), window, _| {
            let n = samples.len().max(2);
            let mid = bounds.origin.y + bounds.size.height * 0.5;
            let amp = bounds.size.height * 0.42;
            let pts: Vec<Point<Pixels>> = samples
                .iter()
                .enumerate()
                .map(|(i, &s)| {
                    let x = bounds.origin.x + bounds.size.width * (i as f32 / (n - 1) as f32);
                    let y = mid - amp * s.clamp(-1.0, 1.0);
                    point(x, y)
                })
                .collect();
            polyline(window, &pts, px(1.5), stroke);
        },
    )
    .size_full()
}

const PAD: f32 = 0.06;
const HEIGHT: f32 = 1. - 2. * PAD;

pub(super) fn position(bounds: Bounds<Pixels>, at: Point<Pixels>) -> (f32, f32) {
    let (x, y) = unit_of(bounds, at);
    (x, ((y - PAD) / HEIGHT).clamp(0., 1.))
}

pub(super) fn curve(
    shape: MsegShape,
    lfo: usize,
    frame: Option<&SynthFrame>,
    bounds_cell: Rc<Cell<Option<Bounds<Pixels>>>>,
    stroke: Hsla,
    node_color: Hsla,
) -> impl IntoElement + use<> {
    let compiled = shape.compile();
    let live_phase = frame.map_or(0.0, |f| f.lfo_phase[lfo]);
    let live_val = frame.map_or(0.0, |f| f.lfo_value[lfo]);
    let has_voices = frame.is_some_and(|f| f.active_voices > 0);

    let fill_c = Hsla { a: 0.16, ..stroke };

    canvas(
        move |bounds, _, _| {
            bounds_cell.set(Some(bounds));
        },
        move |bounds, (), window, _| {
            let n = 80usize;
            let pts: Vec<Point<Pixels>> = (0..n)
                .map(|i| {
                    let u = i as f32 / (n - 1) as f32;
                    let v = compiled.sample(u);
                    point(
                        bounds.origin.x + bounds.size.width * u,
                        bounds.origin.y + bounds.size.height * (1.0 - v * HEIGHT - PAD),
                    )
                })
                .collect();
            area_under(window, &pts, bounds.bottom(), fill_c);
            polyline(window, &pts, px(1.6), stroke);
            for pt in &shape.points {
                let cx_pt = bounds.origin.x + bounds.size.width * pt.x;
                let cy_pt = bounds.origin.y + bounds.size.height * (1.0 - pt.y * HEIGHT - PAD);
                window.paint_quad(fill(
                    Bounds::new(
                        point(cx_pt - px(3.0), cy_pt - px(3.0)),
                        size(px(6.0), px(6.0)),
                    ),
                    node_color,
                ));
            }
            if has_voices {
                let px_live = bounds.origin.x + bounds.size.width * live_phase.clamp(0.0, 1.0);
                let py_live = bounds.origin.y
                    + bounds.size.height * (1.0 - live_val.clamp(0.0, 1.0) * HEIGHT - PAD);
                window.paint_quad(fill(
                    Bounds::new(
                        point(px_live - px(3.5), py_live - px(3.5)),
                        size(px(7.0), px(7.0)),
                    ),
                    stroke,
                ));
            }
        },
    )
    .size_full()
}
