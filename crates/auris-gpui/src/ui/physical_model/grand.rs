//! Plan view of the grand. Key centres register the action, strings and pointer hits.
use super::super::physical_stage::{
    GRAND_ASPECT, PLATE, body_surface, decay_surface, newest_voice,
};
use super::super::{paint, physical_bodies::polygon};
use super::*;
use auris_session::MOTION_PARTIALS;
use gpui::{Window, point, size};

pub(super) struct Surface {
    values: Vec<f32>,
    columns: usize,
    decay: bool,
}

impl Surface {
    fn board(frame: &MotionFrame, gain: f32) -> Self {
        Self {
            values: body_surface(&frame.body, GRAND_ASPECT, gain),
            columns: PLATE.0,
            decay: false,
        }
    }

    pub(super) fn new(view: &PhysicalView, frame: &MotionFrame) -> Self {
        match view.resonance {
            Resonance::Body => Self::board(frame, view.gain),
            Resonance::Decay => {
                let pitch = newest_voice(frame).map_or(f32::from(view.pitch), |v| v.pitch);
                Self {
                    values: decay_surface(&view.history, pitch),
                    columns: MOTION_PARTIALS,
                    decay: true,
                }
            }
        }
    }

    // Stretch each column from the curved inner rim to the action. The modal
    // coefficients come from the radiator, the spatial basis is illustrative.
    fn paint(&self, window: &mut Window, rim: &[Point<Pixels>], base: Pixels, color: Hsla) {
        let left = rim[0].x;
        let width = rim[rim.len() - 1].x - left;
        if width < px(1.) || self.values.iter().all(|&v| v == 0.) {
            return;
        }
        let rows = self.values.len() / self.columns;
        let depths: Vec<_> = (0..self.columns)
            .map(|i| {
                let t = i as f32 / (self.columns - 1) as f32;
                let x = left + width * (0.022 + 0.956 * t);
                let j = rim.partition_point(|p| p.x < x);
                let (a, b) = (rim[j - 1], rim[j]);
                let y = a.y + (b.y - a.y) * ((x - a.x) / (b.x - a.x));
                (x, base - y - width * 0.016)
            })
            .collect();
        let mut line = Vec::with_capacity(2 * self.columns);
        let mut rest = Vec::with_capacity(self.columns);
        for (row, samples) in self.values.chunks_exact(self.columns).enumerate() {
            let t = row as f32 / (rows - 1) as f32;
            let depth = if self.decay { 0.76 * (1. - t) } else { t };
            line.clear();
            rest.clear();
            let mut peak = 0_f32;
            for (&value, &(x, height)) in samples.iter().zip(&depths) {
                let y = base - height * depth;
                let scale = if self.decay { 0.21 } else { 0.16 };
                line.push(point(
                    x,
                    base - height * (depth + scale * value).clamp(0., 1.),
                ));
                rest.push(point(x, y));
                peak = peak.max(value.abs());
            }
            if peak > 0. {
                paint::polyline(window, &line, px(1.2), color.opacity(0.14 + 0.64 * peak));
                line.extend(rest.iter().rev().copied());
                polygon(window, &line, color.opacity(0.04 + 0.16 * peak));
            }
        }
    }
}

const WHITE: f32 = 18.;
const TOP: f32 = 360.;

#[derive(Clone, Copy)]
struct Key {
    pitch: u8,
    x: f32,
    black: bool,
}

fn keys() -> impl Iterator<Item = Key> {
    let mut left = 32.;
    (21..=108).map(move |pitch| {
        let black = matches!(pitch % 12, 1 | 3 | 6 | 8 | 10);
        let x = if black {
            left
        } else {
            left += WHITE;
            left - WHITE / 2.
        };
        Key { pitch, x, black }
    })
}

impl Key {
    fn width(self) -> f32 {
        if self.black { 11. } else { WHITE }
    }
    fn height(self) -> f32 {
        if self.black { 53. } else { 86. }
    }

    // The bass courses cross the tenor strings. The treble bridge follows the curved rim.
    fn pin(self) -> (f32, f32) {
        let x = self.x;
        if self.pitch < 45 {
            (x + 198., 36. + 0.00055 * (x - 100.).powi(2))
        } else {
            let t = ((x - 340.) / 600.).clamp(0., 1.);
            (x - 110. * (1. - t).powi(2), 48. + 188. * t * (2. - t))
        }
    }
}

fn hit(x: f32, y: f32) -> Option<u8> {
    keys()
        .filter(|k| (TOP..TOP + k.height()).contains(&y) && (x - k.x).abs() <= k.width() / 2.)
        .max_by_key(|k| k.black)
        .map(|k| k.pitch)
}

fn hue(pitch: f32) -> f32 {
    pitch.round().rem_euclid(12.) / 12.
}

pub(in crate::ui) fn color(theme: &Theme, pitch: f32) -> Hsla {
    let light = theme.atelier.colors.sunken.l > 0.5;
    gpui::hsla(hue(pitch), 0.88, if light { 0.36 } else { 0.68 }, 1.)
}

// A mouse event can span several keys. Sample more finely than the narrowest
// exposed white key so the path also respects the shorter black keys.
fn crossings(from: (f32, f32), to: (f32, f32)) -> impl Iterator<Item = Option<u8>> {
    let dx = to.0 - from.0;
    let dy = to.1 - from.1;
    let steps = (dx.abs().max(dy.abs()) / 4.).ceil().max(1.) as usize;
    (1..=steps).map(move |i| {
        let t = i as f32 / steps as f32;
        hit(from.0 + dx * t, from.1 + dy * t)
    })
}

pub(super) fn drag(
    app: &mut AurisApp,
    track: TrackId,
    position: Point<Pixels>,
    cx: &mut Context<AurisApp>,
) {
    let view = &mut app.physical_view;
    let (Some(touch), Some(bounds)) = (view.touch.as_mut(), view.grand_bounds.get()) else {
        return;
    };
    let (x, y) = paint::unit_of(bounds, position);
    let to = (x * 1000., (1. - y) * 500.);
    let from = (touch.at, touch.pull);
    (touch.at, touch.pull) = to;
    let mut current = touch.sounding.then_some(touch.pitch);
    for next in crossings(from, to) {
        if current == next {
            continue;
        }
        if let Some(pitch) = current {
            app.session.note_off(track, pitch);
        }
        if let Some(pitch) = next {
            app.session.note_on(track, pitch, 0.75);
            touch.pitch = pitch;
            view.pitch = pitch;
        }
        current = next;
        touch.sounding = next.is_some();
        cx.notify();
    }
}

pub(super) fn view(
    frame: MotionFrame,
    view: &PhysicalView,
    surface: Surface,
    theme: &Theme,
    cx: &mut Context<AurisApp>,
) -> AnyElement {
    let gain = view.gain;
    let effects = !view.effects_disabled;
    let theme = theme.clone();
    let area = view.grand_bounds.clone();
    let layout = area.clone();
    let mut panel = div()
        .id("grand-piano")
        .debug_selector(|| "grand-piano".into())
        .w_full()
        .flex_shrink_0()
        .child(
            canvas(
                move |bounds, _, _| layout.set(Some(bounds)),
                move |bounds, _, window, _| {
                    paint::clipped(window, bounds, |window| {
                        draw(window, bounds, &theme, &frame, gain, effects, &surface);
                    });
                },
            )
            .size_full(),
        )
        .on_mouse_down(
            MouseButton::Left,
            cx.listener(move |app, event: &MouseDownEvent, _, cx| {
                let Some(bounds) = area.get() else { return };
                let (x, y) = paint::unit_of(bounds, event.position);
                let Some(pitch) = hit(x * 1000., (1. - y) * 500.) else {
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
                app.physical_view.pitch = pitch;
                app.session.note_on(track, pitch, 0.75);
                app.physical_view.touch = Some(Touch {
                    lane: LANES,
                    pitch,
                    at: x * 1000.,
                    pull: (1. - y) * 500.,
                    sounding: true,
                });
                cx.stop_propagation();
                cx.notify();
            }),
        )
        .on_mouse_up(
            MouseButton::Left,
            cx.listener(|app, _: &MouseUpEvent, _, cx| app.release_physical_body(cx)),
        );
    panel.style().aspect_ratio = Some(2.);
    panel.into_any_element()
}

/// Grid tiles keep their own selection gestures and always show the live board.
pub(super) fn thumbnail(frame: MotionFrame, theme: Theme) -> AnyElement {
    div()
        .debug_selector(|| "grand-thumbnail".into())
        .size_full()
        .child(
            canvas(
                |_, _, _| {},
                move |bounds, _, window, _| {
                    let width = bounds.size.width.min(bounds.size.height * 2.);
                    if width < px(1.) {
                        return;
                    }
                    let half = point(width / 2., width / 4.);
                    let fitted = Bounds::new(bounds.center() - half, size(width, width / 2.));
                    let gain = 24.;
                    let board = Surface::board(&frame, gain);
                    paint::clipped(window, fitted, |window| {
                        draw(window, fitted, &theme, &frame, gain, true, &board);
                    });
                },
            )
            .size_full(),
        )
        .into_any_element()
}

fn draw(
    window: &mut Window,
    b: Bounds<Pixels>,
    theme: &Theme,
    frame: &MotionFrame,
    gain: f32,
    effects: bool,
    surface: &Surface,
) {
    let c = &theme.atelier.colors;
    let steel = c.text_faint;
    let sx = b.size.width / 1000.;
    let sy = b.size.height / 500.;
    let p = |x: f32, y: f32| point(b.left() + sx * x, b.top() + sy * y);
    let block = |w: &mut Window, x: f32, y: f32, width: f32, height: f32, r: f32, color: Hsla| {
        paint::rounded_rect(
            w,
            Bounds::new(p(x, y), size(sx * width, sy * height)),
            sx * r,
            color,
        );
    };
    let curve = |a: (f32, f32), b: (f32, f32), d: (f32, f32), e: (f32, f32)| {
        (0..=28).map(move |i| {
            let t = i as f32 / 28.;
            let u = 1. - t;
            let coord = |a, b, d, e| {
                u * u * u * a + 3. * u * u * t * b + 3. * u * t * t * d + t * t * t * e
            };
            p(coord(a.0, b.0, d.0, e.0), coord(a.1, b.1, d.1, e.1))
        })
    };
    for (x, offset) in [(458., -9.), (500., 0.), (542., 9.)] {
        let down = frame.pedal && x == 542.;
        let color = if down { c.accent } else { steel };
        let y = if down { 489. } else { 481. };
        let stem = [p(x, 450.), p(x + offset, y)];
        paint::polyline(window, &stem, sx * 14., color.opacity(0.55));
        block(window, x + offset - 10., y - 13., 20., 20., 10., color);
    }
    let rim: Vec<_> = [p(10., 455.)]
        .into_iter()
        .chain(curve((10., 110.), (10., 43.), (47., 10.), (110., 10.)))
        .chain(curve((461., 10.), (644., 10.), (583., 155.), (914., 174.)))
        .chain(curve((914., 174.), (965., 177.), (990., 208.), (990., 258.)).skip(1))
        .chain([p(990., 455.), p(10., 455.)])
        .collect();
    polygon(window, &rim, c.sunken);
    for (width, color) in [(18., steel), (14., c.sunken), (10., steel.opacity(0.18))] {
        paint::polyline(window, &rim, sx * width, color);
    }
    surface.paint(window, &rim[1..rim.len() - 2], p(0., 304.).y, c.accent);
    let resonance = frame.body.iter().fold(0_f32, |peak, v| peak.max(v.abs()));
    for bridge in [
        curve((218., 70.), (327., 45.), (408., 67.), (496., 106.)),
        curve((330., 101.), (505., 183.), (708., 253.), (968., 264.)),
    ] {
        let path: Vec<_> = bridge.collect();
        paint::polyline(window, &path, sx * 10., steel.opacity(0.24));
        paint::polyline(
            window,
            &path,
            sx * 3.,
            c.accent
                .opacity(0.3 + 0.7 * displayed_motion(resonance, gain)),
        );
    }
    for (x, y, r) in [
        (536., 87., 18.),
        (610., 151., 14.),
        (668., 181., 12.),
        (736., 202., 10.),
        (790., 215., 8.),
    ] {
        block(window, x - r, y - r, 2. * r, 2. * r, r, steel.opacity(0.6));
        block(
            window,
            x - r + 2.,
            y - r + 2.,
            2. * r - 4.,
            2. * r - 4.,
            r - 2.,
            c.sunken,
        );
    }
    for k in keys() {
        let (x, y) = k.pin();
        paint::polyline(
            window,
            &[p(k.x, 307.), p(x, y)],
            (sx * 1.6).clamp(px(0.4), px(0.85)),
            steel.opacity(if k.pitch < 45 { 0.74 } else { 0.43 }),
        );
        block(window, x - 2.4, y - 2.4, 4.8, 4.8, 2.4, steel);
        if frame
            .voices
            .iter()
            .any(|v| active(v) && v.pitch.round() == f32::from(k.pitch))
        {
            continue;
        }
        block(window, k.x - 0.8, 304., 1.6, 55., 0., steel);
        block(window, k.x - 3.6, 327., 7.2, 20., 1., steel.opacity(0.65));
        block(
            window,
            k.x - 3.5,
            if frame.pedal { 286. } else { 300. },
            7.,
            3.,
            1.,
            steel,
        );
    }
    for rib in [
        curve((23., 307.), (89., 219.), (165., 116.), (224., 20.)),
        curve((297., 307.), (364., 214.), (457., 102.), (506., 21.)),
        curve((575., 192.), (568., 147.), (584., 113.), (610., 89.)),
        curve((710., 234.), (706., 205.), (706., 176.), (719., 151.)),
        curve((838., 253.), (840., 218.), (828., 205.), (830., 176.)),
    ] {
        let path: Vec<_> = rib.collect();
        paint::polyline(window, &path, sx * 9., steel);
        paint::polyline(window, &path, sx * 6., c.sunken);
    }
    for black in [false, true] {
        for k in keys().filter(|k| k.black == black) {
            let held = frame
                .voices
                .iter()
                .any(|v| active(v) && v.held && v.pitch.round() == f32::from(k.pitch));
            let ink = if held {
                c.accent
            } else if black {
                gpui::rgb(0x30333b).into()
            } else {
                gpui::rgb(0xe2e4e9).into()
            };
            let w = k.width() - 1.2;
            block(
                window,
                k.x - w / 2.,
                TOP,
                w,
                k.height(),
                1.8,
                gpui::rgb(0x17191f).into(),
            );
            block(
                window,
                k.x - w / 2.,
                TOP,
                w,
                k.height() - if held { 1. } else { 4. },
                1.8,
                ink,
            );
        }
    }
    for voice in frame.voices.iter().rev().filter(|v| active(v)) {
        let Some(k) = keys().find(|k| f32::from(k.pitch) == voice.pitch.round()) else {
            continue;
        };
        let ink = color(theme, voice.pitch);
        let (x, y) = k.pin();
        let points = body_points(voice, MotionGeometry::String, gain);
        let path: Vec<_> = points
            .iter()
            .enumerate()
            .map(|(i, v)| {
                let t = i as f32 / (points.len() - 1) as f32;
                p(k.x + (x - k.x) * t + v * 27., 307. + (y - 307.) * t)
            })
            .collect();
        if effects {
            // Reflect the displacement about the resting course to show its excursion.
            let mut envelope = path.clone();
            envelope.extend(points.iter().enumerate().rev().map(|(i, v)| {
                let t = i as f32 / (points.len() - 1) as f32;
                p(k.x + (x - k.x) * t - v * 27., 307. + (y - 307.) * t)
            }));
            polygon(window, &envelope, ink.opacity(0.18));
            paint::polyline(window, &envelope, px(1.2), ink.opacity(0.78));
            paint::polyline(window, &path, sx * 10., ink.opacity(0.12));
        }
        paint::polyline(window, &path, (sx * 4.).clamp(px(1.), px(2.)), ink);
        block(window, x - 4., y - 4., 8., 8., 4., ink);
        let hammer = 327. - 20. * voice.excitation.clamp(0., 1.);
        block(window, k.x - 1., hammer, 2., 359. - hammer, 0., ink);
        block(window, k.x - 4., hammer, 8., 20., 2., ink);
        block(
            window,
            k.x - 4.,
            if voice.held || frame.pedal {
                286.
            } else {
                300.
            },
            8.,
            4.,
            1.,
            ink,
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn semitones_divide_the_hue_circle_evenly() {
        for pitch in 21..=96 {
            let p = pitch as f32;
            assert_eq!(hue(p), hue(p + 12.));
            assert!(((hue(p + 1.) - hue(p)).rem_euclid(1.) - 1. / 12.).abs() < 1e-6);
        }
    }

    #[test]
    fn fast_glissando_follows_the_key_tops_in_both_directions() {
        let sweep = |x, end, y| {
            let mut notes: Vec<_> = hit(x, y)
                .into_iter()
                .chain(crossings((x, y), (end, y)).flatten())
                .collect();
            notes.dedup();
            notes
        };
        assert_eq!(sweep(41., 95., 380.), [21, 22, 23, 24, 25, 26]);
        assert_eq!(sweep(95., 41., 430.), [26, 24, 23, 21]);
    }

    #[test]
    fn grand_uses_the_observed_board_and_newest_notes_partial_history() {
        let mut view = PhysicalView::default();
        let mut frame = MotionFrame {
            active: 1,
            ..Default::default()
        };
        frame.body[0] = 0.01;
        frame.voices[0].pitch = 67.;
        frame.voices[0].level = 0.5;
        frame.voices[0].partials[2] = 0.3;
        view.accept_frame(frame);
        let board = Surface::new(&view, &frame);
        assert!(board.values.iter().any(|&v| v > 0.));
        assert!(board.values[..PLATE.0].iter().all(|&v| v == 0.));
        view.resonance = Resonance::Decay;
        let decay = Surface::new(&view, &frame);
        let latest = decay.values.last_chunk::<MOTION_PARTIALS>().unwrap();
        assert_eq!(latest[2], 1.);
        assert_eq!(latest[0], 0.);
    }

    #[test]
    fn key_fronts_and_overlapping_accidentals_play_the_drawn_pitch() {
        assert_eq!(keys().filter(|k| !k.black).count(), 52);
        for k in keys() {
            assert_eq!(hit(k.x, TOP + 10.), Some(k.pitch));
            if k.black {
                assert_eq!(hit(k.x - 2., TOP + 70.), Some(k.pitch - 1));
                assert_eq!(hit(k.x + 2., TOP + 70.), Some(k.pitch + 1));
            }
        }
        assert_eq!(hit(500., 310.), None);
        assert_eq!(hit(500., 480.), None);
    }
}
