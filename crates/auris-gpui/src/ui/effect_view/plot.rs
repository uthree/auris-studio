//! Graphs on the axes an effect is read by.
//!
//! Atelier's line plot numbers an even axis and draws series on it. A filter is read in octaves, a
//! threshold is a line with its number written on it, and what an effect is doing *now* has to
//! stand out from the curve it rides on: [`Graph`] draws those. Like the window's other canvases
//! it takes plain data, and everything it decides — where a value stands, which numbers there is
//! room for, what becomes of a value off the edge — is a function with a test.

use atelier::plot::format_tick;
use gpui::{
    AnyElement, App, Bounds, Font, Hsla, Pixels, Point, SharedString, Window, canvas, div, point,
    prelude::*, px, size,
};

use crate::theme::Theme;
use crate::ui::paint;

/// A place on a graph, across and then up, in the units of its axes.
pub(super) type Place = (f32, f32);

/// How thick a curve that matters is drawn, in pixels.
const LINE: f32 = 2.0;
/// How thick a line that only explains it is.
const THIN: f32 = 1.25;
/// Dashes of a rule, and the gaps between them, in pixels.
const DASH: (f32, f32) = (4.0, 3.0);
/// How far off a graph a line is still followed, in graphs: far enough that it leaves at the
/// right angle, and not so far that a reading gone wild is a path a kilometre long.
const REACH: f32 = 1.0;
/// Space between a number and the graph, and between two numbers in a row, in pixels.
const NUMBER_GAP: f32 = 6.0;
/// How far along a rule its words are, in pixels: three dashes of it, and then the air beside the
/// words. Any less, and the one dash there is room for between them and the number beside the
/// graph reads as a minus.
const RULE_LEAD: f32 = 3.0 * (DASH.0 + DASH.1) + NUMBER_GAP / 2.0;
/// How tall letters are from the top of a "d" to the bottom of a "g", against the size of the
/// text. The line they stand on is taller, with air over them and under them.
const LETTERS: f32 = 1.1;

/// A line across a graph, and the number at its end.
#[derive(Clone, Debug, PartialEq)]
struct Tick {
    at: f32,
    text: SharedString,
    /// Which numbers go first when there is not room for all of them, the lowest rank first.
    rank: u32,
    /// Whether it is one of the lines the eye looks for: nought, or a decade.
    strong: bool,
}

/// One direction of a graph: what it runs between, and the lines across it.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct Axis {
    from: f32,
    to: f32,
    octaves: bool,
    ticks: Vec<Tick>,
}

impl Axis {
    /// An even axis with a line at every multiple of `step`, and `unit` after the last number.
    pub(super) fn even(from: f32, to: f32, step: f32, unit: &str) -> Self {
        let first = (from / step - 1.0e-3).ceil() as i32;
        let last = (to / step + 1.0e-3).floor() as i32;
        let ticks = (first..=last)
            .map(|index| {
                let at = index as f32 * step;
                let text = format_tick(at, step);
                let unit_goes_here = index == last && !unit.is_empty();
                Tick {
                    at,
                    text: if unit_goes_here {
                        format!("{text} {unit}").into()
                    } else {
                        text.into()
                    },
                    // Every fourth number, then every other, so that what is left when there is
                    // no room for all of them is still evenly spaced.
                    rank: if unit_goes_here {
                        0
                    } else {
                        3 - index.trailing_zeros().min(2)
                    },
                    strong: index == 0,
                }
            })
            .collect();
        Self {
            from,
            to,
            octaves: false,
            ticks,
        }
    }

    /// An axis of frequencies on which every octave is as wide as the next, with lines at one,
    /// two and five of every decade.
    pub(super) fn hertz(from: f32, to: f32) -> Self {
        let mut ticks: Vec<Tick> = (0..6)
            .flat_map(|decade| [1.0, 2.0, 5.0].map(|digit| (digit, digit * 10f32.powi(decade))))
            .filter(|(_, hz)| (from * 0.999..=to * 1.001).contains(hz))
            .map(|(digit, hz)| Tick {
                at: hz,
                text: short_hertz(hz).into(),
                rank: if digit == 1.0 { 1 } else { 2 },
                strong: digit == 1.0,
            })
            .collect();
        if let Some(last) = ticks.last_mut() {
            last.text = hertz_text(last.at).into();
            last.rank = 0;
        }
        Self {
            from,
            to,
            octaves: true,
            ticks,
        }
    }

    /// An even axis with lines where they are asked for, saying what they are told to. The one
    /// at nought stands out, as it does on every axis.
    pub(super) fn named<T: Into<SharedString>>(
        from: f32,
        to: f32,
        names: impl IntoIterator<Item = (f32, T)>,
    ) -> Self {
        let ticks = names
            .into_iter()
            .map(|(at, text)| Tick {
                at,
                text: text.into(),
                rank: 1,
                strong: at == 0.0,
            })
            .collect();
        Self {
            from,
            to,
            octaves: false,
            ticks,
        }
    }

    /// Where along the axis `value` stands, from zero at its start to one at its end and on past
    /// either; `None` for what has no place on it.
    fn along(&self, value: f32) -> Option<f32> {
        let along = if self.octaves {
            (value / self.from).ln() / (self.to / self.from).ln()
        } else {
            (value - self.from) / (self.to - self.from)
        };
        along.is_finite().then_some(along)
    }
}

/// A frequency as a grid line has room to write it: "50", "2k".
fn short_hertz(hz: f32) -> String {
    if hz >= 1_000.0 {
        format!("{}k", hz / 1_000.0)
    } else {
        format!("{hz}")
    }
}

/// A frequency as it is said: "440 Hz", "1.25 kHz". What is not one is a dash.
pub(super) fn hertz_text(hz: f32) -> String {
    if !hz.is_finite() {
        return "–".into();
    }
    // Rounded first, so that nothing just short of a thousand is written "1000 Hz".
    let whole = hz.round();
    if whole >= 1_000.0 {
        let text = format!("{:.2}", hz / 1_000.0);
        let text = text.trim_end_matches('0').trim_end_matches('.');
        format!("{text} kHz")
    } else if hz >= 100.0 {
        format!("{whole:.0} Hz")
    } else {
        let text = format!("{hz:.1}");
        format!("{} Hz", text.trim_end_matches(".0"))
    }
}

/// Which way a line runs.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Way {
    /// From side to side, at a height.
    Across,
    /// From the bottom to the top, at a place across.
    Up,
}

/// Something on a graph.
#[derive(Clone, Debug)]
enum Mark {
    /// A connected run of points, and how thick it is.
    Line(Vec<Place>, f32),
    /// Everything between two runs of points.
    Between(Vec<Place>, Vec<Place>),
    /// A line from a height to each of the points, with a dot on it.
    Stems(Vec<Place>, f32),
    /// Dots, each with its radius in pixels, solid or as rings.
    Dots(Vec<(Place, f32)>, bool),
    /// A dashed line and what it is.
    Rule(Way, f32, SharedString),
    /// A solid rectangle between two corners.
    Block(Place, Place),
    /// Where things are now.
    Spot(Place),
    /// A few words over a place, and how much of them is to the left of it.
    Words(Place, f32, SharedString),
}

impl Mark {
    /// The words that go with it.
    fn text(&self) -> Option<&SharedString> {
        match self {
            Self::Rule(_, _, text) | Self::Words(_, _, text) => Some(text),
            _ => None,
        }
    }
}

/// What a graph takes from the theme.
#[derive(Clone)]
struct Look {
    font: Font,
    text_size: Pixels,
    text: Hsla,
    grid: Hsla,
    grid_faint: Hsla,
    well: Hsla,
}

/// Two axes, and what is drawn between them in the order it was asked for.
#[derive(Clone)]
pub(super) struct Graph {
    across: Axis,
    up: Axis,
    marks: Vec<(Mark, Hsla)>,
    square: bool,
    margin: Pixels,
    look: Look,
}

impl Graph {
    pub(super) fn new(theme: &Theme, across: Axis, up: Axis) -> Self {
        let tokens = &theme.atelier;
        Self {
            across,
            up,
            marks: Vec::new(),
            square: false,
            margin: px(0.0),
            look: Look {
                font: tokens.typography.mono.clone(),
                text_size: tokens.typography.size_xs,
                text: tokens.colors.text_faint,
                grid: tokens.colors.grid,
                grid_faint: tokens.colors.grid_faint,
                well: tokens.colors.sunken,
            },
        }
    }

    /// As tall as it is wide, for a graph with the same thing both ways.
    pub(super) fn square(mut self) -> Self {
        self.square = true;
        self
    }

    /// Leaves at least `margin` for the numbers beside it, so that graphs one above the other
    /// start at the same place.
    pub(super) fn margin(mut self, margin: Pixels) -> Self {
        self.margin = margin;
        self
    }

    fn add(mut self, mark: Mark, color: Hsla) -> Self {
        self.marks.push((mark, color));
        self
    }

    /// The curve a graph is about.
    pub(super) fn line(self, points: impl IntoIterator<Item = Place>, color: Hsla) -> Self {
        self.add(Mark::Line(points.into_iter().collect(), LINE), color)
    }

    /// A curve to read another against.
    pub(super) fn thin_line(self, points: impl IntoIterator<Item = Place>, color: Hsla) -> Self {
        self.add(Mark::Line(points.into_iter().collect(), THIN), color)
    }

    /// Everything between two curves.
    pub(super) fn between(
        self,
        one: impl IntoIterator<Item = Place>,
        other: impl IntoIterator<Item = Place>,
        color: Hsla,
    ) -> Self {
        self.add(
            Mark::Between(one.into_iter().collect(), other.into_iter().collect()),
            color,
        )
    }

    /// Everything between a curve and the height `base`.
    pub(super) fn area(
        self,
        points: impl IntoIterator<Item = Place>,
        base: f32,
        color: Hsla,
    ) -> Self {
        let points: Vec<Place> = points.into_iter().collect();
        let floor: Vec<Place> = points.iter().map(|(x, _)| (*x, base)).collect();
        self.between(points, floor, color)
    }

    /// A line from the height `base` to each point.
    pub(super) fn stems(
        self,
        points: impl IntoIterator<Item = Place>,
        base: f32,
        color: Hsla,
    ) -> Self {
        self.add(Mark::Stems(points.into_iter().collect(), base), color)
    }

    /// Dots, all of one `radius` in pixels.
    pub(super) fn dots(
        self,
        points: impl IntoIterator<Item = Place>,
        radius: f32,
        color: Hsla,
    ) -> Self {
        self.sized_dots(points.into_iter().map(|at| (at, radius)), color)
    }

    /// Dots, each with a radius of its own.
    pub(super) fn sized_dots(
        self,
        dots: impl IntoIterator<Item = (Place, f32)>,
        color: Hsla,
    ) -> Self {
        self.add(Mark::Dots(dots.into_iter().collect(), false), color)
    }

    /// Dots with nothing in them, for the other kind of the same thing.
    pub(super) fn sized_rings(
        self,
        dots: impl IntoIterator<Item = (Place, f32)>,
        color: Hsla,
    ) -> Self {
        self.add(Mark::Dots(dots.into_iter().collect(), true), color)
    }

    /// A dashed line from side to side at a height, and what it is.
    pub(super) fn rule_across(self, at: f32, text: impl Into<SharedString>, color: Hsla) -> Self {
        self.add(Mark::Rule(Way::Across, at, text.into()), color)
    }

    /// A dashed line from the bottom to the top, and what it is.
    pub(super) fn rule_up(self, at: f32, text: impl Into<SharedString>, color: Hsla) -> Self {
        self.add(Mark::Rule(Way::Up, at, text.into()), color)
    }

    /// A solid rectangle between two corners.
    pub(super) fn block(self, one: Place, other: Place, color: Hsla) -> Self {
        self.add(Mark::Block(one, other), color)
    }

    /// Where things are now: a dot that stands out from whatever it is on.
    pub(super) fn spot(self, at: Place, color: Hsla) -> Self {
        self.add(Mark::Spot(at), color)
    }

    /// A few words over a place. `left` is how much of them is to the left of it: a half for
    /// words in the middle over it, one for words that end there and nought for words that begin
    /// there.
    pub(super) fn words(
        self,
        at: Place,
        left: f32,
        text: impl Into<SharedString>,
        color: Hsla,
    ) -> Self {
        self.add(Mark::Words(at, left, text.into()), color)
    }

    /// The graph, as large as what it is put in.
    pub(super) fn element(self) -> AnyElement {
        div()
            .size_full()
            .font(self.look.font.clone())
            .child(
                canvas(
                    |_, _, _| {},
                    move |bounds, _, window, cx| self.paint(bounds, window, cx),
                )
                .size_full(),
            )
            .into_any_element()
    }

    /// The pixel a place falls on. What is off the graph is brought to within `reach` of it.
    fn pixel(&self, area: Bounds<Pixels>, (x, y): Place, reach: f32) -> Option<Point<Pixels>> {
        let across = self.across.along(x)?.clamp(-reach, 1.0 + reach);
        let up = self.up.along(y)?.clamp(-reach, 1.0 + reach);
        Some(point(
            area.origin.x + area.size.width * across,
            area.origin.y + area.size.height * (1.0 - up),
        ))
    }

    fn pixels(&self, area: Bounds<Pixels>, points: &[Place]) -> Vec<Point<Pixels>> {
        points
            .iter()
            .filter_map(|at| self.pixel(area, *at, REACH))
            .collect()
    }

    fn paint(&self, bounds: Bounds<Pixels>, window: &mut Window, cx: &mut App) {
        let look = &self.look;
        let widths = |axis: &Axis, window: &Window| -> Vec<Pixels> {
            axis.ticks
                .iter()
                .map(|tick| paint::measure_label(window, tick.text.clone(), look.text_size))
                .collect()
        };
        let (beside, below) = (widths(&self.up, window), widths(&self.across, window));
        let widest = beside.iter().copied().fold(px(0.0), Pixels::max);
        let line = look.text_size * paint::LINE_HEIGHT;
        let area = data_area(
            bounds,
            if beside.is_empty() {
                self.margin
            } else {
                (widest + px(NUMBER_GAP)).max(self.margin)
            },
            if below.is_empty() { px(0.0) } else { line },
            line,
            self.square,
        );
        if area.size.width <= px(0.0) || area.size.height <= px(0.0) {
            return;
        }
        self.paint_across(bounds, area, &below, window, cx);
        self.paint_up(area, &beside, window, cx);
        paint::clipped(window, area, |window| {
            for (mark, color) in &self.marks {
                self.paint_under(area, mark, *color, window);
            }
        });
        // Over the edge as well as inside it: a dot on the border is a whole dot.
        for (mark, color) in &self.marks {
            self.paint_over(area, mark, *color, window);
        }
        self.paint_words(area, window, cx);
    }

    /// The lines from the bottom to the top, and the numbers under them.
    fn paint_across(
        &self,
        bounds: Bounds<Pixels>,
        area: Bounds<Pixels>,
        widths: &[Pixels],
        window: &mut Window,
        cx: &mut App,
    ) {
        let look = &self.look;
        let mut numbers = Vec::with_capacity(widths.len());
        for (tick, width) in self.across.ticks.iter().zip(widths) {
            let along = self.across.along(tick.at).unwrap_or_default();
            let x = area.origin.x + area.size.width * along;
            let color = if tick.strong {
                look.grid
            } else {
                look.grid_faint
            };
            paint::vline(window, area, x, px(1.0), color);
            let start = (x - *width / 2.0)
                .min(bounds.right() - *width)
                .max(bounds.origin.x);
            numbers.push((f32::from(start), f32::from(start + *width), tick.rank));
        }
        for ((tick, (start, ..)), written) in self
            .across
            .ticks
            .iter()
            .zip(&numbers)
            .zip(readable(&numbers))
        {
            if written {
                let at = point(px(*start), area.bottom() + px(NUMBER_GAP / 2.0));
                let text = tick.text.clone();
                paint::label(window, cx, at, text, look.text_size, look.text);
            }
        }
    }

    /// The lines from side to side, and the numbers beside them.
    fn paint_up(&self, area: Bounds<Pixels>, widths: &[Pixels], window: &mut Window, cx: &mut App) {
        let look = &self.look;
        let line = f32::from(look.text_size * paint::LINE_HEIGHT);
        let mut numbers = Vec::with_capacity(widths.len());
        for tick in &self.up.ticks {
            let along = self.up.along(tick.at).unwrap_or_default();
            let y = area.origin.y + area.size.height * (1.0 - along);
            let color = if tick.strong {
                look.grid
            } else {
                look.grid_faint
            };
            paint::hline(window, area, y, color);
            let start = f32::from(y) - line / 2.0;
            // Numbers one above the other may touch: a line of text has its own air.
            numbers.push((start + NUMBER_GAP, start + line, tick.rank));
        }
        for (((tick, width), (start, ..)), written) in self
            .up
            .ticks
            .iter()
            .zip(widths)
            .zip(&numbers)
            .zip(readable(&numbers))
        {
            if written {
                let left = area.origin.x - px(NUMBER_GAP) - *width;
                let at = point(left, px(*start - NUMBER_GAP));
                let text = tick.text.clone();
                paint::label(window, cx, at, text, look.text_size, look.text);
            }
        }
    }

    /// What stays inside the graph.
    fn paint_under(&self, area: Bounds<Pixels>, mark: &Mark, color: Hsla, window: &mut Window) {
        match mark {
            Mark::Line(points, width) => {
                paint::polyline(window, &self.pixels(area, points), px(*width), color);
            }
            Mark::Between(one, other) => {
                let mut outline = self.pixels(area, one);
                let mut back = self.pixels(area, other);
                back.reverse();
                outline.append(&mut back);
                polygon(window, &outline, color);
            }
            Mark::Stems(points, base) => {
                for (x, y) in points {
                    if let (Some(foot), Some(head)) = (
                        self.pixel(area, (*x, *base), REACH),
                        self.pixel(area, (*x, *y), REACH),
                    ) {
                        paint::polyline(window, &[foot, head], px(THIN), color);
                    }
                }
            }
            Mark::Rule(way, at, _) => {
                for dash in self.dashes(area, *way, *at) {
                    paint::rect(window, dash, color);
                }
            }
            Mark::Block(one, other) => {
                if let (Some(one), Some(other)) =
                    (self.pixel(area, *one, 0.0), self.pixel(area, *other, 0.0))
                {
                    paint::rect(window, corners(one, other), color);
                }
            }
            Mark::Dots(..) | Mark::Spot(_) | Mark::Words(..) => {}
        }
    }

    /// What is drawn whole even on the edge of the graph.
    fn paint_over(&self, area: Bounds<Pixels>, mark: &Mark, color: Hsla, window: &mut Window) {
        match mark {
            Mark::Stems(points, _) => {
                for at in points {
                    if let Some(at) = self.pixel(area, *at, 0.0) {
                        disc(window, at, 3.0, color);
                    }
                }
            }
            Mark::Dots(dots, rings) => {
                for (at, radius) in dots {
                    if let Some(at) = self.pixel(area, *at, 0.0) {
                        if *rings {
                            ring(window, at, *radius, color);
                        } else {
                            disc(window, at, *radius, color);
                        }
                    }
                }
            }
            Mark::Spot(at) => {
                if let Some(at) = self.pixel(area, *at, 0.0) {
                    disc(window, at, 9.0, color.opacity(0.22));
                    disc(window, at, 5.5, self.look.well);
                    disc(window, at, 4.0, color);
                }
            }
            _ => {}
        }
    }

    /// The words, each on a patch that keeps the curves under them from crossing them out.
    fn paint_words(&self, area: Bounds<Pixels>, window: &mut Window, cx: &mut App) {
        let look = &self.look;
        let widths: Vec<Pixels> = self
            .marks
            .iter()
            .map(|(mark, _)| {
                mark.text().map_or(px(0.0), |text| {
                    paint::measure_label(window, text.clone(), look.text_size)
                })
            })
            .collect();
        let places = self.settle(area, &widths);
        for (((mark, color), width), at) in self.marks.iter().zip(&widths).zip(places) {
            if let (Some(text), Some(at)) = (mark.text(), at) {
                let patch = self.patch(at, *width);
                paint::rounded_rect(window, patch, px(2.0), look.well.opacity(0.8));
                paint::label(window, cx, at, text.clone(), look.text_size, *color);
            }
        }
    }

    /// Where the words of every mark start, given how wide they are: the first of the places
    /// they could be at that is on the graph and clear of all the words before them. Words over
    /// words are read by nobody, so what there is no such place for is not written.
    fn settle(&self, area: Bounds<Pixels>, widths: &[Pixels]) -> Vec<Option<Point<Pixels>>> {
        let mut taken: Vec<Bounds<Pixels>> = Vec::new();
        self.marks
            .iter()
            .zip(widths)
            .map(|((mark, _), width)| {
                if *width <= px(0.0) {
                    return None;
                }
                let at = self
                    .word_places(area, mark, *width)
                    .into_iter()
                    .filter(|at| at.x >= area.origin.x && at.x + *width <= area.right())
                    .find(|at| {
                        let patch = self.patch(*at, *width);
                        !taken.iter().any(|other| other.intersects(&patch))
                    })?;
                taken.push(self.patch(at, *width));
                Some(at)
            })
            .collect()
    }

    /// The places the words of a mark could be at, the best of them first.
    fn word_places(&self, area: Bounds<Pixels>, mark: &Mark, width: Pixels) -> Vec<Point<Pixels>> {
        let line = self.look.text_size * paint::LINE_HEIGHT;
        let air = px(NUMBER_GAP);
        let on = |axis: &Axis, at: f32| axis.along(at).filter(|along| (0.0..=1.0).contains(along));
        match mark {
            // On the line, which they break, near one end of it. A line at the very bottom has
            // them over it, clear of the numbers under the graph.
            Mark::Rule(Way::Across, at, _) => on(&self.up, *at).map_or_else(Vec::new, |along| {
                let middle = area.origin.y + area.size.height * (1.0 - along);
                let top = (middle - line / 2.0).min(area.bottom() - line);
                vec![
                    point(area.origin.x + px(RULE_LEAD), top),
                    point(area.right() - air - width, top),
                ]
            }),
            // Beside the top of the line, on one side of it or the other.
            Mark::Rule(Way::Up, at, _) => on(&self.across, *at).map_or_else(Vec::new, |along| {
                let x = area.origin.x + area.size.width * along;
                vec![
                    point(x + air, area.origin.y),
                    point(x - air - width, area.origin.y),
                ]
            }),
            Mark::Words(at, left, _) => self.pixel(area, *at, 0.0).map_or_else(Vec::new, |at| {
                let start = (at.x - width * *left)
                    .min(area.right() - width)
                    .max(area.origin.x);
                vec![point(start, (at.y - line - air).max(area.origin.y))]
            }),
            _ => Vec::new(),
        }
    }

    /// What words that start at `at` cover, with a little to either side of them.
    fn patch(&self, at: Point<Pixels>, width: Pixels) -> Bounds<Pixels> {
        let text = self.look.text_size;
        let side = px(NUMBER_GAP / 2.0);
        Bounds {
            origin: at + point(-side, text * ((paint::LINE_HEIGHT - LETTERS) / 2.0)),
            size: size(width + side * 2.0, text * LETTERS),
        }
    }

    /// The dashes of a line at `at`, or none when that is not on the graph.
    fn dashes(&self, area: Bounds<Pixels>, way: Way, at: f32) -> Vec<Bounds<Pixels>> {
        let axis = match way {
            Way::Across => &self.up,
            Way::Up => &self.across,
        };
        let Some(along) = axis.along(at).filter(|along| (0.0..=1.0).contains(along)) else {
            return Vec::new();
        };
        let length = f32::from(match way {
            Way::Across => area.size.width,
            Way::Up => area.size.height,
        });
        let (dash, gap) = DASH;
        (0..(length / (dash + gap)).ceil() as usize)
            .map(|index| {
                let start = px(index as f32 * (dash + gap));
                match way {
                    Way::Across => Bounds {
                        origin: area.origin + point(start, area.size.height * (1.0 - along)),
                        size: size(px(dash), px(1.0)),
                    },
                    Way::Up => Bounds {
                        origin: area.origin + point(area.size.width * along, start),
                        size: size(px(1.0), px(dash)),
                    },
                }
            })
            .collect()
    }
}

/// What is left for the data once the numbers have `left` beside it and `below` under it, with
/// half of a `line` of text of air over it for the number at the top.
fn data_area(
    bounds: Bounds<Pixels>,
    left: Pixels,
    below: Pixels,
    line: Pixels,
    square: bool,
) -> Bounds<Pixels> {
    let air = line / 2.0;
    let gap = if below > px(0.0) {
        px(NUMBER_GAP / 2.0)
    } else {
        air
    };
    let mut area = Bounds {
        origin: bounds.origin + point(left, air),
        size: size(
            (bounds.size.width - left - air).max(px(0.0)),
            (bounds.size.height - air - gap - below).max(px(0.0)),
        ),
    };
    if square {
        let side = area.size.width.min(area.size.height);
        area.origin.x += (area.size.width - side) / 2.0;
        area.size = size(side, side);
    }
    area
}

/// Which of a row of numbers there is room to write, each given as where it starts, where it ends
/// and its rank: the lowest ranks, and then whatever does not run into one already there.
fn readable(numbers: &[(f32, f32, u32)]) -> Vec<bool> {
    let mut order: Vec<usize> = (0..numbers.len()).collect();
    order.sort_by_key(|index| numbers[*index].2);
    let mut written = vec![false; numbers.len()];
    for index in order {
        let (start, end, _) = numbers[index];
        let clear = numbers.iter().zip(&written).all(|((from, to, _), there)| {
            !there || end + NUMBER_GAP <= *from || to + NUMBER_GAP <= start
        });
        written[index] = clear;
    }
    written
}

/// The rectangle with two of its corners at `one` and `other`.
fn corners(one: Point<Pixels>, other: Point<Pixels>) -> Bounds<Pixels> {
    let origin = point(one.x.min(other.x), one.y.min(other.y));
    let far = point(one.x.max(other.x), one.y.max(other.y));
    Bounds {
        origin,
        size: size(far.x - origin.x, far.y - origin.y),
    }
}

/// Fills what is inside an outline.
fn polygon(window: &mut Window, outline: &[Point<Pixels>], color: Hsla) {
    let [first, rest @ ..] = outline else {
        return;
    };
    if rest.len() < 2 {
        return;
    }
    let mut path = gpui::PathBuilder::fill();
    path.move_to(*first);
    for at in rest {
        path.line_to(*at);
    }
    path.close();
    // A path that cannot be built is a shape missing from a picture, and no worse than that.
    if let Ok(built) = path.build() {
        window.paint_path(built, color);
    }
}

fn around(at: Point<Pixels>, radius: f32) -> Bounds<Pixels> {
    let radius = px(radius);
    Bounds {
        origin: at - point(radius, radius),
        size: size(radius * 2.0, radius * 2.0),
    }
}

fn disc(window: &mut Window, at: Point<Pixels>, radius: f32, color: Hsla) {
    paint::rounded_rect(window, around(at, radius), px(radius), color);
}

fn ring(window: &mut Window, at: Point<Pixels>, radius: f32, color: Hsla) {
    paint::rounded_outline(window, around(at, radius), px(radius), px(1.5), color);
}

#[cfg(test)]
mod tests {
    use super::*;

    fn texts(axis: &Axis) -> Vec<&str> {
        axis.ticks.iter().map(|tick| tick.text.as_ref()).collect()
    }

    fn graph(across: Axis, up: Axis) -> Graph {
        Graph::new(&Theme::default(), across, up)
    }

    fn area() -> Bounds<Pixels> {
        Bounds {
            origin: point(px(100.0), px(50.0)),
            size: size(px(200.0), px(100.0)),
        }
    }

    #[test]
    fn an_even_axis_is_numbered_at_whole_steps_with_the_unit_last() {
        let axis = Axis::even(-60.0, 6.0, 12.0, "dB");
        assert_eq!(texts(&axis), ["−60", "−48", "−36", "−24", "−12", "0 dB"]);
        assert_eq!(axis.along(-60.0), Some(0.0));
        assert_eq!(axis.along(-27.0), Some(0.5));
        assert_eq!(axis.along(6.0), Some(1.0));
        // Off the end is past the end, and nothing is nowhere.
        assert_eq!(axis.along(72.0), Some(2.0));
        assert_eq!(axis.along(f32::NAN), None);
        assert_eq!(axis.along(f32::NEG_INFINITY), None);
        // A step that is not a whole number does not lose the last line to rounding.
        let axis = Axis::even(0.0, 0.3, 0.1, "");
        assert_eq!(texts(&axis), ["0", "0.1", "0.2", "0.3"]);
    }

    #[test]
    fn octaves_are_as_wide_as_each_other_on_an_axis_of_frequencies() {
        let axis = Axis::hertz(20.0, 20_000.0);
        assert_eq!(
            texts(&axis),
            [
                "20", "50", "100", "200", "500", "1k", "2k", "5k", "10k", "20 kHz"
            ]
        );
        let width = |low: f32| axis.along(2.0 * low).unwrap() - axis.along(low).unwrap();
        assert!((width(50.0) - width(5_000.0)).abs() < 1.0e-5);
        assert_eq!(axis.along(20.0), Some(0.0));
        // There is no octave with nothing at the bottom of it.
        assert_eq!(axis.along(0.0), None);
        assert_eq!(axis.along(-440.0), None);
        let strong: Vec<f32> = axis
            .ticks
            .iter()
            .filter(|tick| tick.strong)
            .map(|tick| tick.at)
            .collect();
        assert_eq!(strong, [100.0, 1_000.0, 10_000.0]);
        assert_eq!(texts(&Axis::hertz(40.0, 600.0)).last(), Some(&"500 Hz"));
    }

    #[test]
    fn a_frequency_is_said_with_as_many_digits_as_it_needs() {
        for (hz, text) in [
            (0.8, "0.8 Hz"),
            (55.0, "55 Hz"),
            (55.26, "55.3 Hz"),
            (440.4, "440 Hz"),
            (999.7, "1 kHz"),
            (1_250.0, "1.25 kHz"),
            (12_000.0, "12 kHz"),
            (f32::NAN, "–"),
        ] {
            assert_eq!(hertz_text(hz), text);
        }
    }

    #[test]
    fn numbers_give_way_to_the_ones_that_matter_more() {
        // Ten wide each, with six of air wanted between them, and set down ten apart.
        let row = |ranks: &[u32]| -> Vec<(f32, f32, u32)> {
            ranks
                .iter()
                .enumerate()
                .map(|(index, rank)| (index as f32 * 10.0, index as f32 * 10.0 + 9.0, *rank))
                .collect()
        };
        assert_eq!(
            readable(&row(&[1, 2, 2, 1, 2])),
            [true, false, false, true, false]
        );
        // The one with the unit on it wins over its neighbour whatever that is.
        assert_eq!(readable(&row(&[1, 1, 0])), [true, false, true]);
        assert_eq!(readable(&row(&[2, 1, 0])), [true, false, true]);
        assert!(readable(&[]).is_empty());
        // Every other number of an even axis is left, and not whichever came first.
        let ranks: Vec<u32> = Axis::even(-6.0, 2.0, 1.0, "")
            .ticks
            .iter()
            .map(|tick| tick.rank)
            .collect();
        assert_eq!(ranks, [2, 3, 1, 3, 2, 3, 1, 3, 2]);
    }

    #[test]
    fn what_is_off_the_graph_is_kept_near_it() {
        let graph = graph(
            Axis::even(0.0, 1.0, 0.5, ""),
            Axis::even(-1.0, 1.0, 0.5, ""),
        );
        let at = |place, reach| graph.pixel(area(), place, reach);
        assert_eq!(at((0.5, 0.0), 0.0), Some(point(px(200.0), px(100.0))));
        // Up is up.
        assert_eq!(at((0.0, 1.0), 0.0), Some(point(px(100.0), px(50.0))));
        // A dot too far up is on the edge, and a line is followed for a graph's height.
        assert_eq!(at((1.0, 770.0), 0.0), Some(point(px(300.0), px(50.0))));
        assert_eq!(at((1.0, 770.0), REACH), Some(point(px(300.0), px(-50.0))));
        assert_eq!(at((f32::NAN, 0.0), 0.0), None);
        assert_eq!(
            graph.pixels(area(), &[(0.0, 0.0), (0.5, f32::INFINITY), (1.0, 0.0)]),
            [point(px(100.0), px(100.0)), point(px(300.0), px(100.0))]
        );
    }

    #[test]
    fn a_rule_is_written_on_the_side_there_is_room_on() {
        let color = gpui::black();
        let graph = || {
            graph(
                Axis::hertz(20.0, 20_000.0),
                Axis::even(-60.0, 0.0, 12.0, ""),
            )
        };
        // What the words cover, sixty pixels of them on a graph from 100 to 300 and 50 to 150.
        let covers = |graph: Graph| {
            let at = graph.settle(area(), &[px(60.0)])[0]?;
            Some(graph.patch(at, px(60.0)))
        };
        let across = |at| covers(graph().rule_across(at, "limit", color));
        let up = |at| covers(graph().rule_up(at, "limit", color));
        // The line goes through the middle of its words, at its start.
        let words = across(-30.0).unwrap();
        assert!((words.center().y - px(100.0)).abs() < px(0.1));
        assert!(words.right() < px(200.0));
        // Enough of the line is before them to be seen for one, and not for a minus between them
        // and the number beside the graph.
        let dashes = graph().dashes(area(), Way::Across, -30.0);
        let before = dashes.iter().filter(|dash| dash.right() <= words.left());
        assert_eq!(before.count(), 3);
        // At the bottom they stay clear of the numbers under the graph.
        assert!(across(-60.0).unwrap().bottom() < px(150.0));
        assert_eq!(across(12.0), None, "it is not on the graph");
        // The other way they are beside it, on the left of it where the right is too narrow.
        assert!(up(100.0).unwrap().left() > px(100.0 + 200.0 * 0.23));
        assert!(up(19_000.0).unwrap().right() < px(300.0));
        assert_eq!(up(5.0), None);

        assert!(graph().dashes(area(), Way::Up, 5.0).is_empty());
        let dashes = graph().dashes(area(), Way::Across, -30.0);
        assert_eq!(dashes.len(), 29);
        assert!(dashes.iter().all(|dash| dash.origin.y == px(100.0)));
    }

    #[test]
    fn no_words_are_written_over_others() {
        let color = gpui::black();
        let plain = || {
            graph(
                Axis::even(0.0, 1.0, 0.5, ""),
                Axis::even(0.0, 100.0, 50.0, ""),
            )
        };
        let settled = |graph: &Graph, wide: f32| {
            let widths = vec![px(wide); graph.marks.len()];
            graph.settle(area(), &widths)
        };
        // One line far from the other two, which are three pixels apart: the second of them has
        // its words at the other end, and a third would have nowhere to go.
        let lines = [80.0, 40.0, 37.0, 38.0]
            .into_iter()
            .fold(plain(), |graph, at| graph.rule_across(at, "limit", color));
        let starts: Vec<Option<bool>> = settled(&lines, 60.0)
            .into_iter()
            .map(|at| at.map(|at| at.x < px(200.0)))
            .collect();
        assert_eq!(starts, [Some(true), Some(true), Some(false), None]);

        // Over one place they are in the middle of it, to the left of it or to the right.
        let lean = |left| {
            let graph = plain().words((0.5, 50.0), left, "here", color);
            settled(&graph, 40.0)[0].unwrap()
        };
        assert_eq!(
            [lean(0.5), lean(1.0), lean(0.0)].map(|at| at.x),
            [px(180.0), px(160.0), px(200.0)]
        );
        assert!(lean(0.5).y < px(90.0));
        // At the edge they are brought onto the graph, and too wide for it they are left out.
        let corner = plain().words((0.0, 100.0), 1.0, "here", color);
        assert_eq!(settled(&corner, 40.0), [Some(point(px(100.0), px(50.0)))]);
        assert_eq!(settled(&corner, 400.0), [None]);
        // Nothing to say takes no room.
        let silent = plain()
            .rule_up(0.5, "", color)
            .line([(0.0, 0.0), (1.0, 1.0)], color);
        assert_eq!(silent.settle(area(), &[px(0.0); 2]), [None, None]);
    }

    #[test]
    fn a_block_is_between_two_corners_whichever_way_round_they_are_given() {
        let graph = graph(
            Axis::even(-1.0, 1.0, 1.0, ""),
            Axis::named(0.0, 2.0, [(0.0, "none"), (1.5, "in")]),
        );
        let corner = |place| graph.pixel(area(), place, 0.0).unwrap();
        let forwards = corners(corner((0.0, 1.0)), corner((0.5, 2.0)));
        assert_eq!(forwards.origin, point(px(200.0), px(50.0)));
        assert_eq!(forwards.size, size(px(50.0), px(50.0)));
        assert_eq!(corners(corner((0.5, 2.0)), corner((0.0, 1.0))), forwards);
        // Of the lines that were asked for, the one at nought stands out.
        let strong: Vec<bool> = graph.up.ticks.iter().map(|tick| tick.strong).collect();
        assert_eq!(strong, [true, false]);
    }

    #[test]
    fn the_numbers_have_their_margins_and_a_square_is_one() {
        let bounds = Bounds {
            origin: point(px(0.0), px(0.0)),
            size: size(px(300.0), px(200.0)),
        };
        let area = data_area(bounds, px(40.0), px(14.0), px(14.0), false);
        assert_eq!(area.origin, point(px(40.0), px(7.0)));
        assert_eq!(area.size, size(px(253.0), px(176.0)));
        let square = data_area(bounds, px(40.0), px(14.0), px(14.0), true);
        assert_eq!(square.size, size(px(176.0), px(176.0)));
        assert_eq!(square.center().x, area.center().x);
        // Too small for its numbers is empty, and not inside out.
        let sliver = Bounds {
            origin: bounds.origin,
            size: size(px(10.0), px(10.0)),
        };
        let area = data_area(sliver, px(40.0), px(14.0), px(14.0), false);
        assert_eq!(area.size, size(px(0.0), px(0.0)));
    }
}
