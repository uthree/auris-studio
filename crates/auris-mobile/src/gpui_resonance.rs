//! Touch rendering of the shared tape, tube and rotary measurements.
use super::{graph_paint::polyline, palette, resonance_plot, ui_language};
use crate::gpui::{Div, Hsla, canvas, div, point, prelude::*, px, rgb};
use auris_i18n::Key;
use auris_session::{ResonanceFrame, ResonanceKind};

type Point = (f32, f32);

struct Plot {
    tube: bool,
    x: Point,
    y: Point,
    line: Vec<Point>,
    dots: Vec<Point>,
    marker: Option<Point>,
}

impl Plot {
    fn draw(self, height: f32) -> Div {
        div()
            .flex_none()
            .w_full()
            .h(px(height))
            .overflow_hidden()
            .bg(rgb(palette().sunken))
            .child(
                canvas(
                    |_, _, _| {},
                    move |area, _, window, _| {
                        let (left, right) = self.x;
                        let (bottom, top) = self.y;
                        let at = |(x, y): Point| {
                            point(
                                area.origin.x + area.size.width * ((x - left) / (right - left)),
                                area.origin.y + area.size.height * ((top - y) / (top - bottom)),
                            )
                        };
                        let accent: Hsla = rgb(palette().accent).into();
                        let muted: Hsla = rgb(palette().muted).into();
                        let tube = self.tube;
                        for (a, b) in [((left, 0.), (right, 0.)), ((0., bottom), (0., top))] {
                            if (a.0 == b.0 && left < 0. && right > 0.)
                                || (a.1 == b.1 && bottom < 0. && top > 0.)
                            {
                                polyline(window, &[at(a), at(b)], px(1.), muted.opacity(0.4));
                            }
                        }
                        let line = self.line.iter().copied().map(at).collect::<Vec<_>>();
                        polyline(window, &line, px(2.), if tube { muted } else { accent });
                        let mut dot = |p: Point, width: f32, color: Hsla| {
                            if p.0 >= left && p.0 <= right && p.1 >= bottom && p.1 <= top {
                                let pos = at(p);
                                polyline(
                                    window,
                                    &[
                                        point(pos.x - px(width / 2.), pos.y),
                                        point(pos.x + px(width / 2.), pos.y),
                                    ],
                                    px(width),
                                    color,
                                );
                            }
                        };
                        for &p in &self.dots {
                            dot(p, 3., accent);
                        }
                        if let Some(p) = self.marker {
                            dot(
                                p,
                                6.,
                                if tube {
                                    rgb(palette().text).into()
                                } else {
                                    accent
                                },
                            );
                        }
                    },
                )
                .size_full(),
            )
    }
}

pub(super) fn graph(id: &str, live: Option<&ResonanceFrame>) -> Div {
    let t = |key: Key| key.get(ui_language());
    let root = div().flex().flex_col().flex_none().gap(px(5.));
    let resting = ResonanceFrame::default();
    if id == "auris.fx.rotary" {
        let f = live
            .filter(|f| f.kind == ResonanceKind::Rotary)
            .unwrap_or(&resting);
        let r = resonance_plot::rotary(f, t(Key::ResonanceRotaryStatus));
        let mut top = super::cabinet_ui::Drawing::square(-1.7, 1.7);
        let accent: Hsla = rgb(palette().accent).into();
        let muted: Hsla = rgb(palette().muted).into();

        for radius in [1., 0.6] {
            top = top.thin_line(resonance_plot::circle(radius), muted.opacity(0.4));
        }
        top = top.line(r.drum, muted).line(r.horn, accent);
        for mic in r.mics {
            top = top.spot(mic, muted);
        }
        let speeds = super::cabinet_ui::Drawing::new((r.start.min(-0.1), 0.), (0., 7.5))
            .line(r.horn_speeds, accent)
            .line(r.drum_speeds, muted);
        root.child(r.status)
            .child(top.draw(160.))
            .child(t(Key::ResonanceRotarySpeeds))
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .gap(px(12.))
                    .child(div().text_color(accent).child(t(Key::ResonanceHorn)))
                    .child(div().text_color(muted).child(t(Key::ResonanceDrum))),
            )
            .child(speeds.draw(125.))
    } else if id == "auris.fx.tape" {
        let f = live
            .filter(|f| f.kind == ResonanceKind::Tape)
            .unwrap_or(&resting);
        let tape = resonance_plot::tape(f, t(Key::ResonanceTapeStatus));
        root.child(tape.status)
            .child(t(Key::ResonanceTapeLoop))
            .child(
                Plot {
                    tube: false,
                    x: (-tape.field, tape.field),
                    y: (-1., 1.),
                    line: tape.trace,
                    dots: vec![],
                    marker: Some(tape.head),
                }
                .draw(144.),
            )
            .child(t(Key::ResonanceTapeSpeed))
            .child(
                Plot {
                    tube: false,
                    x: (-2., 0.),
                    y: (tape.low, tape.high),
                    line: tape.speed,
                    dots: vec![],
                    marker: None,
                }
                .draw(60.),
            )
    } else {
        let f = live
            .filter(|f| f.kind == ResonanceKind::Tube)
            .unwrap_or(&resting);
        let tube = resonance_plot::tube(f, t(Key::ResonanceTubeStatus));
        root.child(tube.status)
            .child(
                div()
                    .text_color(rgb(if tube.conducting {
                        palette().accent
                    } else {
                        palette().muted
                    }))
                    .when(!tube.conducting, |d| d.opacity(0.35))
                    .child(t(Key::ResonanceGridConducting)),
            )
            .child(t(Key::ResonanceTubeCurve))
            .child(
                Plot {
                    tube: true,
                    x: (-8., 2.),
                    y: (0., tube.supply),
                    line: tube.curve,
                    dots: tube.trace,
                    marker: Some((tube.bias, tube.rest)),
                }
                .draw(156.),
            )
    }
}
