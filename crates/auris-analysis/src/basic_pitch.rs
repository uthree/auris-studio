//! Polyphonic audio-to-MIDI transcription powered by Spotify's bundled Basic Pitch ONNX model.
//!
//! The model (`models/basic-pitch/nmp.onnx`, ~225 KiB) is licensed under Apache-2.0 by Spotify AB
//! (see `models/basic-pitch/LICENSE` and `models/basic-pitch/NOTICE`). It runs offline via the
//! shared [`auris_onnx::environment`] runtime and handles chords, polyphonic instruments (piano,
//! guitar, synths) and multi-instrument mixes.

use std::sync::{Mutex, OnceLock};

use ort::{
    session::{Session, builder::GraphOptimizationLevel},
    value::Tensor,
};

use crate::transcription::TranscribedNote;
use crate::{AnalysisControl, AnalysisError};

/// Model sample rate expected by Basic Pitch (22,050 Hz mono).
pub const SAMPLE_RATE: f64 = 22_050.0;

/// Hop size in samples between adjacent model output frames.
const FFT_HOP: usize = 256;

/// Window length in seconds for one Basic Pitch forward pass.
const AUDIO_WINDOW_LENGTH: usize = 2;

/// Input sample count per forward pass (`22050 * 2 - 256 = 43844`).
const AUDIO_N_SAMPLES: usize = (SAMPLE_RATE as usize) * AUDIO_WINDOW_LENGTH - FFT_HOP;

/// Output frame rate (`22050 / 256 = 86` frames per second).
const ANNOTATIONS_FPS: usize = (SAMPLE_RATE as usize) / FFT_HOP;

/// Number of output frames per forward pass (`86 * 2 = 172`).
const ANNOT_N_FRAMES: usize = ANNOTATIONS_FPS * AUDIO_WINDOW_LENGTH;

/// Number of piano semitone bins output by the model (MIDI 21 = A0 .. MIDI 108 = C8).
const N_FREQ_BINS: usize = 88;

/// Lowest MIDI pitch represented by bin 0 (A0).
const MIDI_OFFSET: u8 = 21;

/// Highest valid bin index (`87`).
const MAX_FREQ_IDX: usize = N_FREQ_BINS - 1;

/// Number of overlapping output frames between consecutive sliding windows.
const OVERLAPPING_FRAMES: usize = 30;

/// Half-overlap trimmed from each side of a window's output (`15`).
const HALF_OVERLAP: usize = OVERLAPPING_FRAMES / 2;

/// Number of non-overlapping output frames kept per window (`172 - 30 = 142`).
const KEPT_FRAMES_PER_WINDOW: usize = ANNOT_N_FRAMES - OVERLAPPING_FRAMES;

/// Sample overlap between consecutive sliding windows (`30 * 256 = 7680`).
const OVERLAP_SAMPLES: usize = OVERLAPPING_FRAMES * FFT_HOP;

/// Stride in samples between consecutive sliding windows (`43844 - 7680 = 36164`).
const WINDOW_HOP_SAMPLES: usize = AUDIO_N_SAMPLES - OVERLAP_SAMPLES;

/// Consecutive low-energy frames tolerated before ending an active note.
const ENERGY_TOLERANCE: usize = 11;

/// Empirical frame-to-time window alignment constant from Spotify's `note_creation.py`.
const MAGIC_ALIGNMENT_OFFSET: f64 = 0.0018;

/// Embedded Apache-2.0 Basic Pitch ICASSP 2022 ONNX model (~225 KiB).
const MODEL_BYTES: &[u8] = include_bytes!("../models/basic-pitch/nmp.onnx");

/// Input tensor name in `nmp.onnx`.
const INPUT_NAME: &str = "serving_default_input_2:0";

/// Output tensor name for frame-level note activations (`[1, 172, 88]`).
const OUTPUT_NOTE: &str = "StatefulPartitionedCall:1";

/// Output tensor name for onset activations (`[1, 172, 88]`).
const OUTPUT_ONSET: &str = "StatefulPartitionedCall:2";

/// Lazily initialized ONNX session shared across calls in the process.
static SESSION: OnceLock<Mutex<Session>> = OnceLock::new();

/// Decoding thresholds for Basic Pitch polyphonic transcription.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct BasicPitchOptions {
    /// Minimum onset activation peak to start a note (`0.0..=1.0`, default `0.5`).
    pub onset_threshold: f32,
    /// Minimum frame activation to sustain an active note (`0.0..=1.0`, default `0.3`).
    pub frame_threshold: f32,
    /// Minimum note duration in milliseconds (default `127.7`, matching ~11 frames).
    pub min_note_length_ms: f32,
    /// Whether to augment onsets from sharp rises in frame activations (default `true`).
    pub infer_onsets: bool,
    /// Whether to run the melodia fallback pass for notes without clear onsets (default `true`).
    pub melodia_trick: bool,
    /// Optional lowest MIDI pitch to retain (clamped to `21..=108`).
    pub min_midi: Option<u8>,
    /// Optional highest MIDI pitch to retain (clamped to `21..=108`).
    pub max_midi: Option<u8>,
}

impl Default for BasicPitchOptions {
    fn default() -> Self {
        Self {
            onset_threshold: 0.5,
            frame_threshold: 0.3,
            min_note_length_ms: 127.7,
            infer_onsets: true,
            melodia_trick: true,
            min_midi: None,
            max_midi: None,
        }
    }
}

fn open_session() -> Result<&'static Mutex<Session>, AnalysisError> {
    if let Some(session) = SESSION.get() {
        return Ok(session);
    }
    let environment = auris_onnx::environment().map_err(|e| AnalysisError::Model(e.to_string()))?;
    let threads = std::thread::available_parallelism()
        .map(|cores| cores.get().clamp(1, 4))
        .unwrap_or(1);
    let session = Session::builder(&environment)
        .and_then(|b| Ok(b.with_intra_threads(threads)?))
        .and_then(|b| Ok(b.with_optimization_level(GraphOptimizationLevel::Level3)?))
        .and_then(|mut b| b.commit_from_memory(MODEL_BYTES))
        .map_err(|e| AnalysisError::Model(format!("failed to load Basic Pitch ONNX: {e}")))?;
    Ok(SESSION.get_or_init(|| Mutex::new(session)))
}

/// Transcribes mono audio into polyphonic [`TranscribedNote`] events in source seconds.
///
/// For best quality, callers should resample to [`SAMPLE_RATE`] (22,050 Hz) beforehand;
/// if `rate` differs, a linear resampler is used as a fallback.
pub fn transcribe(
    samples: &[f32],
    rate: f64,
    options: BasicPitchOptions,
    control: &AnalysisControl,
) -> Result<Vec<TranscribedNote>, AnalysisError> {
    control.check(0.0)?;
    if !(rate.is_finite() && rate > 0.0) {
        return Err(AnalysisError::Invalid("the sample rate must be positive"));
    }
    if samples.is_empty() {
        return Ok(Vec::new());
    }

    let resampled_storage;
    let audio: &[f32] = if (rate - SAMPLE_RATE).abs() < 1.0 {
        samples
    } else {
        resampled_storage = linear_resample(samples, rate, SAMPLE_RATE);
        &resampled_storage
    };

    let original_len = audio.len();
    if original_len == 0 {
        return Ok(Vec::new());
    }

    // Pad front by half an overlap window (3840 samples) matching Spotify's get_audio_input().
    let front_pad = OVERLAP_SAMPLES / 2;
    let mut padded = Vec::with_capacity(front_pad + original_len);
    padded.resize(front_pad, 0.0f32);
    padded.extend_from_slice(audio);

    let n_windows = padded.len().div_ceil(WINDOW_HOP_SAMPLES);
    let mut all_frames: Vec<f32> =
        Vec::with_capacity(n_windows * KEPT_FRAMES_PER_WINDOW * N_FREQ_BINS);
    let mut all_onsets: Vec<f32> =
        Vec::with_capacity(n_windows * KEPT_FRAMES_PER_WINDOW * N_FREQ_BINS);

    let session_mutex = open_session()?;
    let mut session = session_mutex
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);

    for w_idx in 0..n_windows {
        control.check(w_idx as f32 / n_windows.max(1) as f32 * 0.85)?;
        let start = w_idx * WINDOW_HOP_SAMPLES;
        let mut window = vec![0.0f32; AUDIO_N_SAMPLES];
        let avail = padded.len().saturating_sub(start).min(AUDIO_N_SAMPLES);
        window[..avail].copy_from_slice(&padded[start..start + avail]);

        let tensor = Tensor::from_array(([1usize, AUDIO_N_SAMPLES, 1usize], window))
            .map_err(|e| AnalysisError::Model(format!("basic pitch input tensor: {e}")))?;
        let outputs = session
            .run(ort::inputs![INPUT_NAME => tensor])
            .map_err(|e| AnalysisError::Model(format!("basic pitch inference failed: {e}")))?;

        let (note_shape, note_data) = outputs[OUTPUT_NOTE]
            .try_extract_tensor::<f32>()
            .map_err(|e| AnalysisError::Model(format!("basic pitch note output: {e}")))?;
        let (onset_shape, onset_data) = outputs[OUTPUT_ONSET]
            .try_extract_tensor::<f32>()
            .map_err(|e| AnalysisError::Model(format!("basic pitch onset output: {e}")))?;

        if note_shape.len() != 3
            || note_shape[1] as usize != ANNOT_N_FRAMES
            || note_shape[2] as usize != N_FREQ_BINS
            || onset_shape.len() != 3
            || onset_shape[1] as usize != ANNOT_N_FRAMES
            || onset_shape[2] as usize != N_FREQ_BINS
        {
            return Err(AnalysisError::Model(
                "unexpected Basic Pitch output tensor dimensions".into(),
            ));
        }

        // Trim half the overlap from both ends of this window's 172 frames -> keep 15..157.
        let slice_start = HALF_OVERLAP * N_FREQ_BINS;
        let slice_end = (ANNOT_N_FRAMES - HALF_OVERLAP) * N_FREQ_BINS;
        all_frames.extend_from_slice(&note_data[slice_start..slice_end]);
        all_onsets.extend_from_slice(&onset_data[slice_start..slice_end]);
    }
    drop(session);

    let expected_frames = ((original_len as f64 / WINDOW_HOP_SAMPLES as f64)
        * KEPT_FRAMES_PER_WINDOW as f64) as usize;
    let total_frames = (all_frames.len() / N_FREQ_BINS).min(expected_frames);
    if total_frames < 3 {
        return Ok(Vec::new());
    }
    all_frames.truncate(total_frames * N_FREQ_BINS);
    all_onsets.truncate(total_frames * N_FREQ_BINS);

    control.check(0.9)?;
    let raw_events =
        decode_polyphonic_notes(&mut all_frames, &mut all_onsets, total_frames, options);
    let times = model_frames_to_time(total_frames);
    let duration_sec = original_len as f64 / SAMPLE_RATE;

    let mut notes: Vec<TranscribedNote> = raw_events
        .into_iter()
        .filter_map(|(start_f, end_f, pitch, amp)| {
            let start = times[start_f.min(total_frames - 1)].clamp(0.0, duration_sec);
            let end = times[end_f.min(total_frames - 1)].clamp(start, duration_sec);
            (end > start).then_some(TranscribedNote {
                pitch,
                start,
                end,
                strength: amp.clamp(0.05, 1.0),
            })
        })
        .collect();

    notes.sort_by(|a, b| {
        a.start
            .total_cmp(&b.start)
            .then_with(|| a.pitch.cmp(&b.pitch))
    });
    control.check(1.0)?;
    Ok(notes)
}

fn decode_polyphonic_notes(
    frames: &mut [f32],
    onsets: &mut [f32],
    n_frames: usize,
    options: BasicPitchOptions,
) -> Vec<(usize, usize, u8, f32)> {
    // Apply frequency bounds by zeroing out-of-range semitone bins.
    let min_bin = options
        .min_midi
        .map_or(0, |m| m.saturating_sub(MIDI_OFFSET) as usize)
        .min(N_FREQ_BINS);
    let max_bin = options
        .max_midi
        .map_or(N_FREQ_BINS, |m| {
            (m.saturating_sub(MIDI_OFFSET) as usize + 1).min(N_FREQ_BINS)
        })
        .max(min_bin);

    for t in 0..n_frames {
        let row = t * N_FREQ_BINS;
        for f in 0..min_bin {
            frames[row + f] = 0.0;
            onsets[row + f] = 0.0;
        }
        for f in max_bin..N_FREQ_BINS {
            frames[row + f] = 0.0;
            onsets[row + f] = 0.0;
        }
    }

    // Optionally infer additional onsets from sharp frame activation rises.
    let effective_onsets: Vec<f32> = if options.infer_onsets {
        infer_onsets(onsets, frames, n_frames)
    } else {
        onsets.to_vec()
    };

    let min_note_len =
        ((options.min_note_length_ms / 1000.0) * ANNOTATIONS_FPS as f32).round() as usize;

    // Collect strict local maxima along the time axis >= onset_threshold, walked backwards in time.
    let mut onset_peaks: Vec<(usize, usize)> = Vec::new();
    for t in 1..n_frames.saturating_sub(1) {
        let prev_row = (t - 1) * N_FREQ_BINS;
        let cur_row = t * N_FREQ_BINS;
        let next_row = (t + 1) * N_FREQ_BINS;
        for f in 0..N_FREQ_BINS {
            let v = effective_onsets[cur_row + f];
            if v >= options.onset_threshold
                && v > effective_onsets[prev_row + f]
                && v > effective_onsets[next_row + f]
            {
                onset_peaks.push((t, f));
            }
        }
    }
    onset_peaks.reverse();

    let mut remaining = frames.to_vec();
    let mut events: Vec<(usize, usize, u8, f32)> = Vec::new();

    for (note_start, freq_idx) in onset_peaks {
        if note_start >= n_frames - 1 {
            continue;
        }
        let mut i = note_start + 1;
        let mut k = 0usize;
        while i < n_frames - 1 && k < ENERGY_TOLERANCE {
            if remaining[i * N_FREQ_BINS + freq_idx] < options.frame_threshold {
                k += 1;
            } else {
                k = 0;
            }
            i += 1;
        }
        i = i.saturating_sub(k);

        if i <= note_start + min_note_len {
            continue;
        }

        clear_band(&mut remaining, note_start, i, freq_idx);
        let amp = mean_activation(frames, note_start, i, freq_idx);
        events.push((note_start, i, MIDI_OFFSET + freq_idx as u8, amp));
    }

    if options.melodia_trick {
        loop {
            let (best_idx, best_val) = remaining
                .iter()
                .copied()
                .enumerate()
                .max_by(|a, b| a.1.total_cmp(&b.1))
                .unwrap_or((0, 0.0));
            if best_val <= options.frame_threshold {
                break;
            }
            let i_mid = best_idx / N_FREQ_BINS;
            let freq_idx = best_idx % N_FREQ_BINS;
            remaining[best_idx] = 0.0;

            // Forward pass
            let mut i = i_mid + 1;
            let mut k = 0usize;
            while i < n_frames - 1 && k < ENERGY_TOLERANCE {
                if remaining[i * N_FREQ_BINS + freq_idx] < options.frame_threshold {
                    k += 1;
                } else {
                    k = 0;
                }
                clear_frame_band(&mut remaining, i, freq_idx);
                i += 1;
            }
            let i_end = i.saturating_sub(1 + k);

            // Backward pass
            let mut i = i_mid;
            let mut k = 0usize;
            while i > 0 && k < ENERGY_TOLERANCE {
                i -= 1;
                if remaining[i * N_FREQ_BINS + freq_idx] < options.frame_threshold {
                    k += 1;
                } else {
                    k = 0;
                }
                clear_frame_band(&mut remaining, i, freq_idx);
            }
            let i_start = (i + 1 + k).min(i_end);

            if i_end <= i_start + min_note_len {
                continue;
            }

            let amp = mean_activation(frames, i_start, i_end, freq_idx);
            events.push((i_start, i_end, MIDI_OFFSET + freq_idx as u8, amp));
        }
    }

    events
}

fn infer_onsets(onsets: &[f32], frames: &[f32], n_frames: usize) -> Vec<f32> {
    const N_DIFF: usize = 2;
    let mut frame_diff = vec![0.0f32; n_frames * N_FREQ_BINS];
    let mut max_diff = 0.0f32;
    for t in N_DIFF..n_frames {
        let cur = t * N_FREQ_BINS;
        let prev1 = (t - 1) * N_FREQ_BINS;
        let prev2 = (t - 2) * N_FREQ_BINS;
        for f in 0..N_FREQ_BINS {
            let d1 = frames[cur + f] - frames[prev1 + f];
            let d2 = frames[cur + f] - frames[prev2 + f];
            let d = d1.min(d2).max(0.0);
            frame_diff[cur + f] = d;
            max_diff = max_diff.max(d);
        }
    }
    let max_onset = onsets.iter().copied().fold(0.0f32, f32::max);
    let scale = if max_diff > 1e-9 {
        max_onset / max_diff
    } else {
        0.0
    };
    onsets
        .iter()
        .zip(&frame_diff)
        .map(|(&o, &d)| o.max(d * scale))
        .collect()
}

fn clear_frame_band(matrix: &mut [f32], t: usize, freq_idx: usize) {
    let row = t * N_FREQ_BINS;
    matrix[row + freq_idx] = 0.0;
    if freq_idx < MAX_FREQ_IDX {
        matrix[row + freq_idx + 1] = 0.0;
    }
    if freq_idx > 0 {
        matrix[row + freq_idx - 1] = 0.0;
    }
}

fn clear_band(matrix: &mut [f32], start: usize, end: usize, freq_idx: usize) {
    for t in start..end {
        clear_frame_band(matrix, t, freq_idx);
    }
}

fn mean_activation(frames: &[f32], start: usize, end: usize, freq_idx: usize) -> f32 {
    let count = end.saturating_sub(start).max(1);
    let sum: f32 = (start..end)
        .map(|t| frames[t * N_FREQ_BINS + freq_idx])
        .sum();
    sum / count as f32
}

fn model_frames_to_time(n_frames: usize) -> Vec<f64> {
    let hop_sec = FFT_HOP as f64 / SAMPLE_RATE;
    let window_offset = hop_sec
        * (ANNOT_N_FRAMES as f64 - (AUDIO_N_SAMPLES as f64 / FFT_HOP as f64))
        + MAGIC_ALIGNMENT_OFFSET;
    (0..n_frames)
        .map(|idx| {
            let orig = idx as f64 * hop_sec;
            let win_num = (idx / ANNOT_N_FRAMES) as f64;
            (orig - window_offset * win_num).max(0.0)
        })
        .collect()
}

fn linear_resample(samples: &[f32], from_rate: f64, to_rate: f64) -> Vec<f32> {
    let ratio = to_rate / from_rate;
    let out_len = ((samples.len() as f64) * ratio).round() as usize;
    if out_len == 0 {
        return Vec::new();
    }
    let last = samples.len() - 1;
    (0..out_len)
        .map(|i| {
            let pos = i as f64 / ratio;
            let idx = (pos.floor() as usize).min(last);
            let next = (idx + 1).min(last);
            let frac = (pos - idx as f64) as f32;
            samples[idx] * (1.0 - frac) + samples[next] * frac
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::f32::consts::TAU;

    fn midi_hz(pitch: u8) -> f32 {
        440.0 * 2f32.powf((f32::from(pitch) - 69.0) / 12.0)
    }

    fn synth_piano_chord(pitches: &[u8], seconds: f64, rate: f64) -> Vec<f32> {
        let frames = (seconds * rate) as usize;
        (0..frames)
            .map(|i| {
                let t = i as f32 / rate as f32;
                let env = (t / 0.015).min(1.0) * (-t * 1.4).exp();
                pitches
                    .iter()
                    .map(|&p| {
                        let f = midi_hz(p);
                        (1..=5)
                            .map(|h| (TAU * f * h as f32 * t).sin() / (h as f32).powf(1.3))
                            .sum::<f32>()
                            * 0.14
                            * env
                    })
                    .sum()
            })
            .collect()
    }

    #[test]
    fn transcribes_simultaneous_polyphonic_chords_accurately() {
        // Two-hand style progression: C major triad (C4, E4, G4) -> A minor triad (A3, C4, E4, A4).
        let mut audio = vec![0.0f32; (0.2 * SAMPLE_RATE) as usize];
        audio.extend(synth_piano_chord(&[60, 64, 67], 1.0, SAMPLE_RATE));
        audio.extend(synth_piano_chord(&[57, 60, 64, 69], 1.0, SAMPLE_RATE));
        audio.extend(vec![0.0f32; (0.2 * SAMPLE_RATE) as usize]);

        let notes = transcribe(
            &audio,
            SAMPLE_RATE,
            BasicPitchOptions::default(),
            &AnalysisControl::default(),
        )
        .unwrap();

        let first_chord: Vec<u8> = notes
            .iter()
            .filter(|n| n.start < 0.6)
            .map(|n| n.pitch)
            .collect();
        let second_chord: Vec<u8> = notes
            .iter()
            .filter(|n| n.start >= 0.9 && n.start < 1.6)
            .map(|n| n.pitch)
            .collect();

        for expected in [60, 64, 67] {
            assert!(
                first_chord.contains(&expected),
                "missing pitch {expected} in first chord: {notes:?}"
            );
        }
        for expected in [57, 60, 64, 69] {
            assert!(
                second_chord.contains(&expected),
                "missing pitch {expected} in second chord: {notes:?}"
            );
        }
    }
}
