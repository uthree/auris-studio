//! The effects that play back what they have heard: delay, reverb, chorus, granular and pitch
//! shifter.

use atelier::{Label, TextColor, TextSize};
use auris_i18n::Key;
use auris_session::prelude::*;
use auris_session::{RESONANCE_CURVE, RESONANCE_RESPONSE, ResonanceFrame};
use gpui::{AnyElement, div, prelude::*, px, relative, rems};

use super::plot::{Axis, Graph, Place};
use super::{
    Knobs, SILENT_DB, Scene, change, height, history, number, places, round_up, up_to, used,
};

/// The faintest echo that is drawn, against the sound it is an echo of.
const FAINTEST_ECHO: f32 = 0.004;
/// How many echoes a graph has room for, and how few it is not worth drawing for.
const ECHOES: (f32, f32) = (12.5, 2.5);
/// The longest comb of the reverb, rounded up, in milliseconds.
const LONGEST_COMB_MS: f32 = 40.0;
/// How far a grain is moved in pitch at most, in semitones.
const GRAIN_PITCHES: (f32, f32) = (-12.0, 36.0);
/// How much of the sound a cloud of grains keeps to play from, in seconds.
const RECORDING: f32 = 2.5;

pub(super) fn delay_at_rest(frame: &mut ResonanceFrame, knobs: &Knobs) {
    let ms = delay_time_ms(knobs.get("time_ms"), knobs.get("sync"), knobs.bpm);
    let [feedback, damping, mix, ping_pong] =
        ["feedback", "damping_hz", "mix", "ping_pong"].map(|key| knobs.get(key));
    let seconds = ms / 1_000.0;
    [
        (frame.curve, frame.curve_len),
        (frame.trace, frame.trace_len),
    ] = echo_taps(seconds, feedback, ping_pong >= 0.5);
    frame.values[..5].copy_from_slice(&[seconds, feedback, damping, mix, ping_pong]);
}

pub(super) fn reverb_at_rest(frame: &mut ResonanceFrame, knobs: &Knobs) {
    let [room, damping, width, mix, pre_delay] =
        ["room_size", "damping", "width", "mix", "pre_delay_ms"].map(|key| knobs.get(key));
    let combs = reverb_combs_ms(knobs.sample_rate);
    frame.string_count = combs.len();
    for (string, ms) in frame.strings.iter_mut().zip(combs) {
        string.pitch = ms;
    }
    frame.curve = reverb_decay(room, damping, knobs.sample_rate);
    frame.curve_len = RESONANCE_CURVE;
    frame.values[..5].copy_from_slice(&[room, damping, width, mix, pre_delay]);
}

pub(super) fn chorus_at_rest(frame: &mut ResonanceFrame, knobs: &Knobs) {
    let [rate, depth, mix] = ["rate_hz", "depth_ms", "mix"].map(|key| knobs.get(key));
    [frame.curve, frame.trace] = chorus_cycle(depth);
    (frame.curve_len, frame.trace_len) = (RESONANCE_CURVE, RESONANCE_CURVE);
    let detune = chorus_detune_cents(rate, depth);
    frame.values[..7].copy_from_slice(&[
        0.0,
        frame.curve[0][1],
        frame.trace[0][1],
        rate,
        depth,
        mix,
        detune,
    ]);
}

pub(super) fn granular_at_rest(frame: &mut ResonanceFrame, knobs: &Knobs) {
    let [mode, grain, density, sync, spray, pitch, shimmer] = [
        "mode", "grain_ms", "density", "sync", "spray", "pitch", "shimmer",
    ]
    .map(|key| knobs.get(key));
    frame.values = [
        grain / 1_000.0,
        grain_rate(mode, grain, density, sync, knobs.bpm),
        RECORDING,
        mode,
        0.0,
        spray / 1_000.0,
        pitch,
        shimmer,
    ];
}

pub(super) fn pitch_shift_at_rest(frame: &mut ResonanceFrame, knobs: &Knobs) {
    let semitones = knobs.get("semitones") + knobs.get("cents") / 100.0;
    let window = knobs.get("window_ms");
    frame.curve = pitch_shift_fade();
    frame.curve_len = RESONANCE_CURVE;
    // Two heads at a standstill, half a window apart as they always are, and as loud as each
    // other.
    let heads = [0.25, 0.75];
    for (point, place) in frame.trace.iter_mut().zip(heads) {
        *point = [place, 0.5];
    }
    frame.trace_len = heads.len();
    let [first, second] = heads.map(|place| place * window);
    frame.values[..6].copy_from_slice(&[
        semitones,
        (semitones / 12.0).exp2(),
        window,
        knobs.get("mix"),
        first,
        second,
    ]);
}

/// How loud one side of a delay will be from now on with nothing more going into it, as
/// `[seconds from now, level]`, as far as `end`.
///
/// `line` is a frame's response: what is on the left side's line and then on the right's, each
/// from the newest to the one about to be heard. Once heard, a sound goes round again as the
/// feedback has it, and with `ping_pong` it does so on the other side.
fn still_to_come(
    line: &[f32; RESONANCE_RESPONSE],
    [seconds, feedback]: [f32; 2],
    ping_pong: bool,
    side: usize,
    end: f32,
) -> Vec<Place> {
    let half = line.len() / 2;
    let mut points = Vec::new();
    let mut share = 1.0;
    for trip in 0..ECHOES.0 as usize {
        if !(trip as f32 * seconds < end && share > FAINTEST_ECHO) {
            break;
        }
        let from = if ping_pong { (side + trip) % 2 } else { side };
        let heard_first = line[from * half..][..half].iter().rev();
        points.extend(heard_first.enumerate().map(|(index, level)| {
            let along = (index as f32 + 0.5) / half as f32;
            ((trip as f32 + along) * seconds, share * level)
        }));
        share *= feedback;
    }
    points
}

/// The pitches a grain of a cloud may be at, each once and with the part of all grains that are:
/// the highest there is stands for everything that would be over it.
fn cloud_pitches(mode: f32, pitch: f32, shimmer: f32) -> Vec<[f32; 2]> {
    let mut found: Vec<[f32; 2]> = Vec::new();
    for [semitones, share] in grain_pitches(mode, pitch, shimmer) {
        match found.iter_mut().find(|[there, _]| *there == semitones) {
            Some([_, all]) => *all += share,
            None => found.push([semitones, share]),
        }
    }
    found.retain(|[_, share]| *share > 0.005);
    found
}

/// How high a curve is at `x`, straight between its points and level beyond the last of them.
fn height_at(points: &[[f32; 2]], x: f32) -> Option<f32> {
    let after = points.iter().position(|point| point[0] >= x)?;
    let [right, high] = points[after];
    let Some([left, low]) = after.checked_sub(1).map(|before| points[before]) else {
        return Some(high);
    };
    Some(low + (high - low) * (x - left) / (right - left).max(f32::MIN_POSITIVE))
}

/// How far a copy swept by an oscillator is out of tune at every place in its turn, in cents.
/// `most` is how far it gets, and `lead` how far ahead of the first copy it is, in turns.
fn detune(most: f32, lead: f32) -> impl Iterator<Item = Place> {
    // The delay grows by this part of a second every second where it grows fastest.
    let slope = (most / 1_200.0).exp2() - 1.0;
    (0..=96).map(move |step| {
        let turns = step as f32 / 96.0;
        let growing = slope * (std::f32::consts::TAU * (turns + lead)).cos();
        // What grows is played slower, and so is flat.
        (
            turns,
            1_200.0 * (1.0 - growing).max(f32::MIN_POSITIVE).log2(),
        )
    })
}

impl Scene<'_> {
    /// The names and colours of the left side and the right.
    fn left_and_right(&self) -> [(Key, gpui::Hsla); 2] {
        let [left, right] = self.sides();
        [
            (Key::VisualizerSpectrumLeft, left),
            (Key::VisualizerSpectrumRight, right),
        ]
    }

    pub(super) fn delay(&self) -> Vec<AnyElement> {
        let frame = self.frame;
        let [seconds, feedback, _, _, ping_pong, ..] = frame.values;
        let ping_pong = ping_pong >= 0.5;
        let taps = [
            used(&frame.curve, frame.curve_len),
            used(&frame.trace, frame.trace_len),
        ];
        let last = taps
            .iter()
            .filter_map(|side| side.last())
            .map(|[when, _]| *when)
            .fold(0.0, f32::max);
        let echoes = if ping_pong {
            taps[0].len() + taps[1].len()
        } else {
            taps[0].len()
        };
        let (most, fewest) = ECHOES;
        let end = round_up(last.max(fewest * seconds).min(most * seconds));
        // One side up and the other down, each as loud as it is far from the middle.
        let up = Axis::named(
            -1.15,
            1.15,
            [
                (1.0, "0 dB"),
                (0.5, "−6"),
                (0.0, ""),
                (-0.5, "−6"),
                (-1.0, "0 dB"),
            ],
        );
        let mut graph = Graph::new(self.theme, up_to(end, "s"), up);
        for (side, (color, way)) in self.sides().into_iter().zip([1.0, -1.0]).enumerate() {
            let coming = still_to_come(&frame.response, [seconds, feedback], ping_pong, side, end);
            graph = graph
                .area(
                    coming.into_iter().map(|(when, level)| (when, way * level)),
                    0.0,
                    color.opacity(0.35),
                )
                .stems(
                    taps[side]
                        .iter()
                        .take_while(|[when, _]| *when <= end)
                        .map(|[when, level]| (*when, way * level)),
                    0.0,
                    color,
                );
        }
        let gone = last > 0.0;
        vec![
            self.figures([
                self.figure(
                    Key::EffectTime,
                    seconds.is_finite().then(|| number(1_000.0 * seconds, 0)),
                    "ms",
                ),
                self.figure(
                    Key::EffectEchoes,
                    gone.then(|| {
                        if echoes >= 100 {
                            "100+".into()
                        } else {
                            echoes.to_string()
                        }
                    }),
                    "",
                ),
                self.figure(Key::EffectGoneAfter, gone.then(|| number(last, 1)), "s"),
            ]),
            self.panel(Key::EffectEchoGraph, &self.left_and_right(), 13.0, graph),
        ]
    }

    pub(super) fn reverb(&self) -> Vec<AnyElement> {
        let frame = self.frame;
        let colors = self.colors();
        let count = frame.string_count.min(frame.strings.len());
        let mut combs = Graph::new(
            self.theme,
            Axis::even(0.0, LONGEST_COMB_MS, 10.0, "ms"),
            Axis::named::<&str>(0.0, count.max(1) as f32, []),
        );
        for (row, comb) in frame.strings[..count].iter().enumerate() {
            let middle = (count - row) as f32 - 0.5;
            let side = |way: f32| {
                let steps = comb.points.len() as f32;
                comb.points.iter().enumerate().map(move |(step, level)| {
                    let ago = (step as f32 + 0.5) / steps * comb.pitch;
                    (ago, middle + way * 0.42 * height(*level))
                })
            };
            combs = combs
                .thin_line([(0.0, middle), (comb.pitch, middle)], colors.grid)
                .between(side(1.0), side(-1.0), colors.accent.opacity(0.75))
                // Where it is sent round again.
                .thin_line(
                    [(comb.pitch, middle - 0.35), (comb.pitch, middle + 0.35)],
                    colors.text_muted,
                );
        }
        let decay = used(&frame.curve, frame.curve_len);
        let longest = decay.iter().map(|point| point[1]).fold(0.5, f32::max);
        let decay_graph = Graph::new(
            self.theme,
            Axis::hertz(40.0, 16_000.0),
            up_to(longest.min(100.0), "s"),
        )
        .area(
            places(&frame.curve, frame.curve_len),
            0.0,
            colors.accent.opacity(0.15),
        )
        .line(places(&frame.curve, frame.curve_len), colors.accent);
        let level = |reading| history(&frame.trace, frame.trace_len, reading);
        let levels = self
            .over_time(Axis::even(-60.0, 6.0, 12.0, "dB"))
            .area(level(0), SILENT_DB, colors.text_muted.opacity(0.22))
            .thin_line(level(0), colors.text_muted)
            .line(level(1), colors.accent);
        let rings = |hz| {
            height_at(decay, hz)
                .filter(|seconds| seconds.is_finite())
                .map(|seconds| number(seconds, 2))
        };
        vec![
            self.figures([
                self.figure(Key::EffectDecayMiddle, rings(1_000.0), "s"),
                self.figure(Key::EffectDecayHigh, rings(8_000.0), "s"),
            ]),
            self.panel(Key::EffectCombs, &[], 11.0, combs),
            self.beside([
                self.panel(Key::EffectDecayGraph, &[], 9.0, decay_graph),
                self.panel(
                    Key::EffectLastSeconds,
                    &[
                        (Key::EffectDry, colors.text_muted),
                        (Key::EffectRoom, colors.accent),
                    ],
                    9.0,
                    levels,
                ),
            ]),
        ]
    }

    pub(super) fn chorus(&self) -> Vec<AnyElement> {
        let frame = self.frame;
        let [turns, left_ms, right_ms, _, _, _, most] = {
            let [a, b, c, d, e, f, g, _] = frame.values;
            [a, b, c, d, e, f, g]
        };
        let colors = self.colors();
        let [left, right] = self.sides();
        let turn = || {
            Axis::named(
                0.0,
                1.0,
                [
                    (0.0, "0°"),
                    (0.25, "90°"),
                    (0.5, "180°"),
                    (0.75, "270°"),
                    (1.0, "360°"),
                ],
            )
        };
        let delays = Graph::new(self.theme, turn(), Axis::even(6.0, 24.0, 6.0, "ms"))
            .rule_up(turns, "", colors.text_faint)
            .line(places(&frame.curve, frame.curve_len), left)
            .line(places(&frame.trace, frame.trace_len), right)
            .spot((turns, left_ms), left)
            .spot((turns, right_ms), right);
        let most = if most.is_finite() { most.max(0.0) } else { 0.0 };
        let end = round_up(most.max(5.0));
        // The right side is a quarter of a turn ahead.
        let now = |lead: f32| {
            let place = turns.clamp(0.0, 1.0);
            detune(most, lead)
                .min_by(|one, other| (one.0 - place).abs().total_cmp(&(other.0 - place).abs()))
                .unwrap_or_default()
        };
        let tuning = Graph::new(self.theme, turn(), Axis::even(-end, end, end / 2.0, "¢"))
            .rule_up(turns, "", colors.text_faint)
            .line(detune(most, 0.0), left)
            .line(detune(most, 0.25), right)
            .spot(now(0.0), left)
            .spot(now(0.25), right);
        let ms = |value: f32| value.is_finite().then(|| number(value, 1));
        vec![
            self.figures([
                self.figure(Key::EffectDelayLeft, ms(left_ms), "ms"),
                self.figure(Key::EffectDelayRight, ms(right_ms), "ms"),
                self.figure(
                    Key::EffectDetune,
                    Some(format!("±{}", number(most, 0))),
                    "¢",
                ),
            ]),
            self.beside([
                self.panel(Key::EffectSweepGraph, &self.left_and_right(), 12.0, delays),
                self.panel(Key::EffectDetuneGraph, &self.left_and_right(), 12.0, tuning),
            ]),
        ]
    }

    pub(super) fn granular(&self) -> Vec<AnyElement> {
        let frame = self.frame;
        let [grain, rate, recording, mode, sounding, _, pitch, shimmer] = frame.values;
        let colors = self.colors();
        let long = if recording.is_finite() && recording > 0.0 {
            recording
        } else {
            RECORDING
        };
        let margin = self.theme.atelier.typography.size_xs * 4.0;
        let ago = || Axis::even(-long, 0.0, 0.5, "s");
        // A dot to a grain, as wide as it is loud, and a ring where it is played backwards.
        let grains = places(&frame.curve, frame.curve_len)
            .zip(places(&frame.trace, frame.trace_len))
            .filter(|(_, (loudness, _))| loudness.is_finite())
            .map(|((behind, pitch), (loudness, pan))| {
                let radius = 2.0 + 6.0 * loudness.abs().min(1.0).sqrt();
                (((-behind, pitch), radius), (pan, loudness))
            });
        let (forwards, backwards): (Vec<_>, Vec<_>) =
            grains.partition(|(_, (_, loudness))| *loudness >= 0.0);
        // The pitches a grain may be at, and how many of a hundred are.
        let cloud = cloud_pitches(mode, pitch, shimmer)
            .into_iter()
            .fold(
                Graph::new(
                    self.theme,
                    ago(),
                    Axis::even(GRAIN_PITCHES.0, GRAIN_PITCHES.1, 12.0, "st"),
                )
                .margin(margin),
                |graph, [semitones, share]| {
                    let share = format!("{} %", number(100.0 * share, 0));
                    graph.rule_across(semitones, share, colors.text_faint)
                },
            )
            .sized_dots(
                forwards.iter().map(|(dot, _)| *dot),
                colors.accent.opacity(0.75),
            )
            .sized_rings(backwards.iter().map(|(dot, _)| *dot), colors.series[1]);
        let steps = frame.response.len() as f32;
        let heard = || {
            frame
                .response
                .iter()
                .enumerate()
                .map(move |(step, level)| (-(step as f32 + 0.5) / steps * long, height(*level)))
        };
        let recorded = Graph::new(self.theme, ago(), Axis::named::<&str>(0.0, 1.05, []))
            .margin(margin)
            .area(heard(), 0.0, colors.text_muted.opacity(0.35))
            .thin_line(heard(), colors.text_muted);
        let sides = Graph::new(
            self.theme,
            Axis::named(-1.0, 1.0, [(-1.0, "L"), (0.0, "C"), (1.0, "R")]),
            Axis::even(0.0, 1.0, 0.5, ""),
        )
        .margin(margin)
        .stems(
            forwards
                .iter()
                .map(|(_, (pan, loudness))| (*pan, *loudness)),
            0.0,
            colors.accent,
        )
        .stems(
            backwards
                .iter()
                .map(|(_, (pan, loudness))| (*pan, -loudness)),
            0.0,
            colors.series[1],
        );
        let names = [
            (Key::EffectForwards, colors.accent),
            (Key::EffectBackwards, colors.series[1]),
        ];
        let whole = |value: f32| value.is_finite().then(|| number(value, 0));
        vec![
            self.figures([
                self.figure(Key::EffectGrainsSounding, whole(sounding), ""),
                self.figure(Key::EffectGrainLength, whole(1_000.0 * grain), "ms"),
                self.figure(Key::EffectGrainRate, whole(rate), "/s"),
            ]),
            self.panel(Key::EffectGrainCloud, &names, 13.0, cloud),
            self.panel(Key::EffectRecording, &[], 4.5, recorded),
            self.panel(Key::EffectGrainSides, &names, 7.0, sides),
        ]
    }

    pub(super) fn pitch_shift(&self) -> Vec<AnyElement> {
        let frame = self.frame;
        let [semitones, ratio, window, ..] = frame.values;
        let colors = self.colors();
        let window = if window.is_finite() {
            window.max(1.0)
        } else {
            1.0
        };
        let heads: Vec<Place> = places(&frame.trace, frame.trace_len.min(2)).collect();
        let mut graph = Graph::new(
            self.theme,
            up_to(window, "ms"),
            Axis::even(0.0, 1.0, 0.5, ""),
        )
        .area(
            places(&frame.curve, frame.curve_len).map(|(place, loud)| (place * window, loud)),
            0.0,
            colors.text_muted.opacity(0.12),
        )
        .thin_line(
            places(&frame.curve, frame.curve_len).map(|(place, loud)| (place * window, loud)),
            colors.text_muted,
        );
        for ((place, loud), color) in heads.iter().zip(self.sides()) {
            let at = (place * window, *loud);
            graph = graph.line([(at.0, 0.0), at], color).spot(at, color);
        }
        // Each head jumps back once in the time the reading gains or loses a whole window.
        let jumps = 2.0 * (ratio - 1.0).abs() * 1_000.0 / window;
        let share = heads.first().map_or(0.5, |(_, loud)| *loud);
        vec![
            self.figures([
                self.figure(
                    Key::EffectShift,
                    semitones.is_finite().then(|| change(semitones, 2)),
                    "st",
                ),
                self.figure(
                    Key::EffectSpeed,
                    ratio.is_finite().then(|| number(ratio, 3)),
                    "×",
                ),
                self.figure(
                    Key::EffectJumps,
                    jumps.is_finite().then(|| number(jumps, 1)),
                    "/s",
                ),
            ]),
            self.panel(Key::EffectHeadsGraph, &self.both_heads(), 12.0, graph),
            self.crossfade(share),
        ]
    }

    fn both_heads(&self) -> [(Key, gpui::Hsla); 2] {
        let [first, second] = self.sides();
        [
            (Key::EffectHeadFirst, first),
            (Key::EffectHeadSecond, second),
        ]
    }

    /// How much of what is heard is each head's, as the two parts of one bar.
    fn crossfade(&self, share: f32) -> AnyElement {
        let tokens = &self.theme.atelier;
        let share = if share.is_finite() {
            share.clamp(0.0, 1.0)
        } else {
            0.5
        };
        let shares = [share, 1.0 - share];
        let bar = shares.into_iter().zip(self.sides()).map(|(share, color)| {
            div()
                .h_full()
                .w(relative(share))
                .bg(color)
                .into_any_element()
        });
        let [first, second] = shares.map(|share| format!("{} %", number(100.0 * share, 0)));
        // As much room for nought as for a hundred, or the ends of the bar would move with it.
        let number = |text: String| {
            div().flex().flex_none().w(rems(3.0)).child(
                Label::new(text)
                    .size(TextSize::XSmall)
                    .color(TextColor::Muted)
                    .mono(),
            )
        };
        div()
            .flex()
            .items_center()
            .gap(tokens.spacing.sm)
            .child(number(first).justify_end())
            .child(
                div()
                    .debug_selector(|| "effect-crossfade-bar".into())
                    .flex()
                    .flex_1()
                    .min_w_0()
                    .h(px(8.0))
                    .rounded(tokens.shape.radius_xs)
                    .overflow_hidden()
                    .bg(tokens.colors.sunken)
                    .children(bar),
            )
            .child(number(second))
            .into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use auris_session::testkit::watched_effect;

    const LEFT: usize = 0;
    const RIGHT: usize = 1;

    /// A line with one sound on it: at the left side's end, and so the next thing heard.
    fn about_to_be_heard() -> [f32; RESONANCE_RESPONSE] {
        let mut line = [0.0; RESONANCE_RESPONSE];
        line[RESONANCE_RESPONSE / 2 - 1] = 1.0;
        line
    }

    fn sounds(points: &[Place]) -> Vec<(f32, f32)> {
        points
            .iter()
            .filter(|(_, level)| *level > 0.0)
            .map(|(when, level)| ((when * 10.0).round() / 10.0, *level))
            .collect()
    }

    #[test]
    fn what_is_on_a_delay_line_comes_round_again_as_the_feedback_has_it() {
        let line = about_to_be_heard();
        let coming = still_to_come(&line, [0.5, 0.5], false, LEFT, 1.6);
        assert_eq!(
            sounds(&coming),
            [(0.0, 1.0), (0.5, 0.5), (1.0, 0.25), (1.5, 0.125)]
        );
        assert!(sounds(&still_to_come(&line, [0.5, 0.5], false, RIGHT, 1.6)).is_empty());
        // From side to side it is on the right every other time.
        let left = still_to_come(&line, [0.5, 0.5], true, LEFT, 1.6);
        let right = still_to_come(&line, [0.5, 0.5], true, RIGHT, 1.6);
        assert_eq!(sounds(&left), [(0.0, 1.0), (1.0, 0.25)]);
        assert_eq!(sounds(&right), [(0.5, 0.5), (1.5, 0.125)]);
        // Without feedback it is heard the once, and a time that is no time ends too.
        assert_eq!(still_to_come(&line, [0.5, 0.0], false, LEFT, 1.6).len(), 48);
        assert!(still_to_come(&line, [f32::NAN, 0.5], false, LEFT, 1.6).is_empty());
        assert!(still_to_come(&line, [0.0, 0.999], false, LEFT, 1.6).len() <= 12 * 48);
    }

    /// The delay's own line and its own ears agree with what is drawn of them.
    #[test]
    fn a_click_is_drawn_where_the_delay_plays_it() {
        // A click a tenth of a second long, and then a quarter of a second of nothing.
        let samples: Vec<f32> = (0..16_800)
            .map(|frame| if frame < 4_800 { 1.0 } else { 0.0 })
            .collect();
        let audio = AudioBuffer::from_planar(vec![samples.clone(), samples], 48_000.0).unwrap();
        let knobs = [
            ("time_ms", 500.0),
            ("feedback", 0.5),
            ("ping_pong", 1.0),
            ("damping_hz", 20_000.0),
        ];
        let frame = watched_effect("auris.fx.delay", &knobs, &audio, 120.0).unwrap();
        let [seconds, feedback, _, _, ping_pong, ..] = frame.values;
        let coming = |side| {
            let end = 1.0;
            let taps = [seconds, feedback];
            let coming = still_to_come(&frame.response, taps, ping_pong > 0.5, side, end);
            let loud = coming.iter().filter(|(_, level)| *level > 0.1);
            let when: Vec<f32> = loud.map(|(when, _)| *when).collect();
            [when[0], when[when.len() - 1]]
        };
        // It went in 0.35 s ago, so half a second after that is 0.15 s from now; the other side
        // has it half a second later still. Frames are a thirtieth of a second apart.
        let [first, last] = coming(LEFT);
        assert!((first - 0.15).abs() < 0.05, "from {first} s");
        assert!((last - 0.25).abs() < 0.05, "to {last} s");
        let [first, last] = coming(RIGHT);
        assert!((first - 0.65).abs() < 0.05, "from {first} s");
        assert!((last - 0.75).abs() < 0.05, "to {last} s");
    }

    #[test]
    fn every_pitch_of_a_cloud_is_listed_once() {
        for mode in [0.0, 1.0, 2.0, 3.0] {
            for pitch in [-12.0, 0.0, 20.0, 24.0] {
                let pitches = cloud_pitches(mode, pitch, 0.6);
                let all: f32 = pitches.iter().map(|[_, share]| share).sum();
                assert!((all - 1.0).abs() < 1.0e-5, "{all} of the grains are listed");
                for (index, [semitones, _]) in pitches.iter().enumerate() {
                    assert!(pitches[..index].iter().all(|[there, _]| there != semitones));
                }
            }
        }
        // Two octaves up, three of the four are as high as a grain can go.
        assert_eq!(cloud_pitches(1.0, 24.0, 0.6).len(), 2);
        // Without shimmer there is the one pitch.
        assert_eq!(cloud_pitches(1.0, 7.0, 0.0), [[7.0, 1.0]]);
    }

    #[test]
    fn a_curve_is_read_between_its_points() {
        let curve = [[1.0, 10.0], [2.0, 20.0], [4.0, 0.0]];
        assert_eq!(height_at(&curve, 0.5), Some(10.0));
        assert_eq!(height_at(&curve, 1.5), Some(15.0));
        assert_eq!(height_at(&curve, 3.0), Some(10.0));
        assert_eq!(height_at(&curve, 5.0), None);
        assert_eq!(height_at(&[], 1.0), None);
    }

    #[test]
    fn the_pitch_of_a_chorus_is_how_fast_its_delay_is_changing() {
        let (rate, depth) = (2.0, 4.0);
        let most = chorus_detune_cents(rate, depth);
        let [left, right] = chorus_cycle(depth);
        for (lead, cycle) in [(0.0, left), (0.25, right)] {
            for (turns, cents) in detune(most, lead).skip(1).step_by(9) {
                // How much longer the delay gets around here, a turn being half a second.
                let step = 0.004;
                let around = [turns - step, turns + step].map(|at| height_at(&cycle, at));
                let [Some(before), Some(after)] = around else {
                    continue;
                };
                let slope = (after - before) / 1_000.0 / (2.0 * step / rate);
                let expected = 1_200.0 * (1.0 - slope).log2();
                assert!(
                    (cents - expected).abs() < 4.0,
                    "{cents} cents at {turns}, and {expected} by the delay"
                );
            }
        }
        // Not swept at all, it is not out of tune at all.
        assert!(detune(0.0, 0.0).all(|(_, cents)| cents == 0.0));
    }
}
