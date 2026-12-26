//! Wind instruments, each drawn as the tube or the vessel it is.
//!
//! What the models publish is the air: sixty-four points of pressure from the mouth to the open
//! end. What tells a clarinet from a saxophone, or a flute from a bottle, is what that air is
//! in — a cylinder or a cone, straight or folded back on itself, a bag, a raft of pipes, a pot.
//! So every instrument here is a [`Tube`]: the line down the middle of its air and how wide it
//! is on the way, drawn as its walls with the pressure riding along the middle. The pan flute
//! and the vessel flutes, which are not one tube, are drawn on their own.
use super::instrument::{Drawing, Winds};
use super::*;
use gpui::Window;
use std::f32::consts::{FRAC_PI_2, PI};

/// The air column of an instrument.
struct Tube {
    /// The line down the middle of it, from the mouth to the open end.
    path: Vec<(f32, f32)>,
    /// How far along that line each of its points is; the last is the whole length.
    lengths: Vec<f32>,
    /// Half the bore's width at the mouth, and at the far end before any bell.
    bore: (f32, f32),
    /// How much wider the bell makes the far end, and the share of the way along at which it
    /// starts to open.
    bell: (f32, f32),
    /// Where the tube is drawn in pieces, so that a later piece lies over an earlier one it
    /// crosses: shares of the way along.
    cuts: Vec<f32>,
}

/// A line being laid out: straight runs and parts of circles, end to end.
struct Route {
    points: Vec<(f32, f32)>,
    marks: Vec<usize>,
}

impl Route {
    fn from(x: f32, y: f32) -> Self {
        Self {
            points: vec![(x, y)],
            marks: Vec::new(),
        }
    }

    fn to(mut self, x: f32, y: f32) -> Self {
        self.push((x, y));
        self
    }

    /// Round part of a circle, from one angle to another. Angles grow clockwise on the screen,
    /// zero pointing right.
    fn arc(mut self, centre: (f32, f32), radius: f32, from: f32, to: f32) -> Self {
        let steps = ((to - from).abs() / 0.14).ceil().max(2.) as usize;
        for step in 0..=steps {
            let angle = from + (to - from) * step as f32 / steps as f32;
            self.push((
                centre.0 + radius * angle.cos(),
                centre.1 + radius * angle.sin(),
            ));
        }
        self
    }

    /// A spiral round `centre`, its radius going from one size to another as it turns.
    fn spiral(mut self, centre: (f32, f32), radius: (f32, f32), from: f32, to: f32) -> Self {
        let steps = ((to - from).abs() / 0.12).ceil().max(2.) as usize;
        for step in 0..=steps {
            let share = step as f32 / steps as f32;
            let angle = from + (to - from) * share;
            let out = radius.0 + (radius.1 - radius.0) * share;
            self.push((centre.0 + out * angle.cos(), centre.1 + out * angle.sin()));
        }
        self
    }

    /// Whatever is laid out from here on is drawn over what came before.
    fn cut(mut self) -> Self {
        self.marks.push(self.points.len() - 1);
        self
    }

    fn push(&mut self, point: (f32, f32)) {
        // A run that starts where the last one ended adds no point: two in one place have no
        // direction between them.
        if self
            .points
            .last()
            .is_none_or(|last| (last.0 - point.0).hypot(last.1 - point.1) > 0.5)
        {
            self.points.push(point);
        }
    }

    fn tube(self, bore: (f32, f32), bell: (f32, f32)) -> Tube {
        let mut lengths = Vec::with_capacity(self.points.len());
        let mut total = 0.;
        for (index, &(x, y)) in self.points.iter().enumerate() {
            if index > 0 {
                let (a, b) = self.points[index - 1];
                total += (x - a).hypot(y - b);
            }
            lengths.push(total);
        }
        let cuts = self
            .marks
            .iter()
            .map(|&mark| lengths[mark.min(lengths.len() - 1)] / total.max(1.))
            .collect();
        Tube {
            path: self.points,
            lengths,
            bore,
            bell,
            cuts,
        }
    }
}

impl Tube {
    /// Half the tube's width a share `u` of the way along it.
    fn radius(&self, u: f32) -> f32 {
        let (from, to) = self.bore;
        let (flare, start) = self.bell;
        let open = ((u - start) / (1. - start).max(1e-3)).clamp(0., 1.);
        from + (to - from) * u.clamp(0., 1.) + flare * open.powi(3)
    }

    /// The place a share `u` of the way along, and the direction across the tube there: up,
    /// where the tube runs to the right.
    fn at(&self, u: f32) -> ((f32, f32), (f32, f32)) {
        let total = self.lengths.last().copied().unwrap_or(0.);
        let target = u.clamp(0., 1.) * total;
        let last = self.path.len() - 1;
        let segment = self
            .lengths
            .partition_point(|length| *length < target)
            .clamp(1, last.max(1));
        let (a, b) = (self.path[segment - 1], self.path[segment.min(last)]);
        let span = (self.lengths[segment.min(last)] - self.lengths[segment - 1]).max(1e-6);
        let along = ((target - self.lengths[segment - 1]) / span).clamp(0., 1.);
        let (dx, dy) = ((b.0 - a.0) / span, (b.1 - a.1) / span);
        (
            (a.0 + (b.0 - a.0) * along, a.1 + (b.1 - a.1) * along),
            (dy, -dx),
        )
    }

    /// The direction the air travels at `u`.
    fn heading(&self, u: f32) -> (f32, f32) {
        let (_, (nx, ny)) = self.at(u);
        (-ny, nx)
    }
}

/// What a player's breath meets.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Mouth {
    /// A beak with one reed tied under it.
    Reed,
    /// Two blades of cane on a staple.
    DoubleReed,
    /// Two blades as wide as the tube, flattened to a slit: a duduk's.
    BroadReed,
    /// A duct that aims the breath at an edge cut in the tube.
    Fipple,
    /// The tube's own rim, cut to an edge the breath is aimed at.
    Edge,
    /// A hole in the side of the tube, blown across.
    Embouchure,
    /// A cup the lips buzz in.
    Cup,
    /// Nothing to see: the reed is inside the bag.
    Stock,
}

/// One instrument, laid out.
struct Plan {
    tube: Tube,
    mouth: Mouth,
    /// Finger holes or keys: how many, and the shares of the way along the first and the last
    /// of them are at.
    holes: (usize, f32, f32),
    /// Whether the holes are covered by keys rather than by fingers.
    keyed: bool,
    /// Joints, ferrules and the nodes of bamboo: shares of the way along.
    rings: &'static [f32],
    color: Hsla,
}

fn color(rgb: u32) -> Hsla {
    gpui::rgb(rgb).into()
}

/// A saxophone that is not straight: a neck that climbs to the body, the body, a bow that
/// turns it back, and a bell beside it.
fn saxophone(mouth: (f32, f32), neck: f32, bow: (f32, f32), bell: f32) -> Route {
    let (x, y) = mouth;
    let body = y - 2. * neck;
    Route::from(x, y)
        .to(x + 50., y)
        .arc((x + 50., y - neck), neck, FRAC_PI_2, 0.)
        .arc((x + 50. + 2. * neck, y - neck), neck, PI, 3. * FRAC_PI_2)
        .to(bow.0, body)
        .arc((bow.0, body - bow.1), bow.1, FRAC_PI_2, -FRAC_PI_2)
        .to(bell, body - 2. * bow.1)
}

/// How far a trombone's slide is out for the note `pitch`: seven positions, a semitone each.
fn slide_position(pitch: u8) -> f32 {
    f32::from(6 - pitch % 7)
}

fn plan(wind: Winds, pitch: u8) -> Plan {
    const BLACKWOOD: u32 = 0x6b5560;
    const MAPLE: u32 = 0x9a5238;
    const BRASS: u32 = 0xc3944c;
    const SILVER: u32 = 0xb9c0c9;
    const BAMBOO: u32 = 0xc9a86a;
    let straight = |from: f32, to: f32| Route::from(from, 141.).to(to, 141.);
    type WindSpec<'a> = (Tube, Mouth, (usize, f32, f32), bool, &'a [f32], u32);
    let (tube, mouth, holes, keyed, rings, rgb): WindSpec<'_> = match wind {
        Winds::Clarinet => (
            straight(150., 900.).tube((15., 16.), (26., 0.87)),
            Mouth::Reed,
            (7, 0.24, 0.76),
            false,
            &[0.1, 0.5, 0.86],
            BLACKWOOD,
        ),
        Winds::Oboe => (
            straight(170., 900.).tube((5., 17.), (12., 0.9)),
            Mouth::DoubleReed,
            (7, 0.2, 0.74),
            true,
            &[0.34, 0.68],
            BLACKWOOD,
        ),
        // A bent crook to the reed, and a bulb where an oboe has a bell.
        Winds::CorAnglais => (
            Route::from(190., 112.)
                .arc((190., 230.), 118., -FRAC_PI_2, -FRAC_PI_2 + 0.5)
                .arc((303.2, 23.), 118., FRAC_PI_2 + 0.5, FRAC_PI_2)
                .to(850., 141.)
                .tube((4., 17.), (0., 1.)),
            Mouth::DoubleReed,
            (7, 0.3, 0.8),
            true,
            &[0.2, 0.56],
            BLACKWOOD,
        ),
        // Folded in two: down the wing joint, round the boot, and back up to the bell.
        Winds::Bassoon => (
            Route::from(104., 218.)
                .to(170., 218.)
                .arc((170., 193.), 25., FRAC_PI_2, 0.)
                .arc((220., 193.), 25., PI, 3. * FRAC_PI_2)
                .to(880., 168.)
                .arc((880., 144.), 24., FRAC_PI_2, -FRAC_PI_2)
                .to(96., 120.)
                .tube((3.5, 17.), (5., 0.95)),
            Mouth::DoubleReed,
            (9, 0.25, 0.9),
            true,
            &[0.3, 0.72, 0.97],
            MAPLE,
        ),
        Winds::SopranoSax => (
            straight(150., 900.).tube((5., 24.), (26., 0.84)),
            Mouth::Reed,
            (8, 0.2, 0.76),
            true,
            &[0.12],
            BRASS,
        ),
        Winds::AltoSax => (
            saxophone((96., 208.), 30., (800., 40.), 690.).tube((5., 22.), (24., 0.88)),
            Mouth::Reed,
            (8, 0.26, 0.64),
            true,
            &[0.17],
            BRASS,
        ),
        Winds::TenorSax => (
            saxophone((64., 224.), 34., (830., 46.), 680.).tube((5.5, 25.), (24., 0.88)),
            Mouth::Reed,
            (8, 0.27, 0.64),
            true,
            &[0.19],
            BRASS,
        ),
        Winds::BaritoneSax => (
            saxophone((70., 236.), 32., (850., 54.), 520.).tube((6., 28.), (22., 0.9)),
            Mouth::Reed,
            (8, 0.24, 0.56),
            true,
            &[0.15],
            BRASS,
        ),
        // The chanter, which leaves the bag at its stock.
        Winds::Bagpipe => (
            Route::from(520., 196.)
                .to(900., 236.)
                .tube((6., 14.), (10., 0.9)),
            Mouth::Stock,
            (8, 0.22, 0.84),
            false,
            &[0.06, 0.94],
            BLACKWOOD,
        ),
        Winds::Shanai => (
            straight(200., 860.).tube((6., 20.), (58., 0.76)),
            Mouth::DoubleReed,
            (7, 0.16, 0.62),
            false,
            &[0.74],
            MAPLE,
        ),
        Winds::Duduk => (
            straight(250., 830.).tube((15., 15.), (0., 1.)),
            Mouth::BroadReed,
            (8, 0.18, 0.86),
            false,
            &[0.04],
            0xa9683c,
        ),
        Winds::Whistle => (
            straight(190., 880.).tube((11., 11.), (0., 1.)),
            Mouth::Fipple,
            (6, 0.42, 0.88),
            false,
            &[],
            BRASS,
        ),
        Winds::Flute => (
            straight(110., 930.).tube((13., 13.), (0., 1.)),
            Mouth::Embouchure,
            (12, 0.3, 0.94),
            true,
            &[0.24, 0.84],
            SILVER,
        ),
        Winds::Piccolo => (
            straight(300., 710.).tube((9., 8.), (0., 1.)),
            Mouth::Embouchure,
            (7, 0.34, 0.92),
            true,
            &[0.3],
            BLACKWOOD,
        ),
        // Cut from the root of the bamboo, which is why the far end is the thick one.
        Winds::Shakuhachi => (
            straight(190., 880.).tube((18., 15.), (14., 0.86)),
            Mouth::Edge,
            (4, 0.44, 0.84),
            false,
            &[0.2, 0.38, 0.58, 0.76, 0.9],
            BAMBOO,
        ),
        Winds::Dizi => (
            straight(120., 900.).tube((12., 12.), (0., 1.)),
            Mouth::Embouchure,
            (6, 0.5, 0.84),
            false,
            &[0.16, 0.92],
            BAMBOO,
        ),
        // Once round and out: the tuning slide at the front, the valves, the bell.
        Winds::Trumpet => (
            Route::from(78., 110.)
                .to(640., 110.)
                .arc((640., 140.), 30., -FRAC_PI_2, FRAC_PI_2)
                .to(300., 170.)
                .arc((300., 152.), 18., FRAC_PI_2, 3. * FRAC_PI_2)
                .cut()
                .to(940., 134.)
                .tube((5., 7.), (48., 0.88)),
            Mouth::Cup,
            (0, 0., 0.),
            false,
            &[],
            BRASS,
        ),
        // Wound in a circle, the bell opening beside the player.
        Winds::Horn => (
            Route::from(304., 33.4)
                .arc((254., 120.), 100., -PI / 3., 0.)
                .spiral((430., 120.), (76., 60.), PI, -3. * FRAC_PI_2)
                .cut()
                .to(790., 180.)
                .tube((4.5, 9.), (62., 0.84)),
            Mouth::Cup,
            (0, 0., 0.),
            false,
            &[],
            BRASS,
        ),
        // The slide is the instrument: out for a lower note, in for a higher.
        Winds::Trombone => {
            let out = 640. + 44. * slide_position(pitch);
            (
                Route::from(60., 188.)
                    .to(out, 188.)
                    .arc((out, 166.), 22., FRAC_PI_2, -FRAC_PI_2)
                    .to(230., 144.)
                    .arc((230., 110.), 34., FRAC_PI_2, 3. * FRAC_PI_2)
                    .to(800., 76.)
                    .tube((5.5, 8.), (52., 0.87)),
                Mouth::Cup,
                (0, 0., 0.),
                false,
                &[],
                BRASS,
            )
        }
        Winds::Tuba => (
            Route::from(120., 66.)
                .to(640., 66.)
                .arc((640., 148.), 82., -FRAC_PI_2, FRAC_PI_2)
                .to(300., 230.)
                .arc((300., 186.), 44., FRAC_PI_2, 3. * FRAC_PI_2)
                .cut()
                .to(930., 142.)
                .tube((6., 20.), (84., 0.86)),
            Mouth::Cup,
            (0, 0., 0.),
            false,
            &[],
            BRASS,
        ),
        // Drawn on their own; a plain pipe stands in if they are ever asked for here.
        Winds::PanFlute | Winds::Ocarina | Winds::Bottle | Winds::Xun => (
            straight(190., 880.).tube((12., 12.), (0., 1.)),
            Mouth::Edge,
            (0, 0., 0.),
            false,
            &[],
            BAMBOO,
        ),
    };
    Plan {
        tube,
        mouth,
        holes,
        keyed,
        rings,
        color: color(rgb),
    }
}

/// Half the height of a vessel flute's pot at a share `t` of the way from its mouth to its
/// far end, and where along the drawing it lies.
fn vessel(wind: Winds) -> (f32, f32, fn(f32) -> f32) {
    match wind {
        // A sweet potato: fullest a little past the middle.
        Winds::Ocarina => (250., 770., |t| {
            78. * (PI * t).sin().max(0.).powf(0.55) * (0.72 + 0.28 * t)
        }),
        // A bottle on its side: a lip, a neck, a shoulder and a body.
        Winds::Bottle => (150., 850., |t| {
            let shoulder = ((t - 0.2) / 0.16).clamp(0., 1.);
            let ease = shoulder * shoulder * (3. - 2. * shoulder);
            let base = ((t - 0.97) / 0.03).clamp(0., 1.);
            let lip = if t < 0.025 { 5. } else { 0. };
            (20. + lip + 62. * ease) * (1. - 0.22 * base * base)
        }),
        // An egg, blown across a hole at its point.
        _ => (300., 700., |t| {
            100. * (PI * t.clamp(0., 1.).powf(1.6)).sin().max(0.).powf(0.6)
        }),
    }
}

/// Pipes in a pan flute's raft.
const PIPES: usize = 15;

/// The widest a mute is drawn, as half its width. A harmon mute's stem stands out of the bell
/// by a little more than this, and every bell ends at least that far from the edge.
const MUTE_REACH: f32 = 50.;

/// The pipe of a pan flute that plays `pitch`, on an instrument whose lowest note is `low`.
fn pipe_of(pitch: u8, low: u8) -> usize {
    (usize::from(pitch.saturating_sub(low)) * PIPES / 37).min(PIPES - 1)
}

impl Drawing<'_> {
    /// A stretch of a tube: its inside, and its two walls.
    fn tube(&self, w: &mut Window, tube: &Tube, (from, to): (f32, f32), ink: Hsla) {
        let c = &self.p.theme.atelier.colors;
        let steps = (((to - from) * 110.).ceil() as usize).max(2);
        let mut upper = Vec::with_capacity(steps + 1);
        let mut lower = Vec::with_capacity(steps + 1);
        for step in 0..=steps {
            let u = from + (to - from) * step as f32 / steps as f32;
            let ((x, y), (nx, ny)) = tube.at(u);
            let r = tube.radius(u);
            upper.push((x + nx * r, y + ny * r));
            lower.push((x - nx * r, y - ny * r));
        }
        let mut outline = upper.clone();
        outline.extend(lower.iter().rev());
        self.poly(w, &outline, c.sunken);
        self.poly(w, &outline, ink.opacity(0.3));
        self.line(w, &upper, 3., ink);
        self.line(w, &lower, 3., ink);
    }

    /// A line across a tube at `u`, reaching `beyond` past each wall.
    fn across(&self, w: &mut Window, tube: &Tube, u: f32, beyond: f32, width: f32, ink: Hsla) {
        let ((x, y), (nx, ny)) = tube.at(u);
        let r = tube.radius(u) + beyond;
        self.line(
            w,
            &[(x + nx * r, y + ny * r), (x - nx * r, y - ny * r)],
            width,
            ink,
        );
    }

    pub(super) fn wind(&self, w: &mut Window, wind: Winds, mute: u8) {
        let c = &self.p.theme.atelier.colors;
        let voice = self.newest();
        let n = voice.map_or(self.p.selected, |v| v.pitch.round() as u8);
        let ink = self.color(n);
        let live = voice.is_some() || self.p.touch.is_some();
        self.backdrop(w);
        match wind {
            Winds::PanFlute => return self.pipes(w, voice, n, ink, live),
            Winds::Ocarina | Winds::Bottle | Winds::Xun => {
                return self.pot(w, wind, voice, n, ink, live);
            }
            _ => {}
        }
        let plan = plan(wind, n);
        let tube = &plan.tube;
        let silver = color(0xb9c0c9);
        if wind == Winds::Bagpipe {
            self.bag(w, live, ink);
        }
        if wind == Winds::BaritoneSax {
            // The turn of tubing a baritone's neck makes before it reaches the body.
            let ((x, y), _) = tube.at(0.13);
            self.ring(w, x + 34., y - 26., 21., 9., plan.color);
            self.ring(w, x + 34., y - 26., 21., 4., c.sunken);
        }
        let mut from = 0.;
        for to in tube.cuts.iter().copied().chain([1.]) {
            self.tube(w, tube, (from, to), plan.color);
            from = to;
        }
        if wind == Winds::CorAnglais {
            // The bulb a cor anglais ends in.
            let bulb = Self::oval(858., 141., 40., 29.);
            self.poly(w, &bulb, c.sunken);
            self.poly(w, &bulb, plan.color.opacity(0.3));
            self.line(w, &bulb, 3., plan.color);
        }
        for &ring in plan.rings {
            let metal = if plan.color == color(0xc9a86a) {
                plan.color
            } else {
                silver
            };
            self.across(w, tube, ring, 2., 3.4, metal);
        }
        self.mouthpiece(w, &plan, live, ink);
        // Fingers go down from the top of the tube as the note goes down.
        let (count, first, last) = plan.holes;
        for hole in 0..count {
            let u = first + (last - first) * hole as f32 / (count.max(2) - 1) as f32;
            let ((x, y), _) = tube.at(u);
            let size = (tube.radius(u) * 0.42).clamp(3.6, 8.);
            let down = voice.is_some() && usize::from(n % 12) <= hole * 12 / count;
            if plan.keyed {
                self.dot(w, x, y, size + 3., silver);
            } else {
                self.dot(w, x, y, size + 1.5, c.text_faint);
            }
            self.dot(w, x, y, size, if down { ink } else { c.sunken });
        }
        if wind == Winds::Dizi {
            // The hole a slip of reed membrane is glued over, which is the dizi's buzz.
            let ((x, y), _) = tube.at(0.33);
            self.dot(w, x, y, 7., color(0xe9e2d0));
        }
        match wind {
            Winds::Trumpet | Winds::Tuba => {
                let (first, count, top, bottom) = if wind == Winds::Trumpet {
                    (350., 3_usize, 86., 190.)
                } else {
                    (250., 4, 38., 110.)
                };
                for valve in 0..count {
                    let x = first + 50. * valve as f32;
                    let down = voice.is_some() && usize::from(n % 12) <= valve * 12 / count;
                    self.fill(w, [x - 11., top, 22., bottom - top], 6., c.sunken);
                    self.fill(
                        w,
                        [x - 11., top, 22., bottom - top],
                        6.,
                        plan.color.opacity(0.45),
                    );
                    self.fill(w, [x - 3., top - 16., 6., 18.], 2., silver);
                    self.fill(
                        w,
                        [x - 14., top - if down { 8. } else { 22. }, 28., 9.],
                        4.,
                        if down { ink } else { silver },
                    );
                }
            }
            Winds::Horn => {
                // Rotary valves, each turned by a lever under a finger.
                for valve in 0..3 {
                    let a = -2.65 + 0.36 * valve as f32;
                    let (x, y) = (430. + 68. * a.cos(), 120. + 68. * a.sin());
                    let down = voice.is_some() && usize::from(n % 12) <= valve * 4;
                    self.line(w, &[(x, y), (x - 44., y - 22.)], 4., silver);
                    self.dot(w, x, y, 12., if down { ink } else { silver });
                    self.dot(w, x, y, 5., c.sunken);
                }
            }
            Winds::Trombone => {
                // The stays that hold the two legs of the slide apart.
                let out = 640. + 44. * slide_position(n);
                for x in [250., out - 16.] {
                    self.line(w, &[(x, 144.), (x, 188.)], 5., plan.color);
                }
            }
            _ => {}
        }
        if let Some(v) = voice {
            self.wave(
                w,
                &body_points(v, MotionGeometry::Bore, self.p.gain),
                ink,
                |t, d| {
                    let ((x, y), (nx, ny)) = tube.at(t);
                    let swing = d * (tube.radius(t) * 0.9).max(9.);
                    (x + nx * swing, y + ny * swing)
                },
            );
        }
        if matches!(
            wind,
            Winds::Trumpet | Winds::Horn | Winds::Trombone | Winds::Tuba
        ) && mute > 0
        {
            self.mute(w, tube, mute);
        }
    }

    /// What the breath meets at the start of a tube.
    fn mouthpiece(&self, w: &mut Window, plan: &Plan, live: bool, ink: Hsla) {
        let c = &self.p.theme.atelier.colors;
        let tube = &plan.tube;
        let ((x, y), (nx, ny)) = tube.at(0.);
        let (tx, ty) = tube.heading(0.);
        let r = tube.radius(0.);
        let cane = color(0xd9c389);
        let silver = color(0xb9c0c9);
        // A place `back` behind the mouth of the tube and `side` across it.
        let behind = |back: f32, side: f32| (x - tx * back + nx * side, y - ty * back + ny * side);
        let lit = |rest: Hsla| if live { ink } else { rest };
        match plan.mouth {
            Mouth::Reed => {
                let beak = [
                    behind(0., r),
                    behind(0., -r),
                    behind(48., -r + 3.),
                    behind(48., -r + 7.),
                ];
                self.poly(w, &beak, lit(c.text_faint));
                // The reed under the beak, and the ligature that ties it on.
                self.line(w, &[behind(4., -r - 1.), behind(46., -r + 2.)], 3., cane);
                self.line(w, &[behind(14., r + 1.), behind(14., -r - 2.)], 5., silver);
            }
            Mouth::DoubleReed => {
                self.line(w, &[behind(0., 0.), behind(22., 0.)], 4., silver);
                let blades = [
                    behind(20., 3.),
                    behind(40., 6.5),
                    behind(54., 2.),
                    behind(54., -2.),
                    behind(40., -6.5),
                    behind(20., -3.),
                ];
                self.poly(w, &blades, lit(cane));
            }
            Mouth::BroadReed => {
                let blades = [
                    behind(0., r - 2.),
                    behind(38., r + 3.),
                    behind(88., r - 1.),
                    behind(88., -r + 1.),
                    behind(38., -r - 3.),
                    behind(0., -r + 2.),
                ];
                self.poly(w, &blades, lit(cane));
                // The bridle that holds the slit to the width the player wants.
                self.line(
                    w,
                    &[behind(50., r + 6.), behind(50., -r - 6.)],
                    5.,
                    c.text_faint,
                );
            }
            Mouth::Fipple => {
                let beak = [
                    behind(-18., r),
                    behind(-18., -r),
                    behind(40., -r + 4.),
                    behind(40., 0.),
                ];
                self.poly(w, &beak, lit(c.accent.opacity(0.75)));
                // The window, and the edge the duct aims at.
                self.poly(
                    w,
                    &[
                        behind(-26., r + 1.),
                        behind(-40., r + 1.),
                        behind(-44., 2.),
                        behind(-26., 2.),
                    ],
                    c.sunken,
                );
            }
            Mouth::Edge => {
                // The rim is cut away on the far side to a blade.
                self.poly(
                    w,
                    &[
                        behind(0., r + 2.),
                        behind(-20., r + 2.),
                        behind(0., r - 12.),
                    ],
                    c.sunken,
                );
                self.line(
                    w,
                    &[behind(0., r - 12.), behind(-20., r + 1.)],
                    3.,
                    lit(c.text_faint),
                );
            }
            Mouth::Embouchure => {
                // The end beyond the hole is stopped with a cork.
                self.line(w, &[behind(0., r), behind(0., -r)], 6., plan.color);
                let ((hx, hy), _) = tube.at(0.075);
                self.line(w, &Self::oval(hx, hy, 20., r * 0.92), 3., plan.color);
                self.dot(w, hx, hy, r * 0.5, lit(c.sunken));
            }
            Mouth::Cup => {
                let cup = [
                    behind(0., r),
                    behind(0., -r),
                    behind(26., -12.),
                    behind(26., 12.),
                ];
                self.poly(w, &cup, lit(silver));
                self.line(w, &[behind(26., 14.), behind(26., -14.)], 5., silver);
            }
            Mouth::Stock => {}
        }
    }

    /// A mute in a brass instrument's bell: straight, cup or harmon.
    fn mute(&self, w: &mut Window, tube: &Tube, mute: u8) {
        let c = &self.p.theme.atelier.colors;
        let ((x, y), (nx, ny)) = tube.at(1.);
        let (tx, ty) = tube.heading(1.);
        // A mute is sized by the bell it sits in, up to the room there is in front of the bell
        // for the stem that stands out of it.
        let r = tube.radius(1.).min(MUTE_REACH);
        let metal = color(0xb9c0c9);
        let on = |out: f32, side: f32| (x + tx * out + nx * side, y + ty * out + ny * side);
        if mute == 3 {
            // A bulb that fills the bell, with a stem and a small cup the hand covers.
            let (bx, by) = on(-0.15 * r, 0.);
            self.dot(w, bx, by, 0.5 * r, metal);
            self.dot(w, bx, by, 0.5 * r - 4., c.sunken.opacity(0.35));
            self.line(w, &[on(0.3 * r, 0.), on(0.86 * r, 0.)], 0.2 * r, metal);
            let (sx, sy) = on(0.9 * r, 0.);
            self.dot(w, sx, sy, 0.2 * r, metal);
            return;
        }
        let cone = [
            on(-0.9 * r, 0.16 * r),
            on(0.3 * r, 0.5 * r),
            on(0.3 * r, -0.5 * r),
            on(-0.9 * r, -0.16 * r),
        ];
        self.poly(w, &cone, metal);
        self.line(
            w,
            &[cone[0], cone[1], cone[2], cone[3], cone[0]],
            2.,
            c.text_faint,
        );
        if mute == 2 {
            // The cup that closes most of the bell behind the cone.
            self.line(
                w,
                &[on(0.36 * r, 0.8 * r), on(0.36 * r, -0.8 * r)],
                0.2 * r,
                metal,
            );
        }
    }

    /// A bagpipe's bag, the pipe it is filled through and its drones. The chanter is the tube.
    fn bag(&self, w: &mut Window, live: bool, ink: Hsla) {
        let c = &self.p.theme.atelier.colors;
        let wood = color(0x6b5560);
        let ivory = color(0xe9e2d0);
        let cloth = color(0x4f7a5c);
        let sound = if live { ink.opacity(0.75) } else { wood };
        // Three drones over the shoulder, the bass twice the length of the tenors.
        for (from, to, width) in [
            ((300., 86.), (612., 28.), 11.),
            ((352., 80.), (694., 24.), 11.),
            ((412., 84.), (952., 32.), 13.),
        ] {
            self.line(w, &[from, to], width, sound);
            for share in [0.34, 0.68, 1.] {
                let x = from.0 + (to.0 - from.0) * share;
                let y = from.1 + (to.1 - from.1) * share;
                self.dot(w, x, y, width * 0.75, ivory);
            }
        }
        self.line(w, &[(150., 46.), (262., 104.)], 12., wood);
        self.dot(w, 150., 46., 8., ivory);
        // The bag swells with the arm's pressure on it.
        let swell = 0.94 + 0.08 * self.p.frame.pressure.clamp(0., 1.);
        let bag = Self::oval(370., 150., 176. * swell, 86. * swell);
        self.poly(w, &bag, c.sunken);
        self.poly(w, &bag, cloth.opacity(0.45));
        self.line(w, &bag, 5., cloth);
        self.dot(w, 516., 194., 15., ivory);
    }

    /// A pan flute: a raft of stopped pipes, the one that is sounding with its air in it.
    fn pipes(&self, w: &mut Window, voice: Option<&MotionVoice>, n: u8, ink: Hsla, live: bool) {
        let c = &self.p.theme.atelier.colors;
        let bamboo = color(0xc9a86a);
        let low = self.p.kind.low().saturating_add_signed(self.p.shift) - 12;
        let sounding = pipe_of(n, low);
        let top = 36.;
        for pipe in 0..PIPES {
            let x = 220. + 40. * pipe as f32;
            let length = 226. - 10.5 * pipe as f32;
            let lit = live && pipe == sounding;
            self.fill(
                w,
                [x - 17., top, 34., length],
                9.,
                if lit { ink } else { bamboo },
            );
            // Open at the top, where it is blown across, and stopped at the bottom.
            self.fill(w, [x - 12., top - 2., 24., length - 9.], 6., c.sunken);
            if let Some(v) = voice.filter(|_| pipe == sounding) {
                self.wave(
                    w,
                    &body_points(v, MotionGeometry::Bore, self.p.gain),
                    ink,
                    |t, d| (x + d * 10., top + t * (length - 12.)),
                );
            }
        }
        // The bands that bind the raft.
        for (left, right) in [(70., 62.), (118., 96.)] {
            self.line(w, &[(200., left), (800., right)], 8., bamboo.opacity(0.85));
            self.line(w, &[(200., left), (800., right)], 2., c.sunken);
        }
    }

    /// A vessel flute: a pot of air with a hole to blow across and holes to let it out by.
    fn pot(
        &self,
        w: &mut Window,
        wind: Winds,
        voice: Option<&MotionVoice>,
        n: u8,
        ink: Hsla,
        live: bool,
    ) {
        let c = &self.p.theme.atelier.colors;
        let (from, to, half) = vessel(wind);
        let clay = match wind {
            Winds::Ocarina => color(0x4f86a6),
            Winds::Bottle => color(0x5f9f86),
            _ => color(0xa5694c),
        };
        let upper: Vec<_> = (0..=64)
            .map(|step| {
                let t = step as f32 / 64.;
                (from + (to - from) * t, 141. - half(t))
            })
            .collect();
        let mut outline = upper.clone();
        outline.extend(upper.iter().rev().map(|&(x, y)| (x, 282. - y)));
        outline.push(upper[0]);
        if wind == Winds::Ocarina {
            // The spout the breath goes in by, and the window it sounds at.
            let spout = [(360., 178.), (420., 190.), (404., 262.), (352., 252.)];
            self.poly(w, &spout, c.sunken);
            self.poly(w, &spout, clay.opacity(0.4));
            self.line(w, &[spout[0], spout[3], spout[2], spout[1]], 4., clay);
        }
        self.poly(w, &outline, c.sunken);
        self.poly(w, &outline, clay.opacity(0.32));
        self.line(w, &outline, 4., clay);
        let breath = if live { ink } else { c.text_faint };
        let holes: &[(f32, f32)] = match wind {
            Winds::Ocarina => {
                self.fill(w, [392., 132., 28., 9.], 4., breath);
                &[
                    (474., 122.),
                    (536., 116.),
                    (598., 116.),
                    (660., 124.),
                    (474., 166.),
                    (536., 172.),
                    (598., 172.),
                    (660., 164.),
                ]
            }
            Winds::Bottle => {
                // Blown across the lip.
                self.line(w, &[(96., 92.), (146., 120.)], 5., breath);
                self.line(w, &[(132., 106.), (146., 120.), (128., 122.)], 5., breath);
                &[]
            }
            _ => {
                self.dot(w, 306., 141., 9., breath);
                &[
                    (470., 106.),
                    (540., 98.),
                    (610., 104.),
                    (470., 176.),
                    (540., 184.),
                    (610., 178.),
                ]
            }
        };
        for (hole, &(x, y)) in holes.iter().enumerate() {
            let down = voice.is_some() && usize::from(n % 12) <= hole * 12 / holes.len();
            self.dot(w, x, y, 11., clay);
            self.dot(w, x, y, 8., if down { ink } else { c.sunken });
        }
        if let Some(v) = voice {
            self.wave(
                w,
                &body_points(v, MotionGeometry::Bore, self.p.gain),
                ink,
                |t, d| {
                    (
                        from + (to - from) * (0.04 + 0.92 * t),
                        141. - d * (half(0.04 + 0.92 * t) * 0.7).max(8.),
                    )
                },
            );
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const TUBES: [Winds; 20] = [
        Winds::Clarinet,
        Winds::Oboe,
        Winds::CorAnglais,
        Winds::Bassoon,
        Winds::AltoSax,
        Winds::TenorSax,
        Winds::SopranoSax,
        Winds::BaritoneSax,
        Winds::Bagpipe,
        Winds::Shanai,
        Winds::Duduk,
        Winds::Whistle,
        Winds::Flute,
        Winds::Piccolo,
        Winds::Shakuhachi,
        Winds::Dizi,
        Winds::Trumpet,
        Winds::Horn,
        Winds::Trombone,
        Winds::Tuba,
    ];

    #[test]
    fn every_tube_stays_on_the_drawing_and_above_the_keyboard() {
        for wind in TUBES {
            // Every note, so that a trombone is checked at every position of its slide.
            for pitch in 36..=96 {
                let plan = plan(wind, pitch);
                let tube = &plan.tube;
                assert!(tube.path.len() >= 2, "{wind:?}");
                for step in 0..=200 {
                    let u = step as f32 / 200.;
                    let ((x, y), (nx, ny)) = tube.at(u);
                    let r = tube.radius(u);
                    assert!(r > 2., "{wind:?} closes at {u}");
                    assert!((nx.hypot(ny) - 1.).abs() < 1e-3, "{wind:?} at {u}");
                    for side in [-1., 1.] {
                        let (wx, wy) = (x + side * nx * r, y + side * ny * r);
                        assert!((0. ..=1000.).contains(&wx), "{wind:?}: x {wx} at {u}");
                        assert!((4. ..=284.).contains(&wy), "{wind:?}: y {wy} at {u}");
                    }
                }
                let cuts = &tube.cuts;
                assert!(
                    cuts.iter().all(|cut| (0.05..0.95).contains(cut)),
                    "{wind:?}"
                );
                let (count, first, last) = plan.holes;
                assert!(
                    count == 0 || (0. < first && first < last && last < 1.),
                    "{wind:?}"
                );
            }
        }
    }

    #[test]
    fn a_tube_is_as_wide_as_its_bore_and_its_bell_say() {
        let clarinet = plan(Winds::Clarinet, 60).tube;
        let oboe = plan(Winds::Oboe, 60).tube;
        // A cylinder to the bell, against a cone all the way.
        assert!((clarinet.radius(0.1) - clarinet.radius(0.8)).abs() < 1.);
        assert!(oboe.radius(0.8) > 2.5 * oboe.radius(0.05));
        assert!((clarinet.radius(1.) - 42.).abs() < 1e-3);
        // The air runs to the right down a straight tube, and up is across it.
        assert_eq!(clarinet.heading(0.5), (1., 0.));
        assert_eq!(clarinet.at(0.5), ((525., 141.), (0., -1.)));
        // A bassoon's bell is beside its reed: the tube comes back.
        let bassoon = plan(Winds::Bassoon, 60).tube;
        assert!(bassoon.at(1.).0.0 < 120. && bassoon.heading(1.).0 < -0.99);
        // A trumpet's bell is drawn over the slide it passes, and a horn's over its coil.
        for wind in [Winds::Trumpet, Winds::Horn, Winds::Tuba] {
            assert_eq!(plan(wind, 60).tube.cuts.len(), 1, "{wind:?}");
        }
        assert!(plan(Winds::Trombone, 60).tube.cuts.is_empty());
    }

    #[test]
    fn a_trombone_reaches_out_for_low_notes_and_a_pan_flute_has_a_pipe_for_each() {
        let length = |pitch: u8| {
            let tube = plan(Winds::Trombone, pitch).tube;
            *tube.lengths.last().unwrap()
        };
        // Seven positions, and then the next partial brings the slide home.
        assert!(length(55) < length(54) && length(54) < length(53));
        assert_eq!(slide_position(48), 0.);
        assert_eq!(slide_position(49), 6.);
        assert!(length(49) - length(48) > 500.);
        assert_eq!(pipe_of(48, 48), 0);
        assert_eq!(pipe_of(84, 48), PIPES - 1);
        assert_eq!(pipe_of(30, 48), 0);
        assert_eq!(pipe_of(120, 48), PIPES - 1);
        assert!((48..=84).map(|pitch| pipe_of(pitch, 48)).is_sorted());
    }

    #[test]
    fn every_vessel_is_a_pot_that_fits_above_the_keyboard() {
        for wind in [Winds::Ocarina, Winds::Bottle, Winds::Xun] {
            let (from, to, half) = vessel(wind);
            assert!(from >= 100. && to <= 900. && from < to, "{wind:?}");
            let heights: Vec<f32> = (0..=64).map(|step| half(step as f32 / 64.)).collect();
            let widest = heights.iter().fold(0_f32, |a, b| a.max(*b));
            assert!((60. ..=130.).contains(&widest), "{wind:?}: {widest}");
            assert!(
                heights.iter().all(|h| h.is_finite() && *h >= 0.),
                "{wind:?}"
            );
        }
        // A bottle has a neck, which is what makes it one.
        let (.., bottle) = vessel(Winds::Bottle);
        assert!(bottle(0.1) < 0.3 * bottle(0.6));
        // An egg is fullest toward its base.
        let (.., egg) = vessel(Winds::Xun);
        assert!(egg(0.65) > egg(0.3));
    }
}
