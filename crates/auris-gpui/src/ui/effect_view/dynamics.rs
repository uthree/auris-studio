//! The effects that turn a signal up and down by how loud it is: compressor, limiter, gate and
//! transient shaper.
//!
//! The first three share a picture. On the left is where every level ends up, with the dot at the
//! level there is now; the distance from the diagonal is what the effect is doing to it. On the
//! right is the same over the last few seconds, the level as a shape and the gain as a line.

use atelier::{Badge, Tone};
use auris_i18n::Key;
use auris_session::prelude::*;
use auris_session::{RESONANCE_CURVE, ResonanceFrame};
use gpui::{AnyElement, Hsla, prelude::*};

use super::plot::{Axis, Graph, Place};
use super::{Knobs, SILENT_DB, Scene, change, history, level, number, places, steady};

/// The quietest and the loudest level on a compressor's and a limiter's graphs, in dBFS.
const LOUD: (f32, f32) = (-60.0, 6.0);
/// The same for a gate, whose threshold goes where a compressor's stops.
const QUIET: (f32, f32) = (-84.0, 6.0);
/// How far a transient shaper turns a hit up or down, in decibels.
const SHAPED: (f32, f32) = (-24.0, 24.0);

pub(super) fn compressor_at_rest(frame: &mut ResonanceFrame, knobs: &Knobs) {
    let [threshold, ratio, knee, makeup] =
        ["threshold_db", "ratio", "knee_db", "makeup_db"].map(|key| knobs.get(key));
    frame.curve = compressor_curve_db(threshold, ratio, knee, makeup);
    frame.curve_len = RESONANCE_CURVE;
    frame.values = [
        SILENT_DB,
        0.0,
        threshold,
        ratio,
        knee,
        makeup,
        knobs.get("mix"),
        0.0,
    ];
}

pub(super) fn limiter_at_rest(frame: &mut ResonanceFrame, knobs: &Knobs) {
    let [input, ceiling] = ["input_db", "ceiling_db"].map(|key| knobs.get(key));
    frame.curve = limiter_curve_db(input, ceiling);
    frame.curve_len = RESONANCE_CURVE;
    frame.values[..4].copy_from_slice(&[SILENT_DB, 0.0, ceiling, input]);
}

pub(super) fn gate_at_rest(frame: &mut ResonanceFrame, knobs: &Knobs) {
    let [threshold, range] = ["threshold_db", "range_db"].map(|key| knobs.get(key));
    frame.curve = gate_curve_db(threshold, range);
    frame.curve_len = RESONANCE_CURVE;
    // The bottom of the range is a gate that shuts altogether.
    let closed = if range <= -80.0 { SILENT_DB } else { range };
    frame.values[..4].copy_from_slice(&[SILENT_DB, closed, threshold, range]);
}

pub(super) fn trance_gate_at_rest(frame: &mut ResonanceFrame, knobs: &Knobs) {
    let [pattern, rate, gate, swing, depth] =
        ["pattern", "rate", "gate", "swing", "depth"].map(|key| knobs.get(key));
    frame.curve = trance_gate_cycle(pattern, gate, swing, depth);
    frame.curve_len = RESONANCE_CURVE;
    frame.values = [SILENT_DB, 0.0, 0.0, pattern, rate, gate, swing, depth];
}

pub(super) fn transient_at_rest(frame: &mut ResonanceFrame, knobs: &Knobs) {
    let [attack, sustain, output] =
        ["attack_db", "sustain_db", "output_db"].map(|key| knobs.get(key));
    frame.values[..7].copy_from_slice(&[
        SILENT_DB, SILENT_DB, SILENT_DB, 0.0, attack, sustain, output,
    ]);
}

/// What a gate is doing at one moment.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Door {
    Open,
    /// The level has gone, and the gate waits before it lets go.
    Held,
    /// On its way between open and closed.
    Moving,
    Closed,
}

impl Door {
    /// What a gate set like this was doing when it was hearing `level` and letting `gain`
    /// through, all in decibels.
    fn of(level: f32, gain: f32, threshold: f32, closed: f32) -> Self {
        // The nearest a gate that glides gets to an end in the time it is looked at.
        const NEARLY: f32 = 0.1;
        if gain >= -NEARLY {
            if level >= threshold {
                Self::Open
            } else {
                Self::Held
            }
        } else if gain <= closed + NEARLY {
            Self::Closed
        } else {
            Self::Moving
        }
    }

    /// The reading a gate publishes for what it is doing now.
    fn now(reading: f32) -> Self {
        match reading.round() as i32 {
            3 => Self::Open,
            2 => Self::Held,
            1 => Self::Moving,
            _ => Self::Closed,
        }
    }

    fn name(self) -> Key {
        match self {
            Self::Open => Key::EffectGateOpen,
            Self::Held => Key::EffectGateHeld,
            Self::Moving => Key::EffectGateMoving,
            Self::Closed => Key::EffectGateClosed,
        }
    }
}

/// The stretches of a line over which one thing goes on, each with the first point of the next so
/// that together they are one unbroken line.
fn stretches<T: Copy + PartialEq>(points: &[(Place, T)]) -> Vec<(T, Vec<Place>)> {
    let mut stretches: Vec<(T, Vec<Place>)> = Vec::new();
    for (at, what) in points {
        match stretches.last_mut() {
            Some((same, line)) if *same == *what => line.push(*at),
            last => {
                if let Some((_, line)) = last {
                    line.push(*at);
                }
                stretches.push((*what, vec![*at]));
            }
        }
    }
    stretches
}

impl Scene<'_> {
    /// What comes out for what goes in, over the line of what is left alone.
    fn transfer(&self, (low, high): (f32, f32)) -> Graph {
        let colors = self.colors();
        let levels = || Axis::even(low, high, 12.0, "dB");
        Graph::new(self.theme, levels(), levels())
            .square()
            .thin_line([(low, low), (high, high)], colors.text_faint)
            .line(
                places(&self.frame.curve, self.frame.curve_len),
                colors.accent,
            )
    }

    /// The signal on a transfer graph: where it is, and how far that is from where it would be.
    fn operating_point(&self, graph: Graph, from: f32, to: f32) -> Graph {
        if level(from).is_none() || !to.is_finite() {
            return graph;
        }
        let colors = self.colors();
        graph
            .thin_line([(from, from), (from, to)], colors.warning)
            .spot((from, to), colors.accent)
    }

    /// The level over the last few seconds as a shape standing on `low`.
    fn level_history(&self, (low, high): (f32, f32)) -> Graph {
        let colors = self.colors();
        let levels = || history(&self.frame.trace, self.frame.trace_len, 0);
        self.over_time(Axis::even(low, high, 12.0, "dB"))
            .area(levels(), low, colors.text_muted.opacity(0.22))
            .thin_line(levels(), colors.text_muted)
    }

    fn gain_history(&self) -> impl Iterator<Item = Place> + '_ {
        history(&self.frame.trace, self.frame.trace_len, 1)
    }

    /// The names of a history's two colours.
    fn level_and_gain(&self) -> [(Key, Hsla); 2] {
        let colors = self.colors();
        [
            (Key::EffectLevel, colors.text_muted),
            (Key::EffectGain, colors.warning),
        ]
    }

    fn gain_figure(&self, gain: f32) -> AnyElement {
        let shut = gain <= SILENT_DB;
        let text = if shut {
            "−∞".to_owned()
        } else {
            change(gain, 1)
        };
        self.figure(Key::EffectGain, gain.is_finite().then_some(text), "dB")
    }

    pub(super) fn compressor(&self) -> Vec<AnyElement> {
        let [heard, gain, threshold, _, _, makeup, _, keyed] = self.frame.values;
        let colors = self.colors();
        let limit = self.t(Key::EffectThreshold);
        let transfer = self
            .transfer(LOUD)
            .rule_up(threshold, limit, colors.text_muted);
        let transfer = self.operating_point(transfer, heard, heard + gain + makeup);
        let history = self
            .level_history(LOUD)
            .rule_across(threshold, limit, colors.text_muted)
            .line(self.gain_history(), colors.warning);
        let keyed = (keyed > 0.5).then(|| {
            Badge::new(self.t(Key::EffectKeyed))
                .tone(Tone::Accent)
                .into_any_element()
        });
        vec![
            self.figures(
                [
                    self.figure(Key::EffectLevel, level(heard), "dB"),
                    self.gain_figure(gain),
                ]
                .into_iter()
                .chain(keyed),
            ),
            self.beside([
                self.panel(Key::EffectTransfer, &[], 14.0, transfer),
                self.panel(
                    Key::EffectLastSeconds,
                    &self.level_and_gain(),
                    14.0,
                    history,
                ),
            ]),
        ]
    }

    pub(super) fn limiter(&self) -> Vec<AnyElement> {
        let [heard, gain, ceiling, input, ..] = self.frame.values;
        let colors = self.colors();
        let limit = self.t(Key::EffectCeiling);
        let transfer = self
            .transfer(LOUD)
            .rule_across(ceiling, limit, colors.text_muted);
        // The level is read after the input gain, and the curve starts before it.
        let transfer = self.operating_point(transfer, heard - input, heard + gain);
        let history = self
            .level_history(LOUD)
            .rule_across(ceiling, limit, colors.text_muted)
            .line(self.gain_history(), colors.warning);
        vec![
            self.figures([
                self.figure(Key::EffectLevel, level(heard), "dB"),
                self.gain_figure(gain),
            ]),
            self.beside([
                self.panel(Key::EffectTransfer, &[], 14.0, transfer),
                self.panel(
                    Key::EffectLastSeconds,
                    &self.level_and_gain(),
                    14.0,
                    history,
                ),
            ]),
        ]
    }

    pub(super) fn gate(&self) -> Vec<AnyElement> {
        let [heard, gain, threshold, range, doing, held, ..] = self.frame.values;
        let colors = self.colors();
        let limit = self.t(Key::EffectThreshold);
        let transfer = self
            .transfer(QUIET)
            .rule_up(threshold, limit, colors.text_muted);
        let transfer = self.operating_point(transfer, heard, heard + gain);
        let closed = if range <= -80.0 { SILENT_DB } else { range };
        let color = |door: Door| match door {
            Door::Open => colors.success,
            Door::Held => colors.accent,
            Door::Moving => colors.warning,
            Door::Closed => colors.text_faint,
        };
        let levels = history(&self.frame.trace, self.frame.trace_len, 0);
        let doors: Vec<(Place, Door)> = self
            .gain_history()
            .zip(levels)
            .map(|((when, gain), (_, level))| {
                ((when, gain), Door::of(level, gain, threshold, closed))
            })
            .collect();
        let history = stretches(&doors).into_iter().fold(
            self.level_history(QUIET)
                .rule_across(threshold, limit, colors.text_muted),
            |graph, (door, line)| graph.line(line, color(door)),
        );
        let badge = |door: Door, held: f32| {
            let tone = match door {
                Door::Open => Tone::Success,
                Door::Held => Tone::Accent,
                Door::Moving => Tone::Warning,
                Door::Closed => Tone::Neutral,
            };
            let name = self.t(door.name());
            Badge::new(if door == Door::Held {
                format!("{name} {} %", number(100.0 * held, 0))
            } else {
                name.to_owned()
            })
            .tone(tone)
        };
        let doors = [Door::Open, Door::Held, Door::Moving, Door::Closed];
        // The same room for all of them, and for the longest wait there is.
        let state = steady(
            badge(Door::now(doing), held),
            doors.map(|door| badge(door, 1.0)),
        )
        .debug_selector(|| "effect-gate-state".into());
        vec![
            self.figures([
                self.figure(Key::EffectLevel, level(heard), "dB"),
                self.gain_figure(gain),
                state.into_any_element(),
            ]),
            self.beside([
                self.panel(Key::EffectTransfer, &[], 14.0, transfer),
                self.panel(
                    Key::EffectLastSeconds,
                    &doors.map(|door| (door.name(), color(door))),
                    14.0,
                    history,
                ),
            ]),
        ]
    }

    pub(super) fn trance_gate(&self) -> Vec<AnyElement> {
        let [heard, gain, step, ..] = self.frame.values;
        let colors = self.colors();
        let step_now = if step.is_finite() {
            step.rem_euclid(16.0)
        } else {
            0.0
        };
        let step_number = (step_now.floor() as usize % 16) + 1;
        let pattern = Graph::new(
            self.theme,
            Axis::even(0.0, 16.0, 4.0, ""),
            Axis::named(0.0, 1.05, [(0.0, "0"), (0.5, "50%"), (1.0, "100%")]),
        )
        .area(
            places(&self.frame.curve, self.frame.curve_len),
            0.0,
            colors.accent.opacity(0.22),
        )
        .line(
            places(&self.frame.curve, self.frame.curve_len),
            colors.accent,
        )
        .rule_up(step_now, "", colors.warning);
        let history = self
            .level_history(QUIET)
            .line(self.gain_history(), colors.warning);
        vec![
            self.figures([
                self.figure(Key::EffectLevel, level(heard), "dB"),
                self.gain_figure(gain),
                self.figure(Key::EffectStep, Some(format!("{step_number} / 16")), ""),
            ]),
            self.beside([
                self.panel(Key::EffectPatternGraph, &[], 14.0, pattern),
                self.panel(
                    Key::EffectLastSeconds,
                    &self.level_and_gain(),
                    14.0,
                    history,
                ),
            ]),
        ]
    }

    pub(super) fn transient(&self) -> Vec<AnyElement> {
        let [fast, _, _, gain, attack, sustain, _, _] = self.frame.values;
        let colors = self.colors();
        let (attacks, sustains) = (colors.accent, colors.series[1]);
        let frame = self.frame;
        let fast_level = || history(&frame.curve, frame.curve_len, 0);
        let slow_level = || history(&frame.curve, frame.curve_len, 1);
        let sustain_level = || history(&frame.trace, frame.trace_len, 0);
        // What lies between the fast follower and the other two is what the gain is made from.
        let followers = self
            .over_time(Axis::even(LOUD.0, LOUD.1, 12.0, "dB"))
            .between(fast_level(), slow_level(), attacks.opacity(0.35))
            .between(sustain_level(), fast_level(), sustains.opacity(0.3))
            .thin_line(slow_level(), attacks)
            .thin_line(sustain_level(), sustains)
            .line(fast_level(), colors.text);
        let gains = self
            .over_time(Axis::even(SHAPED.0, SHAPED.1, 12.0, "dB"))
            .area(self.gain_history(), 0.0, colors.warning.opacity(0.22))
            .line(self.gain_history(), colors.warning)
            .rule_across(attack, self.t(Key::EnvelopeAttack), attacks)
            .rule_across(sustain, self.t(Key::EnvelopeSustain), sustains);
        vec![
            self.figures([
                self.figure(Key::EffectLevel, level(fast), "dB"),
                self.gain_figure(gain),
            ]),
            self.panel(
                Key::EffectFollowers,
                &[
                    (Key::EffectLevel, colors.text),
                    (Key::EnvelopeAttack, attacks),
                    (Key::EnvelopeSustain, sustains),
                ],
                12.0,
                followers,
            ),
            self.panel(Key::EffectShapedGain, &[], 9.0, gains),
        ]
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use auris_session::testkit::watched_effect;

    #[test]
    fn a_gate_is_open_held_moving_or_closed() {
        let door = |level, gain| Door::of(level, gain, -40.0, -30.0);
        assert_eq!(door(-20.0, 0.0), Door::Open);
        // The sound has gone and the gate has not.
        assert_eq!(door(-60.0, 0.0), Door::Held);
        assert_eq!(door(-60.0, -12.0), Door::Moving);
        // It opens over a moment as well as closing over one.
        assert_eq!(door(-20.0, -12.0), Door::Moving);
        assert_eq!(door(-60.0, -30.0), Door::Closed);
        assert_eq!(door(f32::NAN, f32::NAN), Door::Moving);
    }

    #[test]
    fn a_gates_reading_and_its_history_say_the_same_of_now() {
        // Half a second well over the threshold, and then as long of nothing.
        let (loud, long) = (24_000, 48_000);
        let samples: Vec<f32> = (0..long)
            .map(|frame| if frame < loud { 0.5 } else { 0.0 })
            .collect();
        let knobs = [
            ("threshold_db", -30.0),
            ("hold_ms", 200.0),
            ("release_ms", 400.0),
            ("range_db", -40.0),
        ];
        // The first is while it is loud, the second within the hold and the third after it.
        for (seconds, expected) in [(0.45, Door::Open), (0.6, Door::Held), (0.85, Door::Moving)] {
            let heard = samples[..(seconds * 48_000.0) as usize].to_vec();
            let audio = AudioBuffer::from_planar(vec![heard], 48_000.0).unwrap();
            let frame = watched_effect("auris.fx.gate", &knobs, &audio, 120.0).unwrap();
            let [level, gain, threshold, range, doing, ..] = frame.values;
            assert_eq!(Door::now(doing), expected, "after {seconds} s");
            assert_eq!(Door::of(level, gain, threshold, range), expected);
        }
        assert_eq!(Door::now(0.0), Door::Closed);
    }

    #[test]
    fn a_line_in_several_colours_has_no_gaps_in_it() {
        let points: Vec<(Place, char)> = "aabbba"
            .chars()
            .enumerate()
            .map(|(index, what)| ((index as f32, 0.0), what))
            .collect();
        let found: Vec<(char, Vec<f32>)> = stretches(&points)
            .into_iter()
            .map(|(what, line)| (what, line.into_iter().map(|(x, _)| x).collect()))
            .collect();
        assert_eq!(
            found,
            [
                ('a', vec![0.0, 1.0, 2.0]),
                ('b', vec![2.0, 3.0, 4.0, 5.0]),
                ('a', vec![5.0])
            ]
        );
        assert!(stretches::<char>(&[]).is_empty());
    }
}
