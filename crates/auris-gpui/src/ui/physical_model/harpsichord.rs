//! Plan view of the harpsichord, on the grand's keyboard.
//!
//! A harpsichord is not a piano with a different sound, and what it does not have is most of the
//! picture: no hammers, no dampers lifted by a pedal, no pedals, no iron frame. A key lifts a
//! jack past its string and a quill plucks it; which strings a key reaches is the registration —
//! two choirs at the played pitch, a third an octave above on a bridge of its own, and a batten
//! of felt that can be slid against one of them. So the strings run straight back from the nut in
//! their three choirs, the ones the registration has drawn bright and the rest faint, with the
//! three rows of jacks across them where they are plucked.
use super::super::{paint, physical_bodies::polygon};
use super::grand::{TOP, keys};
use super::*;
use gpui::{Window, point, size};

/// Where every string leaves the nut.
const NUT: f32 = 308.;

/// The three choirs: how far each string lies from the middle of its key, the share of the
/// eight-foot length it sounds, and where its row of jacks crosses it. The front eight-foot,
/// the back eight-foot and the four-foot, whose jacks stand nearest the nut because its strings
/// are half as long.
const CHOIRS: [(f32, f32, f32); 3] = [(-1.7, 1., 289.), (1.7, 1., 280.), (0., 0.5, 298.)];

/// Which choirs a registration plays: both eight-foots, all three, or one eight-foot — alone,
/// or with the buff stop against it.
pub(super) fn engaged(registration: u8) -> [bool; 3] {
    match registration {
        0 => [true, true, false],
        1 => [true, true, true],
        _ => [true, false, false],
    }
}

/// Whether the buff stop is on: the registration called lute.
pub(super) fn buffed(registration: u8) -> bool {
    registration >= 3
}

/// The sounding length of the eight-foot string over a key at `x`. The bass is long and the
/// treble short, and not in proportion: an instrument scaled truly would be five metres long.
fn length(x: f32) -> f32 {
    let t = ((x - 41.) / 918.).clamp(0., 1.);
    46. + 222. * (1. - t).powf(1.7)
}

#[allow(clippy::too_many_arguments)]
pub(super) fn draw(
    window: &mut Window,
    b: Bounds<Pixels>,
    theme: &Theme,
    frame: &MotionFrame,
    gain: f32,
    effects: bool,
    surface: &Surface,
    registration: u8,
) {
    let c = &theme.atelier.colors;
    let wire = c.text_faint;
    let wood: Hsla = gpui::rgb(0x9a6a42).into();
    let drawn = engaged(registration);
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
    // A string is a hair's width at any size, which a line scaled with the drawing is not.
    let string = |w: &mut Window, x: f32, from: f32, to: f32, color: Hsla| {
        let width = (sx * 1.3).clamp(px(0.5), px(1.));
        let top = p(x, from.min(to));
        paint::rounded_rect(
            w,
            Bounds::new(
                point(top.x - width / 2., top.y),
                size(width, sy * (to - from).abs()),
            ),
            px(0.),
            color,
        );
    };
    let sounding = |pitch: u8| {
        frame
            .voices
            .iter()
            .find(|v| active(v) && v.pitch.round() == f32::from(pitch))
    };

    // The case: a straight spine down the bass side, a short tail, and a bentside that follows
    // the bridge down to the cheek.
    let rim: Vec<_> = [p(10., 455.), p(10., 10.)]
        .into_iter()
        .chain((0..=40).map(|step| {
            let x = 41. + 918. * step as f32 / 40.;
            p(x + 22., NUT - length(x) - 30.)
        }))
        .chain([
            p(990., NUT - length(959.) - 22.),
            p(990., 455.),
            p(10., 455.),
        ])
        .collect();
    polygon(window, &rim, c.sunken);
    for (width, color) in [(18., wood), (14., c.sunken), (10., wood.opacity(0.18))] {
        paint::polyline(window, &rim, sx * width, color);
    }
    surface.paint(
        window,
        &rim[1..rim.len() - 2],
        |_, _| p(0., 268.).y,
        c.accent,
    );

    // The rose in the soundboard, between the two bridges.
    let rose: Vec<_> = (0..=32)
        .map(|step| {
            let a = step as f32 * std::f32::consts::TAU / 32.;
            p(420. + 17. * a.cos(), 206. + 17. * a.sin())
        })
        .collect();
    paint::polyline(window, &rose, sx * 4., wood);
    for petal in 0..6 {
        let a = petal as f32 * std::f32::consts::FRAC_PI_3;
        paint::polyline(
            window,
            &[p(420., 206.), p(420. + 15. * a.cos(), 206. + 15. * a.sin())],
            sx * 1.6,
            wood.opacity(0.7),
        );
    }

    // The bridges: the eight-foot's along the bentside, the four-foot's half way to it.
    let resonance = frame.body.iter().fold(0_f32, |peak, v| peak.max(v.abs()));
    for (share, thick, choir) in [(1., 9., 0), (0.5, 6., 2)] {
        let path: Vec<_> = keys().map(|k| p(k.x, NUT - share * length(k.x))).collect();
        let heard = if drawn[choir] { 1. } else { 0.35 };
        paint::polyline(window, &path, sx * thick, wood.opacity(0.55 * heard));
        paint::polyline(
            window,
            &path,
            sx * 3.,
            c.accent
                .opacity(heard * (0.3 + 0.7 * displayed_motion(resonance, gain))),
        );
    }

    // The wrestplank, with a tuning pin for every string, and the nut at its far edge.
    block(window, 24., NUT + 3., 952., 46., 4., wood.opacity(0.32));
    block(window, 28., NUT - 2., 944., 5., 2., wood);
    for k in keys() {
        for (choir, &(aside, share, _)) in CHOIRS.iter().enumerate() {
            let x = k.x + aside;
            let lit = drawn[choir] && sounding(k.pitch).is_some();
            if !lit {
                string(
                    window,
                    x,
                    NUT,
                    NUT - share * length(k.x),
                    wire.opacity(if drawn[choir] { 0.62 } else { 0.13 }),
                );
            }
            block(
                window,
                x - 1.3,
                NUT + 12. + 12. * choir as f32,
                2.6,
                2.6,
                1.3,
                wire.opacity(if drawn[choir] { 0.9 } else { 0.35 }),
            );
        }
    }

    // The registers: a slide for each row of jacks, drawn to the right when it is on.
    for (choir, &(aside, _, row)) in CHOIRS.iter().enumerate() {
        let on = drawn[choir];
        block(
            window,
            30.,
            row - 2.5,
            940.,
            5.,
            1.,
            if on {
                c.accent.opacity(0.3)
            } else {
                wire.opacity(0.12)
            },
        );
        let knob = if on { 978. } else { 968. };
        block(
            window,
            knob,
            row - 4.,
            10.,
            8.,
            3.,
            if on { c.accent } else { wire.opacity(0.5) },
        );
        for k in keys() {
            let x = k.x + aside;
            match sounding(k.pitch).filter(|_| on) {
                // A jack that has plucked stands on its key until the key is let go.
                Some(voice) => block(
                    window,
                    x - 2.4,
                    row - 4.5,
                    4.8,
                    9.,
                    1.,
                    surface::color(theme, voice.pitch),
                ),
                None => block(
                    window,
                    x - 1.4,
                    row - 3.,
                    2.8,
                    6.,
                    0.6,
                    wire.opacity(if on { 0.8 } else { 0.28 }),
                ),
            }
        }
    }
    // The buff stop: a batten of felt pads beside the nut, slid against the strings.
    if buffed(registration) {
        block(window, 30., NUT - 9., 940., 4., 1.5, c.accent);
    } else {
        block(window, 30., NUT - 13., 940., 3., 1.5, wire.opacity(0.16));
    }

    // The keyboard, in the colours a harpsichord has them: dark naturals and pale sharps.
    for black in [false, true] {
        for k in keys().filter(|k| k.black == black) {
            let held = frame
                .voices
                .iter()
                .any(|v| active(v) && v.held && v.pitch.round() == f32::from(k.pitch));
            let ink = if held {
                c.accent
            } else if black {
                gpui::rgb(0xe6dfcf).into()
            } else {
                gpui::rgb(0x2f2a27).into()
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
        let ink = surface::color(theme, voice.pitch);
        let points = body_points(voice, MotionGeometry::String, gain);
        let last = (points.len().max(2) - 1) as f32;
        for (choir, &(aside, share, _)) in CHOIRS.iter().enumerate() {
            if !drawn[choir] {
                continue;
            }
            let x = k.x + aside;
            let far = NUT - share * length(k.x);
            // The first choir shows how far the string swings; the others only that they sound.
            let swing = if choir == 0 { 27. } else { 9. };
            let trace = |side: f32| {
                points
                    .iter()
                    .enumerate()
                    .map(move |(i, v)| p(x + side * v * swing, NUT + (far - NUT) * i as f32 / last))
            };
            let path: Vec<_> = trace(1.).collect();
            if effects && choir == 0 {
                // Reflect the displacement about the resting string to show its excursion.
                let mut envelope = path.clone();
                envelope.extend(trace(-1.).rev());
                polygon(window, &envelope, ink.opacity(0.18));
                paint::polyline(window, &envelope, px(1.2), ink.opacity(0.78));
                paint::polyline(window, &path, sx * 10., ink.opacity(0.12));
            }
            paint::polyline(window, &path, (sx * 4.).clamp(px(1.), px(2.)), ink);
            block(window, x - 3., far - 3., 6., 6., 3., ink);
            // The quill, where it plucks: wide while it is bending the string, and a point once
            // it has slipped past.
            let pluck = NUT - voice.contact.clamp(0., 1.) * share * length(k.x);
            let reach = 3. + 5. * voice.excitation.clamp(0., 1.);
            block(window, x - reach, pluck - 1.5, 2. * reach, 3., 1.5, ink);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_registration_draws_the_choirs_it_plays() {
        assert_eq!(engaged(0), [true, true, false]);
        assert_eq!(engaged(1), [true, true, true]);
        assert_eq!(engaged(2), [true, false, false]);
        assert_eq!(engaged(3), [true, false, false]);
        assert!(buffed(3) && !buffed(2) && !buffed(0));
    }

    #[test]
    fn every_string_is_long_enough_to_be_plucked_where_its_jacks_stand() {
        let mut longest = f32::MAX;
        for k in keys() {
            let length = length(k.x);
            assert!(length < longest, "the strings shorten toward the treble");
            longest = length;
            for (aside, share, row) in CHOIRS {
                assert!(aside.abs() < 3., "a choir lies over its own key");
                let far = NUT - share * length;
                // The jacks cross between the nut and the bridge, and the case holds the bridge.
                assert!(
                    far + 4. < row && row + 4. < NUT,
                    "key {} row {row}",
                    k.pitch
                );
                assert!(far - 30. >= 10., "key {} leaves the case", k.pitch);
            }
        }
        // The four-foot is half the eight-foot, and its jacks are the nearest the nut.
        assert_eq!(CHOIRS[2].1, 0.5);
        assert!(CHOIRS[2].2 > CHOIRS[0].2 && CHOIRS[0].2 > CHOIRS[1].2);
    }
}
