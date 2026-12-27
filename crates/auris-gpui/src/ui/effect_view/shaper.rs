//! The memoryless part of the distortion and amp displays.
use auris_session::{RESONANCE_CURVE, ResonanceFrame, prelude::*};
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Shaper {
    Distortion,
    Amp,
}
impl Shaper {
    pub(crate) fn preview(self, frame: &mut ResonanceFrame, rate: f64, get: impl Fn(&str) -> f32) {
        match self {
            Self::Distortion => distortion_at_rest(frame, get),
            Self::Amp => guitar_amp_at_rest(rate, frame, get),
        }
    }
}
/// Harmonics drawn of what a waveshaper makes of a sine, the first being the sine.
pub(crate) const HARMONICS: usize = 10;
/// The quietest harmonic drawn, against the sine, in decibels.
pub(crate) const HARMONIC_FLOOR_DB: f32 = -72.0;
/// The peak of the sine while there is no signal to take it from: twelve decibels under full
/// scale, which is about where a track sits.
const RESTING_PEAK: f32 = 0.25;

fn distortion_at_rest(frame: &mut ResonanceFrame, get: impl Fn(&str) -> f32) {
    let [drive, mode, bits, output, mix] =
        ["drive_db", "mode", "bits", "output_db", "mix"].map(get);
    frame.curve = distortion_curve(mode, drive, bits, output, mix);
    frame.curve_len = RESONANCE_CURVE;
    frame.values[..5].copy_from_slice(&[drive, mode, bits, output, mix]);
}

fn guitar_amp_at_rest(rate: f64, frame: &mut ResonanceFrame, get: impl Fn(&str) -> f32) {
    let [drive, bass, middle, treble, cabinet, output] = [
        "drive_db",
        "bass_db",
        "mid_db",
        "treble_db",
        "cabinet",
        "output_db",
    ]
    .map(get);
    frame.curve = guitar_amp_curve(drive);
    frame.curve_len = RESONANCE_CURVE;
    frame.response = guitar_amp_response_db(bass, middle, treble, cabinet, rate);
    frame.values[..6].copy_from_slice(&[drive, bass, middle, treble, cabinet, output]);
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

pub(crate) fn peak(samples: &[[f32; 2]]) -> Option<f32> {
    let peak = samples
        .iter()
        .map(|sample| sample[0].abs())
        .filter(|sample| sample.is_finite())
        .fold(0.0, f32::max);
    (peak > 1.0e-4).then_some(peak)
}
pub(crate) fn spectrum(
    curve: &[[f32; 2]],
    peak: Option<f32>,
) -> (impl Iterator<Item = (f32, f32)>, Option<f32>) {
    let found = harmonics(curve, peak.unwrap_or(RESTING_PEAK));
    let sine = found[0].max(f32::MIN_POSITIVE);
    let stems = found
        .into_iter()
        .enumerate()
        .filter_map(move |(index, strength)| {
            let db = 20.0 * (strength / sine).log10();
            (db > HARMONIC_FLOOR_DB).then_some(((index + 1) as f32, db.min(12.0)))
        });

    (stems, distorted(&found))
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn monitor_uses_input_peak_and_skips_silent_or_invalid_samples() {
        assert_eq!(peak(&[[0., 1.], [f32::NAN, 1.]]), None);
        assert_eq!(peak(&[[-0.7, 0.1], [0.2, 1.]]), Some(0.7));
        for kind in [Shaper::Amp, Shaper::Distortion] {
            let mut frame = ResonanceFrame::default();
            kind.preview(&mut frame, 48000., |key| match key {
                "mix" | "cabinet" => 1.,
                "drive_db" => 18.,
                "bits" => 8.,
                _ => 0.,
            });
            let (mut bars, ratio) = spectrum(&frame.curve, None);
            assert_eq!(bars.next(), Some((1., 0.)));
            assert!(ratio.unwrap().is_finite());
        }
    }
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
}
