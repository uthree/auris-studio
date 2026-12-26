//! Extracting an acoustic search query from a monophonic instrument audio file.
//!
//! Decodes up to 30 seconds of a local audio file, segments individual monophonic notes with
//! pitch estimation (falling back to energy segmentation when a sound is inharmonic or outside
//! the tracker's pitch span), aligns each note's onset before the steady pitch begins, and
//! extracts the same 99-feature timbre descriptors used by the library index.

use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use auris_analysis::AnalysisControl;
use auris_analysis::hum::{TranscribeProfile, transcribe_with_profile};
use auris_analysis::pitch::recording_pitch;
use auris_core::AudioBuffer;
use auris_dsp::timbre::{NoteTimbreObservation, measure_note_observation};

use crate::SoundAxes;

/// Maximum duration decoded from a query audio file, in seconds.
pub const MAX_QUERY_SECONDS: f64 = 30.0;

/// Maximum channel count accepted for query audio.
const MAX_CHANNELS: usize = 8;

/// Maximum slice length analyzed for one segmented note, matching the catalog's 1 s capture.
const MAX_NOTE_SECONDS: f64 = 1.0;

/// Minimum note duration kept when longer notes exist, in seconds.
const MIN_NOTE_SECONDS: f64 = 0.045;

/// Maximum number of segmented notes retained in one query.
const MAX_OBSERVATIONS: usize = 32;

/// Maximum duration of the audition preview clip kept for the desktop finder, in seconds.
const MAX_PREVIEW_SECONDS: f64 = 4.0;

/// Acoustic summary extracted from a monophonic instrument recording for similarity ranking.
#[derive(Clone, Debug)]
pub struct AudioTimbreQuery {
    /// Display label for the query (typically the file name).
    pub label: String,
    /// Per-note timbre observations compared against the catalog's pitch/velocity index.
    pub(crate) observations: Vec<NoteTimbreObservation>,
    /// Where the query audio sits on the sound map's fixed axes (0..=1).
    pub axes: SoundAxes,
    /// Median attack time in milliseconds across notes with clear onsets, if observed.
    pub attack_ms: Option<f64>,
    /// Median held sustain level in dB below peak across sufficiently long notes, if observed.
    pub sustain_db: Option<f64>,
    /// Median 0.6 s held power ratio (0..=1), matching `TimbreCharacter::sustain`, if observed.
    pub(crate) sustain_ratio: Option<f64>,
    /// Number of measured notes in this query.
    pub note_count: usize,
    /// Lowest and highest detected MIDI pitch across measured notes, if pitched.
    pub pitch_range: Option<(u8, u8)>,
    /// Duration of audio analyzed, in seconds.
    pub analyzed_seconds: f64,
    /// Level-matched excerpt for auditioning the query audio directly in the finder.
    preview: Option<Arc<AudioBuffer>>,
}

impl AudioTimbreQuery {
    /// Maximum reference size in bytes, also used when staging a picked file.
    pub const MAX_FILE_BYTES: usize = 64 * 1024 * 1024;

    /// Decodes up to [`MAX_QUERY_SECONDS`] of `path` and extracts a monophonic timbre query.
    ///
    /// Runs blocking file I/O and DSP analysis; call from a worker thread, never the UI or audio
    /// thread. `preview_sample_rate` enables a short level-matched preview buffer resampled to the
    /// session's playback rate when supplied.
    pub fn from_file(
        path: &Path,
        preview_sample_rate: Option<f64>,
        cancelled: Option<&AtomicBool>,
    ) -> Result<Self, String> {
        check_cancelled(cancelled)?;
        let metadata = std::fs::metadata(path).map_err(|e| format!("{}: {e}", path.display()))?;
        if !metadata.is_file() {
            return Err("Audio query path must be a regular file".into());
        }
        if metadata.len() > Self::MAX_FILE_BYTES as u64 {
            return Err("Audio query file exceeds 64 MiB".into());
        }
        let decoded = auris_io::decode_audio_prefix(path, MAX_QUERY_SECONDS)
            .map_err(|e| format!("Could not decode query audio: {e}"))?;
        check_cancelled(cancelled)?;
        let label = path
            .file_name()
            .map(|name| name.to_string_lossy().into_owned())
            .filter(|name| !name.is_empty())
            .unwrap_or_else(|| path.display().to_string());
        Self::from_buffer(label, &decoded.buffer, preview_sample_rate, cancelled)
    }

    /// Extracts a monophonic timbre query from an in-memory [`AudioBuffer`].
    pub fn from_buffer(
        label: String,
        audio: &AudioBuffer,
        preview_sample_rate: Option<f64>,
        cancelled: Option<&AtomicBool>,
    ) -> Result<Self, String> {
        check_cancelled(cancelled)?;
        let rate = audio.sample_rate();
        if !rate.is_finite() || !(8_000.0..=192_000.0).contains(&rate) {
            return Err("Audio query requires a sample rate between 8000 and 192000 Hz".into());
        }
        if audio.channel_count() == 0 || audio.channel_count() > MAX_CHANNELS {
            return Err("Audio query accepts 1 to 8 channels".into());
        }
        let max_frames = (rate * MAX_QUERY_SECONDS).round() as usize;
        let frames = audio.frame_count().min(max_frames);
        if frames == 0 {
            return Err("Audio query is empty".into());
        }
        if audio
            .channels()
            .iter()
            .any(|ch| ch[..frames].iter().any(|v| !v.is_finite()))
        {
            return Err("Audio query contains non-finite samples".into());
        }
        let bounded;
        let source = if frames < audio.frame_count() {
            bounded = audio.slice(0, frames);
            &bounded
        } else {
            audio
        };
        if source.peak() < 1e-6 {
            return Err("Audio query is silent".into());
        }

        let analyzed_seconds = frames as f64 / rate;
        let mono = pitch_mono(source);
        check_cancelled(cancelled)?;

        let segments = segment_notes(source, &mono, rate, cancelled)?;
        check_cancelled(cancelled)?;

        let observations = extract_observations(source, &segments, rate, cancelled)?;
        if observations.is_empty() {
            return Err("No measurable instrument note was found in the audio file".into());
        }

        let brightness = weighted_median(
            &observations
                .iter()
                .map(|o| (o.brightness, o.weight))
                .collect::<Vec<_>>(),
        );
        let noise = weighted_median(
            &observations
                .iter()
                .map(|o| (o.noise, o.weight))
                .collect::<Vec<_>>(),
        );

        let mut attacks: Vec<f64> = observations.iter().filter_map(|o| o.attack_ms).collect();
        let attack_ms = median_f64(&mut attacks);
        let attack_axis = attack_ms
            .map(|ms| 1.0 - (ms.max(1.0).log10() / 4.0).clamp(0.0, 1.0))
            .unwrap_or(0.5);

        let mut sustains: Vec<f64> = observations.iter().filter_map(|o| o.sustain_db).collect();
        let sustain_db = median_f64(&mut sustains);
        let mut sustain_ratios: Vec<f64> = observations
            .iter()
            .filter_map(|o| o.sustain_ratio)
            .collect();
        let sustain_ratio = median_f64(&mut sustain_ratios);
        let sustain_axis = sustain_db
            .map(|db| (db / 60.0 + 1.0).clamp(0.0, 1.0))
            .unwrap_or(0.5);

        let axes = SoundAxes {
            brightness: brightness.clamp(0.0, 1.0),
            attack: attack_axis,
            sustain: sustain_axis,
            noise: noise.clamp(0.0, 1.0),
        };

        let mut pitched: Vec<u8> = observations
            .iter()
            .filter_map(|o| {
                let rounded = o.pitch.round();
                (0.0..=127.0).contains(&rounded).then_some(rounded as u8)
            })
            .collect();
        pitched.sort_unstable();
        let pitch_range = pitched.first().copied().zip(pitched.last().copied());

        let preview = preview_sample_rate
            .and_then(|target_rate| build_preview(source, &segments, target_rate));

        Ok(Self {
            label,
            note_count: observations.len(),
            observations,
            axes,
            attack_ms,
            sustain_db,
            sustain_ratio,
            pitch_range,
            analyzed_seconds,
            preview,
        })
    }

    /// The attack axis value (0..=1) when clear onsets were observed, for envelope comparison.
    pub(crate) fn observed_attack_axis(&self) -> Option<f64> {
        self.attack_ms.map(|_| self.axes.attack)
    }

    /// The 0.6 s sustain power ratio (0..=1) when notes were long enough to observe sustain/decay.
    pub(crate) fn observed_sustain_ratio(&self) -> Option<f64> {
        self.sustain_ratio
    }

    /// Short level-matched excerpt of the query audio for direct auditioning in the finder.
    pub fn preview_audio(&self) -> Option<Arc<AudioBuffer>> {
        self.preview.as_ref().map(Arc::clone)
    }

    /// Summary fields returned alongside `search_instruments` results.
    pub(crate) fn summary_value(&self) -> serde_json::Value {
        let mut value = serde_json::json!({
            "label": self.label,
            "notes_measured": self.note_count,
            "analyzed_seconds": (self.analyzed_seconds * 100.0).round() / 100.0,
            "axes": self.axes,
        });
        if let Some((low, high)) = self.pitch_range {
            value["pitch_range"] = serde_json::json!([low, high]);
        }
        if let Some(ms) = self.attack_ms {
            value["attack_ms"] = ms.round().into();
        }
        if let Some(db) = self.sustain_db {
            value["sustain_db"] = ((db * 10.0).round() / 10.0).into();
        }
        value
    }
}

#[derive(Clone, Copy, Debug)]
struct NoteSegment {
    start: usize,
    end: usize,
    pitch: f64,
    clear_onset: bool,
    peak: f64,
}

fn check_cancelled(cancelled: Option<&AtomicBool>) -> Result<(), String> {
    if cancelled.is_some_and(|flag| flag.load(Ordering::Relaxed)) {
        Err("Audio query analysis cancelled".into())
    } else {
        Ok(())
    }
}

/// Mixes channels for monophonic pitch tracking without letting opposite-phase stereo cancel out.
fn pitch_mono(audio: &AudioBuffer) -> Vec<f32> {
    let frames = audio.frame_count();
    let channels = audio.channel_count();
    if channels == 1 {
        return audio.channel(0).to_vec();
    }
    let mut sum = vec![0.0f32; frames];
    let inv = 1.0 / channels as f32;
    for ch in audio.channels() {
        for (dst, &src) in sum.iter_mut().zip(ch) {
            *dst += src * inv;
        }
    }
    let sum_energy: f64 = sum.iter().map(|&v| f64::from(v).powi(2)).sum();
    let (best_ch, best_energy) = audio
        .channels()
        .iter()
        .enumerate()
        .map(|(idx, ch)| (idx, ch.iter().map(|&v| f64::from(v).powi(2)).sum::<f64>()))
        .max_by(|a, b| a.1.total_cmp(&b.1))
        .unwrap_or((0, 0.0));
    if sum_energy < best_energy * 0.25 {
        audio.channel(best_ch).to_vec()
    } else {
        sum
    }
}

/// Segments a monophonic performance into note spans with refined onsets and pitch estimates.
fn segment_notes(
    audio: &AudioBuffer,
    mono: &[f32],
    rate: f64,
    cancelled: Option<&AtomicBool>,
) -> Result<Vec<NoteSegment>, String> {
    let control = AnalysisControl::default();
    if cancelled.is_some_and(|flag| flag.load(Ordering::Relaxed)) {
        control.cancel();
    }
    let transcribed = transcribe_with_profile(mono, rate, TranscribeProfile::Instrument, &control)
        .map_err(|e| format!("Could not segment query audio: {e}"))?;
    check_cancelled(cancelled)?;

    let frames = audio.frame_count();
    let mut raw_spans: Vec<(usize, usize, f64)> = transcribed
        .into_iter()
        .filter_map(|note| {
            let start = ((note.start * rate).round() as usize).min(frames);
            let end = ((note.end * rate).round() as usize).min(frames);
            (end > start).then_some((start, end, f64::from(note.pitch)))
        })
        .collect();

    if raw_spans.is_empty() {
        raw_spans = energy_fallback_segments(audio, mono, rate);
    }
    if raw_spans.is_empty() {
        return Ok(Vec::new());
    }

    // Refine each onset around the note's initial rise: walk backward on a 14 ms smoothed
    // power envelope (wide enough to smooth low-pitch waveform ripple down to ~70 Hz) from the
    // note's early peak to the valley or -40 dB floor, then snap forward past silence on the
    // 2 ms raw power grid.
    let win = (rate * 0.002).round().max(1.0) as usize;
    let power_2ms = frame_power_windows(audio, win);
    let smooth_power = smooth_power_windows(&power_2ms, 7);
    let max_lookback = (rate * 0.045).round() as usize;
    let min_gap_for_clear = (rate * 0.025).round() as usize;

    let mut segments = Vec::with_capacity(raw_spans.len());
    let mut prev_end = 0usize;
    for (idx, &(start, end, pitch)) in raw_spans.iter().enumerate() {
        let lookback_floor = if idx == 0 { 0 } else { prev_end.min(start) };
        let search_from = start.saturating_sub(max_lookback).max(lookback_floor);
        let peak_window_end = (start + (rate * 0.22).round() as usize).min(end);
        let (refined_start, pre_min_ratio) = refine_onset(
            &power_2ms,
            &smooth_power,
            win,
            search_from,
            start,
            peak_window_end,
        );
        let gap = refined_start.saturating_sub(prev_end);
        let clear_onset = idx == 0 || gap >= min_gap_for_clear || pre_min_ratio <= 0.1;

        let peak = slice_peak(audio, refined_start, end);
        // Refine fractional pitch when YIN finds a voiced steady region inside the note.
        let refined_pitch = refine_note_pitch(&mono[refined_start..end], rate, pitch);

        segments.push(NoteSegment {
            start: refined_start,
            end,
            pitch: refined_pitch,
            clear_onset,
            peak,
        });
        prev_end = end;
    }

    // Drop quiet ghost notes well below the main instrument level.
    let loudest = segments.iter().map(|s| s.peak).fold(0.0f64, f64::max);
    let min_peak = loudest * 0.04; // about -28 dB
    segments.retain(|s| s.peak >= min_peak);

    // Drop ultra-short transient blips when normal notes exist.
    let min_frames = (rate * MIN_NOTE_SECONDS).round() as usize;
    if segments
        .iter()
        .any(|s| s.end.saturating_sub(s.start) >= min_frames)
    {
        segments.retain(|s| s.end.saturating_sub(s.start) >= min_frames);
    }

    Ok(segments)
}

/// Fallback segmentation for recordings where YIN finds no voiced runs (for example inharmonic
/// bells, noisy synths, or bass notes below the tracker's cutoff).
fn energy_fallback_segments(
    audio: &AudioBuffer,
    mono: &[f32],
    rate: f64,
) -> Vec<(usize, usize, f64)> {
    let win = (rate * 0.01).round().max(1.0) as usize;
    let powers = frame_power_windows(audio, win);
    let peak = powers.iter().copied().fold(0.0f64, f64::max);
    if peak <= 1e-12 {
        return Vec::new();
    }
    let active_threshold = peak * 10.0f64.powf(-3.5); // -35 dB
    let frames = audio.frame_count();
    let mut raw = Vec::new();
    let mut start_win: Option<usize> = None;
    let mut quiet_run = 0usize;
    let mut note_peak = 0.0f64;
    let mut trough = f64::MAX;
    let mut trough_win = 0usize;

    for (w, &p) in powers.iter().enumerate() {
        if let Some(s) = start_win {
            if p >= active_threshold {
                quiet_run = 0;
                // Re-strike detection: dipped 12 dB below peak, then climbed 10 dB back up.
                if note_peak > 0.0 && trough <= note_peak * 0.063 && p >= trough * 10.0 {
                    let split = trough_win.max(s + 1);
                    raw.push((s * win, (split * win).min(frames)));
                    start_win = Some(split);
                    note_peak = p;
                    trough = p;
                    trough_win = w;
                } else {
                    if p > note_peak {
                        note_peak = p;
                        trough = p;
                        trough_win = w;
                    } else if p < trough {
                        trough = p;
                        trough_win = w;
                    }
                }
            } else {
                quiet_run += 1;
                if quiet_run >= 4 {
                    let end_win = w.saturating_sub(quiet_run - 1);
                    if end_win > s {
                        raw.push((s * win, (end_win * win).min(frames)));
                    }
                    start_win = None;
                    quiet_run = 0;
                }
            }
        } else if p >= active_threshold {
            start_win = Some(w);
            quiet_run = 0;
            note_peak = p;
            trough = p;
            trough_win = w;
        }
    }
    if let Some(s) = start_win {
        raw.push((s * win, frames));
    }

    if raw.is_empty() {
        raw.push((0, frames));
    }

    raw.into_iter()
        .take(16)
        .map(|(s, e)| {
            let pitch = recording_pitch(&mono[s..e], rate);
            let midi = pitch
                .hz
                .or(pitch.best_hz)
                .map(|hz| 69.0 + 12.0 * (f64::from(hz) / 440.0).log2())
                .filter(|m| m.is_finite() && (12.0..=115.0).contains(m))
                .unwrap_or(60.0);
            (s, e, midi)
        })
        .collect()
}

fn frame_power_windows(audio: &AudioBuffer, win: usize) -> Vec<f64> {
    let frames = audio.frame_count();
    let count = frames.div_ceil(win);
    let mut powers = vec![0.0; count];
    let channels = audio.channel_count().max(1) as f64;
    for ch in audio.channels() {
        for (i, chunk) in ch.chunks(win).enumerate() {
            powers[i] += chunk.iter().map(|&s| f64::from(s).powi(2)).sum::<f64>()
                / chunk.len() as f64
                / channels;
        }
    }
    powers
}

fn smooth_power_windows(powers: &[f64], width: usize) -> Vec<f64> {
    if powers.is_empty() || width <= 1 {
        return powers.to_vec();
    }
    let half = width / 2;
    let mut out = Vec::with_capacity(powers.len());
    for i in 0..powers.len() {
        let lo = i.saturating_sub(half);
        let hi = (i + half + 1).min(powers.len());
        let sum: f64 = powers[lo..hi].iter().sum();
        out.push(sum / (hi - lo) as f64);
    }
    out
}

/// Locates the note's early peak in `[start, peak_end)` on the smoothed power envelope and walks
/// backward toward `search_from` to find the onset valley or −40 dB rise without crossing into a
/// previous note's release tail or tripping over single-cycle waveform ripple.
///
/// Returns `(refined_start_frame, min_power_before_peak / note_peak_power)`.
fn refine_onset(
    raw_powers: &[f64],
    smooth_powers: &[f64],
    win: usize,
    search_from: usize,
    start: usize,
    peak_end: usize,
) -> (usize, f64) {
    let len = smooth_powers.len();
    if len == 0 {
        return (start, 0.0);
    }
    let w_from = (search_from / win).min(len - 1);
    let w_start = (start / win).min(len - 1);
    let w_peak_end = (peak_end / win).max(w_start + 1).min(len);
    let (w_peak, note_peak) = smooth_powers[w_start..w_peak_end]
        .iter()
        .copied()
        .enumerate()
        .fold((w_start, 0.0f64), |(best_w, best_p), (offset, p)| {
            if p > best_p {
                (w_start + offset, p)
            } else {
                (best_w, best_p)
            }
        });
    if note_peak <= 1e-14 || w_peak <= w_from {
        return (start, 0.0);
    }
    // Start walking backward from the first window reaching near the early peak (-2 dB), so a
    // late secondary peak (vibrato/resonance) does not hide an immediate attack.
    let near_peak = note_peak * 0.63;
    let w_anchor = (w_start..=w_peak)
        .find(|&w| smooth_powers[w] >= near_peak)
        .unwrap_or(w_peak);

    let floor = note_peak * 1e-4; // -40 dB
    let mut min_w = w_anchor;
    let mut min_p = smooth_powers[w_anchor];
    for w in (w_from..=w_anchor).rev() {
        let p = smooth_powers[w];
        if p <= min_p {
            min_p = p;
            min_w = w;
        } else if min_p < note_peak * 0.25 && p > min_p * 1.8 {
            // Smoothed power is climbing again as we walk backward: we crossed the valley into the
            // preceding note's release tail, so stop at the valley.
            break;
        }
        if p <= floor {
            break;
        }
    }
    // When the valley reaches silence, snap forward on the 2 ms grid to the first active window so
    // sharp attacks are not smeared by the smoothing width; otherwise keep the valley itself so
    // slow bowed attacks are not clipped.
    let onset_w = if min_p <= floor {
        (min_w..=w_anchor)
            .find(|&k| raw_powers[k] >= floor)
            .unwrap_or(min_w)
    } else {
        min_w
    };
    ((onset_w * win).max(search_from), min_p / note_peak)
}

fn refine_note_pitch(mono_note: &[f32], rate: f64, fallback_midi: f64) -> f64 {
    let expected_hz = 440.0 * 2.0f64.powf((fallback_midi - 69.0) / 12.0);
    let pitch = auris_analysis::pitch::note_pitch(mono_note, rate, expected_hz as f32);
    if pitch.voiced >= 0.4
        && let Some(hz) = pitch.hz
    {
        let midi = 69.0 + 12.0 * (f64::from(hz) / 440.0).log2();
        if (midi - fallback_midi).abs() <= 2.0 {
            return midi;
        }
    }
    fallback_midi
}

fn slice_peak(audio: &AudioBuffer, start: usize, end: usize) -> f64 {
    let mut peak = 0.0f64;
    for ch in audio.channels() {
        for &s in &ch[start..end] {
            peak = peak.max(f64::from(s).abs());
        }
    }
    peak
}

/// Converts segmented notes into bounded [`NoteTimbreObservation`] entries, capping at
/// [`MAX_OBSERVATIONS`] while preserving long, clear notes across the recording.
fn extract_observations(
    audio: &AudioBuffer,
    segments: &[NoteSegment],
    rate: f64,
    cancelled: Option<&AtomicBool>,
) -> Result<Vec<NoteTimbreObservation>, String> {
    let selected = select_segments(segments, MAX_OBSERVATIONS);
    let max_note_frames = (rate * MAX_NOTE_SECONDS).round() as usize;
    let mut observations = Vec::with_capacity(selected.len());
    for seg in selected {
        check_cancelled(cancelled)?;
        let len = seg.end.saturating_sub(seg.start).min(max_note_frames);
        if len == 0 {
            continue;
        }
        let slice = audio.slice(seg.start, len);
        if let Ok(Some(obs)) = measure_note_observation(&slice, seg.pitch, seg.clear_onset) {
            observations.push(obs);
        }
    }
    Ok(observations)
}

fn select_segments(segments: &[NoteSegment], limit: usize) -> Vec<NoteSegment> {
    if segments.len() <= limit {
        return segments.to_vec();
    }
    // Score by duration (capped at 0.8 s) and peak loudness, then keep the top candidates in
    // chronological order so both long sustained notes and representative phrases survive.
    let mut indexed: Vec<(usize, f64)> = segments
        .iter()
        .enumerate()
        .map(|(i, s)| {
            let len = s.end.saturating_sub(s.start) as f64;
            let clear = if s.clear_onset { 1.2 } else { 1.0 };
            (i, len.sqrt() * s.peak.sqrt() * clear)
        })
        .collect();
    indexed.sort_by(|a, b| b.1.total_cmp(&a.1).then(a.0.cmp(&b.0)));
    indexed.truncate(limit);
    indexed.sort_by_key(|(i, _)| *i);
    indexed.into_iter().map(|(i, _)| segments[i]).collect()
}

fn build_preview(
    audio: &AudioBuffer,
    segments: &[NoteSegment],
    target_rate: f64,
) -> Option<Arc<AudioBuffer>> {
    if !target_rate.is_finite() || target_rate <= 0.0 {
        return None;
    }
    let start = segments.first().map_or(0, |s| s.start);
    let max_frames = (audio.sample_rate() * MAX_PREVIEW_SECONDS).round() as usize;
    let len = audio.frame_count().saturating_sub(start).min(max_frames);
    if len == 0 {
        return None;
    }
    let mut excerpt = audio.slice(start, len);
    if (excerpt.sample_rate() - target_rate).abs() > 1.0 {
        excerpt = auris_io::resample_buffer(&excerpt, target_rate).ok()?;
    }
    // Convert to stereo for consistent output preview routing.
    let mut stereo = if excerpt.channel_count() == 2 {
        excerpt
    } else {
        let mut out = AudioBuffer::stereo(excerpt.frame_count(), excerpt.sample_rate());
        if excerpt.channel_count() == 1 {
            out.channel_mut(0).copy_from_slice(excerpt.channel(0));
            out.channel_mut(1).copy_from_slice(excerpt.channel(0));
        } else {
            out.channel_mut(0).copy_from_slice(excerpt.channel(0));
            out.channel_mut(1).copy_from_slice(excerpt.channel(1));
        }
        out
    };
    stereo.sanitize();
    if stereo.peak() <= 1e-8 {
        return None;
    }
    super::timbre::level_match(&mut stereo);
    Some(Arc::new(stereo))
}

fn median_f64(values: &mut [f64]) -> Option<f64> {
    if values.is_empty() {
        return None;
    }
    values.sort_by(f64::total_cmp);
    let mid = values.len() / 2;
    Some(if values.len().is_multiple_of(2) {
        0.5 * (values[mid - 1] + values[mid])
    } else {
        values[mid]
    })
}

fn weighted_median(pairs: &[(f64, f64)]) -> f64 {
    if pairs.is_empty() {
        return 0.5;
    }
    let mut sorted = pairs.to_vec();
    sorted.sort_by(|a, b| a.0.total_cmp(&b.0));
    let total: f64 = sorted.iter().map(|(_, w)| *w).sum();
    if total <= 0.0 {
        return sorted[sorted.len() / 2].0;
    }
    let half = total * 0.5;
    let mut acc = 0.0;
    for (v, w) in sorted {
        acc += w;
        if acc >= half {
            return v;
        }
    }
    pairs.last().map_or(0.5, |(v, _)| *v)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::session::fixtures::session;
    use crate::session::timbre::{TimbreMapControl, TimbreSound};
    use auris_core::plugin::{NoteEvent, PrepareContext, ProcessContext};

    fn render_monophonic_phrase(
        registry: &auris_core::PluginRegistry,
        sound: &TimbreSound,
        notes: &[(u8, f64, f64, f32)],
        total_seconds: f64,
        sample_rate: f64,
    ) -> AudioBuffer {
        const BLOCK: usize = 512;
        let prepare = PrepareContext::new(sample_rate, BLOCK, 2);
        let mut instrument =
            crate::session::sound_search::in_process_instrument(&sound.source, registry, &prepare)
                .unwrap();
        let total_frames = (total_seconds * sample_rate).round() as usize;
        let mut audio = AudioBuffer::stereo(total_frames, sample_rate);
        let mut block = AudioBuffer::stereo(BLOCK, sample_rate);
        let scheduled: Vec<(usize, NoteEvent)> = {
            let mut evs = Vec::new();
            for &(pitch, start_s, dur_s, vel) in notes {
                let on = (start_s * sample_rate).round() as usize;
                let off = ((start_s + dur_s) * sample_rate).round() as usize;
                evs.push((on, NoteEvent::note_on(0, pitch, vel)));
                evs.push((
                    off,
                    NoteEvent::NoteOff {
                        frame: 0,
                        key: pitch,
                    },
                ));
            }
            evs.sort_by_key(|(f, _)| *f);
            evs
        };
        for start in (0..total_frames).step_by(BLOCK) {
            let count = (total_frames - start).min(BLOCK);
            block.set_frame_count(count);
            block.clear();
            let mut events = Vec::new();
            for &(frame, ev) in &scheduled {
                if frame >= start && frame < start + count {
                    let offset = (frame - start) as u32;
                    let ev = match ev {
                        NoteEvent::NoteOn {
                            key,
                            velocity,
                            pitch,
                            ..
                        } => NoteEvent::NoteOn {
                            frame: offset,
                            key,
                            velocity,
                            pitch,
                        },
                        NoteEvent::NoteOff { key, .. } => NoteEvent::NoteOff { frame: offset, key },
                        other => other,
                    };
                    events.push(ev);
                }
            }
            instrument.process(
                &events,
                &mut block,
                &ProcessContext {
                    sample_rate,
                    block_frames: count,
                    playhead_samples: start as u64,
                    bpm: 120.0,
                    is_playing: true,
                    is_offline: true,
                },
            );
            for ch in 0..2 {
                audio.channel_mut(ch)[start..start + count].copy_from_slice(block.channel(ch));
            }
        }
        audio.sanitize();
        audio
    }

    #[test]
    fn monophonic_phrases_retrieve_their_source_instrument_near_the_top() {
        let studio = session();
        let map = studio
            .timbre_map_job(&[])
            .without_plugins()
            .run(&TimbreMapControl::default())
            .unwrap();
        let registry = crate::default_registry(auris_sampler::SoundFontBank::shared());
        let rate = studio.sample_rate();

        // Standard monophonic melody off the exact reference pitches (D4, F#4, A4, G4, E4, C#4).
        let mid_phrase = [
            (62, 0.05, 0.42, 0.72),
            (66, 0.55, 0.38, 0.65),
            (69, 1.00, 0.55, 0.80),
            (67, 1.65, 0.35, 0.60),
            (64, 2.08, 0.48, 0.75),
            (61, 2.65, 0.65, 0.70),
        ];
        // Bass phrase (E2..D3), mostly below C3 (48).
        let bass_phrase = [
            (40, 0.05, 0.45, 0.78),
            (43, 0.55, 0.40, 0.72),
            (45, 1.02, 0.50, 0.80),
            (47, 1.60, 0.42, 0.75),
            (50, 2.10, 0.55, 0.70),
        ];
        // High flute/whistle phrase (G5..D6), above C5 (72).
        let high_phrase = [
            (79, 0.05, 0.42, 0.70),
            (81, 0.52, 0.40, 0.75),
            (83, 0.98, 0.55, 0.78),
            (86, 1.60, 0.60, 0.72),
        ];
        // Short staccato phrase (140 ms notes).
        let staccato_phrase = [
            (60, 0.05, 0.14, 0.80),
            (64, 0.28, 0.14, 0.75),
            (67, 0.50, 0.14, 0.78),
            (71, 0.72, 0.14, 0.72),
            (69, 0.95, 0.14, 0.76),
            (65, 1.18, 0.14, 0.74),
        ];

        type PhraseNote = (u8, f64, f64, f32);
        let cases: &[(&str, &[PhraseNote], f64)] = &[
            ("Physical Piano", &mid_phrase, 3.6),
            ("Tine Piano", &mid_phrase, 3.6),
            ("Physical Harpsichord", &staccato_phrase, 1.8),
            ("Physical Organ", &mid_phrase, 3.6),
            ("Solo Violin", &mid_phrase, 3.6),
            ("Erhu", &mid_phrase, 3.6),
            ("Cello", &bass_phrase, 3.0),
            ("Concert Flute", &high_phrase, 2.5),
            ("Shakuhachi", &mid_phrase, 3.6),
            ("Clarinet", &mid_phrase, 3.6),
            ("Alto Saxophone", &mid_phrase, 3.6),
            ("Trumpet", &mid_phrase, 3.6),
            ("Tuba", &bass_phrase, 3.0),
            ("Physical Guitar", &mid_phrase, 3.6),
            ("Physical Bass", &bass_phrase, 3.0),
            ("Koto", &mid_phrase, 3.6),
            ("Physical Handpan / Handpan", &mid_phrase, 3.6),
            ("FM 2-Op", &mid_phrase, 3.6),
            ("Wavetable Synth", &mid_phrase, 3.6),
            ("Chiptune", &staccato_phrase, 1.8),
            ("Marimba", &staccato_phrase, 1.8),
        ];

        let near_top_limit = (map.sounds.len() / 16).max(5);
        let mut tested = 0usize;
        let mut top1 = 0usize;
        let mut top3 = 0usize;
        let mut near_top = 0usize;
        let mut report = String::new();

        for &(needle, phrase, total) in cases {
            let Some((target_idx, sound)) = map.sounds.iter().enumerate().find(|(_, s)| {
                matches!(
                    s.source,
                    crate::TimbreSource::Builtin(_) | crate::TimbreSource::BuiltinChoice { .. }
                ) && s.name.to_lowercase().contains(&needle.to_lowercase())
            }) else {
                continue;
            };
            tested += 1;
            let audio = render_monophonic_phrase(&registry, sound, phrase, total, rate);
            let query = AudioTimbreQuery::from_buffer(sound.name.clone(), &audio, None, None)
                .expect("monophonic phrase parses");
            let ranked = map.nearest_to_audio(&query).unwrap();
            let rank = ranked
                .iter()
                .position(|(i, _)| *i == target_idx)
                .map(|r| r + 1)
                .unwrap_or(999);
            if rank == 1 {
                top1 += 1;
            }
            if rank <= 3 {
                top3 += 1;
            }
            if rank <= near_top_limit {
                near_top += 1;
            }
            let top3_names: Vec<String> = ranked
                .iter()
                .take(3)
                .map(|(i, d)| format!("{} ({d:.2})", map.sounds[*i].name))
                .collect();
            report.push_str(&format!(
                "  [{needle}] target='{}' notes={} range={:?} -> rank={rank} | top3: {}\n",
                sound.name,
                query.note_count,
                query.pitch_range,
                top3_names.join(", ")
            ));
        }
        assert!(tested >= 8, "expected builtin instruments to be tested");
        assert!(
            top1 * 2 >= tested,
            "expected at least half of queries at rank 1 ({top1}/{tested}):\n{report}"
        );
        assert!(
            top3 * 10 >= tested * 7,
            "expected at least 70% of queries in top 3 ({top3}/{tested}):\n{report}"
        );
        assert!(
            near_top * 10 >= tested * 9,
            "expected at least 90% of queries in top {near_top_limit} ({near_top}/{tested}):\n{report}"
        );
    }

    #[test]
    fn energy_fallback_handles_inharmonic_percussive_notes() {
        let rate = 44_100.0;
        let frames = (rate * 1.2) as usize;
        let mut buf = AudioBuffer::new(1, frames, rate);
        // Two metallic, inharmonic bell-like hits where harmonic YIN may find no voiced run.
        let freqs = [513.0f64, 829.0, 1411.0, 2377.0];
        for start in [(rate * 0.05) as usize, (rate * 0.60) as usize] {
            let len = (rate * 0.45) as usize;
            for i in 0..len {
                let t = i as f64 / rate;
                let env = (-t * 10.0).exp();
                let s: f64 = freqs
                    .iter()
                    .enumerate()
                    .map(|(k, &f)| (std::f64::consts::TAU * f * t).sin() / (k + 1) as f64)
                    .sum();
                buf.channel_mut(0)[start + i] += (s * env * 0.25) as f32;
            }
        }
        let query = AudioTimbreQuery::from_buffer("bell.wav".into(), &buf, Some(rate), None)
            .expect("inharmonic audio falls back cleanly");
        assert!(query.note_count >= 1);
        assert!(query.preview_audio().is_some());
    }

    #[test]
    fn audio_query_is_invariant_to_gain_and_stereo_polarity_and_rejects_silence() {
        let rate = 44_100.0;
        let frames = (rate * 0.8) as usize;
        let mut loud = AudioBuffer::stereo(frames, rate);
        let mut quiet_flipped = AudioBuffer::stereo(frames, rate);
        for i in 0..frames {
            let t = i as f64 / rate;
            let v = (0.5 * (std::f64::consts::TAU * 440.0 * t).sin()
                + 0.2 * (std::f64::consts::TAU * 880.0 * t).sin()) as f32;
            loud.channel_mut(0)[i] = v;
            loud.channel_mut(1)[i] = v;
            quiet_flipped.channel_mut(0)[i] = v * 0.05;
            quiet_flipped.channel_mut(1)[i] = -v * 0.05;
        }
        let a = AudioTimbreQuery::from_buffer("a.wav".into(), &loud, None, None).unwrap();
        let b = AudioTimbreQuery::from_buffer("b.wav".into(), &quiet_flipped, None, None).unwrap();
        assert_eq!(a.pitch_range, b.pitch_range);
        assert!((a.axes.brightness - b.axes.brightness).abs() < 0.02);
        assert!((a.axes.noise - b.axes.noise).abs() < 0.02);

        let silent = AudioBuffer::stereo(frames, rate);
        assert!(AudioTimbreQuery::from_buffer("s.wav".into(), &silent, None, None).is_err());
    }
}
