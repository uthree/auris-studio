//! Bodies that are struck or rubbed and then ring: the frames mallet bars hang in, what an
//! electric piano's keys set going, bells, tuned shells and single drums.
//!
//! Each model here is several instruments, and they share a way of being touched but not a
//! look: a tine is not a reed, a singing bowl is not a church bell, a woodblock is not a
//! kettledrum. What is drawn is chosen by the same selector the sound is.
use super::instrument::{Bars, Bells, Drawing, Drums, Kind, Pans, Pianos, course};
use super::*;
use gpui::{App, Window};
use std::f32::consts::{PI, TAU};

/// The middle of the round body a bell, a shell or a drum is drawn as.
const CENTRE: (f32, f32) = (500., 141.);
/// How many keys an electric piano shows, each with something of its own to strike.
const ELECTRIC_LANES: usize = 37;
/// Where an electric piano's tines, reeds and strings are held.
const ROOT: f32 = 262.;

/// The note in the middle of a handpan, and the tone fields round it: D Kurd.
const DING: u8 = 50;
const FIELDS: [u8; 8] = [57, 58, 60, 62, 64, 65, 67, 69];
/// A tongue drum's tongues, in A minor pentatonic.
const TONGUES: [u8; 8] = [57, 60, 62, 64, 67, 69, 72, 74];
/// A glass harp's glasses, a diatonic octave and a sixth.
const GLASSES: [u8; 13] = [60, 62, 64, 65, 67, 69, 71, 72, 74, 76, 77, 79, 81];
/// Where round a shell each note sits, counted from the player: the lowest nearest, and the
/// rest climbing by turns to the right and to the left.
const ROUND: [usize; 8] = [0, 1, 3, 5, 7, 6, 4, 2];
/// Half the width of a tongue.
const TONGUE: f32 = 15.;

fn lane_x(lane: usize) -> f32 {
    30. + 940. * (lane as f32 + 0.5) / ELECTRIC_LANES as f32
}

/// How long the tine, reed or string of key `lane` is drawn: the low ones long.
fn reach(piano: Pianos, lane: usize) -> f32 {
    let t = lane as f32 / (ELECTRIC_LANES - 1) as f32;
    match piano {
        Pianos::Tine => 226. - 120. * t,
        Pianos::Reed => 150. - 84. * t,
        Pianos::Clavinet => 232. - 96. * t,
    }
}

/// The key whose tine, reed or string is under a point of the drawing, and how far along it
/// from the end it is held at the point is.
pub(super) fn electric_hit(piano: Pianos, x: f32, y: f32) -> Option<(usize, f32)> {
    if !(30. ..970.).contains(&x) {
        return None;
    }
    let lane = ((((x - 30.) / 940.) * ELECTRIC_LANES as f32) as usize).min(ELECTRIC_LANES - 1);
    let length = reach(piano, lane);
    if y > ROOT + 8. || y < ROOT - length - 20. {
        return None;
    }
    Some((lane, ((ROOT - y) / length).clamp(0.05, 0.95)))
}

/// A place on a tuned shell that has a note of its own.
#[derive(Clone, Copy, Debug)]
struct Place {
    x: f32,
    y: f32,
    /// Its radius, or half the length of a tongue.
    r: f32,
    pitch: u8,
    /// The direction a tongue's root lies in from its tip.
    turn: f32,
}

fn places(pan: Pans) -> Vec<Place> {
    let (ox, oy) = CENTRE;
    let round = |notes: &[u8; 8], out: f32, size: &dyn Fn(usize) -> f32| -> Vec<Place> {
        ROUND
            .iter()
            .enumerate()
            .map(|(seat, &note)| {
                let turn = PI / 2. + seat as f32 * TAU / 8.;
                Place {
                    x: ox + out * turn.cos(),
                    y: oy + out * turn.sin(),
                    r: size(note),
                    pitch: notes[note],
                    turn,
                }
            })
            .collect()
    };
    match pan {
        Pans::Handpan => {
            let mut all = vec![Place {
                x: ox,
                y: oy,
                r: 30.,
                pitch: DING,
                turn: 0.,
            }];
            all.extend(round(&FIELDS, 84., &|_| 27.));
            all
        }
        // A lower tongue is a longer one.
        Pans::TongueDrum => round(&TONGUES, 76., &|note| 36. - 1.4 * note as f32),
        Pans::GlassHarp => GLASSES
            .iter()
            .enumerate()
            .map(|(index, &pitch)| {
                let along = (index / 2) as f32;
                // Two rows, the notes climbing from one to the other and back.
                let (x, y) = if index % 2 == 0 {
                    (140. + 120. * along, 86.)
                } else {
                    (200. + 120. * along, 200.)
                };
                Place {
                    x,
                    y,
                    r: 52. - 1.5 * index as f32,
                    pitch,
                    turn: 0.,
                }
            })
            .collect(),
    }
}

/// The note under a point of a tuned shell: which place, its pitch `shift` semitones from
/// where it is tuned, and where on it the point is. A struck oval is read from its middle
/// out, a tongue from its tip to its root, a glass from its lip in; a rubbed one is read
/// round its rim, which is where the finger starts.
pub(super) fn pan_hit(
    pan: Pans,
    rubbed: bool,
    x: f32,
    y: f32,
    shift: i8,
) -> Option<(usize, u8, f32)> {
    places(pan).iter().enumerate().find_map(|(lane, place)| {
        let (dx, dy) = (x - place.x, y - place.y);
        let at = if pan == Pans::TongueDrum {
            let (sin, cos) = place.turn.sin_cos();
            let along = dx * cos + dy * sin;
            let across = dy * cos - dx * sin;
            if along.abs() > place.r || across.abs() > TONGUE {
                return None;
            }
            (along + place.r) / (2. * place.r)
        } else {
            let out = dx.hypot(dy) / place.r;
            if out > 1. {
                return None;
            }
            if rubbed {
                dx.atan2(-dy).rem_euclid(TAU) / TAU
            } else if pan == Pans::GlassHarp {
                1. - out
            } else {
                out
            }
        };
        Some((
            lane,
            place.pitch.saturating_add_signed(shift),
            at.clamp(0., 1.),
        ))
    })
}

impl Drawing<'_> {
    /// What mallet bars hang in or stand on: the tubes under them, the cords through them,
    /// the case they lie in or the comb they are cut from.
    pub(super) fn frame_of(&self, w: &mut Window, bars: Bars) {
        let c = &self.p.theme.atelier.colors;
        let kind = Kind::Mallet(bars);
        let (low, n) = kind.courses();
        let wood = gpui::hsla(0.084, 0.6, 0.58, 1.);
        let metal: Hsla = gpui::rgb(0xb9c0c9).into();
        let first = course(kind, 0);
        let last = course(kind, n - 1);
        let rail = |share: f32| {
            [
                (first.0 - 16., first.1 + share * (first.2 - first.1)),
                (last.0 + 16., last.1 + share * (last.2 - last.1)),
            ]
        };
        match bars {
            Bars::Marimba | Bars::Vibraphone | Bars::Xylophone => {
                let longest = match bars {
                    Bars::Marimba => 118.,
                    Bars::Vibraphone => 110.,
                    _ => 88.,
                };
                for i in 0..n {
                    let (x, _, bottom) = course(kind, i);
                    // A quarter of the note's wave long, so an octave up is half the tube.
                    let length = longest * (-(i as f32) / 18.).exp2();
                    let top = bottom + 30.;
                    let sounding = self.voice(low + i as u8).is_some();
                    let shell = if sounding {
                        self.color(low + i as u8)
                    } else {
                        c.text_faint.opacity(0.45)
                    };
                    self.fill(w, [x - 9., top, 18., length], 7., shell);
                    self.fill(w, [x - 6., top + 3., 12., length - 6.], 5., c.sunken);
                    if bars == Bars::Vibraphone {
                        // The disc that turns in the mouth of each of a vibraphone's tubes.
                        self.fill(w, [x - 8., top + 5., 16., 4.], 2., metal);
                    }
                }
                // The cords the bars hang on, through the two places on each that stay still.
                for share in [0.224, 0.776] {
                    self.line(w, &rail(share), 5., c.text_faint);
                }
                if bars == Bars::Vibraphone {
                    // The felt bar under the middle of the bars, which the pedal lets fall.
                    let lifted = self.p.frame.pedal;
                    self.line(
                        w,
                        &rail(0.5),
                        9.,
                        if lifted {
                            c.accent.opacity(0.55)
                        } else {
                            c.text_faint.opacity(0.4)
                        },
                    );
                }
            }
            Bars::Glockenspiel => {
                // Steel bars in a case, on two rails of felt.
                let case = [
                    (first.0 - 26., first.1 - 20.),
                    (last.0 + 26., last.1 - 20.),
                    (last.0 + 26., last.2 + 36.),
                    (first.0 - 26., first.2 + 36.),
                ];
                self.poly(w, &case, c.sunken);
                self.poly(w, &case, wood.opacity(0.18));
                let mut edge = case.to_vec();
                edge.push(case[0]);
                self.line(w, &edge, 8., wood);
                for share in [0.224, 0.776] {
                    self.line(w, &rail(share), 7., c.text_faint.opacity(0.6));
                }
            }
            Bars::Tine => {
                // The comb the tines are cut from, screwed down to its box.
                self.fill(w, [20., 364., 960., 46.], 9., c.sunken);
                self.fill(w, [20., 364., 960., 46.], 9., metal.opacity(0.22));
                self.fill(w, [20., 364., 960., 9.], 4., metal);
                for screw in 0..9 {
                    self.dot(w, 60. + 110. * screw as f32, 398., 5., metal.opacity(0.7));
                }
            }
            Bars::ToyPiano => {
                // The iron bar the rods stand in, and a plastic hammer under every rod.
                self.fill(w, [20., 324., 960., 12.], 5., metal.opacity(0.8));
                for i in 0..n {
                    let (x, ..) = course(kind, i);
                    let pitch = low + i as u8;
                    let struck = self.voice(pitch).is_some_and(|v| v.excitation > 0.);
                    let head = if struck { 362. } else { 382. };
                    let ink = if self.lit(pitch) {
                        self.color(pitch)
                    } else {
                        c.text_faint
                    };
                    self.line(w, &[(x, head + 8.), (x, 424.)], 3., ink.opacity(0.7));
                    self.fill(w, [x - 6., head, 12., 13.], 4., ink);
                }
            }
        }
    }

    /// One bar, tine or rod, from its far end to the end nearest the player.
    pub(super) fn bar(
        &self,
        w: &mut Window,
        bars: Bars,
        (x, top, bottom): (f32, f32, f32),
        black: bool,
        lit: Option<Hsla>,
    ) {
        let c = &self.p.theme.atelier.colors;
        let wood = gpui::hsla(0.084, 0.6, 0.58, 1.);
        let dark: Hsla = gpui::rgb(0x795345).into();
        let metal: Hsla = gpui::rgb(0xb9c0c9).into();
        let shade: Hsla = gpui::rgb(0x8e959f).into();
        let pick = |plain: Hsla, sharp: Hsla| if black { sharp } else { plain };
        let (width, rest) = match bars {
            Bars::Marimba => (22., pick(wood, dark)),
            Bars::Xylophone => (17., pick(wood, dark)),
            Bars::Vibraphone => (21., pick(metal, shade)),
            Bars::Glockenspiel => (18., pick(metal, shade)),
            Bars::Tine => (8., pick(metal, shade)),
            Bars::ToyPiano => (6., pick(metal, shade)),
        };
        let clamped = matches!(bars, Bars::Tine | Bars::ToyPiano);
        self.fill(
            w,
            [x - width / 2., top, width, bottom - top],
            if clamped { width / 2. } else { 5. },
            lit.unwrap_or(rest),
        );
        if !clamped {
            for y in [
                top + 0.224 * (bottom - top),
                bottom - 0.224 * (bottom - top),
            ] {
                self.dot(w, x, y, 3., c.sunken);
            }
        }
    }

    /// An electric piano with its lid off: a tine and its tone bar, a reed, or a string for
    /// every key, and the pickups that hear them.
    pub(super) fn electric(&self, w: &mut Window, piano: Pianos) {
        let c = &self.p.theme.atelier.colors;
        let steel: Hsla = gpui::rgb(0xd3c8b8).into();
        let brass: Hsla = gpui::rgb(0xc3944c).into();
        let base = self.p.kind.low().saturating_add_signed(self.p.shift) - 12;
        self.backdrop(w);
        let across = |from: f32, to: f32| {
            [
                (lane_x(0) - 14., ROOT - reach(piano, 0) * from),
                (
                    lane_x(ELECTRIC_LANES - 1) + 14.,
                    ROOT - reach(piano, ELECTRIC_LANES - 1) * to,
                ),
            ]
        };
        match piano {
            Pianos::Tine => {}
            // One plate of brass, slotted, that every reed's tip swings in.
            Pianos::Reed => self.line(w, &across(1., 1.), 22., brass.opacity(0.4)),
            // Two pickups lie across the strings, one nearer the bridge than the other.
            Pianos::Clavinet => {
                for (from, to) in [(0.26, 0.2), (0.5, 0.4)] {
                    self.line(w, &across(from, to), 15., c.text_faint.opacity(0.75));
                    self.line(w, &across(from, to), 9., c.sunken);
                }
            }
        }
        // The rail everything is held on.
        self.fill(w, [20., ROOT, 960., 12.], 4., c.text_faint.opacity(0.7));
        for lane in 0..ELECTRIC_LANES {
            let pitch = base.saturating_add(lane as u8);
            let length = reach(piano, lane);
            let tip = ROOT - length;
            let ink = self.color(pitch);
            let lit = self.lit(pitch);
            let rest = if lit { ink } else { steel };
            let x = match piano {
                Pianos::Tine => {
                    let x = lane_x(lane) + 4.;
                    // The tone bar the tine is paired with, and the coil that hears the tip.
                    self.fill(
                        w,
                        [x - 13., tip + length * 0.2, 7., length * 0.8],
                        3.,
                        c.text_faint.opacity(0.6),
                    );
                    self.line(w, &[(x, ROOT), (x, tip)], 2.2, rest);
                    self.dot(w, x, tip - 13., 7., if lit { ink } else { c.text_faint });
                    self.dot(w, x, tip - 13., 3., c.sunken);
                    x
                }
                Pianos::Reed => {
                    let x = lane_x(lane);
                    self.fill(w, [x - 5., tip, 10., length], 3., rest);
                    // The lump of solder that tunes it, and the screw that holds it.
                    self.dot(w, x, tip + 6., 4.4, if lit { ink } else { c.text_faint });
                    self.dot(w, x, ROOT - 7., 3., c.sunken);
                    x
                }
                Pianos::Clavinet => {
                    let x = lane_x(lane);
                    self.line(w, &[(x, ROOT), (x, tip)], 1.7, rest);
                    self.dot(w, x, tip, 3.4, c.text_faint);
                    x
                }
            };
            if let Some(v) = self.voice(pitch) {
                let geometry = v.geometry.unwrap_or(self.p.frame.geometry);
                self.wave(w, &body_points(v, geometry, self.p.gain), ink, |t, d| {
                    (x + d * 10., ROOT - t * length)
                });
                self.dot(w, x, ROOT - v.contact.clamp(0., 1.) * length, 5., ink);
            }
            if let Some(t) = self.p.touch.filter(|t| t.pitch == pitch && t.sounding) {
                self.dot(w, x, ROOT - t.at.clamp(0., 1.) * length, 7., ink);
            }
        }
        if piano == Pianos::Clavinet {
            // Yarn woven through the far ends, so that only a held key's string rings.
            let yarn: Vec<_> = (0..ELECTRIC_LANES)
                .map(|lane| {
                    let side = if lane % 2 == 0 { 5. } else { -5. };
                    (lane_x(lane), ROOT - reach(piano, lane) + 14. + side)
                })
                .collect();
            self.line(w, &yarn, 5., gpui::rgb(0xb4534a).into());
        }
    }

    /// A rim seen from above, pushed in and out by the motion round it.
    fn rim_wave(&self, w: &mut Window, x: f32, y: f32, r: f32, v: &MotionVoice, ink: Hsla) {
        let count = v.points.len();
        let rim: Vec<_> = (0..=count)
            .map(|i| {
                let turn = i as f32 * TAU / count as f32;
                let out = r * (1. + 0.16 * displayed_motion(v.points[i % count], self.p.gain));
                (x + out * turn.sin(), y - out * turn.cos())
            })
            .collect();
        if self.p.effects {
            self.line(w, &rim, 9., ink.opacity(0.18));
        }
        self.line(w, &rim, 3., ink);
    }

    /// What sets a shell ringing, drawn beside it: a mallet that strikes, or a wand that is
    /// held against the rim and drawn round it.
    fn striker(&self, w: &mut Window, rubbed: bool, touching: bool, ink: Hsla) {
        let c = &self.p.theme.atelier.colors;
        let wood = gpui::hsla(0.084, 0.6, 0.58, 1.);
        if rubbed {
            self.line(w, &[(760., 44.), (652., 152.)], 15., wood);
            self.line(w, &[(706., 98.), (652., 152.)], 21., ink);
            // Round and round.
            let turn: Vec<_> = (0..=20)
                .map(|i| {
                    let a = -2.2 + 2.6 * i as f32 / 20.;
                    (812. + 44. * a.cos(), 150. + 44. * a.sin())
                })
                .collect();
            self.line(w, &turn, 3., c.text_faint);
            if let Some(&(x, y)) = turn.last() {
                self.line(
                    w,
                    &[(x - 13., y - 4.), (x, y), (x + 3., y - 14.)],
                    3.,
                    c.text_faint,
                );
            }
        } else {
            let x = if touching { 656. } else { 676. };
            self.line(w, &[(x + 118., 52.), (x + 8., 134.)], 9., wood);
            self.dot(w, x, 141., 20., ink);
        }
    }

    /// A bell: what it looks like from the side, and its rim from above, which is where it
    /// is struck and what the model follows.
    pub(super) fn bell(&self, w: &mut Window, bell: Bells, rubbed: bool) {
        let c = &self.p.theme.atelier.colors;
        let bronze: Hsla = gpui::rgb(0xad724c).into();
        let brass: Hsla = gpui::rgb(0xc3944c).into();
        let wood = gpui::hsla(0.084, 0.6, 0.58, 1.);
        let voice = self.newest();
        let n = voice.map_or(self.p.selected, |v| v.pitch.round() as u8);
        let ink = self.color(n);
        let at = self
            .p
            .touch
            .map(|t| t.at)
            .or_else(|| voice.map(|v| v.contact));
        let live = voice.is_some() || self.p.touch.is_some();
        let touching = voice.is_some_and(|v| v.excitation > 0.);
        let metal = if live { ink } else { bronze };
        self.backdrop(w);
        let side = 186.;
        // A bell's flank from its shoulder to its lip, mirrored.
        let flank = |top: f32, height: f32, half: &dyn Fn(f32) -> f32| -> Vec<(f32, f32)> {
            let left: Vec<_> = (0..=24)
                .map(|i| {
                    let u = i as f32 / 24.;
                    (side - half(u), top + height * u)
                })
                .collect();
            let mut outline = left.clone();
            outline.extend(left.iter().rev().map(|&(x, y)| (2. * side - x, y)));
            outline.push(left[0]);
            outline
        };
        let cast = |w: &mut Window, outline: &[(f32, f32)]| {
            self.poly(w, outline, c.sunken);
            self.poly(w, outline, metal.opacity(0.28));
            self.line(w, outline, 6., metal);
        };
        let clapper = |w: &mut Window, from: f32, to: f32, swing: f32| {
            let x = side + if touching { swing } else { 0. };
            self.line(w, &[(side, from), (x, to)], 5., c.text_faint);
            self.dot(w, x, to, 11., c.text_faint);
        };
        match bell {
            Bells::Cast => {
                // Hung from a headstock by its cannons, a clapper inside.
                self.fill(w, [side - 80., 28., 160., 18.], 5., wood);
                self.fill(w, [side - 15., 44., 30., 22.], 5., metal);
                cast(w, &flank(64., 184., &|u| 24. + 26. * u + 66. * u.powf(3.4)));
                clapper(w, 86., 230., 70.);
            }
            Bells::Tubular => {
                // Tubes of brass hung in a rack, each a note; the one sounding is lit.
                self.fill(w, [52., 26., 268., 10.], 4., c.text_faint);
                let sounding = usize::from(n) * 7 / 12 % 7;
                for tube in 0..7 {
                    let x = 76. + 37. * tube as f32;
                    let length = 206. - 20. * tube as f32;
                    let color = if live && tube == sounding { ink } else { brass };
                    self.line(w, &[(x, 36.), (x, 52.)], 2., c.text_faint);
                    self.fill(w, [x - 9., 50., 18., length], 6., color);
                    self.fill(w, [x - 9., 50., 18., 9.], 4., color.opacity(0.5));
                    self.fill(
                        w,
                        [x - 4., 62., 4., length - 20.],
                        2.,
                        c.sunken.opacity(0.3),
                    );
                }
            }
            Bells::Hand => {
                // A strap to hold it by, a guard for the hand, and a small bell under them.
                self.line(w, &Self::oval(side, 66., 22., 34.), 10., wood);
                self.fill(w, [side - 24., 98., 48., 13.], 6., c.text_faint);
                cast(
                    w,
                    &flank(110., 138., &|u| 16. + 22. * u + 58. * u.powf(3.2)),
                );
                clapper(w, 128., 232., 56.);
            }
            Bells::Bowl => {
                // A bowl on its cushion, open upward.
                self.line(
                    w,
                    &Self::oval(side, 244., 86., 11.),
                    13.,
                    c.text_faint.opacity(0.6),
                );
                let bowl: Vec<_> = (0..=32)
                    .map(|i| {
                        let a = PI * i as f32 / 32.;
                        (side + 118. * a.cos(), 128. + 112. * a.sin())
                    })
                    .collect();
                self.poly(w, &bowl, c.sunken);
                self.poly(w, &bowl, metal.opacity(0.28));
                self.line(w, &bowl, 6., metal);
                self.line(w, &Self::oval(side, 128., 118., 15.), 5., metal);
            }
        }
        let samples = voice.map_or_else(
            || vec![0.; auris_session::MOTION_POINTS],
            |v| body_points(v, MotionGeometry::Shell, self.p.gain),
        );
        let mut plot = BodyPlot::new(Shape::Ring { contact: at }, samples, ink, &self.p.theme);
        if !live {
            plot = plot.inactive();
        }
        plot.paint(w, self.rect(360., 1., 280., 280.));
        self.striker(w, rubbed, touching, if live { ink } else { c.text_faint });
    }

    /// A tuned shell from above: a handpan's fields round its ding, a tongue drum's tongues,
    /// or the rims of a glass harp's glasses. Every note is where it is played.
    pub(super) fn pan(&self, w: &mut Window, cx: &mut App, pan: Pans, rubbed: bool) {
        let c = &self.p.theme.atelier.colors;
        let steel: Hsla = gpui::rgb(0x6f7f8c).into();
        let glass: Hsla = gpui::rgb(0x9fc6d8).into();
        let (ox, oy) = CENTRE;
        let shift = self.p.shift;
        let seats = places(pan);
        self.backdrop(w);
        if pan != Pans::GlassHarp {
            self.dot(w, ox, oy, 134., steel);
            self.dot(w, ox, oy, 128., c.sunken);
            self.dot(w, ox, oy, 128., steel.opacity(0.2));
        }
        if pan == Pans::TongueDrum {
            self.dot(w, ox, oy, 13., c.sunken);
            self.ring(w, ox, oy, 13., 3., steel);
        }
        for place in &seats {
            let pitch = place.pitch.saturating_add_signed(shift);
            let ink = self.color(pitch);
            let lit = self.lit(pitch);
            let edge = if lit { ink } else { steel };
            match pan {
                Pans::Handpan => {
                    // A field is hammered flat into the dome with a dimple in its middle; the
                    // ding is a dome of its own, pushed out.
                    self.dot(w, place.x, place.y, place.r, edge.opacity(0.3));
                    self.ring(w, place.x, place.y, place.r, 3., edge);
                    if place.pitch == DING {
                        self.ring(w, place.x, place.y, place.r * 0.5, 2., edge.opacity(0.7));
                    } else {
                        self.dot(w, place.x, place.y, place.r * 0.3, c.sunken.opacity(0.8));
                    }
                }
                Pans::TongueDrum => {
                    let (sin, cos) = place.turn.sin_cos();
                    let on = |along: f32, across: f32| {
                        (
                            place.x + along * cos - across * sin,
                            place.y + along * sin + across * cos,
                        )
                    };
                    let half = place.r;
                    if lit {
                        self.poly(
                            w,
                            &[
                                on(half, -TONGUE + 3.),
                                on(-half + 4., -TONGUE + 3.),
                                on(-half + 4., TONGUE - 3.),
                                on(half, TONGUE - 3.),
                            ],
                            ink.opacity(0.35),
                        );
                    }
                    // The slit that frees the tongue on three sides.
                    self.line(
                        w,
                        &[
                            on(half, -TONGUE),
                            on(-half + 9., -TONGUE),
                            on(-half, -TONGUE + 9.),
                            on(-half, TONGUE - 9.),
                            on(-half + 9., TONGUE),
                            on(half, TONGUE),
                        ],
                        3.4,
                        edge,
                    );
                }
                Pans::GlassHarp => {
                    // The rim, the water that tunes it, and the stem under it.
                    self.dot(w, place.x, place.y, place.r, glass.opacity(0.1));
                    self.dot(w, place.x, place.y, place.r * 0.62, glass.opacity(0.16));
                    self.ring(
                        w,
                        place.x,
                        place.y,
                        place.r,
                        3.,
                        if lit { ink } else { glass },
                    );
                    self.dot(w, place.x, place.y, 5., glass.opacity(0.55));
                }
            }
            if let Some(v) = self.voice(pitch) {
                self.rim_wave(w, place.x, place.y, place.r, v, ink);
                if rubbed {
                    let turn = TAU * v.contact;
                    self.dot(
                        w,
                        place.x + place.r * turn.sin(),
                        place.y - place.r * turn.cos(),
                        6.,
                        ink,
                    );
                }
            }
            self.label(
                w,
                cx,
                (place.x - 13., place.y - 10.),
                midi_name(pitch.into()),
                c.text,
            );
        }
        // A note with no place of its own rings the whole shell, or the glass nearest it.
        for v in self.p.frame.voices.iter().filter(|v| active(v)) {
            let pitch = v.pitch.round() as u8;
            let own = |place: &&Place| place.pitch.saturating_add_signed(shift) == pitch;
            if seats.iter().any(|place| own(&place)) {
                continue;
            }
            let ink = self.color(pitch);
            if pan == Pans::GlassHarp {
                let nearest = seats.iter().min_by_key(|place| {
                    (i16::from(place.pitch) + i16::from(shift) - i16::from(pitch)).abs()
                });
                if let Some(place) = nearest {
                    self.rim_wave(w, place.x, place.y, place.r, v, ink);
                }
            } else {
                self.rim_wave(w, ox, oy, 128., v, ink);
            }
        }
    }

    /// One drum from above, or what stands in for one: a kettle, a tacked head, a hoop and
    /// its lugs, a rubber pad, a pair of iron bells, a slotted block.
    pub(super) fn drum(&self, w: &mut Window, drum: Drums, rolled: bool) {
        let c = &self.p.theme.atelier.colors;
        let copper: Hsla = gpui::rgb(0xad724c).into();
        let chrome: Hsla = gpui::rgb(0xb9c0c9).into();
        let wood = gpui::hsla(0.084, 0.6, 0.58, 1.);
        let skin: Hsla = gpui::rgb(0xe9e2d0).into();
        let voice = self.newest();
        let n = voice.map_or(self.p.selected, |v| v.pitch.round() as u8);
        let ink = self.color(n);
        let at = self
            .p
            .touch
            .map(|t| t.at)
            .or_else(|| voice.map(|v| v.contact));
        let (ox, oy) = CENTRE;
        self.backdrop(w);
        let lugs = |w: &mut Window, count: usize, out: f32, size: f32, color: Hsla| {
            for lug in 0..count {
                let a = (lug as f32 + 0.5) * TAU / count as f32;
                self.dot(w, ox + out * a.cos(), oy + out * a.sin(), size, color);
            }
        };
        // Where the motion is drawn: its middle, half its width, and whether it is square.
        let mut face = (ox, oy, 121., false);
        match drum {
            Drums::Timpani => {
                self.dot(w, ox, oy, 136., copper);
                self.dot(w, ox, oy, 128., c.sunken);
                lugs(w, 8, 131., 7., c.text_faint);
            }
            Drums::Taiko => {
                // The skin is nailed to the body: two rows of tacks all the way round.
                self.dot(w, ox, oy, 136., wood);
                self.dot(w, ox, oy, 128., c.sunken);
                self.dot(w, ox, oy, 128., skin.opacity(0.1));
                let tack: Hsla = gpui::rgb(0x2a2420).into();
                for row in 0..2 {
                    for nail in 0..28 {
                        let a = (nail as f32 + 0.5 * row as f32) * TAU / 28.;
                        let out = 121. - 9. * row as f32;
                        self.dot(w, ox + out * a.cos(), oy + out * a.sin(), 3.4, tack);
                    }
                }
                face.2 = 100.;
            }
            Drums::Tom => {
                self.dot(w, ox, oy, 136., chrome);
                self.dot(w, ox, oy, 129., c.sunken);
                lugs(w, 6, 133., 9., c.text_faint);
                lugs(w, 6, 133., 4., chrome);
                self.ring(w, ox, oy, 38., 2., c.text_faint.opacity(0.5));
            }
            Drums::Synth => {
                // A six-sided pad of rubber in a plastic shell.
                let hexagon = |r: f32| -> Vec<(f32, f32)> {
                    (0..=6)
                        .map(|k| {
                            let a = k as f32 * TAU / 6.;
                            (ox + r * a.cos(), oy + r * a.sin())
                        })
                        .collect()
                };
                self.poly(w, &hexagon(148.), gpui::rgb(0x23252d).into());
                self.line(w, &hexagon(148.), 6., c.text_faint);
                self.poly(w, &hexagon(122.), c.sunken);
                self.line(w, &hexagon(122.), 2., c.accent.opacity(0.6));
                face.2 = 96.;
            }
            Drums::Agogo => {
                // Two iron bells on one bent rod, the small one a fourth or so above the other.
                let high = n >= self.p.kind.low().saturating_add_signed(self.p.shift);
                let iron: Hsla = gpui::rgb(0x5d6470).into();
                self.line(
                    w,
                    &[(464., 46.), (464., 22.), (576., 22.), (576., 76.)],
                    8.,
                    iron,
                );
                for (x, top, bottom, half, small) in
                    [(464., 44., 240., 76., false), (576., 74., 226., 54., true)]
                {
                    let lit = voice.is_some() && high == small;
                    let flank = [
                        (x - 12., top),
                        (x + 12., top),
                        (x + half, bottom),
                        (x - half, bottom),
                        (x - 12., top),
                    ];
                    self.poly(w, &flank, c.sunken);
                    self.poly(w, &flank, iron.opacity(0.4));
                    self.line(w, &flank, 5., if lit { ink } else { iron });
                    self.line(w, &Self::oval(x, bottom, half, 9.), 4., iron);
                }
                face = if high {
                    (576., 172., 24., true)
                } else {
                    (464., 178., 34., true)
                };
            }
            Drums::Woodblock => {
                // A block of hardwood with a slot sawn along it, which is what rings.
                self.fill(w, [382., 81., 236., 120.], 12., wood);
                self.fill(w, [390., 89., 220., 104.], 8., c.sunken);
                self.fill(w, [390., 89., 220., 104.], 8., wood.opacity(0.25));
                self.fill(w, [400., 172., 200., 11.], 5., c.sunken);
                face = (500., 128., 36., true);
            }
        }
        if let Some(v) = voice {
            self.motion(w, face.0, face.1, face.2, face.3, v, ink);
        }
        // The stick, or both of them when the drum is rolled.
        let reach = face.2 * at.unwrap_or(0.45).clamp(0., 1.);
        let down = voice.is_some_and(|v| v.excitation > 0.) || self.p.touch.is_some();
        let lift = if down { 0. } else { 14. };
        let sides: &[f32] = if rolled { &[1., -1.] } else { &[1.] };
        for &side in sides {
            let tip = (face.0 + side * reach, face.1 - lift);
            self.line(
                w,
                &[(tip.0 + side * 190., tip.1 - 92.), tip],
                if drum == Drums::Taiko { 11. } else { 7. },
                wood,
            );
            if drum == Drums::Timpani {
                self.dot(w, tip.0, tip.1, 14., skin);
            }
        }
        if let Some(at) = at {
            self.dot(w, face.0 + face.2 * at.clamp(0., 1.), face.1, 8., ink);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_note_of_a_tuned_shell_is_played_where_it_is_drawn() {
        for pan in [Pans::Handpan, Pans::TongueDrum, Pans::GlassHarp] {
            let seats = places(pan);
            for (lane, place) in seats.iter().enumerate() {
                let (found, pitch, at) = pan_hit(pan, false, place.x, place.y, 0).unwrap();
                assert_eq!((found, pitch), (lane, place.pitch), "{pan:?}");
                // The middle of an oval and of a tongue, and the bowl of a glass.
                let middle = match pan {
                    Pans::Handpan => 0.,
                    Pans::TongueDrum => 0.5,
                    Pans::GlassHarp => 1.,
                };
                assert!((at - middle).abs() < 1e-4, "{pan:?} at {at}");
                // No two overlap, and all of them are above the keyboard.
                assert!(
                    place.y + place.r < 280. && place.y - place.r > 0.,
                    "{pan:?}"
                );
                assert!(
                    place.x - place.r > 0. && place.x + place.r < 1000.,
                    "{pan:?}"
                );
                for other in &seats[..lane] {
                    let apart = (place.x - other.x).hypot(place.y - other.y);
                    assert!(apart > place.r.max(other.r), "{pan:?}: {lane} is covered");
                }
            }
            // The octave buttons move every note with the keyboard.
            let first = seats[0];
            assert_eq!(
                pan_hit(pan, false, first.x, first.y, 12).unwrap().1,
                first.pitch + 12
            );
        }
        // Between a handpan's fields there is only the shell, which has no note.
        assert!(pan_hit(Pans::Handpan, false, 500., 141. + 44., 0).is_none());
        assert!(pan_hit(Pans::GlassHarp, false, 20., 270., 0).is_none());
        assert_eq!(places(Pans::Handpan).len(), FIELDS.len() + 1);
        assert_eq!(places(Pans::GlassHarp).len(), GLASSES.len());
    }

    #[test]
    fn a_tongue_is_read_from_its_tip_and_a_rubbed_rim_round_it() {
        let tongue = places(Pans::TongueDrum)[0];
        // The lowest tongue is nearest the player, its tip toward the middle of the drum.
        assert!(tongue.y > CENTRE.1 && (tongue.x - CENTRE.0).abs() < 1e-3);
        let tip = pan_hit(
            Pans::TongueDrum,
            false,
            tongue.x,
            tongue.y - tongue.r + 1.,
            0,
        );
        let root = pan_hit(
            Pans::TongueDrum,
            false,
            tongue.x,
            tongue.y + tongue.r - 1.,
            0,
        );
        assert!(tip.unwrap().2 < 0.05 && root.unwrap().2 > 0.95);
        // A finger on the right of a glass's rim starts a quarter of the way round it.
        let glass = places(Pans::GlassHarp)[3];
        let (_, pitch, at) =
            pan_hit(Pans::GlassHarp, true, glass.x + glass.r * 0.9, glass.y, 0).unwrap();
        assert_eq!(pitch, GLASSES[3]);
        assert!((at - 0.25).abs() < 1e-3, "{at}");
        // Struck there instead, it is struck at the lip.
        let (.., at) =
            pan_hit(Pans::GlassHarp, false, glass.x + glass.r * 0.9, glass.y, 0).unwrap();
        assert!((at - 0.1).abs() < 1e-3, "{at}");
    }

    #[test]
    fn every_key_of_an_electric_piano_has_something_of_its_own_to_strike() {
        for piano in [Pianos::Tine, Pianos::Reed, Pianos::Clavinet] {
            for lane in 0..ELECTRIC_LANES {
                let length = reach(piano, lane);
                assert!(length > 40. && ROOT - length > 20., "{piano:?} {lane}");
                let middle = electric_hit(piano, lane_x(lane), ROOT - length / 2.).unwrap();
                assert_eq!(middle.0, lane, "{piano:?}");
                assert!((middle.1 - 0.5).abs() < 1e-4);
                // Low keys are long ones.
                assert!(lane == 0 || length < reach(piano, lane - 1));
            }
            // Under the rail, and well past the tips, there is nothing to strike.
            assert!(electric_hit(piano, 500., ROOT + 20.).is_none());
            assert!(electric_hit(piano, lane_x(36), 20.).is_none());
            assert!(electric_hit(piano, 10., 200.).is_none());
        }
        // A reed is a short thing beside a tine.
        assert!(reach(Pianos::Reed, 0) < reach(Pianos::Tine, 0));
    }
}
