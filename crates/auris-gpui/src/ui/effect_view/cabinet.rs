//! A guitar cabinet: the box from the front with the microphone on one of its speakers, a cut
//! through a speaker of each side with the cone moving in it, and what the two of them make of a
//! signal.

use auris_i18n::Key;
use auris_session::{RESONANCE_HIGH_HZ, RESONANCE_LOW_HZ, ResonanceFrame, response_hz};
use gpui::{AnyElement, Hsla};

use super::plot::{Axis, Graph};
use super::{Knobs, Scene, frequency, height, number};

use super::cabinet_shape::{self, Ink};
pub(super) fn at_rest(frame: &mut ResonanceFrame, knobs: &Knobs) {
    cabinet_shape::preview(frame, |key| knobs.get(key));
}
impl Scene<'_> {
    fn cabinet_ink(&self) -> Ink {
        let c = self.colors();
        Ink {
            elevated: c.elevated,
            border_strong: c.border_strong,
            accent: c.accent,
            sunken: c.sunken,
            text_faint: c.text_faint,
            warning: c.warning,
            text_muted: c.text_muted,
        }
    }
    fn cabinet_front(&self) -> Graph {
        let whole = || Axis::named::<&str>(-1.05, 1.05, []);
        cabinet_shape::front(
            self.frame,
            self.cabinet_ink(),
            Graph::new(self.theme, whole(), whole()),
        )
    }
    fn cabinet_cut(&self) -> Graph {
        let graph = Graph::new(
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
        cabinet_shape::cut(self.frame, self.cabinet_ink(), graph)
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
