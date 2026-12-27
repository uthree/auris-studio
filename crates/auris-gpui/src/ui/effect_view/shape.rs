//! The effects that change what a sound is made of: ring modulator, distortion, guitar amplifier
//! and filter.

use auris_i18n::Key;
use auris_session::prelude::*;
use auris_session::{
    RESONANCE_CURVE, RESONANCE_HIGH_HZ, RESONANCE_LOW_HZ, ResonanceFrame, response_hz,
};
use gpui::AnyElement;

use super::plot::{Axis, Graph, Place, hertz_text};
use super::{Knobs, SILENT_DB, Scene, change, frequency, level, number, places, used};

/// Harmonics drawn of what a waveshaper makes of a sine, the first being the sine.
const HARMONICS: usize = 10;
/// The quietest harmonic drawn, against the sine, in decibels.
const HARMONIC_FLOOR_DB: f32 = -72.0;
/// The peak of the sine while there is no signal to take it from: twelve decibels under full
/// scale, which is about where a track sits.
const RESTING_PEAK: f32 = 0.25;

pub(super) fn ring_mod_at_rest(frame: &mut ResonanceFrame, knobs: &Knobs) {
    let [carrier, mix] = ["frequency", "mix"].map(|key| knobs.get(key));
    frame.curve = ring_mod_cycle(mix);
    frame.curve_len = RESONANCE_CURVE;
    frame.values[..5].copy_from_slice(&[carrier, 0.0, frame.curve[0][1], mix, 0.0]);
}

pub(super) fn distortion_at_rest(frame: &mut ResonanceFrame, knobs: &Knobs) {
    let [drive, mode, bits, output, mix] =
        ["drive_db", "mode", "bits", "output_db", "mix"].map(|key| knobs.get(key));
    frame.curve = distortion_curve(mode, drive, bits, output, mix);
    frame.curve_len = RESONANCE_CURVE;
    frame.values[..5].copy_from_slice(&[drive, mode, bits, output, mix]);
}

pub(super) fn guitar_amp_at_rest(frame: &mut ResonanceFrame, knobs: &Knobs) {
    let [drive, bass, middle, treble, cabinet, output] = [
        "drive_db",
        "bass_db",
        "mid_db",
        "treble_db",
        "cabinet",
        "output_db",
    ]
    .map(|key| knobs.get(key));
    frame.curve = guitar_amp_curve(drive);
    frame.curve_len = RESONANCE_CURVE;
    frame.response = guitar_amp_response_db(bass, middle, treble, cabinet, knobs.sample_rate);
    frame.values[..6].copy_from_slice(&[drive, bass, middle, treble, cabinet, output]);
}

pub(super) fn filter_at_rest(frame: &mut ResonanceFrame, knobs: &Knobs) {
    let [mode, cutoff, resonance, output] =
        ["mode", "cutoff", "resonance", "output_db"].map(|key| knobs.get(key));
    frame.curve = filter_response_db(mode, cutoff, resonance, output, knobs.sample_rate);
    frame.curve_len = RESONANCE_CURVE;
    frame.values[..5].copy_from_slice(&[cutoff, cutoff, resonance, mode, output]);
}

/// What a waveshaper makes of one sample: its curve, straight between the points of it.
fn shaped(curve: &[[f32; 2]], sample: f32) -> f32 {
    let last = curve.len() - 1;
    // The points are evenly spaced from -1 to 1.
    let along = (sample.clamp(-1.0, 1.0) + 1.0) / 2.0 * last as f32;
    let before = (along as usize).min(last.saturating_sub(1));
    let after = (before + 1).min(last);
    let part = along - before as f32;
    curve[before][1] + (curve[after][1] - curve[before][1]) * part
}

/// How strong each harmonic is of what a waveshaper makes of a sine that peaks at `peak`, the
/// sine's own pitch first.
fn harmonics(curve: &[[f32; 2]], peak: f32) -> [f32; HARMONICS] {
    const STEPS: usize = 256;
    let mut found = [0.0; HARMONICS];
    if curve.is_empty() || !peak.is_finite() {
        return found;
    }
    let turn = |step: usize| std::f32::consts::TAU * step as f32 / STEPS as f32;
    let wave: [f32; STEPS] = std::array::from_fn(|step| shaped(curve, peak * turn(step).sin()));
    for (index, strength) in found.iter_mut().enumerate() {
        let (mut sine, mut cosine) = (0.0, 0.0);
        for (step, sample) in wave.iter().enumerate() {
            // Counted in whole steps, so that a high harmonic is as exact as a low one.
            let angle = turn((index + 1) * step % STEPS);
            sine += sample * angle.sin();
            cosine += sample * angle.cos();
        }
        let sum = 2.0 / STEPS as f32 * f32::hypot(sine, cosine);
        *strength = if sum.is_finite() { sum } else { 0.0 };
    }
    found
}

/// How much there is of everything but the sine, as a part of the sine.
fn distorted(harmonics: &[f32; HARMONICS]) -> Option<f32> {
    let [sine, rest @ ..] = harmonics;
    let rest = rest.iter().map(|strength| strength * strength).sum::<f32>();
    (*sine > 1.0e-6).then(|| rest.sqrt() / sine)
}

/// Whether there is room for the name of a sideband to the left of it, and not the line of what
/// was `heard`.
fn room_before(sideband: f32, heard: f32) -> bool {
    /// How wide a name is, in octaves.
    const NAME: f32 = 1.6;
    !(0.0..NAME).contains(&(sideband / heard).log2())
}

impl Scene<'_> {
    pub(super) fn ring_mod(&self) -> Vec<AnyElement> {
        let [carrier, turns, times, mix, heard, ..] = self.frame.values;
        let colors = self.colors();
        let cycle = Graph::new(
            self.theme,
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
            ),
            Axis::even(-1.0, 1.0, 0.5, ""),
        )
        .line(
            places(&self.frame.curve, self.frame.curve_len),
            colors.accent,
        )
        .spot((turns, times), colors.accent);

        // What goes in stands behind what comes out of it, with room over it for its name and
        // over that for the carrier's.
        let mut spectrum = Graph::new(
            self.theme,
            Axis::hertz(20.0, 20_000.0),
            Axis::named::<&str>(0.0, 1.5, []),
        )
        .rule_up(carrier, self.t(Key::SynthCarrier), colors.text_faint);
        let hears = heard.is_finite() && heard > 0.0;
        let sidebands = ring_mod_sidebands(carrier, heard);
        if hears {
            spectrum = spectrum
                .stems([(heard, 1.0)], 0.0, colors.text_muted)
                .stems([(heard, 1.0 - mix)], 0.0, colors.accent)
                .words((heard, 1.0), 0.5, hertz_text(heard), colors.text_muted);
            // The lower one is named to its left and the upper one to its right, so that they are
            // out of each other's way however close together they are.
            let [lower, upper] = sidebands.map(|hz| (hz, 0.5 * mix));
            spectrum = spectrum.stems([lower, upper], 0.0, colors.accent).words(
                upper,
                0.0,
                hertz_text(upper.0),
                colors.accent_text,
            );
            if room_before(lower.0, heard) {
                spectrum = spectrum.words(lower, 1.0, hertz_text(lower.0), colors.accent_text);
            }
        }
        let [difference, sum] = sidebands.map(|hz| frequency(hz).filter(|_| hears));
        vec![
            self.figures([
                self.figure(Key::SynthCarrier, frequency(carrier), ""),
                self.figure(Key::EffectHeard, frequency(heard), ""),
                self.figure(Key::EffectDifference, difference, ""),
                self.figure(Key::EffectSum, sum, ""),
            ]),
            self.beside([
                self.panel(Key::EffectMultiplier, &[], 11.0, cycle),
                self.panel(
                    Key::EffectSidebands,
                    &[
                        (Key::ResonanceInput, colors.text_muted),
                        (Key::EffectOutput, colors.accent),
                    ],
                    11.0,
                    spectrum,
                ),
            ]),
        ]
    }

    /// The curve of a waveshaper with the part of it in use picked out, and the peak of what is
    /// using it.
    fn shaper(&self) -> (Graph, Option<f32>) {
        let frame = self.frame;
        let colors = self.colors();
        let sides = || Axis::even(-1.0, 1.0, 0.5, "");
        let samples = used(&frame.trace, frame.trace_len);
        let peak = samples
            .iter()
            .map(|sample| sample[0].abs())
            .filter(|sample| sample.is_finite())
            .fold(0.0, f32::max);
        let peak = (peak > 1.0e-4).then_some(peak);
        let reach = peak.unwrap_or(0.0);
        let within = move |(sample, _): &Place| sample.abs() <= reach;
        let curve = || places(&frame.curve, frame.curve_len);
        let graph = Graph::new(self.theme, sides(), sides())
            .square()
            .thin_line([(-1.0, -1.0), (1.0, 1.0)], colors.text_faint)
            .line(
                curve(),
                if peak.is_some() {
                    colors.accent.opacity(0.4)
                } else {
                    colors.accent
                },
            )
            .line(curve().filter(within), colors.accent)
            .dots(
                places(&frame.trace, frame.trace_len),
                1.5,
                colors.text.opacity(0.6),
            );
        (graph, peak)
    }

    /// The harmonics a waveshaper adds, and how much of the sine they come to.
    fn added(&self, peak: Option<f32>) -> (Graph, Option<String>) {
        let colors = self.colors();
        let curve = used(&self.frame.curve, self.frame.curve_len);
        let found = harmonics(curve, peak.unwrap_or(RESTING_PEAK));
        let sine = found[0].max(f32::MIN_POSITIVE);
        let stems = found.iter().enumerate().filter_map(|(index, strength)| {
            let db = 20.0 * (strength / sine).log10();
            (db > HARMONIC_FLOOR_DB).then_some(((index + 1) as f32, db.min(12.0)))
        });
        let (first, rest): (Vec<Place>, Vec<Place>) = stems.partition(|(number, _)| *number < 1.5);
        let numbers = (1..=HARMONICS).map(|number| (number as f32, number.to_string()));
        let graph = Graph::new(
            self.theme,
            Axis::named(0.4, HARMONICS as f32 + 0.6, numbers),
            Axis::even(HARMONIC_FLOOR_DB, 12.0, 12.0, "dB"),
        )
        .stems(first, HARMONIC_FLOOR_DB, colors.text_muted)
        .stems(rest, HARMONIC_FLOOR_DB, colors.accent);
        let share = distorted(&found).map(|share| number(100.0 * share, 1));
        (graph, share)
    }

    pub(super) fn distortion(&self) -> Vec<AnyElement> {
        let (curve, peak) = self.shaper();
        let (added, share) = self.added(peak);
        let heard = peak.and_then(|peak| level(20.0 * peak.log10()));
        vec![
            self.figures([
                self.figure(Key::EffectPeak, heard, "dB"),
                self.figure(Key::EffectAdded, share, "%"),
            ]),
            self.beside([
                self.panel(Key::EffectShaperGraph, &[], 14.0, curve),
                self.panel(Key::EffectHarmonicsGraph, &[], 14.0, added),
            ]),
        ]
    }

    pub(super) fn guitar_amp(&self) -> Vec<AnyElement> {
        let [_, bass, middle, treble, cabinet, ..] = self.frame.values;
        let colors = self.colors();
        let (curve, peak) = self.shaper();
        let (added, share) = self.added(peak);
        let heard = peak.and_then(|peak| level(20.0 * peak.log10()));
        let at = |response: &TelemetryResponse| -> Vec<Place> {
            let points = response.iter().enumerate();
            points
                .map(|(index, db)| (response_hz(index), *db))
                .collect()
        };
        let mut color = Graph::new(
            self.theme,
            Axis::hertz(RESONANCE_LOW_HZ, RESONANCE_HIGH_HZ),
            Axis::even(-36.0, 18.0, 12.0, "dB"),
        );
        // The knobs by themselves, where there is a speaker after them to tell them from. The
        // shelves are the same to a fraction of a decibel at any rate the engine runs at.
        let speaker = cabinet >= 0.5;
        if speaker {
            let knobs = guitar_amp_response_db(bass, middle, treble, 0.0, 48_000.0);
            color = color.thin_line(at(&knobs), colors.text_muted);
        }
        color = color
            .area(at(&self.frame.response), 0.0, colors.accent.opacity(0.12))
            .line(at(&self.frame.response), colors.accent);
        let names = [
            (Key::EffectToneKnobs, colors.text_muted),
            (Key::EffectWholeAmp, colors.accent),
        ];
        vec![
            self.figures([
                self.figure(Key::EffectPeak, heard, "dB"),
                self.figure(Key::EffectAdded, share, "%"),
            ]),
            self.beside([
                self.panel(Key::EffectPreampGraph, &[], 13.0, curve),
                self.panel(Key::EffectHarmonicsGraph, &[], 13.0, added),
            ]),
            self.panel(
                Key::EffectToneGraph,
                if speaker { &names } else { &[] },
                9.0,
                color,
            ),
        ]
    }

    pub(super) fn filter(&self) -> Vec<AnyElement> {
        let frame = self.frame;
        let [cutoff, target, _, _, output, ..] = frame.values;
        let colors = self.colors();
        let (low, high) = (-48.0, 24.0);
        let points = used(&frame.curve, frame.curve_len);
        // One of the points of the curve is on the cutoff, so that the marker is on the curve.
        let there = points
            .iter()
            .filter(|[hz, db]| hz.is_finite() && db.is_finite())
            .min_by(|one, other| {
                (one[0] - cutoff)
                    .abs()
                    .total_cmp(&(other[0] - cutoff).abs())
            });
        let moving = (target / cutoff).log2().abs() > 0.02;
        let mut response = Graph::new(
            self.theme,
            Axis::hertz(20.0, 20_000.0),
            Axis::even(low, high, 12.0, "dB"),
        )
        .area(
            places(&frame.curve, frame.curve_len),
            low,
            colors.accent.opacity(0.15),
        )
        .line(places(&frame.curve, frame.curve_len), colors.accent)
        .rule_up(cutoff, hertz_text(cutoff), colors.text_muted);
        if moving {
            response = response.rule_up(target, "", colors.warning);
        }
        if let Some([_, db]) = there {
            response = response.spot((cutoff, *db), colors.accent);
        }
        let reading = |reading| super::history(&frame.trace, frame.trace_len, reading);
        let travelled = self
            .over_time(Axis::hertz(20.0, 20_000.0))
            .thin_line(reading(1), colors.text_muted)
            .line(reading(0), colors.accent);
        let at_cutoff = there.map(|[_, db]| change(db.max(SILENT_DB) - output, 1));
        vec![
            self.figures([
                self.figure(Key::SynthCutoff, frequency(cutoff), ""),
                self.figure(Key::EffectAtCutoff, at_cutoff, "dB"),
            ]),
            self.panel(Key::EffectFilterGraph, &[], 14.0, response),
            self.panel(
                Key::EffectCutoffGraph,
                &[
                    (Key::SynthCutoff, colors.accent),
                    (Key::SynthCutoffSet, colors.text_muted),
                ],
                8.0,
                travelled,
            ),
        ]
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A curve given by what it does to a sample.
    fn curve(shape: impl Fn(f32) -> f32) -> Vec<[f32; 2]> {
        (0..RESONANCE_CURVE)
            .map(|index| {
                let sample = 2.0 * index as f32 / (RESONANCE_CURVE - 1) as f32 - 1.0;
                [sample, shape(sample)]
            })
            .collect()
    }

    #[test]
    fn a_straight_line_adds_nothing_and_a_square_law_adds_the_octave() {
        let plain = harmonics(&curve(|sample| 0.5 * sample), 0.8);
        assert!((plain[0] - 0.4).abs() < 1.0e-4, "{plain:?}");
        assert!(plain[1..].iter().all(|strength| *strength < 1.0e-4));
        assert!(distorted(&plain).unwrap() < 1.0e-3);

        // Half of the square of a sine is a constant, and the other half is the octave above it.
        let octave = harmonics(&curve(|sample| sample + 0.5 * sample * sample), 1.0);
        assert!((octave[0] - 1.0).abs() < 1.0e-3, "{octave:?}");
        assert!((octave[1] - 0.25).abs() < 1.0e-3, "{octave:?}");
        assert!(octave[2..].iter().all(|strength| *strength < 1.0e-3));
        assert!((distorted(&octave).unwrap() - 0.25).abs() < 1.0e-3);
    }

    #[test]
    fn a_sine_clipped_square_has_the_harmonics_of_a_square_wave() {
        // Turned up until it is all but square: every odd harmonic, each as strong as its number
        // says, and none of the even ones.
        let found = harmonics(&curve(|sample| (1_000.0 * sample).clamp(-1.0, 1.0)), 1.0);
        for (index, strength) in found.iter().enumerate() {
            let number = (index + 1) as f32;
            let expected = if index % 2 == 0 {
                4.0 / std::f32::consts::PI / number
            } else {
                0.0
            };
            assert!(
                (strength - expected).abs() < 0.02,
                "harmonic {number} is {strength}, not {expected}"
            );
        }
        // Too quiet to reach the corners of a hard clip, it is not changed at all.
        let clip = curve(|sample| (2.0 * sample).clamp(-1.0, 1.0));
        assert!(distorted(&harmonics(&clip, 0.3)).unwrap() < 1.0e-3);
        assert!(distorted(&harmonics(&clip, 0.9)).unwrap() > 0.1);
    }

    #[test]
    fn a_curve_that_is_not_there_has_no_harmonics() {
        assert_eq!(harmonics(&[], 1.0), [0.0; HARMONICS]);
        assert_eq!(
            harmonics(&curve(|sample| sample), f32::NAN),
            [0.0; HARMONICS]
        );
        assert_eq!(harmonics(&[[0.0, f32::NAN]; 2], 1.0), [0.0; HARMONICS]);
        assert_eq!(distorted(&[0.0; HARMONICS]), None);
        assert_eq!(shaped(&[[0.0, 0.5]], 0.3), 0.5);
        // The curve is asked for its ends as well as for what is between its points.
        let line = curve(|sample| sample);
        for sample in [-1.0, -0.33, 0.0, 0.71, 1.0] {
            assert!((shaped(&line, sample) - sample).abs() < 1.0e-5);
        }
        assert!((shaped(&line, 9.0) - 1.0).abs() < 1.0e-5);
    }

    #[test]
    fn a_name_is_not_written_across_the_line_of_what_was_heard() {
        // Below what was heard there is nothing in its way, however close it is.
        assert!(room_before(110.0, 440.0) && room_before(436.0, 440.0));
        // Above it, only from an octave and a half on.
        assert!(!room_before(444.0, 440.0) && !room_before(1_200.0, 440.0));
        assert!(room_before(2_000.0, 440.0));
        // The lower sideband is never above the upper one, so that is the one to ask about.
        for carrier in [5.0, 200.0, 440.0, 900.0, 5_000.0] {
            let [lower, upper] = ring_mod_sidebands(carrier, 440.0);
            assert!(lower < upper && upper > 440.0);
        }
    }
}
