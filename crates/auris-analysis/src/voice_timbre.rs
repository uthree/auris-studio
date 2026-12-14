//! What a singing voice sounds like, read from a short sung probe.
//!
//! A voice map compares voices, not songs, so every voice sings the same probe: held syllables
//! at a few fixed pitches, each from silence. This module reads that recording and returns two
//! things: a feature vector for similarity and grouping, and three descriptors with fixed
//! scales for the map's axes.
//!
//! * **Features**, per note: the twelve MFCCs above coefficient zero, averaged over the held
//!   part, then spectral tilt, log centroid, YIN aperiodicity and the voiced share. Each note's
//!   features stay in their own place, so a vowel at a pitch is only compared with the same
//!   vowel at the same pitch.
//! * **Brightness** is the spectral tilt: energy from 1 to 5 kHz against energy from 50 Hz to
//!   1 kHz.
//! * **Breathiness** is YIN aperiodicity ([`crate::pitch::NotePitch::aperiodicity`]): how far
//!   each period is from repeating the last.
//! * **Depth** is the vocal-tract scale: the factor by which a voice's vowel envelopes must be
//!   stretched in frequency to fit a fixed reference (`template`). Formants scale with the
//!   length of the tract, so a long tract (a deep voice) reads below 1 and a short one above.
//!   The envelope is read from the harmonics themselves, which a sung note samples finely
//!   enough only low in the range, so it is read from notes below E4.
//!
//! How the pitch wobbles is deliberately *not* a feature. Measured on seventeen VOICEVOX 0.26.2
//! styles, vibrato and drift put a character's styles together no more often than chance,
//! since those styles share one pitch model, and two probes of the same style differed in them
//! by more than two different styles did. It describes the pitch predictor, not the voice.
//!
//! Everything is relative to the note's own level, so a voice's loudness does not move it.

use realfft::RealFftPlanner;

#[path = "voice_timbre/template.rs"]
mod template;

/// The five vowels of the probe, in the order of the reference envelope's rows.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Vowel {
    /// あ
    A,
    /// い
    I,
    /// う
    U,
    /// え
    E,
    /// お
    O,
}

impl Vowel {
    fn row(self) -> usize {
        self as usize
    }
}

/// One note of the probe, as it was written.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ProbeNote {
    /// The written MIDI pitch.
    pub pitch: u8,
    /// The vowel held, for the notes that hold one of the five plainly.
    pub vowel: Option<Vowel>,
    /// Where the note starts, in seconds from the start of the recording.
    pub from: f64,
    /// Where it ends.
    pub to: f64,
}

/// What a voice's probe measured.
#[derive(Clone, Debug, PartialEq)]
pub struct VoiceDescriptors {
    /// [`FEATURES_PER_NOTE`] values per probe note, in note order.
    pub features: Vec<f64>,
    /// Mean spectral tilt over the vowel notes, in dB: 1–5 kHz against 50 Hz–1 kHz.
    pub tilt_db: f64,
    /// Mean YIN aperiodicity over the vowel notes, 0 (clean) to 1 (noise).
    pub aperiodicity: f64,
    /// The vocal-tract scale against the reference: below 1 is a longer tract than its middle.
    pub tract_scale: f64,
}

/// Where a voice sits on the map, every axis from −1 to +1 on a fixed scale.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct VoiceAxes {
    /// −1 dark, +1 bright.
    pub brightness: f64,
    /// −1 clean, +1 breathy.
    pub breathiness: f64,
    /// −1 a light, short tract (a child's voice), +1 a deep, long one.
    pub depth: f64,
}

/// Values per probe note in [`VoiceDescriptors::features`].
pub const FEATURES_PER_NOTE: usize = 16;
/// Skipped at the start of each note: the onset and the consonant.
const ONSET_SKIP: f64 = 0.18;
/// Skipped at the end of each note: the release.
const RELEASE_SKIP: f64 = 0.05;
/// The highest written pitch whose harmonics sample a vowel's envelope finely enough (D#4).
const ENVELOPE_PITCH_LIMIT: u8 = 63;
/// The envelope grid: [`GRID_POINTS`] log-spaced frequencies over this span, in hertz.
const GRID_SPAN: (f64, f64) = (250.0, 5000.0);
const GRID_POINTS: usize = 160;
/// The part of the grid the stretch is judged over.
const FIT_SPAN: (f64, f64) = (300.0, 4800.0);
/// The stretches tried, as `(lowest, highest, count)`, log-spaced.
const SCALES: (f64, f64, usize) = (0.6, 1.6, 241);

/// Tilt, in dB, that maps to brightness −1 and +1.
const TILT_SCALE: (f64, f64) = (-24.0, 6.0);
/// Aperiodicity, as a natural log, that maps to breathiness −1 and +1.
const APERIODICITY_SCALE: (f64, f64) = (-4.6, -0.6);
/// The natural log of the tract scale that maps to depth +1 (the negation maps to −1).
const DEPTH_LOG_SCALE: f64 = 0.45;

/// Reads a sung probe. `None` when a note is silent or no vowel note is low enough to read an
/// envelope from: a voice that did not sing the probe has nothing to place.
pub fn voice_descriptors(
    samples: &[f32],
    rate: f64,
    notes: &[ProbeNote],
) -> Option<VoiceDescriptors> {
    if rate.is_nan() || rate <= 0.0 || notes.is_empty() {
        return None;
    }
    let length = ((rate * 0.0853).round() as usize)
        .next_power_of_two()
        .max(256);
    let padded = length * 4;
    let mut planner = RealFftPlanner::<f64>::new();
    let fft = planner.plan_fft_forward(padded);
    let window: Vec<f64> = (0..length)
        .map(|i| 0.5 - 0.5 * (std::f64::consts::TAU * i as f64 / length as f64).cos())
        .collect();
    let bin_hz = rate / padded as f64;
    let filters = mel_filters(padded / 2 + 1, bin_hz, rate);
    let mut features = Vec::with_capacity(notes.len() * FEATURES_PER_NOTE);
    let (mut tilts, mut aperiodicities, mut scales) = (Vec::new(), Vec::new(), Vec::new());
    let mut input = fft.make_input_vec();
    let mut output = fft.make_output_vec();
    for note in notes {
        let at = |seconds: f64| ((seconds * rate).max(0.0) as usize).min(samples.len());
        let held = &samples[at(note.from + ONSET_SKIP)..at(note.to - RELEASE_SKIP)];
        if held.len() < length {
            return None;
        }
        let mut power = vec![0.0; padded / 2 + 1];
        let mut logs = vec![0.0; filters.len()];
        let mut frames = 0usize;
        for start in (0..=held.len() - length).step_by(length / 4) {
            input.fill(0.0);
            for (i, slot) in input.iter_mut().take(length).enumerate() {
                *slot = f64::from(held[start + i]) * window[i];
            }
            fft.process(&mut input, &mut output).ok()?;
            let frame: Vec<f64> = output.iter().map(|bin| bin.norm_sqr()).collect();
            let bands: Vec<f64> = filters
                .iter()
                .map(|(first, weights)| {
                    weights
                        .iter()
                        .zip(&frame[*first..])
                        .map(|(w, p)| w * p)
                        .sum::<f64>()
                })
                .collect();
            let total: f64 = bands.iter().sum();
            if total <= 0.0 {
                continue;
            }
            for (log, band) in logs.iter_mut().zip(&bands) {
                *log += (band / total).max(1e-10).ln();
            }
            for (sum, p) in power.iter_mut().zip(&frame) {
                *sum += p;
            }
            frames += 1;
        }
        if frames == 0 {
            return None;
        }
        logs.iter_mut().for_each(|log| *log /= frames as f64);
        let written_hz = 440.0 * 2f64.powf((f64::from(note.pitch) - 69.0) / 12.0);
        let pitch = crate::pitch::note_pitch(held, rate, written_hz as f32);
        let f0 = pitch.hz.or(pitch.best_hz).map_or(written_hz, f64::from);
        let band = |low: f64, high: f64| -> f64 {
            let (a, b) = (
                (low / bin_hz) as usize,
                ((high / bin_hz) as usize).min(power.len()),
            );
            power[a..b].iter().sum()
        };
        let tilt = 10.0 * (band(1000.0, 5000.0).max(1e-30) / band(50.0, 1000.0).max(1e-30)).log10();
        let (weighted, total) = power
            .iter()
            .enumerate()
            .filter(|(i, _)| (100.0..8000.0).contains(&(*i as f64 * bin_hz)))
            .fold((0.0, 0.0), |(w, t), (i, p)| {
                (w + i as f64 * bin_hz * p, t + p)
            });
        if total <= 0.0 {
            return None;
        }
        let n = logs.len() as f64;
        features.extend((1..=12).map(|k| {
            logs.iter()
                .enumerate()
                .map(|(m, log)| {
                    log * (std::f64::consts::PI * k as f64 * (m as f64 + 0.5) / n).cos()
                })
                .sum::<f64>()
                / n.sqrt()
        }));
        features.extend([
            tilt,
            (weighted / total).ln(),
            f64::from(pitch.aperiodicity),
            f64::from(pitch.voiced),
        ]);
        if let Some(vowel) = note.vowel {
            tilts.push(tilt);
            aperiodicities.push(f64::from(pitch.aperiodicity));
            if note.pitch <= ENVELOPE_PITCH_LIMIT {
                let envelope = harmonic_envelope(&power, bin_hz, f0);
                scales.push(tract_scale(&envelope, &template::TEMPLATE[vowel.row()]).ln());
            }
        }
    }
    if scales.is_empty() {
        return None;
    }
    let mean = |values: &[f64]| values.iter().sum::<f64>() / values.len() as f64;
    Some(VoiceDescriptors {
        features,
        tilt_db: mean(&tilts),
        aperiodicity: mean(&aperiodicities),
        tract_scale: median(&mut scales).exp(),
    })
}

impl VoiceAxes {
    /// Places descriptors on the map's fixed scales, clamped to −1..+1.
    pub fn from_descriptors(descriptors: &VoiceDescriptors) -> Self {
        let scale = |value: f64, (low, high): (f64, f64)| {
            (2.0 * (value - low) / (high - low) - 1.0).clamp(-1.0, 1.0)
        };
        Self {
            brightness: scale(descriptors.tilt_db, TILT_SCALE),
            breathiness: scale(descriptors.aperiodicity.max(1e-6).ln(), APERIODICITY_SCALE),
            depth: (-descriptors.tract_scale.ln() / DEPTH_LOG_SCALE).clamp(-1.0, 1.0),
        }
    }
}

/// Triangular filters of 32 mel bands from 40 Hz to the lesser of 10 kHz and Nyquist, each as
/// its first bin and its weights from there.
fn mel_filters(bins: usize, bin_hz: f64, rate: f64) -> Vec<(usize, Vec<f64>)> {
    let mel = |hz: f64| 2595.0 * (1.0 + hz / 700.0).log10();
    let hz = |m: f64| 700.0 * (10f64.powf(m / 2595.0) - 1.0);
    let (low, high) = (mel(40.0), mel((rate / 2.0).min(10_000.0)));
    let edges: Vec<f64> = (0..34)
        .map(|i| hz(low + (high - low) * i as f64 / 33.0))
        .collect();
    edges
        .windows(3)
        .map(|e| {
            let first = ((e[0] / bin_hz).floor() as usize).min(bins);
            let last = ((e[2] / bin_hz).ceil() as usize + 1).min(bins);
            let weights = (first..last)
                .map(|i| {
                    let f = i as f64 * bin_hz;
                    ((f - e[0]) / (e[1] - e[0]))
                        .min((e[2] - f) / (e[2] - e[1]))
                        .max(0.0)
                })
                .collect();
            (first, weights)
        })
        .collect()
}

fn grid(i: usize) -> f64 {
    GRID_SPAN.0 * (GRID_SPAN.1 / GRID_SPAN.0).powf(i as f64 / (GRID_POINTS - 1) as f64)
}

/// The log power of each harmonic of `f0` up to 6 kHz — the peak within three tenths of a
/// harmonic either side — interpolated onto the envelope grid.
fn harmonic_envelope(power: &[f64], bin_hz: f64, f0: f64) -> Vec<f64> {
    let harmonics: Vec<(f64, f64)> = (1..)
        .map(|k| k as f64 * f0)
        .take_while(|h| *h < 6000.0)
        .map(|h| {
            let a = ((h - 0.3 * f0) / bin_hz).ceil().max(0.0) as usize;
            let b = (((h + 0.3 * f0) / bin_hz).floor() as usize + 1).min(power.len());
            let peak = power[a.min(b)..b].iter().copied().fold(0.0, f64::max);
            (h, (peak + 1e-20).ln())
        })
        .collect();
    (0..GRID_POINTS)
        .map(|i| interpolate(&harmonics, grid(i)))
        .collect()
}

/// Piecewise-linear interpolation through `(x, y)` points sorted by `x`, held flat past either
/// end.
fn interpolate(points: &[(f64, f64)], x: f64) -> f64 {
    match points.iter().position(|p| p.0 >= x) {
        None => points.last().map_or(0.0, |p| p.1),
        Some(0) => points[0].1,
        Some(i) => {
            let (a, b) = (points[i - 1], points[i]);
            a.1 + (b.1 - a.1) * (x - a.0) / (b.0 - a.0)
        }
    }
}

/// The stretch `α` that best fits `envelope` at `α·f` to `reference` at `f`, after removing
/// the best line in log frequency, so that level and tilt do not pass for formant position.
fn tract_scale(envelope: &[f64], reference: &[f32]) -> f64 {
    let points: Vec<(f64, f64)> = (0..GRID_POINTS).map(|i| (grid(i), envelope[i])).collect();
    let (lowest, highest, count) = SCALES;
    let mut best = (f64::INFINITY, 1.0);
    for step in 0..count {
        let alpha = lowest * (highest / lowest).powf(step as f64 / (count - 1) as f64);
        let mut rows = Vec::new();
        for (i, &target) in reference.iter().enumerate() {
            let f = grid(i);
            let inside = |hz: f64| hz > FIT_SPAN.0 && hz < FIT_SPAN.1;
            if inside(f) && inside(f * alpha) {
                rows.push((f.ln(), interpolate(&points, f * alpha) - f64::from(target)));
            }
        }
        let error = residual_after_line(&rows);
        if error < best.0 {
            best = (error, alpha);
        }
    }
    best.1
}

/// Mean squared residual of `(x, y)` after the least-squares line.
fn residual_after_line(rows: &[(f64, f64)]) -> f64 {
    let n = rows.len() as f64;
    if n < 3.0 {
        return f64::INFINITY;
    }
    let (mx, my) = rows
        .iter()
        .fold((0.0, 0.0), |(a, b), (x, y)| (a + x / n, b + y / n));
    let (sxy, sxx) = rows.iter().fold((0.0, 0.0), |(a, b), (x, y)| {
        (a + (x - mx) * (y - my), b + (x - mx) * (x - mx))
    });
    let slope = if sxx > 0.0 { sxy / sxx } else { 0.0 };
    rows.iter()
        .map(|(x, y)| (y - my - slope * (x - mx)).powi(2))
        .sum::<f64>()
        / n
}

fn median(values: &mut [f64]) -> f64 {
    values.sort_by(f64::total_cmp);
    let middle = values.len() / 2;
    if values.len().is_multiple_of(2) {
        (values[middle - 1] + values[middle]) / 2.0
    } else {
        values[middle]
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const RATE: f64 = 24_000.0;
    const VOWELS: [(Vowel, [f64; 3]); 5] = [
        (Vowel::A, [850.0, 1300.0, 2900.0]),
        (Vowel::I, [300.0, 2700.0, 3300.0]),
        (Vowel::U, [350.0, 1500.0, 2700.0]),
        (Vowel::E, [500.0, 2300.0, 3000.0]),
        (Vowel::O, [450.0, 850.0, 2900.0]),
    ];

    /// A probe sung by a source-filter vowel: harmonics of the written pitch shaped by three
    /// resonances at `stretch` times the formants, plus `noise` of white noise relative to it.
    fn probe(stretch: f64, noise: f64, gain: f32) -> (Vec<f32>, Vec<ProbeNote>) {
        let mut samples = Vec::new();
        let mut notes = Vec::new();
        let mut seed = 12_345u32;
        for pitch in [55u8, 60, 67] {
            for (vowel, formants) in VOWELS {
                let from = samples.len() as f64 / RATE + 0.2;
                samples.extend(std::iter::repeat_n(0.0, (0.2 * RATE) as usize));
                let f0 = 440.0 * 2f64.powf((f64::from(pitch) - 69.0) / 12.0);
                let harmonics: Vec<(f64, f64)> = (1..)
                    .map(|k| k as f64 * f0)
                    .take_while(|h| *h < 8000.0)
                    .map(|h| {
                        let gain: f64 = formants
                            .iter()
                            .map(|f| {
                                let (f, b) = (f * stretch, 100.0);
                                f * f / ((f * f - h * h).powi(2) + (b * h).powi(2)).sqrt()
                            })
                            .product();
                        (h, gain)
                    })
                    .collect();
                let peak: f64 = harmonics.iter().map(|(_, g)| g).sum();
                for n in 0..(0.6 * RATE) as usize {
                    let t = n as f64 / RATE;
                    let voiced: f64 = harmonics
                        .iter()
                        .map(|(h, g)| g * (std::f64::consts::TAU * h * t).sin())
                        .sum::<f64>()
                        / peak;
                    seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                    let white = f64::from(seed >> 8) / f64::from(1u32 << 24) * 2.0 - 1.0;
                    samples.push(gain * (voiced + noise * white) as f32);
                }
                notes.push(ProbeNote {
                    pitch,
                    vowel: Some(vowel),
                    from,
                    to: from + 0.6,
                });
            }
        }
        samples.extend(std::iter::repeat_n(0.0, (0.2 * RATE) as usize));
        (samples, notes)
    }

    fn read(stretch: f64, noise: f64, gain: f32) -> VoiceDescriptors {
        let (samples, notes) = probe(stretch, noise, gain);
        voice_descriptors(&samples, RATE, &notes).expect("a sung probe is read")
    }

    #[test]
    fn level_does_not_move_a_voice() {
        let loud = read(1.0, 0.01, 0.5);
        let quiet = read(1.0, 0.01, 0.005);
        assert!((loud.tilt_db - quiet.tilt_db).abs() < 0.01);
        assert!((loud.tract_scale - quiet.tract_scale).abs() < 1e-6);
        for (a, b) in loud.features.iter().zip(&quiet.features) {
            assert!((a - b).abs() < 1e-3 * a.abs().max(1.0), "{a} vs {b}");
        }
    }

    #[test]
    fn stretched_formants_read_as_a_proportionally_shorter_tract() {
        let reference = read(1.0, 0.01, 0.3).tract_scale;
        for stretch in [0.85, 1.15] {
            let ratio = read(stretch, 0.01, 0.3).tract_scale / reference;
            assert!(
                (ratio / stretch - 1.0).abs() < 0.05,
                "formants ×{stretch} read as ×{ratio:.3}"
            );
        }
        let deep = VoiceAxes::from_descriptors(&read(0.85, 0.01, 0.3));
        let light = VoiceAxes::from_descriptors(&read(1.15, 0.01, 0.3));
        assert!(deep.depth > light.depth + 0.4);
    }

    #[test]
    fn noise_reads_as_breathiness_and_high_formants_as_brightness() {
        let clean = read(1.0, 0.0, 0.3);
        let breathy = read(1.0, 0.6, 0.3);
        assert!(breathy.aperiodicity > clean.aperiodicity * 3.0);
        assert!(
            VoiceAxes::from_descriptors(&breathy).breathiness
                > VoiceAxes::from_descriptors(&clean).breathiness + 0.3
        );
        assert!(read(1.2, 0.0, 0.3).tilt_db > clean.tilt_db);
        assert_eq!(clean.features.len(), 15 * FEATURES_PER_NOTE);
    }

    #[test]
    fn silence_and_a_probe_with_no_low_vowel_are_not_placed() {
        let (samples, notes) = probe(1.0, 0.0, 0.0);
        assert!(voice_descriptors(&samples, RATE, &notes).is_none());
        let (samples, notes) = probe(1.0, 0.0, 0.3);
        let high: Vec<_> = notes.into_iter().filter(|n| n.pitch == 67).collect();
        assert!(voice_descriptors(&samples, RATE, &high).is_none());
        assert!(voice_descriptors(&samples, 0.0, &high).is_none());
    }
}
