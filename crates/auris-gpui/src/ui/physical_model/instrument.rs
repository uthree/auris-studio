//! Instrument layouts shared by the editor and read-only track tiles.
//! Coordinates are in a 1000 by 440 drawing, including all hit regions.
use super::super::{paint, physical_bodies::polygon};
use super::*;
use gpui::{App, Window, point, size};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Kind {
    Bass,
    Violin,
    Harp,
    Dulcimer,
    Mallet,
    Bell,
    Timpani,
    Kit,
    Pads,
    Wind(BoreEnd),
    Choir,
    Synth(u8),
}
use Kind::*;
const DRUMS: [u8; 12] = [36, 38, 42, 46, 49, 51, 41, 43, 45, 47, 48, 50];
const PADS: [u8; 12] = [36, 35, 38, 39, 37, 42, 46, 49, 51, 56, 41, 45];
const HEADS: [(f32, f32, f32); 12] = [
    (500., 322., 109.),
    (282., 300., 84.),
    (88., 252., 82.),
    (107., 91., 69.),
    (315., 70., 65.),
    (876., 100., 95.),
    (870., 314., 106.),
    (685., 321., 70.),
    (635., 166., 66.),
    (493., 130., 73.),
    (366., 164., 49.),
    (716., 63., 51.),
];

impl Kind {
    pub(super) fn of(id: &str) -> Option<Self> {
        Some(match id {
            "auris.physical.bass" => Bass,
            "auris.physical.violin" | "auris.physical.erhu" => Violin,
            "auris.physical.harp" | "auris.physical.koto" | "auris.physical.sitar" => Harp,
            "auris.physical.hammered_dulcimer" => Dulcimer,
            "auris.physical.mallet" | "auris.physical.electric_piano" => Mallet,
            "auris.physical.bell" | "auris.physical.handpan" => Bell,
            "auris.physical.timpani" | "auris.physical.taiko" => Timpani,
            "auris.physical.clarinet" | "auris.physical.saxophone" | "auris.physical.bagpipe" => {
                Wind(BoreEnd::Reed)
            }
            "auris.physical.tin_whistle"
            | "auris.physical.shakuhachi"
            | "auris.physical.ocarina" => Wind(BoreEnd::Fipple),
            "auris.physical.brass" => Wind(BoreEnd::Bell),
            "auris.physical.choir" => Choir,
            id if is_drum_model(id) => Kit,
            id if is_electro_kit(id) => Pads,
            id if is_oscillator_model(id) => Synth(if id.contains("_bass") { 36 } else { 60 }),
            _ => return None,
        })
    }
    fn aspect(self) -> Option<f32> {
        match self {
            Bass => Some(1.25),
            Violin => Some(1.7),
            Harp => Some(4.),
            Dulcimer => Some(2.2),
            _ => None,
        }
    }
    fn tuning(self) -> [u8; 4] {
        if self == Bass {
            [28, 33, 38, 43]
        } else {
            [55, 62, 69, 76]
        }
    }
    pub(super) fn has_keys(self) -> bool {
        matches!(self, Synth(_) | Bell | Timpani | Wind(_) | Choir)
    }
    pub(super) fn low(self) -> u8 {
        match self {
            Synth(n) => n,
            Timpani => 36,
            _ => 60,
        }
    }
    fn courses(self) -> (u8, usize) {
        match self {
            Harp => (24, 80),
            Dulcimer => (43, 37),
            _ => (48, 37),
        }
    }
    fn hit(self, x: f32, y: f32, selected: u8, shift: i8) -> Option<Touch> {
        let mut t = Touch {
            pitch: selected,
            lane: 0,
            at: 0.5,
            pull: 0.65,
            sounding: !matches!(self, Bass | Harp),
        };
        match self {
            Bass | Violin => {
                if !(115. ..=851.).contains(&x) || !(156. ..284.).contains(&y) {
                    return None;
                }
                t.lane = ((268. - y) / 32.).round().clamp(0., 3.) as usize;
                let n = if x < 140. || x > stop(20) {
                    0
                } else {
                    (1..=20).find(|&n| stop(n) >= x)?
                };
                t.pitch = self.tuning()[t.lane] + n;
                t.at = if x > stop(20) {
                    ((850. - x) / 710.).clamp(0.02, 0.45)
                } else {
                    0.16
                };
                t.pull = if self == Violin {
                    0.7
                } else {
                    ((268. - 32. * t.lane as f32 - y) / 16.).clamp(-1., 1.)
                };
            }
            Harp | Dulcimer | Mallet => {
                let (low, n) = self.courses();
                if !(30. ..970.).contains(&x) {
                    return None;
                }
                t.lane = (((x - 30.) / 940.) * n as f32) as usize;
                let (mid, top, end) = course(self, t.lane);
                if y < top - 6. || y > end + 6. {
                    return None;
                }
                t.pitch = low + t.lane as u8;
                t.at = ((end - y) / (end - top)).clamp(0.02, 0.98);
                if self == Harp {
                    t.pull = ((x - mid) / 7.).clamp(-1., 1.);
                }
            }
            Kit => {
                let (i, d) = HEADS
                    .iter()
                    .enumerate()
                    .map(|(i, &(a, b, r))| (i, (x - a).hypot(y - b) / r))
                    .filter(|(_, d)| *d <= 1.)
                    .min_by(|a, b| a.1.total_cmp(&b.1))?;
                t.lane = i;
                t.pitch = DRUMS[i];
                t.at = d;
            }
            Pads => {
                if !(12. ..988.).contains(&x) || !(10. ..430.).contains(&y) {
                    return None;
                }
                let u = (x - 12.) / 244.;
                let v = (y - 10.) / 140.;
                if u.fract() > 0.96 || v.fract() > 0.94 {
                    return None;
                }
                t.lane = u as usize + 4 * v as usize;
                t.pitch = PADS[t.lane];
                t.at = v.fract();
            }
            _ if y >= 290. => {
                t.pitch = keyboard(self.low().saturating_add_signed(shift))
                    .filter(|k| k.contains(x, y))
                    .max_by_key(|k| k.black)?
                    .pitch;
                t.at = 0.25;
            }
            Bell | Timpani => {
                let (dx, dy) = (x - 500., y - 141.);
                let r = dx.hypot(dy) / 128.;
                if r > 1. {
                    return None;
                }
                t.at = if self == Bell {
                    dx.atan2(-dy).rem_euclid(std::f32::consts::TAU) / std::f32::consts::TAU
                } else {
                    r
                };
            }
            _ => {
                if !(24. ..976.).contains(&x) || !(12. ..276.).contains(&y) {
                    return None;
                }
                t.at = (x - 24.) / 952.;
                t.pull = ((141. - y) / 128.).clamp(-1., 1.);
            }
        }
        Some(t)
    }
}
fn stop(n: u8) -> f32 {
    850. - 710. * (-f32::from(n) / 12.).exp2()
}
fn course(kind: Kind, i: usize) -> (f32, f32, f32) {
    let (_, n) = kind.courses();
    let t = (i as f32 + 0.5) / n as f32;
    let x = 30. + 940. * t;
    match kind {
        Harp => (x, 58. + 50. * (t * 5.).sin() + 62. * t, 399. - 242. * t),
        Dulcimer => (x, 27. + 83. * t, 412. - 83. * t),
        _ => (x, 32. + 105. * t, 405. - 105. * t),
    }
}
struct KeyRect {
    pitch: u8,
    x: f32,
    black: bool,
}
impl KeyRect {
    fn width(&self) -> f32 {
        if self.black { 27. } else { 44. }
    }
    fn height(&self) -> f32 {
        if self.black { 85. } else { 140. }
    }
    fn contains(&self, x: f32, y: f32) -> bool {
        (self.x - x).abs() <= self.width() / 2. && y < 290. + self.height()
    }
}
fn keyboard(low: u8) -> impl Iterator<Item = KeyRect> {
    let mut left = 16.;
    (low - 12..=low + 24).map(move |pitch| {
        let black = matches!(pitch % 12, 1 | 3 | 6 | 8 | 10);
        let x = if black {
            left
        } else {
            left += 44.;
            left - 22.
        };
        KeyRect { pitch, x, black }
    })
}
fn coords(b: Bounds<Pixels>, pos: Point<Pixels>) -> (f32, f32) {
    let (x, y) = paint::unit_of(b, pos);
    (x * 1000., (1. - y) * 440.)
}
fn begin(app: &mut AurisApp, track: TrackId, t: Touch) {
    app.physical_view.pitch = t.pitch;
    if t.sounding {
        app.session
            .touch_instrument(track, t.pitch, t.at, touch_velocity(t.pull));
    }
    app.physical_view.touch = Some(t);
}
pub(super) fn drag(
    app: &mut AurisApp,
    track: TrackId,
    kind: Kind,
    pos: Point<Pixels>,
    cx: &mut Context<AurisApp>,
) {
    let (Some(b), Some(mut old)) = (
        app.physical_view.instrument_bounds.get(),
        app.physical_view.touch,
    ) else {
        return;
    };
    let (x, y) = coords(b, pos);
    let shift = app.physical_view.key_shift;
    // Interpolate in keyboard space, so the exposed white fronts skip accidentals.
    if let Some((a, b)) = app.physical_view.key_pointer {
        app.physical_view.key_pointer = Some((x, y));
        let steps = ((x - a).abs().max((y - b).abs()) / 6.).ceil().max(1.) as usize;
        for step in 1..=steps {
            let t = step as f32 / steps as f32;
            let py = b + (y - b) * t;
            let next = if py >= 290. {
                kind.hit(a + (x - a) * t, py, old.pitch, shift)
            } else {
                None
            };
            if old.sounding.then_some(old.pitch) == next.map(|touch| touch.pitch) {
                continue;
            }
            if old.sounding {
                app.session.note_off(track, old.pitch);
            }
            if let Some(touch) = next {
                begin(app, track, touch);
                old = touch;
            } else {
                old.sounding = false;
                app.physical_view.touch = Some(old);
            }
        }
        cx.notify();
        return;
    }
    let Some(next) = kind.hit(x, y, old.pitch, shift) else {
        return;
    };
    if old.pitch == next.pitch {
        if !old.sounding {
            app.physical_view.touch = Some(next);
            cx.notify();
        }
        return;
    }
    if matches!(kind, Harp | Mallet | Dulcimer | Bass) {
        let step = if next.pitch > old.pitch { 1i16 } else { -1 };
        while old.pitch != next.pitch {
            if old.sounding {
                app.session.note_off(track, old.pitch);
            } else {
                app.session.touch_instrument(track, old.pitch, old.at, 0.75);
                app.physical_view.swept.insert(old.pitch);
            }
            old.pitch = (i16::from(old.pitch) + step) as u8;
            if kind == Bass {
                break;
            }
            if old.sounding && old.pitch != next.pitch {
                app.session.touch_instrument(track, old.pitch, old.at, 0.7);
            }
        }
    } else if old.sounding {
        app.session.note_off(track, old.pitch);
    }
    begin(app, track, next);
    cx.notify();
}

struct Picture {
    kind: Kind,
    frame: MotionFrame,
    theme: Theme,
    gain: f32,
    selected: u8,
    shift: i8,
    touch: Option<Touch>,
    cycle: Vec<f32>,
    language: Language,
    surface: Option<Surface>,
    effects: bool,
}
pub(super) fn view(
    kind: Kind,
    frame: MotionFrame,
    view: &PhysicalView,
    theme: &Theme,
    cycle: Vec<f32>,
    language: Language,
    cx: &mut Context<AurisApp>,
) -> AnyElement {
    let layout = view.instrument_bounds.clone();
    let picture = Picture {
        kind,
        frame,
        theme: theme.clone(),
        gain: view.gain,
        selected: view.pitch,
        shift: view.key_shift,
        touch: view.touch,
        cycle,
        language,
        surface: (!matches!(kind, Synth(_) | Choir | Pads | Kit))
            .then(|| Surface::new(view, &frame, kind.aspect())),
        effects: !view.effects_disabled,
    };
    let mut panel = div()
        .id("physical-motion")
        .debug_selector(|| "physical-motion".into())
        .w_full()
        .flex_shrink_0()
        .child(
            canvas(
                move |b, _, _| layout.set(Some(b)),
                move |b, _, w, cx| picture.draw(b, w, cx),
            )
            .size_full(),
        )
        .on_mouse_down(
            MouseButton::Left,
            cx.listener(move |app, event: &MouseDownEvent, _, cx| {
                let Some(b) = app.physical_view.instrument_bounds.get() else {
                    return;
                };
                let (x, y) = coords(b, event.position);
                let Some(t) = kind.hit(x, y, app.physical_view.pitch, app.physical_view.key_shift)
                else {
                    return;
                };
                let Some((track, _)) = app.physical_view.source.as_ref() else {
                    return;
                };
                let track = *track;
                if !app.acquire_audio(cx) {
                    return;
                }
                app.release_physical_preview();
                if kind.has_keys() && y >= 290. {
                    app.physical_view.key_pointer = Some((x, y));
                }
                begin(app, track, t);
                cx.notify();
                cx.stop_propagation();
            }),
        )
        .on_mouse_up(
            MouseButton::Left,
            cx.listener(|app, _: &MouseUpEvent, _, cx| app.release_physical_body(cx)),
        );
    panel.style().aspect_ratio = Some(1000. / 440.);
    panel.into_any_element()
}
pub(super) fn thumbnail(
    kind: Kind,
    frame: MotionFrame,
    theme: Theme,
    language: Language,
) -> AnyElement {
    let picture = Picture {
        kind,
        frame,
        theme,
        gain: 24.,
        selected: kind.low(),
        shift: 0,
        touch: None,
        cycle: vec![],
        language,
        surface: kind.aspect().map(|a| Surface::board(&frame, 24., a)),
        effects: true,
    };
    canvas(
        |_, _, _| {},
        move |b, _, w, cx| {
            let width = b.size.width.min(b.size.height / 0.44);
            picture.draw(
                Bounds::new(
                    b.center() - point(width / 2., width * 0.22),
                    size(width, width * 0.44),
                ),
                w,
                cx,
            );
        },
    )
    .size_full()
    .into_any_element()
}

struct Drawing<'a> {
    p: &'a Picture,
    b: Bounds<Pixels>,
    s: Pixels,
}
impl Picture {
    fn draw(&self, b: Bounds<Pixels>, w: &mut Window, cx: &mut App) {
        if b.size.width < px(2.) {
            return;
        }
        let d = Drawing {
            p: self,
            b,
            s: b.size.width / 1000.,
        };
        paint::clipped(w, b, |w| match self.kind {
            Bass | Violin => d.strings(w, cx),
            Harp | Mallet | Dulcimer => d.courses(w, cx),
            Kit | Pads => d.kit(w, cx),
            _ => {
                d.solo(w);
                d.keys(w, cx);
            }
        });
    }
}
impl Drawing<'_> {
    fn pt(&self, x: f32, y: f32) -> Point<Pixels> {
        point(self.b.left() + self.s * x, self.b.top() + self.s * y)
    }
    fn rect(&self, x: f32, y: f32, width: f32, height: f32) -> Bounds<Pixels> {
        Bounds::new(self.pt(x, y), size(self.s * width, self.s * height))
    }
    fn fill(&self, w: &mut Window, r: [f32; 4], radius: f32, color: Hsla) {
        paint::rounded_rect(w, self.rect(r[0], r[1], r[2], r[3]), self.s * radius, color);
    }
    fn dot(&self, w: &mut Window, x: f32, y: f32, r: f32, color: Hsla) {
        self.fill(w, [x - r, y - r, r * 2., r * 2.], r, color);
    }
    fn line(&self, w: &mut Window, pts: &[(f32, f32)], width: f32, color: Hsla) {
        let path: Vec<_> = pts.iter().map(|&(x, y)| self.pt(x, y)).collect();
        paint::polyline(w, &path, (self.s * width).max(px(0.6)), color);
    }
    fn label(&self, w: &mut Window, cx: &mut App, pos: (f32, f32), name: String, color: Hsla) {
        if self.s >= px(0.43) {
            paint::label(
                w,
                cx,
                self.pt(pos.0, pos.1),
                name,
                (self.s * 20.).clamp(px(9.), px(14.)),
                color,
            );
        }
    }
    fn color(&self, pitch: u8) -> Hsla {
        surface::color(&self.p.theme, f32::from(pitch))
    }
    fn voice(&self, n: u8) -> Option<&MotionVoice> {
        self.p
            .frame
            .voices
            .iter()
            .find(|v| active(v) && v.pitch.round() as u8 == n)
    }
    fn lit(&self, n: u8) -> bool {
        self.voice(n).is_some()
            || self
                .p
                .touch
                .is_some_and(|t| t.pitch == n && (t.sounding || matches!(self.p.kind, Harp | Bass)))
    }
    fn wave(
        &self,
        w: &mut Window,
        values: &[f32],
        ink: Hsla,
        map: impl Fn(f32, f32) -> (f32, f32),
    ) {
        if values.len() < 2 {
            return;
        }
        let pts: Vec<_> = values
            .iter()
            .enumerate()
            .map(|(i, &v)| map(i as f32 / (values.len() - 1) as f32, v))
            .collect();
        if self.p.effects {
            self.line(w, &pts, 11., ink.opacity(0.18));
        }
        self.line(w, &pts, 3.4, ink);
    }
    fn keys(&self, w: &mut Window, cx: &mut App) {
        for black in [false, true] {
            for k in keyboard(self.p.kind.low().saturating_add_signed(self.p.shift))
                .filter(|k| k.black == black)
            {
                let active = self.lit(k.pitch);
                let color = if active {
                    self.color(k.pitch)
                } else if black {
                    gpui::rgb(0x262832).into()
                } else {
                    gpui::rgb(0xe4e3de).into()
                };
                let width = k.width() - 2.;
                self.fill(
                    w,
                    [k.x - width / 2., 290., width, k.height()],
                    4.,
                    gpui::rgb(0x121417).into(),
                );
                self.fill(
                    w,
                    [
                        k.x - width / 2.,
                        290.,
                        width,
                        k.height() - if active { 2. } else { 7. },
                    ],
                    4.,
                    color,
                );
                if !black && k.pitch.is_multiple_of(12) {
                    self.label(
                        w,
                        cx,
                        (k.x - 14., 390.),
                        midi_name(k.pitch.into()),
                        gpui::rgb(0x282a32).into(),
                    );
                }
            }
        }
    }
    fn solo(&self, w: &mut Window) {
        let c = &self.p.theme.atelier.colors;
        let voice = self.p.frame.voices.iter().find(|v| active(v));
        let n = voice.map_or(self.p.selected, |v| v.pitch.round() as u8);
        let ink = self.color(n);
        let at = self
            .p
            .touch
            .map(|t| t.at)
            .or_else(|| voice.map(|v| v.contact));
        if let Some(surface) = &self.p.surface {
            surface.paint(
                w,
                &[self.pt(18., 16.), self.pt(982., 16.)],
                |_, _| self.pt(0., 269.).y,
                c.accent,
            );
        }
        match self.p.kind {
            Synth(_) => {
                self.fill(w, [14., 9., 972., 262.], 16., c.sunken);
                for i in 1..16 {
                    let x = 14. + i as f32 * 60.75;
                    self.line(w, &[(x, 18.), (x, 260.)], 1., c.grid);
                }
                for i in 1..8 {
                    let y = 10. + i as f32 * 32.;
                    self.line(w, &[(20., y), (978., y)], 1., c.grid);
                }
                if voice.is_none() {
                    self.wave(w, &self.p.cycle, c.accent, |t, v| {
                        (28. + 944. * t, 140. - 105. * v)
                    });
                }
                for v in self.p.frame.voices.iter().filter(|v| active(v)) {
                    self.wave(w, &v.points, self.color(v.pitch.round() as u8), |t, d| {
                        (28. + 944. * t, 140. - 105. * d.clamp(-1., 1.))
                    });
                }
            }
            Timpani => {
                self.dot(w, 500., 141., 136., gpui::rgb(0xad724c).into());
                self.dot(w, 500., 141., 128., c.sunken);
                for i in 0..12 {
                    let a = i as f32 * std::f32::consts::TAU / 12.;
                    self.dot(
                        w,
                        500. + a.cos() * 130.,
                        141. + a.sin() * 130.,
                        6.,
                        c.text_faint,
                    );
                }
                self.head(w, 500., 141., 121., voice, ink);
                if let Some(at) = at {
                    self.dot(w, 500. + 121. * at, 141., 8., ink);
                }
            }
            _ => {
                let shape = match self.p.kind {
                    Wind(end) => Shape::Bore(end),
                    Choir => Shape::Tract(tract_areas(voice)),
                    _ => Shape::Ring { contact: at },
                };
                let samples = voice.map_or_else(
                    || vec![0.; 64],
                    |v| body_points(v, self.p.frame.geometry, self.p.gain),
                );
                let mut plot = BodyPlot::new(shape, samples, ink, &self.p.theme);
                if voice.is_none() && at.is_none() {
                    plot = plot.inactive();
                }
                let bounds = if self.p.kind == Bell {
                    self.rect(360., 1., 280., 280.)
                } else {
                    self.rect(16., 25., 968., 232.)
                };
                plot.paint(w, bounds);
                if let Wind(end) = self.p.kind {
                    let count = if end == BoreEnd::Bell { 3 } else { 6 };
                    for i in 0..count {
                        let x = 304. + i as f32 * 61.;
                        let down = voice.is_some() && (n % 12) as usize <= i * 12 / count;
                        if end == BoreEnd::Bell {
                            self.fill(w, [x - 6., 82., 12., 58.], 4., c.text_faint);
                            self.fill(
                                w,
                                [x - 18., if down { 87. } else { 68. }, 36., 12.],
                                4.,
                                if down { ink } else { c.text_faint },
                            );
                        } else {
                            self.dot(w, x, 141., 10., c.text_faint);
                            self.dot(
                                w,
                                x,
                                141.,
                                7.,
                                if down && voice.is_some() {
                                    ink
                                } else {
                                    c.sunken
                                },
                            );
                        }
                    }
                }
            }
        }
    }
    fn head(&self, w: &mut Window, x: f32, y: f32, r: f32, v: Option<&MotionVoice>, ink: Hsla) {
        let Some(v) = v else { return };
        for row in 0..8 {
            for col in 0..8 {
                let dx = (col as f32 - 3.5) / 4.;
                let dy = (row as f32 - 3.5) / 4.;
                if dx * dx + dy * dy > 0.86 {
                    continue;
                }
                let value = displayed_motion(v.points[row * 8 + col], self.p.gain);
                self.dot(
                    w,
                    x + dx * r,
                    y + dy * r,
                    r * 0.12,
                    ink.opacity(value.abs()),
                );
            }
        }
    }
    fn kit(&self, w: &mut Window, cx: &mut App) {
        let c = &self.p.theme.atelier.colors;
        let pads = self.p.kind == Pads;
        for (i, &pitch) in (if pads { &PADS } else { &DRUMS }).iter().enumerate() {
            let voice = self.voice(pitch);
            let ink = self.color(pitch);
            let active = self.lit(pitch);
            let name = drum_name(pitch, pads, self.p.language);
            if pads {
                let x = 12. + 244. * (i % 4) as f32;
                let y = 10. + 140. * (i / 4) as f32;
                self.fill(
                    w,
                    [x, y, 234., 131.],
                    13.,
                    if active { ink } else { c.grid },
                );
                self.fill(w, [x + 3., y + 3., 228., 125.], 11., c.sunken);
                self.fill(w, [x + 14., y + 13., 35., 6.], 3., ink);
                self.label(w, cx, (x + 14., y + 92.), name.to_owned(), c.text);
                let values = voice.map(|v| v.points.as_slice()).unwrap_or(if i == 0 {
                    self.p.cycle.as_slice()
                } else {
                    &[]
                });
                self.wave(w, values, ink, |t, d| {
                    (x + 14. + 204. * t, y + 57. - 34. * d)
                });
            } else {
                let (x, y, r) = HEADS[i];
                let cymbal = drum_geometry(pitch) == MotionGeometry::Plate;
                let edge = if active {
                    ink
                } else if cymbal {
                    gpui::rgb(0xc3944c).into()
                } else {
                    c.text_faint
                };
                self.dot(w, x, y, r, edge);
                self.dot(w, x, y, r - 5., c.sunken);
                if cymbal {
                    for k in 1..=5 {
                        self.dot(
                            w,
                            x,
                            y,
                            (r - 6.) * (1. - k as f32 * 0.14),
                            edge.opacity(0.10),
                        );
                    }
                    self.dot(w, x, y, 10., edge);
                } else {
                    self.dot(w, x, y, r - 10., edge.opacity(0.1));
                }
                self.head(w, x, y, r - 6., voice, ink);
                self.label(w, cx, (x - r * 0.58, y + r * 0.18), name.to_owned(), c.text);
            }
        }
    }

    fn courses(&self, w: &mut Window, cx: &mut App) {
        let c = &self.p.theme.atelier.colors;
        let kind = self.p.kind;
        let wood = gpui::hsla(0.084, 0.6, 0.58, 1.);
        let (low, n) = kind.courses();
        let upper: Vec<_> = (0..n)
            .map(|i| {
                let (x, y, _) = course(kind, i);
                self.pt(x, y)
            })
            .collect();
        let lower: Vec<_> = (0..n)
            .map(|i| {
                let (x, _, y) = course(kind, i);
                self.pt(x, y)
            })
            .collect();
        if kind != Mallet {
            let mut rim = upper.clone();
            rim.extend(lower.iter().rev());
            polygon(w, &rim, c.sunken);
            if let Some(surface) = &self.p.surface {
                surface.paint(
                    w,
                    &upper,
                    |x, _| {
                        let t = (x - self.b.left()) / self.b.size.width;
                        self.pt(
                            0.,
                            if kind == Harp {
                                399. - 242. * t
                            } else {
                                412. - 83. * t
                            },
                        )
                        .y
                    },
                    c.accent,
                );
            }
            for path in [&upper, &lower] {
                paint::polyline(w, path, self.s * 20., wood);
                paint::polyline(w, path, self.s * 10., c.sunken);
            }
            self.line(w, &[(33., 54.), (33., 399.)], 19., wood);
            if kind == Dulcimer {
                self.line(w, &[(965., 111.), (965., 329.)], 15., wood);
            }
        } else {
            if let Some(surface) = &self.p.surface {
                surface.paint(w, &upper, |_, _| self.pt(0., 395.).y, c.accent);
            }
            for y in [151., 285.] {
                self.line(w, &[(25., y), (975., y)], 12., c.text_faint);
            }
        }
        for i in 0..n {
            let pitch = low + i as u8;
            let (x, a, b) = course(kind, i);
            let ink = self.color(pitch);
            let lit = self.lit(pitch);
            let black = matches!(pitch % 12, 1 | 3 | 6 | 8 | 10);
            let rest = if pitch.is_multiple_of(12) {
                gpui::rgb(0xd26256).into()
            } else if pitch % 12 == 5 {
                gpui::rgb(0x519ecb).into()
            } else {
                c.text_faint
            };
            if kind == Mallet {
                self.fill(
                    w,
                    [x - 11., a, 22., b - a],
                    5.,
                    if lit {
                        ink
                    } else if black {
                        gpui::rgb(0x795345).into()
                    } else {
                        wood
                    },
                );
                for y in [a + 0.22 * (b - a), b - 0.22 * (b - a)] {
                    self.dot(w, x, y, 3., c.sunken);
                }
            } else {
                self.line(
                    w,
                    &[(x, a), (x, b)],
                    if black { 1.2 } else { 2.1 },
                    if lit { ink } else { rest },
                );
                self.dot(w, x, a, 3.4, rest);
            }
            if pitch.is_multiple_of(12) {
                self.label(w, cx, (x - 10., b + 10.), midi_name(pitch.into()), c.text);
            }
            let map = |t: f32, d: f32| (x + d * 11., b - t * (b - a));
            if let Some(v) = self.voice(pitch) {
                self.wave(
                    w,
                    &body_points(v, self.p.frame.geometry, self.p.gain),
                    ink,
                    map,
                );
                self.dot(w, x, b - v.contact * (b - a), 6., ink);
            }
            if let Some(t) = self.p.touch.filter(|t| t.pitch == pitch) {
                if kind == Harp {
                    self.wave(w, &pulled_string(t.at, t.pull), ink, map);
                }
                self.dot(w, x, b - t.at * (b - a), 8., ink);
            }
        }
    }
    fn strings(&self, w: &mut Window, cx: &mut App) {
        let c = &self.p.theme.atelier.colors;
        let bass = self.p.kind == Bass;
        let wood = if bass {
            c.accent
        } else {
            gpui::hsla(0.065, 0.68, 0.52, 1.)
        };
        let open = self.p.kind.tuning();
        let top: Vec<_> = (0..=96)
            .map(|i| {
                let t = i as f32 / 96.;
                let half = (4. * t * (1. - t)).sqrt()
                    * (198. - 112. * (-((t - 0.42) / 0.145).powi(2)).exp());
                self.pt(496. + 489. * t, 220. - half)
            })
            .collect();
        let mirror = |y| self.b.center().y + (self.b.center().y - y);
        let mut rim = top.clone();
        rim.extend(top.iter().rev().skip(1).map(|p| point(p.x, mirror(p.y))));
        polygon(w, &rim, c.sunken);
        polygon(w, &rim, wood.opacity(0.23));
        paint::polyline(w, &rim, self.s * 8., wood);
        if let Some(surface) = &self.p.surface {
            surface.paint(w, &top, |_, y| mirror(y), c.accent);
        }
        if bass {
            for x in [680., 772.] {
                self.fill(w, [x, 145., 24., 150.], 5., c.sunken);
            }
            for x in [866., 918.] {
                self.dot(w, x, 309., 15., c.text_faint);
                self.dot(w, x, 309., 10., c.sunken);
            }
        } else {
            for sign in [-1., 1.] {
                let y = 220. + sign * 88.;
                self.line(
                    w,
                    &[
                        (715., y - 7.),
                        (730., y - 12.),
                        (766., y + 12.),
                        (789., y + 7.),
                    ],
                    7.,
                    c.sunken,
                );
                self.dot(w, 715., y - 7., 7., c.sunken);
                self.dot(w, 789., y + 7., 7., c.sunken);
            }
            self.fill(w, [843., 153., 14., 134.], 5., wood);
            self.line(
                w,
                &[(853., 176.), (970., 220.), (853., 264.)],
                15.,
                c.sunken,
            );
        }
        self.fill(w, [12., 154., 130., 132.], 20., c.sunken);
        self.fill(
            w,
            [140., 155., stop(20) - 140., 130.],
            5.,
            gpui::rgb(0x302931).into(),
        );
        for i in 0..=20 {
            let x = stop(i);
            if bass || i == 0 {
                self.line(
                    w,
                    &[(x, 155.), (x, 285.)],
                    if i == 0 { 6. } else { 1.6 },
                    c.text_faint,
                );
            }
            if matches!(i, 3 | 5 | 7 | 9 | 12 | 15 | 17) {
                self.dot(w, (x + stop(i - 1)) / 2., 220., 4., c.text_faint);
            }
        }
        for (i, &pitch) in open.iter().enumerate() {
            let y = 268. - i as f32 * 32.;
            let peg = 36. + (i % 2) as f32 * 43.;
            self.dot(w, peg, y, 9., wood);
            self.line(
                w,
                &[(peg, y), (850., y)],
                if bass { 4.5 - i as f32 * 0.8 } else { 2. },
                gpui::rgb(0xd3c8b8).into(),
            );
            self.label(w, cx, (101., y - 20.), midi_name(pitch.into()), c.text);
        }
        let show = |w: &mut Window, pitch: u8, i: usize, points: &[f32], at: f32| {
            let ink = self.color(pitch);
            let y = 268. - i as f32 * 32.;
            let start = stop(pitch.saturating_sub(open[i]).min(20));
            self.wave(w, points, ink, |t, d| {
                (850. - t * (850. - start), y - 15. * d)
            });
            self.dot(w, start, y, 9., ink);
            let x = 850. - at * (850. - start);
            if !bass {
                let offset = self.p.frame.pressure.clamp(0., 1.) * 24.;
                self.line(
                    w,
                    &[(x - 22., 14. + offset), (x + 21., 401. + offset)],
                    8.,
                    wood,
                );
                self.line(
                    w,
                    &[(x - 14., 14. + offset), (x + 29., 401. + offset)],
                    3.,
                    c.text,
                );
            }
            self.dot(w, x, y, 6., ink);
        };
        for v in self.p.frame.voices.iter().filter(|v| active(v)) {
            let n = v.pitch.round() as u8;
            let i = self.p.touch.filter(|t| t.pitch == n).map_or_else(
                || open.iter().rposition(|&o| o <= n).unwrap_or(0),
                |t| t.lane,
            );
            show(
                w,
                n,
                i,
                &body_points(v, MotionGeometry::String, self.p.gain),
                v.contact,
            );
        }
        if let Some(t) = self.p.touch {
            show(w, t.pitch, t.lane, &pulled_string(t.at, t.pull), t.at);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn every_course_and_pad_selects_its_drawn_note() {
        for kind in [Harp, Mallet, Dulcimer] {
            let (low, count) = kind.courses();
            for i in 0..count {
                let (x, a, b) = course(kind, i);
                let hit = kind.hit(x, (a + b) / 2., 60, 0).unwrap();
                assert_eq!(hit.pitch, low + i as u8);
                assert!((hit.at - 0.5).abs() < 0.001);
            }
        }
        for (i, &(x, y, _)) in HEADS.iter().enumerate() {
            assert_eq!(Kit.hit(x, y, 36, 0).unwrap().pitch, DRUMS[i]);
            assert_eq!(
                Pads.hit(
                    130. + 244. * (i % 4) as f32,
                    75. + 140. * (i / 4) as f32,
                    36,
                    0
                )
                .unwrap()
                .pitch,
                PADS[i]
            );
        }
    }
    #[test]
    fn twelfth_position_sounds_an_octave_above_each_open_string() {
        for kind in [Bass, Violin] {
            for (i, open) in kind.tuning().into_iter().enumerate() {
                let y = 268. - 32. * i as f32;
                assert_eq!(kind.hit(780., y, 60, 0).unwrap().pitch, open);
                assert_eq!(kind.hit(stop(12) - 2., y, 60, 0).unwrap().pitch, open + 12);
            }
        }
    }
}
