//! Organs and free reeds, each drawn as what the player sets and what makes the sound.
//!
//! The model publishes one cycle of each note, which is a waveform and not a thing: the same
//! trace whether it came off a tonewheel, out of a pipe or from a reed. What tells the eight
//! instruments apart is beside it — drawbars or drawknobs or rocker tabs, standing where the
//! track has them, and wheels, ranks of pipes, bellows or a comb of reeds. The cycle stays, on
//! the same grid an oscillator is drawn on, because it is the one thing here that is measured.
use super::instrument::{Drawing, Organs, keyboard};
use super::*;
use gpui::{App, Window};

/// The registration, on the left of the drawing.
const PANEL: [f32; 4] = [14., 9., 286., 262.];
/// Where the works are drawn, to the right of it.
const WORKS: (f32, f32) = (312., 674.);

/// The group of stops each of a tonewheel organ's nine drawbars belongs to.
const DRAWBAR_GROUPS: [usize; 9] = [0, 0, 1, 1, 2, 2, 3, 3, 3];
/// What is engraved on them: the length of the pipe each would be.
const DRAWBAR_FEET: [&str; 9] = ["16", "5⅓", "8", "4", "2⅔", "2", "1⅗", "1⅓", "1"];
/// Teeth on the wheel behind each drawbar, in proportion to its pitch.
const WHEEL_TEETH: [usize; 9] = [4, 12, 8, 16, 24, 32, 40, 48, 64];

/// A pipe organ's drawknobs: the group each belongs to and its length in feet.
const STOPS: [(usize, &str); 6] = [(0, "16"), (1, "8"), (1, "8"), (2, "4"), (3, "2⅔"), (3, "2")];

/// Ranks of pipes, back to front: the height of the lowest pipe, the width of one, and whether
/// it is wood.
const RANKS: [(f32, f32, bool); 4] = [
    (150., 13., true),
    (114., 11., false),
    (82., 9., false),
    (54., 6., false),
];

/// Pipes in a rank: one for each key of the keyboard under it.
const PIPES: usize = 37;

/// Where pipe `index` of a rank stands in a case `width` wide with `gap` left open in the
/// middle, from its left edge. The pipes of a divided chest alternate sides, the longest at the
/// outside: the C side to the left, the C♯ side to the right.
fn pipe_place(index: usize, width: f32, gap: f32) -> f32 {
    let step = (width - gap) / PIPES as f32;
    let inward = (index / 2) as f32 * step + step / 2.;
    if index.is_multiple_of(2) {
        inward
    } else {
        width - inward
    }
}

/// How tall pipe `index` is beside the lowest of its rank: half at an octave and a half, which
/// is less than a pipe really shortens by and keeps the top of a rank from vanishing.
fn pipe_height(index: usize) -> f32 {
    (-(index as f32) / 18.).exp2()
}

/// The hole of a ten-hole harmonica that plays `pitch`, on a keyboard that starts at `low`.
fn harmonica_hole(pitch: u8, low: u8) -> usize {
    (usize::from(pitch.saturating_sub(low)) * 10 / PIPES).min(9)
}

impl Drawing<'_> {
    pub(super) fn organ(&self, w: &mut Window, cx: &mut App, organ: Organs) {
        let c = &self.p.theme.atelier.colors;
        self.fill(w, PANEL, 16., c.sunken);
        let gauge = match organ {
            Organs::Tonewheel => {
                self.drawbars(w, cx);
                self.tonewheels(w);
                Key::OrganSwell
            }
            Organs::Combo => {
                self.tabs(w, cx);
                self.dividers(w);
                Key::OrganSwell
            }
            Organs::House => {
                self.faders(w, gpui::rgb(0x4f86a6).into());
                self.lamps(w);
                Key::OrganSwell
            }
            Organs::Pipe | Organs::Cathedral => {
                self.drawknobs(w, cx);
                self.ranks(w, organ == Organs::Cathedral);
                Key::OrganWind
            }
            Organs::Accordion => {
                self.register(w);
                self.bellows(w);
                Key::OrganBellows
            }
            Organs::Harmonica => {
                self.faders(w, gpui::rgb(0xc3944c).into());
                self.comb(w);
                Key::OrganBreath
            }
            Organs::Melodica => {
                self.faders(w, gpui::rgb(0x5f9f86).into());
                self.melodica(w);
                Key::OrganBreath
            }
        };
        // The wind in the chest, the bellows, the breath or the swell pedal: what the note is
        // fed with.
        let (x, y, width) = (PANEL[0] + 18., PANEL[1] + 236., PANEL[2] - 36.);
        let pressure = self.p.frame.pressure.clamp(0., 1.);
        self.label(
            w,
            cx,
            (x, y - 26.),
            gauge.get(self.p.language).to_owned(),
            c.text_faint,
        );
        self.fill(w, [x, y, width, 10.], 5., c.grid);
        self.fill(w, [x, y, (width * pressure).max(10.), 10.], 5., c.accent);
        let tall = matches!(organ, Organs::Pipe | Organs::Cathedral);
        let top = if tall { 183. } else { 109. };
        self.scope(w, [WORKS.0, top, WORKS.1, 271. - top]);
    }

    /// The low key of the keyboard under the picture.
    fn lowest_key(&self) -> u8 {
        self.p.kind.low().saturating_add_signed(self.p.shift) - 12
    }

    /// How far each of the four groups of stops is drawn, from zero to one.
    fn dial(&self, group: usize) -> f32 {
        self.p.dials[group.min(3)].clamp(0., 1.)
    }

    /// A tonewheel organ's nine drawbars: pulled toward the player to be heard.
    fn drawbars(&self, w: &mut Window, cx: &mut App) {
        let c = &self.p.theme.atelier.colors;
        let brown: Hsla = gpui::rgb(0x7b4a2e).into();
        let white: Hsla = gpui::rgb(0xe9e6dc).into();
        let black: Hsla = gpui::rgb(0x23252b).into();
        // The edge of the console they slide out from.
        self.fill(w, [PANEL[0] + 12., 22., PANEL[2] - 24., 16.], 5., c.grid);
        for (bar, (&group, feet)) in DRAWBAR_GROUPS.iter().zip(DRAWBAR_FEET).enumerate() {
            let x = 46. + 28. * bar as f32;
            let out = 10. + 108. * self.dial(group);
            let cap = match bar {
                0 | 1 => brown,
                4 | 6 | 7 => black,
                _ => white,
            };
            self.fill(w, [x - 4., 34., 8., out], 2., gpui::rgb(0xb9c0c9).into());
            self.fill(w, [x - 12., 34. + out, 24., 30.], 5., cap);
            self.fill(
                w,
                [x - 12., 34. + out + 23., 24., 7.],
                3.,
                c.sunken.opacity(0.35),
            );
            self.label(w, cx, (x - 11., 186.), feet.to_owned(), c.text_faint);
        }
    }

    /// The wheels behind the drawbars: each a toothed disc turning past a magnet, a tooth
    /// going by for every cycle of its note.
    fn tonewheels(&self, w: &mut Window) {
        let c = &self.p.theme.atelier.colors;
        let steel: Hsla = gpui::rgb(0xb9c0c9).into();
        let ink = self.newest().map(|v| self.color(v.pitch.round() as u8));
        self.fill(w, [WORKS.0, 9., WORKS.1, 92.], 16., c.sunken);
        self.line(
            w,
            &[(WORKS.0 + 12., 60.), (WORKS.0 + WORKS.1 - 12., 60.)],
            4.,
            c.grid,
        );
        for (wheel, (&teeth, &group)) in WHEEL_TEETH.iter().zip(&DRAWBAR_GROUPS).enumerate() {
            let x = WORKS.0 + 44. + 73. * wheel as f32;
            let heard = self.dial(group);
            let color = ink.unwrap_or(steel).opacity(0.3 + 0.7 * heard);
            let rim: Vec<_> = (0..=teeth * 2)
                .map(|step| {
                    let a = step as f32 * std::f32::consts::PI / teeth as f32;
                    let r = if step.is_multiple_of(2) { 27. } else { 22. };
                    (x + r * a.cos(), 60. + r * a.sin())
                })
                .collect();
            self.poly(w, &rim, color);
            self.dot(w, x, 60., 6., c.sunken);
            // The magnet and coil the teeth pass.
            self.fill(
                w,
                [x - 4., 14., 8., 16.],
                2.,
                steel.opacity(0.4 + 0.6 * heard),
            );
        }
    }

    /// A combo organ's rocker tabs: one for each footage and one for the mixture.
    fn tabs(&self, w: &mut Window, cx: &mut App) {
        let c = &self.p.theme.atelier.colors;
        let ivory: Hsla = gpui::rgb(0xe9e6dc).into();
        let red: Hsla = gpui::rgb(0xc8553d).into();
        for (tab, feet) in ["16", "8", "4", "IV"].into_iter().enumerate() {
            let x = PANEL[0] + 22. + 64. * tab as f32;
            let on = self.dial(tab);
            let face = if tab == 3 { red } else { ivory };
            self.fill(w, [x, 30., 50., 126.], 8., c.grid);
            self.fill(w, [x + 3., 33., 44., 120.], 6., face);
            // A tab rocks: the end that is down is in shadow.
            let down = if on >= 0.5 { 93. } else { 33. };
            self.fill(w, [x + 3., down, 44., 60.], 6., c.sunken.opacity(0.28));
            // How far it is on, which a rocker cannot show.
            self.fill(w, [x, 164., 50., 7.], 3., c.grid);
            self.fill(w, [x, 164., (50. * on).max(7.), 7.], 3., c.accent);
            self.label(w, cx, (x + 14., 178.), feet.to_owned(), c.text_faint);
        }
    }

    /// A combo organ's generator: twelve oscillators for the top octave, and the dividers that
    /// halve each of them for every octave under it.
    fn dividers(&self, w: &mut Window) {
        let c = &self.p.theme.atelier.colors;
        self.fill(w, [WORKS.0, 9., WORKS.1, 92.], 16., c.sunken);
        for class in 0..12_u8 {
            let x = WORKS.0 + 18. + 54. * f32::from(class);
            // The octave a sounding note takes this oscillator's pitch from: none is the
            // oscillator itself, and each one down is another divider.
            let taken = |stage: u8| {
                self.p.frame.voices.iter().find(|v| {
                    let pitch = v.pitch.round().clamp(0., 127.) as u8;
                    active(v)
                        && pitch % 12 == class
                        && 6_u8.saturating_sub(pitch / 12).min(3) == stage
                })
            };
            for stage in 0..4_u8 {
                let (y, height) = if stage == 0 {
                    (18., 24.)
                } else {
                    (34. + 16. * f32::from(stage), 11.)
                };
                let color = taken(stage).map_or(c.grid, |v| self.color(v.pitch.round() as u8));
                self.fill(w, [x, y, 42., height], 4., color);
            }
        }
    }

    /// Four faders: where an instrument with no stops to draw has its four groups.
    fn faders(&self, w: &mut Window, cap: Hsla) {
        let c = &self.p.theme.atelier.colors;
        for fader in 0..4 {
            let x = PANEL[0] + 52. + 61. * fader as f32;
            let at = 190. - 150. * self.dial(fader);
            self.fill(w, [x - 4., 34., 8., 162.], 4., c.grid);
            self.fill(w, [x - 4., at, 8., 196. - at], 4., cap.opacity(0.55));
            self.fill(w, [x - 19., at - 9., 38., 18.], 5., cap);
            self.fill(w, [x - 15., at - 1.5, 30., 3.], 1., c.sunken);
        }
    }

    /// A lamp for each of the sixteen notes the instrument can hold, lit while it holds one.
    fn lamps(&self, w: &mut Window) {
        let c = &self.p.theme.atelier.colors;
        let ink = self.newest().map(|v| self.color(v.pitch.round() as u8));
        self.fill(w, [WORKS.0, 9., WORKS.1, 92.], 16., c.sunken);
        for lamp in 0..16 {
            let x = WORKS.0 + 37. + 40. * lamp as f32;
            let lit = lamp < self.p.frame.active;
            self.dot(w, x, 55., 14., c.grid);
            self.dot(w, x, 55., 10., ink.filter(|_| lit).unwrap_or(c.sunken));
        }
    }

    /// A pipe organ's drawknobs: out to be heard, in to be silent.
    fn drawknobs(&self, w: &mut Window, cx: &mut App) {
        let c = &self.p.theme.atelier.colors;
        let ivory: Hsla = gpui::rgb(0xe9e6dc).into();
        let wood: Hsla = gpui::rgb(0x7b4a2e).into();
        for (knob, &(group, feet)) in STOPS.iter().enumerate() {
            let seat = PANEL[0] + 62. + 132. * (knob % 2) as f32;
            let y = 46. + 56. * (knob / 2) as f32;
            let out = self.dial(group);
            let x = seat + 34. * out;
            self.dot(w, seat, y, 9., c.grid);
            self.line(w, &[(seat, y), (x, y)], 7., wood);
            self.dot(w, x, y, 23., wood);
            self.dot(w, x, y, 19., ivory.opacity(0.35 + 0.65 * out));
            self.label(
                w,
                cx,
                (x - 5. * feet.chars().count() as f32, y - 11.),
                feet.to_owned(),
                gpui::rgb(0x282a32).into(),
            );
        }
    }

    /// The pipes: four ranks, one behind another, a pipe of each over every key.
    fn ranks(&self, w: &mut Window, cathedral: bool) {
        let c = &self.p.theme.atelier.colors;
        let wood: Hsla = gpui::rgb(0x9a6a42).into();
        let tin: Hsla = gpui::rgb(0xc9ced6).into();
        let brass: Hsla = gpui::rgb(0xc3944c).into();
        let (left, width) = WORKS;
        let foot = 168.;
        let (gap, scale) = if cathedral { (150., 1.) } else { (0., 0.84) };
        let low = self.lowest_key();
        self.fill(w, [left, 9., width, 166.], 16., c.sunken);
        let sounding = |index: usize| {
            self.p.frame.voices.iter().find(|v| {
                let pitch = v.pitch.round().clamp(0., 127.) as u8;
                active(v) && pitch.checked_sub(low).map(usize::from) == Some(index)
            })
        };
        for (rank, &(tallest, thick, wooden)) in RANKS.iter().enumerate() {
            let drawn = self.dial(rank);
            let metal = if wooden { wood } else { tin };
            for index in 0..PIPES {
                let x = left + pipe_place(index, width, gap);
                let height = tallest * scale * pipe_height(index);
                let voice = sounding(index).filter(|_| drawn > 0.02);
                let color = voice.map_or(metal.opacity(0.22 + 0.78 * drawn), |v| {
                    self.color(v.pitch.round() as u8)
                });
                self.fill(
                    w,
                    [x - thick / 2., foot - height, thick, height],
                    thick / 4.,
                    color,
                );
                // The mouth, where the wind is cut into sound.
                self.fill(
                    w,
                    [
                        x - thick / 2. + 1.5,
                        foot - height * 0.2 - 2.,
                        thick - 3.,
                        3.,
                    ],
                    1.,
                    c.sunken,
                );
            }
        }
        if cathedral {
            // The trumpets of the reed stops, laid out of the front of the case, and the rose
            // the two halves of the case leave between them.
            let (x, y) = (left + width / 2. + (width - gap) / PIPES as f32 / 2., 74.);
            self.ring(w, x, y, 46., 5., wood);
            for spoke in 0..8 {
                let a = spoke as f32 * std::f32::consts::FRAC_PI_4;
                self.line(
                    w,
                    &[(x, y), (x + 44. * a.cos(), y + 44. * a.sin())],
                    2.,
                    wood,
                );
            }
            self.dot(w, x, y, 9., wood);
            let reeds = (self.dial(0) + self.dial(1) + self.dial(2)) / 3.;
            let ink = self.newest().map(|v| self.color(v.pitch.round() as u8));
            for trumpet in 0..7 {
                let a = (trumpet as f32 - 3.) * 0.2;
                let (dx, dy) = (a.sin(), a.cos());
                let (fx, fy) = (x + 60. * dx, 132.);
                let (tx, ty) = (fx + 34. * dx, fy + 34. * dy);
                let color = ink
                    .filter(|_| reeds > 0.02)
                    .unwrap_or(brass.opacity(0.22 + 0.78 * reeds));
                self.poly(
                    w,
                    &[
                        (fx - 2. * dy, fy + 2. * dx),
                        (fx + 2. * dy, fy - 2. * dx),
                        (tx + 8. * dy, ty - 8. * dx),
                        (tx - 8. * dy, ty + 8. * dx),
                    ],
                    color,
                );
            }
        }
        // The chest the pipes stand on.
        self.fill(w, [left + 6., foot, width - 12., 7.], 3., wood);
    }

    /// An accordion's register: which reeds a key opens. A dot in the low band, three in the
    /// middle for the reeds tuned apart, one in the high band; and under it how bright they are.
    fn register(&self, w: &mut Window) {
        let c = &self.p.theme.atelier.colors;
        let ivory: Hsla = gpui::rgb(0xe9e6dc).into();
        let (x, y, r) = (PANEL[0] + PANEL[2] / 2., 98., 74.);
        self.dot(w, x, y, r, c.grid);
        self.dot(w, x, y, r - 4., c.sunken);
        for band in [-1., 1.] {
            let across = (r * r - 25. * 25.).sqrt() - 6.;
            self.line(
                w,
                &[(x - across, y + 25. * band), (x + across, y + 25. * band)],
                3.,
                c.grid,
            );
        }
        let reed = |w: &mut Window, dx: f32, dy: f32, group: usize| {
            let on = self.dial(group);
            self.dot(w, x + dx, y + dy, 11., ivory.opacity(0.14 + 0.86 * on));
        };
        reed(w, 0., -48., 2);
        for dx in [-30., 0., 30.] {
            reed(w, dx, 0., 1);
        }
        reed(w, 0., 48., 0);
        let bright = self.dial(3);
        self.fill(w, [x - 60., 188., 120., 7.], 3., c.grid);
        self.fill(w, [x - 60., 188., (120. * bright).max(7.), 7.], 3., ivory);
    }

    /// An accordion's bellows between its two ends: open as far as the air in them is pressed.
    fn bellows(&self, w: &mut Window) {
        let c = &self.p.theme.atelier.colors;
        let red: Hsla = gpui::rgb(0xb0413e).into();
        let pearl: Hsla = gpui::rgb(0xe9e6dc).into();
        let ink = self.newest().map(|v| self.color(v.pitch.round() as u8));
        let (left, width) = WORKS;
        self.fill(w, [left, 9., width, 92.], 16., c.sunken);
        let open = left + 64.;
        let close = open + 250. + 290. * self.p.frame.pressure.clamp(0., 1.);
        const FOLDS: usize = 13;
        let fold = |index: usize| {
            let x = open + (close - open) * index as f32 / FOLDS as f32;
            let inset = if index.is_multiple_of(2) { 0. } else { 7. };
            (x, 16. + inset, 94. - inset)
        };
        let mut outline: Vec<_> = (0..=FOLDS)
            .map(|index| (fold(index).0, fold(index).1))
            .collect();
        outline.extend(
            (0..=FOLDS)
                .rev()
                .map(|index| (fold(index).0, fold(index).2)),
        );
        self.poly(w, &outline, red.opacity(0.55));
        for index in 0..=FOLDS {
            let (x, top, bottom) = fold(index);
            self.line(w, &[(x, top), (x, bottom)], 2., red);
        }
        // The treble end, with its grille, and the bass end with its buttons.
        self.fill(w, [left + 8., 13., 56., 84.], 8., ink.unwrap_or(pearl));
        for slot in 0..4 {
            self.fill(
                w,
                [left + 18., 24. + 17. * slot as f32, 36., 6.],
                3.,
                c.sunken,
            );
        }
        self.fill(w, [close, 13., 62., 84.], 8., pearl);
        for button in 0..12 {
            self.dot(
                w,
                close + 14. + 17. * (button % 3) as f32,
                25. + 20. * (button / 3) as f32,
                5.,
                c.sunken,
            );
        }
    }

    /// A harmonica: a comb of ten holes between two covers, the hole being played lit.
    fn comb(&self, w: &mut Window) {
        let c = &self.p.theme.atelier.colors;
        let steel: Hsla = gpui::rgb(0xb9c0c9).into();
        let pear: Hsla = gpui::rgb(0xb98a5a).into();
        let (left, width) = WORKS;
        self.fill(w, [left, 9., width, 92.], 16., c.sunken);
        let (x, span) = (left + 77., 520.);
        self.fill(w, [x, 20., span, 70.], 14., steel);
        self.fill(w, [x + 6., 40., span - 12., 30.], 4., pear);
        let low = self.lowest_key();
        for hole in 0..10 {
            let voice = self.p.frame.voices.iter().find(|v| {
                active(v) && harmonica_hole(v.pitch.round().clamp(0., 127.) as u8, low) == hole
            });
            self.fill(
                w,
                [x + 21. + 49. * hole as f32, 45., 36., 20.],
                3.,
                voice.map_or(c.sunken, |v| self.color(v.pitch.round() as u8)),
            );
        }
    }

    /// A melodica: a keyboard blown through a tube, the keys held down lit.
    fn melodica(&self, w: &mut Window) {
        let c = &self.p.theme.atelier.colors;
        let shell: Hsla = gpui::rgb(0x5f9f86).into();
        let (left, width) = WORKS;
        self.fill(w, [left, 9., width, 92.], 16., c.sunken);
        // The hose, and the mouthpiece at the end of it.
        let hose: Vec<_> = (0..=24)
            .map(|step| {
                let t = step as f32 / 24.;
                (
                    left + 26. + 100. * t,
                    62. - 26. * (t * std::f32::consts::PI).sin(),
                )
            })
            .collect();
        self.line(w, &hose, 9., c.text_faint);
        self.line(w, &hose, 4., c.sunken);
        self.fill(w, [left + 12., 54., 22., 16.], 5., c.text_faint);
        let (x, span) = (left + 122., 530.);
        self.fill(w, [x, 24., span, 62.], 12., shell);
        // The same keys as the keyboard under the picture, in small.
        let keys: Vec<_> = keyboard(self.lowest_key() + 12).collect();
        let step = (span - 28.) / keys.iter().filter(|k| !k.black).count() as f32;
        for black in [false, true] {
            // White keys so far, this one included: a black key sits on the line after them.
            let mut whites = 0.;
            for k in &keys {
                if !k.black {
                    whites += 1.;
                }
                if k.black != black {
                    continue;
                }
                let lit = self.voice(k.pitch).map(|_| self.color(k.pitch));
                if black {
                    let rest: Hsla = gpui::rgb(0x262832).into();
                    let at = x + 14. + step * (whites - 0.3);
                    self.fill(w, [at, 36., step * 0.6, 24.], 2., lit.unwrap_or(rest));
                } else {
                    let rest: Hsla = gpui::rgb(0xe4e3de).into();
                    let at = x + 15. + step * (whites - 1.);
                    self.fill(w, [at, 36., step - 2., 40.], 2., lit.unwrap_or(rest));
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_pipe_has_a_place_of_its_own_and_the_long_ones_stand_outside() {
        for gap in [0., 150.] {
            let width = WORKS.1;
            let places: Vec<f32> = (0..PIPES)
                .map(|index| pipe_place(index, width, gap))
                .collect();
            let step = (width - gap) / PIPES as f32;
            for (index, &x) in places.iter().enumerate() {
                assert!((0. ..=width).contains(&x), "pipe {index} at {x}");
                for (other, &y) in places.iter().enumerate().skip(index + 1) {
                    assert!(
                        (x - y).abs() > step * 0.9,
                        "pipes {index} and {other} share a place"
                    );
                }
            }
            // The C side to the left and the C♯ side to the right, the longest at the edges.
            assert!(places[0] < places[2] && places[2] < places[36]);
            assert!(places[1] > places[3] && places[3] > places[35]);
            assert!(places[36] < places[35]);
            // A divided case leaves its middle open.
            let middle = width / 2.;
            let nearest = places
                .iter()
                .fold(f32::MAX, |a, x| a.min((x - middle).abs()));
            assert!(
                nearest >= gap / 2. - 1e-3,
                "{nearest} inside a gap of {gap}"
            );
        }
    }

    #[test]
    fn a_rank_shortens_as_it_rises_and_fits_the_case() {
        assert_eq!(pipe_height(0), 1.);
        assert!((pipe_height(18) - 0.5).abs() < 1e-6);
        assert!((0..PIPES - 1).all(|index| pipe_height(index + 1) < pipe_height(index)));
        // A rank in front is shorter than the one behind, or it would hide it.
        assert!(
            RANKS
                .windows(2)
                .all(|pair| pair[1].0 < pair[0].0 && pair[1].1 < pair[0].1)
        );
        assert!(RANKS[0].0 <= 168. - 9. - 6.);
        assert!(RANKS[3].0 * 0.84 * pipe_height(PIPES - 1) > 8.);
    }

    #[test]
    fn nine_drawbars_and_six_stops_stand_in_their_four_groups() {
        // 16' and 5 1/3'; 8' and 4'; 2 2/3' and 2'; the three above.
        assert_eq!(DRAWBAR_GROUPS, [0, 0, 1, 1, 2, 2, 3, 3, 3]);
        assert_eq!(DRAWBAR_FEET[2], "8");
        // A wheel an octave up has twice the teeth.
        assert_eq!(WHEEL_TEETH[2], 2 * WHEEL_TEETH[0]);
        assert_eq!(WHEEL_TEETH[3], 2 * WHEEL_TEETH[2]);
        assert_eq!(WHEEL_TEETH[8], 2 * WHEEL_TEETH[5]);
        assert!(STOPS.iter().all(|(group, _)| *group < 4));
        assert_eq!(STOPS.iter().filter(|(group, _)| *group == 1).count(), 2);
    }

    #[test]
    fn every_note_of_the_keyboard_has_a_hole_and_the_holes_go_up_with_it() {
        let holes: Vec<usize> = (48..=84).map(|pitch| harmonica_hole(pitch, 48)).collect();
        assert_eq!(holes[0], 0);
        assert_eq!(*holes.last().unwrap(), 9);
        assert!(holes.is_sorted());
        assert_eq!(harmonica_hole(20, 48), 0);
        assert_eq!(harmonica_hole(120, 48), 9);
    }
}
