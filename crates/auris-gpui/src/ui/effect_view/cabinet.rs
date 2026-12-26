//! A guitar cabinet: the box from the front with the microphone on one of its speakers, a cut
//! through a speaker of each side with the cone moving in it, and what the two of them make of a
//! signal.

use auris_i18n::Key;
use auris_session::{RESONANCE_HIGH_HZ, RESONANCE_LOW_HZ, ResonanceFrame, response_hz};
use gpui::{AnyElement, Hsla};

use super::plot::{Axis, Graph, Place};
use super::{Knobs, Scene, frequency, height, number};

/// A box as it is drawn, in halves of the drawing's width.
struct Enclosure {
    /// How far the box reaches either side of its middle, and above and below it.
    half: (f32, f32),
    /// Where its speakers are.
    speakers: &'static [Place],
    /// How large each of them is.
    radius: f32,
    /// Whether the back of the box is open.
    open: bool,
}

/// The boxes, in the order the effect numbers them.
const ENCLOSURES: [Enclosure; 4] = [
    Enclosure {
        half: (0.8, 0.66),
        speakers: &[(0.0, 0.0)],
        radius: 0.5,
        open: true,
    },
    Enclosure {
        half: (1.0, 0.58),
        speakers: &[(-0.48, 0.0), (0.48, 0.0)],
        radius: 0.42,
        open: true,
    },
    Enclosure {
        half: (0.95, 0.95),
        speakers: &[(-0.45, 0.45), (0.45, 0.45), (-0.45, -0.45), (0.45, -0.45)],
        radius: 0.4,
        open: false,
    },
    Enclosure {
        half: (0.66, 0.58),
        speakers: &[(0.0, 0.0)],
        radius: 0.4,
        open: true,
    },
];

/// The part of a speaker that is its cone, and the part that is the cap over its middle.
const CONE: f32 = 0.86;
const CAP: f32 = 0.3;
/// How far a cone swings either way at full scale, in the units of the cut.
const SWING: f32 = 0.16;
/// The smallest and the largest a box can be made, as the effect has it.
const SIZES: (f32, f32) = (0.7, 1.4);

fn enclosure(kind: f32) -> &'static Enclosure {
    // What is not a number is the first of them.
    &ENCLOSURES[(kind.round().max(0.0) as usize).min(ENCLOSURES.len() - 1)]
}

pub(super) fn at_rest(frame: &mut ResonanceFrame, knobs: &Knobs) {
    let [cabinet, microphone, size, drive, air, width] = [
        "cabinet",
        "mic_position",
        "size",
        "speaker_drive",
        "air",
        "width",
    ]
    .map(|key| knobs.get(key));
    frame.values = [cabinet, microphone, size, drive, air, width, 0.0, 0.0];
}

/// How large a box is drawn: the largest fills the drawing.
fn drawn_size(size: f32) -> f32 {
    let (small, large) = SIZES;
    let size = if size.is_finite() {
        size.clamp(small, large)
    } else {
        1.0
    };
    0.7 + 0.3 * (size - small) / (large - small)
}

fn circle((x, y): Place, radius: f32) -> impl Iterator<Item = Place> {
    (0..=48).map(move |step| {
        let angle = std::f32::consts::TAU * step as f32 / 48.0;
        (x + radius * angle.cos(), y + radius * angle.sin())
    })
}

/// The outline of a box about the middle, back to where it began.
fn outline((x, y): (f32, f32)) -> [Place; 5] {
    [(-x, -y), (x, -y), (x, y), (-x, y), (-x, -y)]
}

/// Where the microphone is over a speaker: from the middle of its cap to the edge of its cone.
fn microphone((x, y): Place, radius: f32, position: f32) -> Place {
    let position = if position.is_finite() {
        position.clamp(0.0, 1.0)
    } else {
        0.0
    };
    (x + position * CONE * radius, y)
}

/// A cut through a cone about the height `middle`, from the top edge of it to the bottom, moved
/// forward by `moved`. The edges are glued to the box and stay where they are.
fn cone(middle: f32, moved: f32) -> [Place; 6] {
    let half = |place: f32| 0.42 * place;
    [
        (0.0, middle + half(1.0)),
        (-0.04 + moved, middle + half(CONE)),
        (-0.36 + moved, middle + half(CAP)),
        (-0.36 + moved, middle - half(CAP)),
        (-0.04 + moved, middle - half(CONE)),
        (0.0, middle - half(1.0)),
    ]
}

/// How far a cone swings, from nought to one, on a scale on which a quiet one is still seen to.
fn swing(level: f32) -> f32 {
    if level.is_finite() {
        level.clamp(0.0, 1.0).sqrt()
    } else {
        0.0
    }
}

impl Scene<'_> {
    /// The box from the front. The louder a side is, the brighter its speakers.
    fn cabinet_front(&self) -> Graph {
        let [kind, position, size, _, _, _, left, right] = self.frame.values;
        let colors = self.colors();
        let enclosure = enclosure(kind);
        let scale = drawn_size(size);
        let scaled = |(x, y): Place| (x * scale, y * scale);
        let radius = enclosure.radius * scale;
        let whole = || Axis::named::<&str>(-1.05, 1.05, []);
        let half = scaled(enclosure.half);
        let mut graph = Graph::new(self.theme, whole(), whole())
            .square()
            .between(outline(half), [], colors.elevated)
            .thin_line(outline(half), colors.border_strong);
        for speaker in enclosure.speakers {
            let at = scaled(*speaker);
            // A speaker in the middle is as much of the one side as of the other.
            let level = match at.0 {
                x if x < 0.0 => left,
                x if x > 0.0 => right,
                _ => left.max(right),
            };
            let lit = colors.accent.opacity(0.12 + 0.6 * swing(level));
            graph = graph
                .between(circle(at, radius), [], colors.sunken)
                .thin_line(circle(at, radius), colors.border_strong)
                .between(circle(at, CONE * radius), [], lit)
                .thin_line(circle(at, CONE * radius), colors.text_faint)
                .between(circle(at, CAP * radius), [], lit)
                .thin_line(circle(at, CAP * radius), colors.text_faint);
        }
        let first = scaled(enclosure.speakers[0]);
        graph.spot(microphone(first, radius, position), colors.warning)
    }

    /// A cut through a speaker of the left side and one of the right.
    fn cabinet_cut(&self) -> Graph {
        let [kind, position, _, _, _, _, left, right] = self.frame.values;
        let colors = self.colors();
        let open = enclosure(kind).open;
        let mut graph = Graph::new(
            self.theme,
            Axis::named::<&str>(-1.05, 0.95, []),
            Axis::named(
                -1.0,
                1.0,
                [
                    (0.5, self.t(Key::VisualizerSpectrumLeft)),
                    (-0.5, self.t(Key::VisualizerSpectrumRight)),
                ],
            ),
        )
        .square();
        for (middle, level) in [(0.5, left), (-0.5, right)] {
            let (top, bottom) = (middle + 0.46, middle - 0.46);
            let wall = colors.border_strong;
            // The front with a hole in it for the speaker, the top and the bottom, and the back,
            // or the edges of it that an open one still has.
            let edge = if open { 0.16 } else { 0.46 };
            for (way, end) in [(1.0, top), (-1.0, bottom)] {
                graph = graph.line(
                    [
                        (0.0, middle + way * 0.42),
                        (0.0, end),
                        (-1.0, end),
                        (-1.0, end - way * edge),
                    ],
                    wall,
                );
            }
            let moved = SWING * swing(level);
            graph = graph
                // The magnet, and the coil that moves in it.
                .block((-0.72, middle - 0.2), (-0.5, middle + 0.2), wall)
                .thin_line([(-0.5, middle + 0.09), (-0.36, middle + 0.09)], wall)
                .thin_line([(-0.5, middle - 0.09), (-0.36, middle - 0.09)], wall)
                .between(
                    cone(middle, moved),
                    cone(middle, -moved),
                    colors.accent.opacity(0.4),
                )
                .line(cone(middle, 0.0), colors.accent);
            // As far from the middle of this one as from the middle of the one seen from the front.
            let (off, _) = microphone((0.0, 0.0), 0.42, position);
            let at = middle + off;
            graph = graph.line([(0.4, at), (0.9, at)], colors.text_muted).block(
                (0.26, at - 0.05),
                (0.42, at + 0.05),
                colors.warning,
            );
        }
        graph
    }

    /// What the box and the microphone make of every frequency, when somebody has measured it.
    fn cabinet_response(&self) -> Graph {
        let colors = self.colors();
        let (low, high) = (-36.0, 18.0);
        let graph = Graph::new(
            self.theme,
            Axis::hertz(RESONANCE_LOW_HZ, RESONANCE_HIGH_HZ),
            Axis::even(low, high, 12.0, "dB"),
        );
        let response = &self.frame.response;
        // All of it nought is what nobody has written to, and not a box that does nothing.
        if response.iter().all(|db| *db == 0.0) {
            return graph;
        }
        let points = || {
            let points = response.iter().enumerate();
            points.map(|(index, db)| (response_hz(index), *db))
        };
        graph
            .area(points(), low, colors.accent.opacity(0.15))
            .line(points(), colors.accent)
    }

    pub(super) fn cabinet(&self) -> Vec<AnyElement> {
        let [.., left, right] = self.frame.values;
        let colors = self.colors();
        let cone =
            |level: f32| (height(level) > 0.0).then(|| number(100.0 * level.clamp(0.0, 9.99), 0));
        let names: [(Key, Hsla); 2] = [
            (Key::EffectCone, colors.accent),
            (Key::EffectMicrophone, colors.warning),
        ];
        vec![
            self.figures([
                self.figure(Key::EffectConeLeft, cone(left), "%"),
                self.figure(Key::EffectConeRight, cone(right), "%"),
                self.figure(Key::EffectBoxTone, frequency(self.frame.mode_hz[0]), ""),
            ]),
            self.beside([
                self.panel(Key::EffectCabinetFront, &names, 14.0, self.cabinet_front()),
                self.panel(Key::EffectCabinetCut, &names, 14.0, self.cabinet_cut()),
            ]),
            self.panel(
                Key::EffectCabinetResponse,
                &[],
                9.0,
                self.cabinet_response(),
            ),
        ]
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use auris_session::plugin_catalogue;

    #[test]
    fn a_box_has_as_many_speakers_as_it_is_called_after() {
        let effect = plugin_catalogue()
            .create_effect("auris.fx.cabinet")
            .unwrap();
        let cabinet = effect
            .parameters()
            .iter()
            .find(|parameter| parameter.key == "cabinet")
            .unwrap();
        let names = &cabinet.choices;
        assert_eq!(names.len(), ENCLOSURES.len());
        for (index, name) in names.iter().enumerate() {
            let enclosure = enclosure(index as f32);
            let speakers: usize = name.split('x').next().unwrap().parse().unwrap();
            assert_eq!(enclosure.speakers.len(), speakers, "{name}");
            if name.contains("Open") {
                assert!(enclosure.open, "{name}");
            }
            if name.contains("Closed") {
                assert!(!enclosure.open, "{name}");
            }
        }
        assert_eq!(enclosure(f32::NAN).speakers.len(), 1);
        assert_eq!(enclosure(40.0).speakers.len(), 1);
    }

    #[test]
    fn every_speaker_is_inside_its_box_and_clear_of_the_others() {
        for enclosure in &ENCLOSURES {
            let (wide, tall) = enclosure.half;
            assert!(wide <= 1.0 && tall <= 1.0);
            for (index, (x, y)) in enclosure.speakers.iter().enumerate() {
                assert!(x.abs() + enclosure.radius < wide);
                assert!(y.abs() + enclosure.radius < tall);
                for (other_x, other_y) in &enclosure.speakers[..index] {
                    let far = f32::hypot(x - other_x, y - other_y);
                    assert!(far > 2.0 * enclosure.radius);
                }
            }
        }
        // A larger box is drawn larger, and the largest still fits.
        assert!(drawn_size(0.7) < drawn_size(1.0) && drawn_size(1.0) < drawn_size(1.4));
        assert!((drawn_size(1.4) - 1.0).abs() < 1.0e-6);
        assert_eq!(drawn_size(9.0), drawn_size(1.4));
        assert!(drawn_size(f32::NAN).is_finite());
    }

    #[test]
    fn the_microphone_goes_from_the_cap_to_the_edge_of_the_cone() {
        let speaker = (0.5, 0.2);
        assert_eq!(microphone(speaker, 0.4, 0.0), speaker);
        let (x, y) = microphone(speaker, 0.4, 1.0);
        assert!((x - 0.5 - 0.4 * CONE).abs() < 1.0e-6);
        assert_eq!(y, 0.2);
        assert_eq!(microphone(speaker, 0.4, 7.0), (x, y));
        assert_eq!(microphone(speaker, 0.4, f32::NAN), speaker);
    }

    #[test]
    fn a_cone_moves_and_its_edge_does_not() {
        let (rest, out) = (cone(0.5, 0.0), cone(0.5, 0.1));
        assert_eq!((rest[0], rest[5]), (out[0], out[5]));
        for (rest, out) in rest.iter().zip(&out).skip(1).take(4) {
            assert!((out.0 - rest.0 - 0.1).abs() < 1.0e-6);
            assert_eq!(out.1, rest.1);
        }
        // At full scale it clears its own magnet.
        assert!(cone(0.0, -SWING)[2].0 > -0.72);
        assert_eq!([swing(0.0), swing(0.25), swing(4.0)], [0.0, 0.5, 1.0]);
        assert_eq!(swing(f32::NAN), 0.0);
    }
}
