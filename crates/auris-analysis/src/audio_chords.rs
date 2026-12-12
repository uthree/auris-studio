//! Audio-domain chroma, bass root, chord and key estimation via deterministic STFT DSP.
//!
//! Unlike [`crate::chords::analyze_notes`], which reads symbolic MIDI notes, this module
//! extracts 12-bin pitch-class energy (chroma) and low-register bass dominance directly from
//! mono PCM audio, then scores the same chord vocabulary with Viterbi temporal smoothing and
//! Krumhansl-Schmuckler key profiles.

use std::f32::consts::TAU;

use auris_core::theory::{
    chord::{Chord, Quality},
    pitch::PitchClass,
};
use realfft::RealFftPlanner;
use serde::Serialize;

use crate::chords::{ChordCandidate, ChordReading, ChordState};
use crate::{AnalysisControl, AnalysisError};

/// Highest frequency mapped into the harmonic chroma profile (just above C7).
const CHROMA_MAX_HZ: f32 = 2_150.0;

/// Lowest frequency searched for bass root dominance (just below E1).
const BASS_MIN_HZ: f32 = 40.0;

/// Energy floor below which a window is treated as silent (`NoChord`).
const SILENCE_RMS: f32 = 1e-4;

/// Minimum template similarity required to declare a chord `Recognized` on audio.
const RECOGNIZED_SCORE: f32 = 0.45;

/// Minimum margin between the top two audio chord candidates to avoid `Unknown`.
const RECOGNIZED_MARGIN: f32 = 0.015;

/// Viterbi transition penalty for changing chords between adjacent audio windows.
const TRANSITION_PENALTY: f32 = 0.07;

/// Krumhansl-Schmuckler major key profile (C = index 0).
const MAJOR_PROFILE: [f32; 12] = [
    6.35, 2.23, 3.48, 2.33, 4.38, 4.09, 2.52, 5.19, 2.39, 3.66, 2.29, 2.88,
];

/// Krumhansl-Schmuckler minor key profile (C = index 0).
const MINOR_PROFILE: [f32; 12] = [
    6.33, 2.68, 3.52, 5.38, 2.60, 3.53, 2.54, 4.75, 3.98, 2.69, 3.34, 3.17,
];

const AUDIO_QUALITIES: [Quality; 11] = [
    Quality::Major,
    Quality::Minor,
    Quality::Diminished,
    Quality::Augmented,
    Quality::Sus2,
    Quality::Sus4,
    Quality::Dominant7,
    Quality::Major7,
    Quality::Minor7,
    Quality::HalfDiminished7,
    Quality::Diminished7,
];

/// One estimated musical key ranked by Krumhansl-Schmuckler chroma correlation.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct KeyCandidate {
    /// Key name such as `"E minor"` or `"G major"`.
    pub key: String,
    /// Pearson correlation against the key profile, in `-1.0..=1.0`.
    pub correlation: f32,
}

/// Extracted spectral chroma and bass evidence for one time window of audio.
#[derive(Clone, Debug, PartialEq)]
pub struct AudioChromaWindow {
    /// Normalized 12-bin pitch-class energy (`C = 0 .. B = 11`).
    pub chroma: [f32; 12],
    /// Dominant pitch class in the bass register (`40..175 Hz`), when tonal energy is present.
    pub bass: Option<PitchClass>,
    /// Root-mean-square amplitude of the window.
    pub rms: f32,
}

/// Computes STFT-based chroma and low-register bass dominance for each `[start_sec, end_sec)` window.
pub fn extract_chroma_windows(
    samples: &[f32],
    rate: f64,
    windows: &[(f64, f64)],
    control: &AnalysisControl,
) -> Result<Vec<AudioChromaWindow>, AnalysisError> {
    control.check(0.0)?;
    if !(rate.is_finite() && rate > 0.0) {
        return Err(AnalysisError::Invalid("the sample rate must be positive"));
    }
    if windows.len() > 16_384 {
        return Err(AnalysisError::Invalid(
            "select a shorter range or a coarser chord grid",
        ));
    }
    if samples.is_empty() || windows.is_empty() {
        return Ok(windows
            .iter()
            .map(|_| AudioChromaWindow {
                chroma: [0.0; 12],
                bass: None,
                rms: 0.0,
            })
            .collect());
    }

    // Choose FFT size so bin spacing is <= ~6 Hz (enough to resolve bass semitones cleanly).
    let fft_size: usize = if rate > 16_000.0 { 8192 } else { 4096 };
    let hop = fft_size / 4;
    let bin_hz = rate as f32 / fft_size as f32;

    let hann: Vec<f32> = (0..fft_size)
        .map(|i| 0.5 - 0.5 * (TAU * i as f32 / (fft_size - 1) as f32).cos())
        .collect();

    // Map each MIDI semitone (E1 = 28 .. C7 = 96) to its FFT bin range [lo, hi].
    // Taking the local peak per semitone eliminates the high-frequency bin-density bias
    // that otherwise drowns low roots under upper chord tones.
    const MIDI_LO: usize = 28; // E1 (~41.2 Hz)
    const MIDI_HI: usize = 96; // C7 (~2093 Hz)
    const CHROMA_MIDI_LO: usize = 36; // C2 (~65.4 Hz)
    const BASS_MIDI_HI: usize = 55; // G3 (~196 Hz)
    let bins = fft_size / 2 + 1;
    let mut semitone_bins: Vec<(usize, usize, usize, f32)> = Vec::new(); // (midi, bin_lo, bin_hi, octave_w)
    for midi in MIDI_LO..=MIDI_HI {
        let hz = 440.0 * 2f32.powf((midi as f32 - 69.0) / 12.0);
        if hz < BASS_MIN_HZ || hz > CHROMA_MAX_HZ {
            continue;
        }
        let low_hz = hz * 2f32.powf(-0.42 / 12.0);
        let high_hz = hz * 2f32.powf(0.42 / 12.0);
        // Only include bins whose center frequency actually lies inside this semitone's
        // ±42 cent band; never expand outward with floor/ceil, which bleeds low roots
        // into their neighbouring semitone.
        let mut b_lo = (low_hz / bin_hz).ceil() as usize;
        let mut b_hi = (high_hz / bin_hz).floor() as usize;
        if b_lo > b_hi {
            let nearest = (hz / bin_hz).round() as usize;
            b_lo = nearest;
            b_hi = nearest;
        }
        b_lo = b_lo.clamp(1, bins - 1);
        b_hi = b_hi.clamp(b_lo, bins - 1);
        // Gentle taper above E5 so fundamental chord tones outweigh upper harmonics.
        let octave_w = if midi <= 76 {
            1.0
        } else {
            0.94f32.powi((midi - 76) as i32)
        };
        semitone_bins.push((midi, b_lo, b_hi, octave_w));
    }

    let mut planner = RealFftPlanner::<f32>::new();
    let fft = planner.plan_fft_forward(fft_size);
    let mut scratch = fft.make_scratch_vec();
    let mut input = vec![0.0f32; fft_size];
    let mut spectrum = fft.make_output_vec();

    let mut out = Vec::with_capacity(windows.len());
    let total = windows.len().max(1) as f32;

    for (idx, &(start_sec, end_sec)) in windows.iter().enumerate() {
        if idx % 16 == 0 {
            control.check(idx as f32 / total * 0.7)?;
        }
        let s_from = (start_sec.max(0.0) * rate).floor() as usize;
        let s_to = ((end_sec.max(start_sec) * rate).ceil() as usize).min(samples.len());
        if s_from >= samples.len() || s_to <= s_from {
            out.push(AudioChromaWindow {
                chroma: [0.0; 12],
                bass: None,
                rms: 0.0,
            });
            continue;
        }
        let slice = &samples[s_from..s_to];
        let rms = (slice.iter().map(|&x| x * x).sum::<f32>() / slice.len() as f32).sqrt();
        if rms < SILENCE_RMS {
            out.push(AudioChromaWindow {
                chroma: [0.0; 12],
                bass: None,
                rms,
            });
            continue;
        }

        let mut chroma_acc = [0.0f32; 12];
        let mut bass_acc = [0.0f32; 12];
        let mut frames = 0usize;

        // Walk overlapping STFT frames strictly inside [s_from, s_to) so adjacent
        // windows never bleed chords across bar or beat boundaries.
        let mut pos = s_from;
        loop {
            input.fill(0.0);
            let copy_len = s_to.saturating_sub(pos).min(fft_size);
            if copy_len == 0 {
                break;
            }
            let win_denom = (copy_len.saturating_sub(1)).max(1) as f32;
            for i in 0..copy_len {
                let w = if copy_len == fft_size {
                    hann[i]
                } else {
                    0.5 - 0.5 * (TAU * i as f32 / win_denom).cos()
                };
                input[i] = samples[pos + i] * w;
            }
            fft.process_with_scratch(&mut input, &mut spectrum, &mut scratch)
                .map_err(|_| AnalysisError::Invalid("fft failed"))?;

            let mut frame_chroma = [0.0f32; 12];
            let mut frame_bass = [0.0f32; 12];
            for &(midi, b_lo, b_hi, octave_w) in &semitone_bins {
                let peak = spectrum[b_lo..=b_hi]
                    .iter()
                    .map(|c| c.norm())
                    .fold(0.0f32, f32::max);
                let pc = midi % 12;
                if midi >= CHROMA_MIDI_LO {
                    frame_chroma[pc] += peak * octave_w;
                }
                if midi <= BASS_MIDI_HI {
                    // Lower bass notes get a stronger weight so the true bass root wins
                    // over inner chord voicings in the E2..G3 range.
                    let low_bias = 1.0 + (BASS_MIDI_HI - midi) as f32 * 0.08;
                    frame_bass[pc] = frame_bass[pc].max(peak * low_bias);
                }
            }

            // Subtract lower-quartile floor to suppress broadband noise / percussion.
            let mut sorted = frame_chroma;
            sorted.sort_by(f32::total_cmp);
            let floor = sorted[2];
            for (acc, &v) in chroma_acc.iter_mut().zip(&frame_chroma) {
                *acc += (v - floor).max(0.0);
            }
            for (acc, &v) in bass_acc.iter_mut().zip(&frame_bass) {
                *acc += v;
            }

            frames += 1;
            if pos + fft_size >= s_to {
                break;
            }
            pos += hop;
            if pos >= s_to {
                break;
            }
        }

        let max_c = chroma_acc.iter().copied().fold(0.0f32, f32::max);
        if max_c > 1e-9 {
            for c in &mut chroma_acc {
                *c /= max_c;
            }
        }

        // Dominant bass pitch class when the strongest bass bin stands clearly above the median.
        let bass = if frames > 0 {
            let mut sorted_b = bass_acc;
            sorted_b.sort_by(f32::total_cmp);
            let med_b = sorted_b[5];
            let (best_pc, best_val) = bass_acc
                .iter()
                .copied()
                .enumerate()
                .max_by(|a, b| a.1.total_cmp(&b.1))
                .unwrap_or((0, 0.0));
            if best_val > 1e-4 && best_val > med_b * 1.45 {
                Some(PitchClass::new(best_pc as i32))
            } else {
                None
            }
        } else {
            None
        };

        out.push(AudioChromaWindow {
            chroma: chroma_acc,
            bass,
            rms,
        });
    }

    control.check(0.75)?;
    Ok(out)
}

/// Scores and temporally smooths chord readings from audio chroma windows.
pub fn analyze_chroma_windows(
    windows: &[AudioChromaWindow],
    control: &AnalysisControl,
) -> Result<Vec<ChordReading>, AnalysisError> {
    let readings: Vec<ChordReading> = windows.iter().map(rank_audio_window).collect();
    smooth_audio_readings(readings, control, 0.75, 1.0)
}

/// End-to-end audio chord recognition over mono samples and `[start_sec, end_sec)` windows.
pub fn analyze_audio_chords(
    samples: &[f32],
    rate: f64,
    windows: &[(f64, f64)],
    control: &AnalysisControl,
) -> Result<Vec<ChordReading>, AnalysisError> {
    let chroma = extract_chroma_windows(samples, rate, windows, control)?;
    analyze_chroma_windows(&chroma, control)
}

/// Ranks a single audio chroma window against chord templates with bass root support.
pub fn rank_audio_window(window: &AudioChromaWindow) -> ChordReading {
    let total: f32 = window.chroma.iter().sum();
    if window.rms < SILENCE_RMS || total <= 1e-6 {
        return ChordReading {
            state: ChordState::NoChord,
            candidates: vec![],
            margin: 0.0,
        };
    }

    // L2-normalized chroma for cosine similarity.
    let norm_c = window.chroma.iter().map(|x| x * x).sum::<f32>().sqrt();
    if norm_c <= 1e-6 {
        return ChordReading {
            state: ChordState::NoChord,
            candidates: vec![],
            margin: 0.0,
        };
    }

    let bass_pc = window.bass.map(|p| p.semitones());
    let mut candidates = Vec::with_capacity(12 * AUDIO_QUALITIES.len());

    for root in 0..12 {
        for quality in AUDIO_QUALITIES {
            let intervals = quality.intervals();
            // Harmonic chord template: each chord tone contributes its fundamental (1.0)
            // plus expected 3rd-harmonic (+7 st) overtone bleed (~0.28) so natural triads
            // are not misread as maj7/m7 chords due to the 3rd's fifth harmonic.
            let mut template = [0.0f32; 12];
            for (idx, &iv) in intervals.iter().enumerate() {
                let pc = ((root + iv) % 12) as usize;
                let base_w = match idx {
                    0 => 1.25,
                    1 => 1.05,
                    2 => 0.90,
                    _ => 0.85,
                };
                template[pc] += base_w;
                template[(pc + 7) % 12] += base_w * 0.28;
            }
            let norm_t = template.iter().map(|x| x * x).sum::<f32>().sqrt();
            let dot: f32 = window
                .chroma
                .iter()
                .zip(&template)
                .map(|(a, b)| a * b)
                .sum();
            let cosine = dot / (norm_c * norm_t);

            // Penalty for missing chord tones (especially root, third, or seventh).
            // A 7th must clearly exceed natural 3rd-harmonic bleed (~0.30) to qualify.
            let missing = intervals
                .iter()
                .enumerate()
                .filter(|&(idx, &iv)| {
                    let threshold = if idx >= 3 { 0.35 } else { 0.25 };
                    window.chroma[((root + iv) % 12) as usize] < threshold
                })
                .count() as f32;

            // Mild preference for triads when a 4-note chord scores nearly identically.
            let complexity_penalty = (intervals.len() as f32 - 3.0) * 0.04;

            // Strong bass-root alignment reward (critical for pop/rock/chiptune progressions).
            let bass_bonus = match bass_pc {
                Some(b) if b == root => 0.16,
                Some(b) if intervals.iter().any(|&iv| (root + iv) % 12 == b) => 0.01,
                Some(_) => -0.07,
                None => 0.0,
            };

            let score = (cosine - missing * 0.16 - complexity_penalty + bass_bonus).clamp(0.0, 1.0);
            let chord = Chord::new(PitchClass::new(root), quality);
            candidates.push(ChordCandidate {
                symbol: chord.to_string(),
                score,
            });
        }
    }

    candidates.sort_by(|a, b| {
        b.score
            .total_cmp(&a.score)
            .then_with(|| a.symbol.cmp(&b.symbol))
    });
    candidates.truncate(4);
    let margin = candidates.get(1).map_or(candidates[0].score, |second| {
        candidates[0].score - second.score
    });
    let state = if candidates[0].score < RECOGNIZED_SCORE || margin < RECOGNIZED_MARGIN {
        ChordState::Unknown
    } else {
        ChordState::Recognized
    };

    ChordReading {
        state,
        candidates,
        margin,
    }
}

fn smooth_audio_readings(
    mut readings: Vec<ChordReading>,
    control: &AnalysisControl,
    start: f32,
    finish: f32,
) -> Result<Vec<ChordReading>, AnalysisError> {
    let mut scores: Vec<Vec<f32>> = Vec::with_capacity(readings.len());
    let mut previous: Vec<Vec<usize>> = Vec::with_capacity(readings.len());
    for (i, reading) in readings.iter().enumerate() {
        control.check(start + (finish - start) * i as f32 / readings.len().max(1) as f32)?;
        let mut values = Vec::new();
        let mut links = Vec::new();
        for c in &reading.candidates {
            let best = if i > 0 && !readings[i - 1].candidates.is_empty() {
                readings[i - 1]
                    .candidates
                    .iter()
                    .enumerate()
                    .map(|(j, p)| {
                        (
                            j,
                            scores[i - 1][j]
                                - if p.symbol == c.symbol {
                                    0.0
                                } else {
                                    TRANSITION_PENALTY
                                },
                        )
                    })
                    .max_by(|a, b| a.1.total_cmp(&b.1))
                    .unwrap_or((0, 0.0))
            } else {
                (0, 0.0)
            };
            values.push(best.1 + c.score);
            links.push(best.0);
        }
        scores.push(values);
        previous.push(links);
    }

    let mut next = None;
    for i in (0..readings.len()).rev() {
        if readings[i].candidates.is_empty() {
            next = None;
            continue;
        }
        let index = next.unwrap_or_else(|| {
            scores[i]
                .iter()
                .enumerate()
                .max_by(|a, b| a.1.total_cmp(b.1))
                .map_or(0, |x| x.0)
        });
        next = Some(previous[i][index]);
        let selected = readings[i].candidates.remove(index);
        if selected.score < RECOGNIZED_SCORE {
            readings[i].state = ChordState::Unknown;
        } else {
            readings[i].state = ChordState::Recognized;
        }
        readings[i].candidates.insert(0, selected);
    }
    Ok(readings)
}

/// Estimates the most likely musical keys from aggregate chroma using Krumhansl-Schmuckler profiles.
pub fn estimate_keys_from_chroma(windows: &[AudioChromaWindow], top_n: usize) -> Vec<KeyCandidate> {
    let mut sum = [0.0f32; 12];
    let mut weight_total = 0.0f32;
    for w in windows {
        if w.rms < SILENCE_RMS {
            continue;
        }
        for (dst, &src) in sum.iter_mut().zip(&w.chroma) {
            *dst += src * w.rms;
        }
        // Subtle extra weight for observed bass roots to resolve relative major/minor ties.
        if let Some(b) = w.bass {
            sum[b.semitones().rem_euclid(12) as usize] += 0.22 * w.rms;
        }
        weight_total += w.rms;
    }
    if weight_total <= 1e-9 {
        return Vec::new();
    }

    let mut out = Vec::with_capacity(24);
    for tonic in 0..12 {
        let rotated: [f32; 12] = std::array::from_fn(|i| sum[(tonic + i) % 12]);
        let pc = PitchClass::new(tonic as i32);
        out.push(KeyCandidate {
            key: format!("{pc} major"),
            correlation: pearson(&rotated, &MAJOR_PROFILE),
        });
        out.push(KeyCandidate {
            key: format!("{pc} minor"),
            correlation: pearson(&rotated, &MINOR_PROFILE),
        });
    }
    out.sort_by(|a, b| {
        b.correlation
            .total_cmp(&a.correlation)
            .then_with(|| a.key.cmp(&b.key))
    });
    out.truncate(top_n);
    out
}

/// Returns the strongest pitch class names in a chroma window, ordered by energy.
pub fn top_pitch_classes(chroma: &[f32; 12], count: usize) -> Vec<String> {
    let mut pairs: Vec<(usize, f32)> = chroma
        .iter()
        .copied()
        .enumerate()
        .filter(|&(_, v)| v >= 0.25)
        .collect();
    pairs.sort_by(|a, b| b.1.total_cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
    pairs
        .into_iter()
        .take(count)
        .map(|(pc, _)| PitchClass::new(pc as i32).to_string())
        .collect()
}

fn pearson(a: &[f32; 12], b: &[f32; 12]) -> f32 {
    let mean_a = a.iter().sum::<f32>() / 12.0;
    let mean_b = b.iter().sum::<f32>() / 12.0;
    let mut num = 0.0f32;
    let mut da = 0.0f32;
    let mut db = 0.0f32;
    for (&x, &y) in a.iter().zip(b) {
        let dx = x - mean_a;
        let dy = y - mean_b;
        num += dx * dy;
        da += dx * dx;
        db += dy * dy;
    }
    let denom = (da * db).sqrt();
    if denom <= 1e-9 {
        0.0
    } else {
        (num / denom).clamp(-1.0, 1.0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const RATE: f64 = 24_000.0;

    fn midi_hz(pitch: u8) -> f32 {
        440.0 * 2f32.powf((f32::from(pitch) - 69.0) / 12.0)
    }

    fn synth_chord(pitches: &[u8], seconds: f64) -> Vec<f32> {
        let frames = (seconds * RATE) as usize;
        (0..frames)
            .map(|i| {
                let t = i as f32 / RATE as f32;
                pitches
                    .iter()
                    .map(|&p| {
                        let f = midi_hz(p);
                        // Rich tone with 4 harmonics so octave/fifth overtones are exercised.
                        (1..=4)
                            .map(|h| (TAU * f * h as f32 * t).sin() / (h as f32).powf(1.2))
                            .sum::<f32>()
                            * 0.15
                    })
                    .sum()
            })
            .collect()
    }

    #[test]
    fn recognizes_audio_chord_progression_and_estimates_key() {
        // Em - C - G - D in E minor, 1 second each.
        let mut audio = Vec::new();
        audio.extend(synth_chord(&[40, 52, 55, 59], 1.0)); // Em
        audio.extend(synth_chord(&[36, 48, 52, 55], 1.0)); // C
        audio.extend(synth_chord(&[43, 55, 59, 62], 1.0)); // G
        audio.extend(synth_chord(&[38, 50, 54, 57], 1.0)); // D

        let windows = [(0.0, 1.0), (1.0, 2.0), (2.0, 3.0), (3.0, 4.0)];
        let chroma =
            extract_chroma_windows(&audio, RATE, &windows, &AnalysisControl::default()).unwrap();
        let readings = analyze_chroma_windows(&chroma, &AnalysisControl::default()).unwrap();

        let symbols: Vec<&str> = readings
            .iter()
            .map(|r| r.candidates[0].symbol.as_str())
            .collect();
        assert_eq!(symbols, vec!["Em", "C", "G", "D"]);
        assert!(readings.iter().all(|r| r.state == ChordState::Recognized));

        let keys = estimate_keys_from_chroma(&chroma, 3);
        assert!(
            keys.iter()
                .take(2)
                .any(|k| k.key == "E minor" || k.key == "G major"),
            "unexpected keys: {keys:?}"
        );
    }

    #[test]
    fn recognizes_seventh_chords_when_seventh_is_sounded() {
        let mut audio = Vec::new();
        audio.extend(synth_chord(&[43, 55, 59, 62, 65], 1.0)); // G7
        audio.extend(synth_chord(&[36, 48, 52, 55, 59], 1.0)); // Cmaj7
        let readings = analyze_audio_chords(
            &audio,
            RATE,
            &[(0.0, 1.0), (1.0, 2.0)],
            &AnalysisControl::default(),
        )
        .unwrap();
        let symbols: Vec<&str> = readings
            .iter()
            .map(|r| r.candidates[0].symbol.as_str())
            .collect();
        assert_eq!(symbols, vec!["G7", "Cmaj7"]);
    }

    #[test]
    fn silence_is_reported_as_no_chord() {
        let audio = vec![0.0f32; (RATE * 1.0) as usize];
        let readings = analyze_audio_chords(
            &audio,
            RATE,
            &[(0.0, 0.5), (0.5, 1.0)],
            &AnalysisControl::default(),
        )
        .unwrap();
        assert_eq!(readings[0].state, ChordState::NoChord);
        assert_eq!(readings[1].state, ChordState::NoChord);
    }
}
