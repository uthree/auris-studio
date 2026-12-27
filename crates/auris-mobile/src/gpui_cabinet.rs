//! Touch canvas for the shared cabinet and rotary diagrams.
use super::{
    cabinet_shape::{self, Ink},
    frequency::hertz_text,
    graph_paint::polyline,
    palette, ui_language,
};
use crate::gpui::{Div, Hsla, PathBuilder, canvas, div, point, prelude::*, px, rgb};
use auris_i18n::Key;
use auris_session::{
    RESONANCE_HIGH_HZ, RESONANCE_LOW_HZ, ResonanceFrame, ResonanceKind,
    prelude::{ParamDescriptor, ParamId, ParamTarget},
    response_hz,
};
type Place = (f32, f32);
enum Mark {
    Fill,
    Stroke(f32),
    Dot,
}
pub(super) struct Drawing {
    x: Place,
    y: Place,
    square: bool,
    paths: Vec<(Mark, Vec<Place>, Hsla)>,
}
impl Drawing {
    pub(super) fn new(x: Place, y: Place) -> Self {
        Self {
            x,
            y,
            square: false,
            paths: vec![],
        }
    }
    pub(super) fn square(low: f32, high: f32) -> Self {
        Self {
            square: true,
            ..Self::new((low, high), (low, high))
        }
    }
    fn add(mut self, mark: Mark, points: impl IntoIterator<Item = Place>, ink: Hsla) -> Self {
        self.paths.push((mark, points.into_iter().collect(), ink));
        self
    }
    pub(super) fn line(self, p: impl IntoIterator<Item = Place>, ink: Hsla) -> Self {
        self.add(Mark::Stroke(2.), p, ink)
    }
    pub(super) fn thin_line(self, p: impl IntoIterator<Item = Place>, ink: Hsla) -> Self {
        self.add(Mark::Stroke(1.), p, ink)
    }
    pub(super) fn spot(self, p: Place, ink: Hsla) -> Self {
        self.add(Mark::Dot, [p], ink)
    }
    pub(super) fn between(
        self,
        p: impl IntoIterator<Item = Place>,
        q: impl IntoIterator<Item = Place>,
        ink: Hsla,
    ) -> Self {
        let mut points: Vec<_> = p.into_iter().collect();
        let mut back: Vec<_> = q.into_iter().collect();
        back.reverse();
        points.extend(back);
        self.add(Mark::Fill, points, ink)
    }
    pub(super) fn block(self, (x, y): Place, (u, v): Place, ink: Hsla) -> Self {
        self.add(Mark::Fill, [(x, y), (u, y), (u, v), (x, v)], ink)
    }
    pub(super) fn draw(self, height: f32) -> Div {
        div().flex_none().w_full().h(px(height)).overflow_hidden().bg(rgb(palette().sunken)).child(canvas(|_,_,_|{},move |area,_,window,_|{
 let (w,h)=(f32::from(area.size.width),f32::from(area.size.height));
 let (a,b)=if self.square {(w.min(h),w.min(h))}else{(w,h)};
 let at=|&(x,y):&Place| point(area.origin.x+px((w-a)*0.5+a*(x-self.x.0)/(self.x.1-self.x.0)),area.origin.y+px((h-b)*0.5+b*(self.y.1-y)/(self.y.1-self.y.0)));
 for (mark,points,color) in &self.paths{
 let Some((first,rest))=points.split_first() else{continue};
 match mark{
 Mark::Stroke(width)=>polyline(window,&points.iter().map(at).collect::<Vec<_>>(),px(*width),*color),
 Mark::Dot=>{let p=at(first);polyline(window,&[point(p.x-px(3.),p.y),point(p.x+px(3.),p.y)],px(6.),*color);}
 Mark::Fill=>{let mut path=PathBuilder::fill();path.move_to(at(first));for p in rest{path.line_to(at(p));}path.close();if let Ok(path)=path.build(){window.paint_path(path,*color);}}
 }
 }
 }).size_full())
    }
}
fn ink() -> Ink {
    let p = palette();
    Ink {
        elevated: rgb(p.surface).into(),
        border_strong: rgb(p.muted).into(),
        accent: rgb(p.accent).into(),
        sunken: rgb(p.sunken).into(),
        text_faint: Hsla::from(rgb(p.muted)).opacity(0.65),
        warning: rgb(p.warning).into(),
        text_muted: rgb(p.muted).into(),
    }
}
pub(super) fn graph(
    parameters: &[(ParamDescriptor, f32)],
    live: Option<&ResonanceFrame>,
    target: impl Fn(ParamId) -> ParamTarget,
    preview: Option<(ParamTarget, f32)>,
) -> Div {
    let mut resting = ResonanceFrame::default();
    let frame = live
        .filter(|f| f.kind == ResonanceKind::Cabinet && preview.is_none())
        .unwrap_or_else(|| {
            cabinet_shape::preview(&mut resting, |key| {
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
    let t = |key: Key| key.get(ui_language());
    let front = cabinet_shape::front(frame, ink(), Drawing::square(-1.05, 1.05));
    let cut = cabinet_shape::cut(
        frame,
        ink(),
        Drawing {
            square: true,
            ..Drawing::new((-1.05, 0.95), (-1., 1.))
        },
    );
    let (lo, hi) = (RESONANCE_LOW_HZ.log10(), RESONANCE_HIGH_HZ.log10());
    let mut graph = Drawing::new((lo, hi), (-36., 18.));
    for db in [-36., -24., -12., 0., 12.] {
        graph = graph.thin_line(
            [(lo, db), (hi, db)],
            ink().text_muted.opacity(if db == 0. { 0.7 } else { 0.25 }),
        );
    }
    for hz in [100_f32, 1000., 10000.] {
        graph = graph.thin_line([(hz.log10(), -36.), (hz.log10(), 18.)], ink().text_faint);
    }
    if frame.response.iter().any(|v| v.is_finite() && *v != 0.) {
        let points = frame
            .response
            .iter()
            .enumerate()
            .filter(|(_, db)| db.is_finite())
            .map(|(i, db)| (response_hz(i).log10(), *db))
            .collect::<Vec<_>>();
        graph = graph
            .between(
                points.iter().copied(),
                [(lo, -36.), (hi, -36.)],
                ink().accent.opacity(0.15),
            )
            .line(points, ink().accent);
    }
    let cone = |level: f32| {
        if level > 0. {
            format!("{:.0}%", level.min(9.99) * 100.)
        } else {
            "–".into()
        }
    };
    let tone = if frame.mode_hz[0] > 0. {
        hertz_text(frame.mode_hz[0])
    } else {
        "–".into()
    };
    div()
        .flex()
        .flex_col()
        .flex_none()
        .gap(px(5.))
        .child(
            div().flex().flex_wrap().gap(px(10.)).children(
                [
                    (Key::EffectConeLeft, cone(frame.values[6])),
                    (Key::EffectConeRight, cone(frame.values[7])),
                    (Key::EffectBoxTone, tone),
                ]
                .map(|(k, v)| div().child(format!("{} {v}", t(k)))),
            ),
        )
        .child(
            div()
                .flex()
                .flex_wrap()
                .gap(px(10.))
                .child(div().text_color(ink().accent).child(t(Key::EffectCone)))
                .child(
                    div()
                        .text_color(ink().warning)
                        .child(t(Key::EffectMicrophone)),
                ),
        )
        .child(t(Key::EffectCabinetFront))
        .child(front.draw(164.))
        .child(t(Key::EffectCabinetCut))
        .child(
            div()
                .flex()
                .items_center()
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .h(px(164.))
                        .justify_around()
                        .child(t(Key::VisualizerSpectrumLeft))
                        .child(t(Key::VisualizerSpectrumRight)),
                )
                .child(div().flex_1().min_w_0().child(cut.draw(164.))),
        )
        .child(t(Key::EffectCabinetResponse))
        .child(graph.draw(120.))
        .child(
            div()
                .flex()
                .flex_wrap()
                .justify_between()
                .child(hertz_text(RESONANCE_LOW_HZ))
                .child("−36 … +18 dB")
                .child(hertz_text(RESONANCE_HIGH_HZ)),
        )
}
