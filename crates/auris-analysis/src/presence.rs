//! Whether a written note shows up in a part that plays other notes at the same time.
//!
//! [`crate::pitch`] reads a note played alone, where a frame never has to choose between two
//! pitches. A chord gives it nothing to read: YIN finds one period, and the other notes are lost
//! in it. This module asks the narrower question a chord does allow — *is there energy where this
//! note's harmonics would be?* — and answers it from one spectrum of the stretch where the note
//! should be sounding.
//!
//! A harmonic is only evidence when nothing else written at the same time puts a partial near it.
//! In C–E–G the third harmonic of C is the second of G, so a C that never sounded would still
//! show energy there; that harmonic is left out, and C is judged on its first, second and fourth.
//! A note whose first and second harmonics are both taken — the upper note of an octave, most
//! often — cannot be judged, and [`Window::presence`] says so with `None` rather than guessing:
//! a sound with little above its second harmonic would read as missing on its fifth alone.
//!
//! The level is relative to the window's strongest partial, so the answer does not depend on the
//! instrument's loudness or the fader: a note that sounds sits within a few tens of decibels of
//! its neighbours, and one that does not is down at the window's leakage.

use std::f32::consts::TAU;

use realfft::RealFftPlanner;

/// Harmonics of the note that are looked at.
const HARMONICS: usize = 6;
/// The highest of them that may be the note's only evidence. A sound close to a sine has little
/// above its second harmonic, so a note whose lower harmonics are all hidden is not judged: its
/// fifth would read as missing whether it sounded or not.
const DECISIVE: usize = 2;
/// Partials of the other notes that can hide one of this note's harmonics.
const OTHER_PARTIALS: usize = 12;
/// How far from a harmonic's exact frequency its energy is looked for, in cents: tuning, stretch
/// and a little vibrato.
const BAND_CENTS: f32 = 40.0;
/// Another note's partial nearer than this to a harmonic, in cents, hides it.
const HIDDEN_CENTS: f32 = 100.0;
/// Another partial nearer than this many bin widths past a band's edge leaks into it through the
/// window: a Hann window's sidelobes are about 49 dB down at five widths.
const LEAK_WIDTHS: f32 = 5.0;
/// Below this frequency the spectrum is not read: no partial of a pitched note lives there, and a
/// DC offset would otherwise be the window's strongest "partial".
const LOWEST_HZ: f32 = 25.0;

/// One stretch of a part, transformed once and asked about each note written over it.
#[derive(Clone, Debug)]
pub struct Window {
    /// Power per bin.
    power: Vec<f32>,
    /// Hertz per bin.
    bin_hz: f32,
    /// The width of the window's main lobe's half, in hertz: one over the stretch's length.
    resolution_hz: f32,
    /// The strongest bin at or above [`LOWEST_HZ`].
    strongest: f32,
    /// The highest frequency a bin can stand for.
    nyquist: f32,
}

impl Window {
    /// Transforms `samples`, mono at `rate`. Returns `None` for a stretch too short to resolve
    /// anything, or one with no signal at all.
    pub fn new(samples: &[f32], rate: f64) -> Option<Self> {
        let rate = rate as f32;
        if samples.len() < 64 || rate <= 0.0 {
            return None;
        }
        // Zero-padded to at least twice the stretch, so a partial between two bins is still read
        // near its height.
        let size = (samples.len() * 2).next_power_of_two();
        let length = samples.len();
        let mut input: Vec<f32> = samples
            .iter()
            .enumerate()
            .map(|(index, sample)| {
                sample * (0.5 - 0.5 * (TAU * index as f32 / (length - 1) as f32).cos())
            })
            .collect();
        input.resize(size, 0.0);
        let transform = RealFftPlanner::<f32>::new().plan_fft_forward(size);
        let mut spectrum = transform.make_output_vec();
        transform.process(&mut input, &mut spectrum).ok()?;
        let power: Vec<f32> = spectrum.iter().map(|bin| bin.norm_sqr()).collect();
        let bin_hz = rate / size as f32;
        let first = (LOWEST_HZ / bin_hz).ceil() as usize;
        let strongest = power.iter().skip(first).fold(0.0f32, |a, b| a.max(*b));
        if strongest <= 0.0 || !strongest.is_finite() {
            return None;
        }
        Some(Self {
            power,
            bin_hz,
            resolution_hz: rate / length as f32,
            strongest,
            nyquist: rate / 2.0,
        })
    }

    /// How strongly a note at `hz` shows in the window, given the other notes written over the
    /// same stretch at `others` hertz.
    ///
    /// The level, in dB against the window's strongest partial, of the note's strongest harmonic
    /// that no other note can account for. `None` when its first and second harmonics are both
    /// hidden by other notes' partials or lie past the top of the spectrum: the note cannot be
    /// judged here.
    pub fn presence(&self, hz: f32, others: &[f32]) -> Option<f32> {
        if hz <= 0.0 {
            return None;
        }
        let mut best: Option<f32> = None;
        let mut decisive = false;
        for harmonic in 1..=HARMONICS {
            let target = hz * harmonic as f32;
            let low = target * cents(-BAND_CENTS) - self.resolution_hz;
            let high = target * cents(BAND_CENTS) + self.resolution_hz;
            if high >= self.nyquist * 0.95 {
                break;
            }
            if self.hidden(target, low, high, others) {
                continue;
            }
            decisive |= harmonic <= DECISIVE;
            let from = (low / self.bin_hz).floor().max(0.0) as usize;
            let to = ((high / self.bin_hz).ceil() as usize).min(self.power.len() - 1);
            let level = self.power[from..=to].iter().fold(0.0f32, |a, b| a.max(*b));
            let db = 10.0 * (level.max(1e-30) / self.strongest).log10();
            best = Some(best.map_or(db, |best| best.max(db)));
        }
        best.filter(|_| decisive)
    }

    /// Whether another note puts a partial near enough to the harmonic at `target` hertz, whose
    /// energy is read between `low` and `high`, to account for whatever is found there.
    fn hidden(&self, target: f32, low: f32, high: f32, others: &[f32]) -> bool {
        let leak = LEAK_WIDTHS * self.resolution_hz;
        others.iter().filter(|other| **other > 0.0).any(|other| {
            (1..=OTHER_PARTIALS)
                .map(|partial| other * partial as f32)
                .take_while(|partial| *partial < self.nyquist + leak)
                .any(|partial| {
                    (1200.0 * (partial / target).log2()).abs() < HIDDEN_CENTS
                        || (partial > low - leak && partial < high + leak)
                })
        })
    }
}

/// The frequency ratio of `cents`.
fn cents(cents: f32) -> f32 {
    2f32.powf(cents / 1200.0)
}

#[cfg(test)]
mod tests {
    use super::*;

    const RATE: f64 = 24_000.0;

    fn hertz(pitch: u8) -> f32 {
        440.0 * 2f32.powf((f32::from(pitch) - 69.0) / 12.0)
    }

    /// A bright tone: harmonics falling at 6 dB per octave, like a sawtooth.
    fn tone(pitches: &[(u8, f32)], seconds: f64) -> Vec<f32> {
        let frames = (seconds * RATE) as usize;
        (0..frames)
            .map(|frame| {
                let t = frame as f32 / RATE as f32;
                pitches
                    .iter()
                    .map(|(pitch, gain)| {
                        let f = hertz(*pitch);
                        (1..=20)
                            .filter(|k| f * *k as f32 <= 11_000.0)
                            .map(|k| (TAU * f * k as f32 * t).sin() / k as f32)
                            .sum::<f32>()
                            * gain
                    })
                    .sum()
            })
            .collect()
    }

    #[test]
    fn every_note_of_a_triad_shows_and_a_missing_one_does_not() {
        let triad = [60, 64, 67];
        let sounding = Window::new(&tone(&[(60, 0.3), (64, 0.3), (67, 0.3)], 0.3), RATE).unwrap();
        for pitch in triad {
            let others: Vec<f32> = triad
                .iter()
                .filter(|other| **other != pitch)
                .map(|other| hertz(*other))
                .collect();
            let level = sounding.presence(hertz(pitch), &others).unwrap();
            assert!(level > -10.0, "{pitch} measured {level:.1} dB");
        }
        // The E is written but the instrument dropped it.
        let dropped = Window::new(&tone(&[(60, 0.3), (67, 0.3)], 0.3), RATE).unwrap();
        let level = dropped
            .presence(hertz(64), &[hertz(60), hertz(67)])
            .unwrap();
        assert!(level < -50.0, "the missing E measured {level:.1} dB");
        // The C is missing: its third harmonic is G's second, and is not taken as evidence.
        let dropped = Window::new(&tone(&[(64, 0.3), (67, 0.3)], 0.3), RATE).unwrap();
        let level = dropped
            .presence(hertz(60), &[hertz(64), hertz(67)])
            .unwrap();
        assert!(level < -50.0, "the missing C measured {level:.1} dB");
    }

    #[test]
    fn the_upper_note_of_an_octave_cannot_be_judged() {
        let window = Window::new(&tone(&[(48, 0.5)], 0.3), RATE).unwrap();
        assert_eq!(window.presence(hertz(60), &[hertz(48)]), None);
        // The lower one can: its odd harmonics are its own.
        assert!(window.presence(hertz(48), &[hertz(60)]).unwrap() > -10.0);
    }

    #[test]
    fn a_soft_note_under_loud_ones_still_shows() {
        let window = Window::new(&tone(&[(60, 0.5), (64, 0.02), (67, 0.5)], 0.3), RATE).unwrap();
        let level = window.presence(hertz(64), &[hertz(60), hertz(67)]).unwrap();
        assert!(level > -35.0, "a note 28 dB down measured {level:.1} dB");
    }

    #[test]
    fn silence_and_a_scrap_have_no_window() {
        assert!(Window::new(&[0.0; 4_800], RATE).is_none());
        assert!(Window::new(&[0.5; 10], RATE).is_none());
    }
}
