//! Six-string instruments in playing position, with the bridge at the right.
use super::super::{paint, physical_bodies::polygon};
use super::*;
use gpui::{Window, point, size};

const OPEN: [u8; 6] = [40, 45, 50, 55, 59, 64];
const NUT: f32 = 142.;
const BRIDGE: f32 = 854.;
const HEIGHT: f32 = 380.;
const STEP: f32 = 21.;

pub(super) fn matches(id: &str) -> bool {
    matches!(
        id,
        "auris.physical.guitar" | "auris.physical.electric_guitar"
    )
}

#[derive(Debug, Default)]
pub(super) struct Playing {
    bounds: Rc<Cell<Option<Bounds<Pixels>>>>,
    pub(super) ringing: [Option<u8>; 6],
}

fn y(string: usize) -> f32 {
    HEIGHT / 2. + (2.5 - string as f32) * STEP
}
fn fret(n: u8) -> f32 {
    BRIDGE - (BRIDGE - NUT) * (-f32::from(n) / 12.).exp2()
}

fn position(bounds: Bounds<Pixels>, mouse: Point<Pixels>) -> (f32, f32) {
    let (x, y) = paint::unit_of(bounds, mouse);
    (x * 1000., (1. - y) * HEIGHT)
}

fn string_at(y: f32) -> usize {
    (2.5 + (HEIGHT / 2. - y) / STEP).round().clamp(0., 5.) as usize
}

fn pick(x: f32, py: f32, string: usize) -> Touch {
    let stopped = if x <= NUT || x > fret(20) {
        0
    } else {
        (1..=20).find(|&n| x <= fret(n)).unwrap_or(20)
    };
    let at = if stopped > 0 || x <= NUT {
        0.18
    } else {
        ((BRIDGE - x) / (BRIDGE - NUT)).clamp(0.02, 0.48)
    };
    Touch {
        lane: string,
        pitch: OPEN[string] + stopped,
        at,
        pull: ((y(string) - py) / STEP).clamp(-1., 1.),
        sounding: false,
    }
}

pub(super) fn pluck(app: &mut AurisApp, track: TrackId, touch: Touch) {
    let ringing = &mut app.physical_view.guitar.ringing;
    for previous in ringing.iter_mut().filter(|p| **p == Some(touch.pitch)) {
        app.session.note_off(track, touch.pitch);
        *previous = None;
    }
    if let Some(old) = ringing[touch.lane].replace(touch.pitch) {
        app.session.note_off(track, old);
    }
    app.physical_view.pitch = touch.pitch;
    app.session
        .touch_instrument(track, touch.pitch, touch.at, touch_velocity(touch.pull));
}

pub(super) fn drag(
    app: &mut AurisApp,
    track: TrackId,
    mouse: Point<Pixels>,
    cx: &mut Context<AurisApp>,
) {
    let view = &app.physical_view;
    let (Some(bounds), Some(mut touch)) = (view.guitar.bounds.get(), view.touch) else {
        return;
    };
    let (x, py) = position(bounds, mouse);
    let target = string_at(py);
    // Release each crossed string, including ones skipped by a fast pointer.
    while touch.lane != target {
        touch.pull = if target > touch.lane { 1. } else { -1. };
        pluck(app, track, touch);
        let next = if target > touch.lane {
            touch.lane + 1
        } else {
            touch.lane - 1
        };
        touch = pick(x, py, next);
    }
    app.physical_view.touch = Some(pick(x, py, target));
    cx.notify();
}

struct Picture {
    frame: MotionFrame,
    gain: f32,
    electric: bool,
    surface: Option<Surface>,
    touch: Option<Touch>,
    ringing: [Option<u8>; 6],
    effects: bool,
    theme: Theme,
}

pub(super) fn view(
    frame: MotionFrame,
    view: &PhysicalView,
    surface: Surface,
    theme: &Theme,
    electric: bool,
    cx: &mut Context<AurisApp>,
) -> AnyElement {
    let picture = Picture {
        frame,
        gain: view.gain,
        electric,
        surface: Some(surface),
        touch: view.touch,
        ringing: view.guitar.ringing,
        effects: !view.effects_disabled,
        theme: theme.clone(),
    };
    let layout = view.guitar.bounds.clone();
    let mut panel = div()
        .id("guitar")
        .debug_selector(|| "guitar".into())
        .w_full()
        .flex_shrink_0()
        .child(
            canvas(
                move |bounds, _, _| layout.set(Some(bounds)),
                move |bounds, _, window, cx| picture.draw(bounds, window, cx),
            )
            .size_full(),
        )
        .on_mouse_down(
            MouseButton::Left,
            cx.listener(|app, event: &MouseDownEvent, _, cx| {
                let Some(bounds) = app.physical_view.guitar.bounds.get() else {
                    return;
                };
                let (x, py) = position(bounds, event.position);
                if !(NUT - 18. ..=BRIDGE).contains(&x)
                    || (py - HEIGHT / 2.).abs() > 3. * STEP
                    || !app.acquire_audio(cx)
                {
                    return;
                }
                app.release_physical_preview();
                app.physical_view.touch = Some(pick(x, py, string_at(py)));
                cx.stop_propagation();
                cx.notify();
            }),
        )
        .on_mouse_up(
            MouseButton::Left,
            cx.listener(|app, _: &MouseUpEvent, _, cx| app.release_physical_body(cx)),
        );
    panel.style().aspect_ratio = Some(1000. / HEIGHT);
    panel.into_any_element()
}

pub(super) fn thumbnail(frame: MotionFrame, theme: Theme, electric: bool) -> AnyElement {
    let picture = Picture {
        frame,
        gain: 24.,
        electric,
        surface: (!electric).then(|| Surface::board(&frame, 24., 1.25)),
        touch: None,
        ringing: [None; 6],
        effects: true,
        theme,
    };
    div()
        .debug_selector(|| "guitar-thumbnail".into())
        .size_full()
        .child(
            canvas(
                |_, _, _| {},
                move |bounds, _, window, cx| {
                    let width = bounds.size.width.min(bounds.size.height * (1000. / HEIGHT));
                    let height = width * (HEIGHT / 1000.);
                    picture.draw(
                        Bounds::new(
                            bounds.center() - point(width / 2., height / 2.),
                            size(width, height),
                        ),
                        window,
                        cx,
                    );
                },
            )
            .size_full(),
        )
        .into_any_element()
}

impl Picture {
    fn draw(&self, b: Bounds<Pixels>, window: &mut Window, cx: &mut gpui::App) {
        if b.size.width < px(1.) {
            return;
        }
        paint::clipped(window, b, |w| self.paint(b, w, cx));
    }

    fn paint(&self, b: Bounds<Pixels>, w: &mut Window, cx: &mut gpui::App) {
        let c = &self.theme.atelier.colors;
        let edge = c.text_faint;
        let wood = if self.electric {
            c.accent
        } else {
            gpui::hsla(0.087, 0.78, 0.61, 1.)
        };
        let s = b.size.width / 1000.;
        let p = |x: f32, y: f32| point(b.left() + s * x, b.top() + s * y);
        let block = |w: &mut Window, x, y, width: f32, height: f32, r: f32, color| {
            paint::rounded_rect(
                w,
                Bounds::new(p(x, y), size(s * width, s * height)),
                s * r,
                color,
            )
        };
        let dot = |w: &mut Window, x: f32, y: f32, r: f32, color| {
            block(w, x - r, y - r, 2. * r, 2. * r, r, color)
        };
        let line = |w: &mut Window, a, b, width: f32, color| {
            paint::polyline(w, &[a, b], (s * width).max(px(0.55)), color)
        };
        // Sample the upper bout, waist and lower bout once for the binding and soundboard.
        let mut top = Vec::with_capacity(129);
        let waist = if self.electric { 73. } else { 89. };
        let shoulder = if self.electric {
            // The cutaway doubles back before the horn. Only the section to
            // its right is single-valued in x and can carry the decay plot.
            [
                ((618., 190.), (618., 86.), (563., 110.), (533., 76.)),
                ((533., 76.), (488., 19.), (574., 10.), (686., waist)),
            ]
        } else {
            [
                ((515., 190.), (515., 104.), (548., 56.), (599., 56.)),
                ((599., 56.), (635., 56.), (660., 89.), (686., waist)),
            ]
        };
        for (a, b, c, d) in shoulder.into_iter().chain([
            ((686., waist), (739., 89.), (748., 10.), (855., 10.)),
            ((855., 10.), (944., 10.), (990., 75.), (990., 190.)),
        ]) {
            for i in 0..32 {
                let t = i as f32 / 32.;
                let u = 1. - t;
                let f = |a: f32, b: f32, c: f32, d: f32| {
                    u * u * u * a + 3. * u * u * t * b + 3. * u * t * t * c + t * t * t * d
                };
                top.push(p(f(a.0, b.0, c.0, d.0), f(a.1, b.1, c.1, d.1)));
            }
        }
        top.push(p(990., 190.));
        let mirror = |v| b.center().y + (b.center().y - v);
        let mut rim = top.clone();
        rim.extend(top.iter().rev().skip(1).map(|v| point(v.x, mirror(v.y))));
        polygon(w, &rim, c.sunken);
        polygon(w, &rim, wood.opacity(0.16));
        paint::polyline(w, &rim, s * 9., wood.opacity(0.65));
        paint::polyline(w, &rim, s * 4., c.sunken);
        if let Some(surface) = &self.surface {
            let edge = if self.electric { &top[64..] } else { &top[..] };
            surface.paint(w, edge, |_, v| mirror(v) - s * 8., c.accent);
        }
        if self.electric {
            for x in [681., 743., 806.] {
                block(w, x - 14., 119., 28., 142., 10., edge);
                block(w, x - 11., 122., 22., 136., 8., c.sunken);
                for i in 0..6 {
                    dot(w, x, y(i), 4., edge);
                }
            }
            for (x, y) in [(877., 287.), (918., 253.)] {
                dot(w, x, y, 15., edge);
                dot(w, x, y, 12., c.sunken);
                line(w, p(x, y), p(x + 4., y - 10.), 3., wood);
            }
        } else {
            for (r, ink) in [
                (77., wood),
                (73., c.sunken),
                (69., wood),
                (66., c.sunken),
                (60., gpui::rgb(0x101116).into()),
            ] {
                dot(w, 737., 190., r, ink);
            }
        }
        let head = [
            p(142., 130.),
            p(110., 122.),
            p(25., 108.),
            p(8., 122.),
            p(8., 258.),
            p(25., 272.),
            p(110., 258.),
            p(142., 250.),
            p(142., 130.),
        ];
        polygon(w, &head, c.sunken);
        paint::polyline(w, &head, s * 3., edge);
        block(
            w,
            NUT,
            126.,
            fret(20) - NUT,
            128.,
            4.,
            gpui::rgb(0x30272a).into(),
        );
        for n in 0..=20 {
            let x = fret(n);
            line(
                w,
                p(x, 126.),
                p(x, 254.),
                if n == 0 { 7. } else { 1.8 },
                edge,
            );
            if matches!(n, 3 | 5 | 7 | 9 | 12 | 15 | 17 | 19) {
                let mid = (x + fret(n - 1)) * 0.5;
                if b.size.width >= px(480.) && n <= 12 {
                    paint::label(
                        w,
                        cx,
                        p(mid - 6., 262.),
                        n.to_string(),
                        (s * 17.).clamp(px(10.), px(14.)),
                        edge,
                    );
                }
                if n == 12 {
                    for y in [148., 232.] {
                        dot(w, mid, y, 4., edge);
                    }
                } else {
                    dot(w, mid, 190., 4., edge);
                }
            }
        }
        block(w, 838., 104., 46., 172., 9., c.sunken);
        block(w, 852., 126., 5., 128., 2., wood);
        for (i, open) in OPEN.iter().copied().enumerate() {
            if b.size.width >= px(480.) {
                paint::label(
                    w,
                    cx,
                    p(110., y(i) - 10.),
                    midi_name(i32::from(open)),
                    (s * 15.).clamp(px(9.), px(13.)),
                    c.text,
                );
            }
            let side = if i < 3 { 1. } else { -1. };
            let x = 106. - (i.min(5 - i) as f32) * 35.;
            let peg = 190. + side * 51.;
            block(w, x - 3., if i < 3 { peg } else { 88. }, 6., 51., 2., edge);
            block(w, x - 11., 190. + side * 103. - 7., 22., 14., 5., edge);
            dot(w, x, peg, 8., edge);
            line(
                w,
                p(x, peg),
                p(if b.size.width >= px(480.) { 107. } else { NUT }, y(i)),
                1.4,
                edge,
            );
            line(
                w,
                p(NUT, y(i)),
                p(868., y(i)),
                2.8 - i as f32 * 0.32,
                gpui::hsla(0.1, 0.23, 0.78, 0.78),
            );
            dot(w, 868., y(i), 4., edge);
        }
        for v in self.frame.voices.iter().rev().filter(|v| active(v)) {
            let pitch = v.pitch.round().clamp(0., 127.) as u8;
            let string = self
                .ringing
                .iter()
                .position(|&n| n == Some(pitch))
                .or_else(|| OPEN.iter().rposition(|&n| n <= pitch))
                .unwrap_or(0);
            let points = body_points(v, MotionGeometry::String, self.gain);
            self.vibration(w, b, string, pitch, &points, v.contact);
        }
        if let Some(t) = self.touch {
            self.vibration(w, b, t.lane, t.pitch, &pulled_string(t.at, t.pull), t.at);
        }
    }

    fn vibration(
        &self,
        w: &mut Window,
        b: Bounds<Pixels>,
        string: usize,
        pitch: u8,
        points: &[f32],
        at: f32,
    ) {
        let ink = surface::color(&self.theme, f32::from(pitch));
        let s = b.size.width / 1000.;
        let start = fret(pitch.saturating_sub(OPEN[string]).min(20));
        let pos = |t: f32, d: f32| {
            point(
                b.left() + s * (BRIDGE - (BRIDGE - start) * t),
                b.top() + s * (y(string) - d * 16.),
            )
        };
        let path: Vec<_> = points
            .iter()
            .enumerate()
            .map(|(i, &d)| pos(i as f32 / (points.len() - 1) as f32, d))
            .collect();
        if self.effects {
            paint::polyline(w, &path, s * 12., ink.opacity(0.2));
        }
        paint::polyline(w, &path, (s * 3.8).max(px(1.3)), ink);
        for (at, r) in [(1., 8.), (at.clamp(0., 1.), 4.5)] {
            let center = pos(
                at,
                points[(at * (points.len() - 1) as f32).round() as usize],
            );
            paint::rounded_rect(
                w,
                Bounds::new(
                    center - point(s * r, s * r),
                    size(s * (2. * r), s * (2. * r)),
                ),
                s * r,
                ink,
            );
        }
    }
}
