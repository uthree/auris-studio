//! Strings stopped along a neck, seen from above: the bass, the violin family, the two-stringed
//! fiddles and the hurdy-gurdy, and the lutes whose bodies are a drum, a gourd or a bowl.
//!
//! They share one layout, the nut at 140 and the bridge at 850, so a place along a string
//! means the same thing on all of them. What differs is what is strung, the box the bridge
//! stands on and what sets the string going.
use super::super::{paint, physical_bodies::polygon};
use super::instrument::{Bowing, Drawing, Kind, Lutes, stop, string_rows};
use super::*;
use gpui::{App, Window, point};

/// The outline of a body: where it starts along the drawing, how long it is, and half its
/// width at each place along that length.
struct Outline {
    left: f32,
    length: f32,
    half: fn(f32) -> f32,
}

/// A rounded end, zero at both tips.
fn bout(t: f32) -> f32 {
    (4. * t * (1. - t)).max(0.).sqrt()
}

fn outline(kind: Kind) -> Outline {
    let waisted = |t: f32| bout(t) * (198. - 112. * (-((t - 0.42) / 0.145).powi(2)).exp());
    let (left, length, half): (f32, f32, fn(f32) -> f32) = match kind {
        Kind::Bowed(Bowing::Viola, _) => (512., 473., |t| {
            bout(t) * (198. - 108. * (-((t - 0.42) / 0.145).powi(2)).exp())
        }),
        Kind::Bowed(Bowing::Cello, _) => (478., 498., |t| {
            bout(t) * (202. - 108. * (-((t - 0.42) / 0.15).powi(2)).exp())
        }),
        // A bass's shoulders slope into its neck where a violin's are square.
        Kind::Bowed(Bowing::Contrabass, _) => (466., 510., |t| {
            bout(t).powf(1.5 - 0.5 * t) * (204. - 96. * (-((t - 0.44) / 0.15).powi(2)).exp())
        }),
        // Six sides of wood, one end closed with python skin.
        Kind::Bowed(Bowing::Erhu, _) => (748., 204., |t| {
            96. * (0.55 + 2.4 * t).min(1.).min(0.55 + 2.4 * (1. - t))
        }),
        // A box that widens toward the tail.
        Kind::Bowed(Bowing::MorinKhuur, _) => (610., 372., |t| 112. + 78. * t),
        Kind::Bowed(Bowing::HurdyGurdy, _) => (410., 572., |t| 168. * bout(t).powf(0.45)),
        // A square drum, its corners eased.
        Kind::Lute(Lutes::Shamisen) => (650., 330., |t| {
            162. * (1. - (2. * t - 1.).powi(8)).max(0.).powf(0.125)
        }),
        Kind::Lute(Lutes::Ukulele) => (570., 410., |t| {
            bout(t) * (176. - 66. * (-((t - 0.4) / 0.16).powi(2)).exp())
        }),
        Kind::Lute(Lutes::Banjo) => (576., 396., |t| 192. * bout(t)),
        // A gourd: round, and fullest behind the bridge.
        Kind::Lute(Lutes::Sitar) => (590., 392., |t| 186. * bout(t).powf(0.8) * (0.8 + 0.2 * t)),
        // A bowl of ribs that swells from the neck to the tail.
        Kind::Lute(Lutes::Oud) => (452., 532., |t| {
            198. * (std::f32::consts::PI * t.powf(0.72))
                .sin()
                .max(0.)
                .powf(0.72)
        }),
        _ => (496., 489., waisted),
    };
    Outline { left, length, half }
}

impl Drawing<'_> {
    pub(super) fn strings(&self, w: &mut Window, cx: &mut App) {
        let c = &self.p.theme.atelier.colors;
        let kind = self.p.kind;
        let bass = kind == Kind::Bass;
        let wood = match kind {
            Kind::Bass => c.accent,
            Kind::Lute(Lutes::Shamisen) => gpui::hsla(0.05, 0.42, 0.34, 1.),
            Kind::Lute(Lutes::Banjo) => gpui::hsla(0.09, 0.2, 0.62, 1.),
            Kind::Lute(Lutes::Ukulele) => gpui::hsla(0.085, 0.58, 0.6, 1.),
            Kind::Lute(Lutes::Sitar) => gpui::hsla(0.07, 0.62, 0.44, 1.),
            Kind::Lute(Lutes::Oud) => gpui::hsla(0.09, 0.5, 0.56, 1.),
            Kind::Bowed(Bowing::Erhu | Bowing::MorinKhuur, _) => gpui::hsla(0.03, 0.55, 0.36, 1.),
            _ => gpui::hsla(0.065, 0.68, 0.52, 1.),
        };
        let open = kind.tuning(self.p.shift);
        let count = open.len();
        let (first, gap) = string_rows(count);
        let row = |i: usize| first - gap * i as f32;
        let span = gap * (count - 1) as f32;
        let shape = outline(kind);
        let top: Vec<_> = (0..=96)
            .map(|i| {
                let t = i as f32 / 96.;
                self.pt(shape.left + shape.length * t, 220. - (shape.half)(t))
            })
            .collect();
        let mirror = |y| self.b.center().y + (self.b.center().y - y);
        let mut rim = top.clone();
        rim.extend(top.iter().rev().map(|p| point(p.x, mirror(p.y))));
        if let Some(first) = rim.first().copied() {
            rim.push(first);
        }
        polygon(w, &rim, c.sunken);
        polygon(w, &rim, wood.opacity(0.23));
        paint::polyline(w, &rim, self.s * 8., wood);
        if let Some(surface) = &self.p.surface {
            surface.paint(w, &top, |_, y| mirror(y), c.accent);
        }
        self.fittings(w, kind, wood, (first, gap, count));
        // The head the pegs are in, and the neck.
        self.fill(
            w,
            [12., row(count - 1) - 18., 130., span + 36.],
            20.,
            c.sunken,
        );
        let board = [140., row(count - 1) - 17., stop(20) - 140., span + 34.];
        let fretless = matches!(kind, Kind::Bowed(Bowing::Erhu | Bowing::MorinKhuur, _));
        if fretless {
            // No fingerboard: the strings are stopped in the air above a bare neck.
            self.fill(w, [130., 213., 716., 14.], 5., wood);
        } else {
            self.fill(w, board, 5., gpui::rgb(0x302931).into());
        }
        let fretted = matches!(
            kind,
            Kind::Bass | Kind::Lute(Lutes::Ukulele | Lutes::Banjo | Lutes::Sitar)
        );
        for i in 0..=20 {
            let x = stop(i);
            if fretted || i == 0 {
                self.line(
                    w,
                    &[(x, board[1]), (x, board[1] + board[3])],
                    if i == 0 { 6. } else { 1.6 },
                    c.text_faint,
                );
            }
            if !fretless && matches!(i, 3 | 5 | 7 | 9 | 12 | 15 | 17) {
                self.dot(w, (x + stop(i - 1)) / 2., 220., 4., c.text_faint);
            }
        }
        if kind == Kind::Bowed(Bowing::HurdyGurdy, false)
            || kind == Kind::Bowed(Bowing::HurdyGurdy, true)
        {
            // The keybox: a tangent for every semitone, pressed against the string from the side.
            for i in 1..=20 {
                let x = stop(i);
                let down = self
                    .newest()
                    .is_some_and(|v| v.pitch.round() as u8 == open[0].saturating_add(i));
                self.fill(
                    w,
                    [x - 4., if down { 228. } else { 244. }, 8., 44.],
                    3.,
                    if down { self.color(open[0] + i) } else { wood },
                );
            }
        }
        let doubled = kind == Kind::Lute(Lutes::Oud);
        for (i, &pitch) in open.iter().enumerate() {
            let y = row(i);
            let peg = 36. + (i % 2) as f32 * 43.;
            self.dot(w, peg, y, 9., wood);
            let width = if bass { 4.5 - i as f32 * 0.8 } else { 2. };
            let steel = gpui::rgb(0xd3c8b8).into();
            if doubled {
                // Two strings to a course, never quite in tune with one another.
                for side in [-2.6, 2.6] {
                    self.line(w, &[(peg, y), (850., y + side)], 1.3, steel);
                }
            } else {
                self.line(w, &[(peg, y), (850., y)], width, steel);
            }
            self.label(w, cx, (101., y - 20.), midi_name(pitch.into()), c.text);
        }
        let bowed = matches!(kind, Kind::Bowed(bowing, false) if bowing != Bowing::HurdyGurdy);
        let show = |w: &mut Window, pitch: u8, i: usize, points: Option<&[f32]>, at: f32| {
            let ink = self.color(pitch);
            let y = row(i.min(count - 1));
            let start = stop(pitch.saturating_sub(open[i.min(count - 1)]).min(20));
            if let Some(points) = points {
                self.wave(w, points, ink, |t, d| {
                    (850. - t * (850. - start), y - 15. * d)
                });
            }
            self.dot(w, start, y, 9., ink);
            let x = 850. - at * (850. - start);
            if bowed {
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
                Some(&body_points(v, MotionGeometry::String, self.p.gain)),
                v.contact,
            );
        }
        if let Some(t) = self.p.touch {
            // A string under the bow is not pulled aside: only where the bow is, is drawn.
            show(w, t.pitch, t.lane, t.pulled().as_deref(), t.at);
        }
    }

    /// What stands on or is cut into a body: pickups, sound holes, a skin, a wheel.
    fn fittings(&self, w: &mut Window, kind: Kind, wood: Hsla, rows: (f32, f32, usize)) {
        let c = &self.p.theme.atelier.colors;
        let (first, gap, count) = rows;
        let top = first - gap * (count - 1) as f32;
        let sounding = self.newest();
        let skin: Hsla = gpui::rgb(0xe9e2d0).into();
        let bridge = |w: &mut Window, color: Hsla| {
            self.fill(w, [843., top - 19., 14., first - top + 38.], 5., color);
        };
        match kind {
            Kind::Bass => {
                for x in [680., 772.] {
                    self.fill(w, [x, 145., 24., 150.], 5., c.sunken);
                }
                for x in [866., 918.] {
                    self.dot(w, x, 309., 15., c.text_faint);
                    self.dot(w, x, 309., 10., c.sunken);
                }
            }
            Kind::Bowed(Bowing::Erhu, _) => {
                // The skin, and the small bridge that stands in the middle of it.
                self.dot(w, 850., 220., 62., skin.opacity(0.5));
                for i in -3..=3 {
                    let x = 850. + i as f32 * 16.;
                    self.line(w, &[(x - 30., 176.), (x + 30., 264.)], 1., c.text_faint);
                }
                self.fill(w, [843., 196., 14., 48.], 4., wood);
                // The loop of thread that is the erhu's nut.
                self.line(w, &[(140., 190.), (140., 250.)], 5., skin);
            }
            Kind::Bowed(Bowing::MorinKhuur, _) => {
                bridge(w, wood);
                for sign in [-1., 1.] {
                    let y = 220. + sign * 96.;
                    self.line(w, &[(700., y), (760., y - sign * 14.)], 6., c.sunken);
                }
                // The horse's head the neck ends in.
                self.poly(
                    w,
                    &[
                        (10., 214.),
                        (30., 168.),
                        (66., 150.),
                        (96., 172.),
                        (74., 196.),
                        (98., 226.),
                    ],
                    wood,
                );
                self.dot(w, 62., 176., 4., c.sunken);
            }
            Kind::Bowed(Bowing::HurdyGurdy, _) => {
                bridge(w, wood);
                // Drones either side of the melody string: the trompette on its loose bridge,
                // the dog, and the bourdon.
                let live = sounding.map(|v| self.color(v.pitch.round() as u8));
                for (sign, dog) in [(-1., true), (1., false)] {
                    let y = 220. + sign * 58.;
                    self.line(
                        w,
                        &[(150., y), (850., y)],
                        if dog { 1.6 } else { 2.6 },
                        live.map_or(c.text_faint, |ink| ink.opacity(0.7)),
                    );
                    if dog {
                        self.poly(
                            w,
                            &[(834., y + 12.), (846., y - 10.), (858., y + 12.)],
                            wood,
                        );
                    }
                }
                // The wheel that does a bow's work, and its crank.
                let hub = (792., 220.);
                self.dot(w, hub.0, hub.1, 74., live.unwrap_or(wood).opacity(0.3));
                self.ring(w, hub.0, hub.1, 74., 6., live.unwrap_or(wood));
                for spoke in 0..6 {
                    let a = spoke as f32 * std::f32::consts::PI / 3.;
                    self.line(
                        w,
                        &[hub, (hub.0 + 68. * a.cos(), hub.1 + 68. * a.sin())],
                        2.,
                        wood,
                    );
                }
                self.line(w, &[hub, (962., 220.), (962., 262.)], 7., c.text_faint);
                self.dot(w, 962., 270., 11., wood);
            }
            Kind::Bowed(bowing, _) => {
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
                if matches!(bowing, Bowing::Cello | Bowing::Contrabass) {
                    // The spike a cello and a bass stand on.
                    self.line(w, &[(968., 220.), (998., 220.)], 4., c.text_faint);
                }
            }
            Kind::Lute(Lutes::Shamisen) => {
                // Skin over the whole face of the drum, and the patch the bachi lands on.
                self.fill(w, [664., 76., 302., 288.], 34., skin.opacity(0.82));
                self.poly(
                    w,
                    &[(700., 96.), (792., 96.), (792., 150.), (700., 132.)],
                    c.text_faint.opacity(0.35),
                );
                bridge(w, wood);
                // The ridge beside the nut that the lowest string grazes: sawari.
                self.fill(w, [146., first - 9., 12., 18.], 3., skin);
            }
            Kind::Lute(Lutes::Ukulele) => {
                self.dot(w, 716., 220., 44., c.sunken);
                self.ring(w, 716., 220., 50., 3., wood);
                bridge(w, wood);
            }
            Kind::Lute(Lutes::Banjo) => {
                // A drum head under tension, hooks all the way round its hoop.
                self.dot(w, 774., 220., 178., skin.opacity(0.85));
                for hook in 0..24 {
                    let a = hook as f32 * std::f32::consts::TAU / 24.;
                    self.dot(
                        w,
                        774. + 186. * a.cos(),
                        220. + 186. * a.sin(),
                        5.,
                        c.text_faint,
                    );
                }
                bridge(w, wood);
                // The short fifth string, which starts at a peg of its own on the neck.
                let y = first + gap * 0.8;
                self.dot(w, stop(5), y + 8., 8., wood);
                self.line(
                    w,
                    &[(stop(5), y), (850., y)],
                    1.4,
                    gpui::rgb(0xd3c8b8).into(),
                );
            }
            Kind::Lute(Lutes::Sitar) => {
                // The second gourd under the head, and the pegs of the strings that only answer.
                self.dot(w, 118., 92., 58., wood.opacity(0.45));
                self.ring(w, 118., 92., 58., 4., wood);
                let answering = sounding.map(|v| self.color(v.pitch.round() as u8));
                for string in 0..13 {
                    let x = 196. + string as f32 * 44.;
                    let y = first + 22. + string as f32 * 1.6;
                    self.dot(w, x, y + 3., 4., wood);
                    self.line(
                        w,
                        &[(x, y), (850., first + 26.)],
                        0.9,
                        answering.map_or(c.text_faint, |ink| ink.opacity(0.55)),
                    );
                }
                // The chikari, which a hard stroke catches.
                for (string, x) in [(0, 300.), (1, 420.)] {
                    let y = top - 20. - string as f32 * 9.;
                    self.dot(w, x, y - 6., 6., wood);
                    self.line(w, &[(x, y), (850., y)], 1.2, gpui::rgb(0xd3c8b8).into());
                }
                // The jawari: a wide bridge filed to a curve the string wraps on and off.
                self.fill(w, [826., top - 30., 46., first - top + 60.], 9., skin);
                self.fill(
                    w,
                    [838., top - 30., 6., first - top + 60.],
                    2.,
                    c.text_faint,
                );
            }
            Kind::Lute(Lutes::Oud) => {
                for (x, y, r) in [(700., 220., 52.), (790., 136., 22.), (790., 304., 22.)] {
                    self.dot(w, x, y, r, c.sunken);
                    self.ring(w, x, y, r, 3., wood);
                    self.ring(w, x, y, r * 0.55, 2., wood.opacity(0.7));
                }
                bridge(w, wood);
            }
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_body_is_wide_enough_for_its_bridge_and_fits_the_drawing() {
        for kind in [
            Kind::Bass,
            Kind::Bowed(Bowing::Section, false),
            Kind::Bowed(Bowing::Violin, false),
            Kind::Bowed(Bowing::Viola, false),
            Kind::Bowed(Bowing::Cello, false),
            Kind::Bowed(Bowing::Contrabass, false),
            Kind::Bowed(Bowing::Erhu, false),
            Kind::Bowed(Bowing::MorinKhuur, false),
            Kind::Bowed(Bowing::HurdyGurdy, false),
            Kind::Lute(Lutes::Shamisen),
            Kind::Lute(Lutes::Ukulele),
            Kind::Lute(Lutes::Banjo),
            Kind::Lute(Lutes::Sitar),
            Kind::Lute(Lutes::Oud),
        ] {
            let shape = outline(kind);
            assert!(
                shape.left + shape.length <= 990.,
                "{kind:?} runs off the drawing"
            );
            for step in 0..=96 {
                let half = (shape.half)(step as f32 / 96.);
                assert!((0. ..=214.).contains(&half), "{kind:?}: {half} at {step}");
            }
            // The bridge at 850 stands on the body, with room for every string on it.
            let at = (850. - shape.left) / shape.length;
            assert!(
                (0. ..1.).contains(&at),
                "{kind:?} has no body under its bridge"
            );
            let (first, gap) = string_rows(kind.tuning(0).len());
            let reach = first - 220. + gap / 2.;
            assert!(
                (shape.half)(at) >= reach,
                "{kind:?}: {} under strings reaching {reach}",
                (shape.half)(at)
            );
        }
    }
}
