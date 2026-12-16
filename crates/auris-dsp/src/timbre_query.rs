//! Comparing a monophonic instrument recording against the library's timbre index.
//!
//! Each catalog sound is measured at six reference conditions — three pitches (C3, C4, C5) at
//! two velocities (0.45, 0.85) — producing 6 × 93 raw descriptors. A recorded performance has
//! arbitrary note pitches, durations, and legato joins, so only the duration-independent subset
//! of each 93-feature block is compared: attack/body MFCCs and onset-relative spectra, aligned
//! to the catalog's pitch blocks by linear interpolation and projected onto the segment between
//! each sound's soft and loud velocities.

use auris_core::AudioBuffer;

use crate::timbre::extract_raw_timbre;

/// Number of raw features emitted by [`crate::timbre::timbre_features`] for one reference note.
pub const NOTE_FEATURE_COUNT: usize = 93;

/// MIDI pitches measured for every catalog sound, in feature-block order.
pub const REFERENCE_PITCHES: [u8; 3] = [48, 60, 72];

/// Normalized velocities measured at each reference pitch, in feature-block order.
pub const REFERENCE_VELOCITIES: [f32; 2] = [0.45, 0.85];

/// Reference note hold duration, matching the catalog's timbre measurements.
const REFERENCE_HOLD_SECONDS: f64 = 0.6;

/// Expected width of one full catalog feature row: 3 pitches × 2 velocities × 93 features.
const CATALOG_ROW_WIDTH: usize =
    REFERENCE_PITCHES.len() * REFERENCE_VELOCITIES.len() * NOTE_FEATURE_COUNT;

/// Window width for smoothed envelope attack/sustain reads, matching `EnvelopeProbe`.
const ENVELOPE_WINDOW_SECONDS: f64 = 0.005;
const ENVELOPE_SMOOTH_WINDOWS: usize = 5;
const ENVELOPE_FLOOR: f64 = 1e-14;

/// Per-dimension mean and standard deviation across a catalog's raw feature matrix.
#[derive(Clone, Debug, PartialEq)]
pub struct TimbreStandardization {
    /// Column means.
    pub mean: Vec<f64>,
    /// Column standard deviations.
    pub sd: Vec<f64>,
}

impl TimbreStandardization {
    /// Fits column means and standard deviations to `rows`.
    pub fn fit(rows: &[Vec<f64>]) -> Result<Self, &'static str> {
        let dims = rows.first().map_or(0, Vec::len);
        if rows.len() > 100_000
            || dims > 2048
            || rows
                .iter()
                .any(|r| r.len() != dims || r.iter().any(|v| !v.is_finite()))
        {
            return Err("invalid or excessive timbre matrix");
        }
        let n = rows.len().max(1) as f64;
        let mut mean = vec![0.0; dims];
        let mut sd = vec![0.0; dims];
        for d in 0..dims {
            let m = rows.iter().map(|r| r[d]).sum::<f64>() / n;
            let s = (rows.iter().map(|r| (r[d] - m).powi(2)).sum::<f64>() / n).sqrt();
            mean[d] = m;
            sd[d] = s;
        }
        Ok(Self { mean, sd })
    }
}

/// Timbre features extracted from one monophonic note of a query audio recording.
#[derive(Clone, Debug, PartialEq)]
pub struct NoteTimbreObservation {
    /// Detected MIDI pitch (fractional semitones).
    pub pitch: f64,
    /// Active duration from onset to note end, in seconds.
    pub duration_seconds: f64,
    /// 93 raw descriptors in the exact layout of [`crate::timbre::timbre_features`].
    pub features: [f64; NOTE_FEATURE_COUNT],
    /// Whether the attack MFCC region (0..100 ms) contained active frames.
    pub has_attack_mfcc: bool,
    /// Whether the body MFCC region (100..600 ms) contained enough steady frames.
    pub has_body_mfcc: bool,
    /// Whether the note lasted long enough for a body spectrum (60..200 ms).
    pub has_body_spectrum: bool,
    /// Whether the note lasted long enough for a tail spectrum (200 ms+).
    pub has_tail_spectrum: bool,
    /// Measured attack time in milliseconds (peak −40 dB to −1 dB) when the onset was clean.
    pub attack_ms: Option<f64>,
    /// Held power ratio (0..=1) around 0.48–0.60 s relative to peak 10 ms power, matching
    /// [`crate::timbre::TimbreCharacter::sustain`], when the note lasted long enough.
    pub sustain_ratio: Option<f64>,
    /// Held level relative to the note's peak (dB, −60..=0) when the note lasted long enough.
    pub sustain_db: Option<f64>,
    /// Fixed-scale brightness descriptor (0..=1), matching `TimbreCharacter::brightness`.
    pub brightness: f64,
    /// Fixed-scale noise descriptor (0..=1), matching `TimbreCharacter::noise`.
    pub noise: f64,
    /// Relative reliability weight of this note in phrase aggregation.
    pub weight: f64,
}

/// Measures one isolated or segmented note from a monophonic recording.
///
/// `pitch` is the detected MIDI pitch in semitones. Set `clear_onset` to `true` when the note
/// starts from silence or a distinct re-strike rather than a legato join, so attack time is only
/// read from genuine attacks. Returns `Ok(None)` when the slice is silent.
pub fn measure_note_observation(
    audio: &AudioBuffer,
    pitch: f64,
    clear_onset: bool,
) -> Result<Option<NoteTimbreObservation>, &'static str> {
    if !pitch.is_finite() {
        return Err("note pitch must be finite");
    }
    let Some(raw) = extract_raw_timbre(audio, REFERENCE_HOLD_SECONDS)? else {
        return Ok(None);
    };
    if raw.features.len() != NOTE_FEATURE_COUNT || raw.features.iter().any(|v| !v.is_finite()) {
        return Err("note timbre features were not finite");
    }
    let mut features = [0.0; NOTE_FEATURE_COUNT];
    features.copy_from_slice(&raw.features);

    let duration_seconds = raw.duration_from_onset;
    let has_attack_mfcc = raw.region_frames[0] >= 1;
    // Require enough held duration so short staccato release tails do not masquerade as steady body.
    let has_body_mfcc = raw.region_frames[1] >= 3 && duration_seconds >= 0.22;
    let has_body_spectrum = duration_seconds >= 0.16;
    let has_tail_spectrum = duration_seconds >= 0.30;

    let (attack_ms, sustain_ratio, sustain_db) =
        measure_note_envelope(audio, raw.onset_seconds, duration_seconds, clear_onset);

    // Brightness comes from the body centroid when available, falling back to the attack centroid
    // on short notes so plucked/staccato phrases still read cleanly.
    let centroid_index = if has_body_spectrum { 81 } else { 75 };
    let centroid = features[centroid_index].exp_m1();
    let brightness = ((centroid.max(100.0) / 100.0).ln() / 80.0f64.ln()).clamp(0.0, 1.0);

    let mut flatness_sum = features[76];
    let mut flatness_count = 1.0;
    if has_body_spectrum {
        flatness_sum += features[82];
        flatness_count += 1.0;
    }
    if has_tail_spectrum {
        flatness_sum += features[88];
        flatness_count += 1.0;
    }
    let noise = (flatness_sum / flatness_count).clamp(0.0, 1.0);

    let weight = duration_seconds.clamp(0.06, 0.8)
        * if has_body_mfcc { 1.0 } else { 0.7 }
        * if clear_onset { 1.0 } else { 0.85 };

    Ok(Some(NoteTimbreObservation {
        pitch,
        duration_seconds,
        features,
        has_attack_mfcc,
        has_body_mfcc,
        has_body_spectrum,
        has_tail_spectrum,
        attack_ms,
        sustain_ratio,
        sustain_db,
        brightness,
        noise,
        weight,
    }))
}

/// Reads attack time (ms), 0.6 s held power ratio (matching `TimbreCharacter::sustain`), and
/// held level in dB below peak from one note buffer.
fn measure_note_envelope(
    audio: &AudioBuffer,
    onset_seconds: f64,
    duration_from_onset: f64,
    clear_onset: bool,
) -> (Option<f64>, Option<f64>, Option<f64>) {
    let rate = audio.sample_rate();
    let window = (rate * ENVELOPE_WINDOW_SECONDS).round().max(1.0) as usize;
    let frames = audio.frame_count();
    let start_frame = ((onset_seconds * rate).floor() as usize).min(frames);
    // Only look back one smoothing window before the measured onset so any preceding silence or
    // tail bleed is not counted as attack time.
    let scan_from = start_frame.saturating_sub(window);
    let active_frames = frames.saturating_sub(scan_from);
    let num_windows = active_frames / window;
    if num_windows < 3 {
        return (None, None, None);
    }

    let mut raw_db = Vec::with_capacity(num_windows);
    let mut raw_power = Vec::with_capacity(num_windows);
    for w in 0..num_windows {
        let from = scan_from + w * window;
        let to = from + window;
        let mut power = 0.0;
        for ch in audio.channels() {
            power += ch[from..to]
                .iter()
                .map(|&s| f64::from(s).powi(2))
                .sum::<f64>();
        }
        power /= window as f64;
        raw_power.push(power);
        raw_db.push(10.0 * power.max(ENVELOPE_FLOOR).log10());
    }
    let levels = median_smooth(&raw_db);

    let Some((peak_at, peak)) = levels
        .iter()
        .copied()
        .enumerate()
        .fold(None, |best, (i, v)| match best {
            Some((_, b)) if b >= v => best,
            _ => Some((i, v)),
        })
    else {
        return (None, None, None);
    };
    if peak <= 10.0 * ENVELOPE_FLOOR.log10() + 1.0 {
        return (None, None, None);
    }

    let attack_ms = if clear_onset {
        let audible = levels
            .iter()
            .position(|&v| v >= peak - 40.0)
            .unwrap_or(0)
            .min(peak_at);
        let reached = levels[audible..=peak_at]
            .iter()
            .position(|&v| v >= peak - 1.0)
            .map_or(peak_at, |offset| audible + offset);
        Some(reached.saturating_sub(audible) as f64 * ENVELOPE_WINDOW_SECONDS * 1000.0)
    } else {
        None
    };

    // Measure sustain on notes lasting at least 400 ms, using the late held slice near 0.45–0.60 s
    // (skipping the final 40 ms so note-off decay is excluded).
    let (sustain_ratio, sustain_db) = if duration_from_onset >= 0.40 {
        let onset_win = start_frame.saturating_sub(scan_from) / window;
        let safe_end_s = (duration_from_onset - 0.04).min(REFERENCE_HOLD_SECONDS);
        let end_win =
            (onset_win + (safe_end_s / ENVELOPE_WINDOW_SECONDS).floor() as usize).min(levels.len());
        let span = end_win.saturating_sub(onset_win);
        if span >= 20 {
            let tail_start = onset_win + span * 4 / 5;
            let tail_end = end_win.max(tail_start + 1);
            let mut db_slice: Vec<f64> = levels[tail_start..tail_end].to_vec();
            db_slice.sort_by(f64::total_cmp);
            let held_db = db_slice[db_slice.len() / 2];
            let peak_power = raw_power[onset_win..end_win]
                .iter()
                .copied()
                .fold(0.0f64, f64::max)
                .max(1e-30);
            let held_power = raw_power[tail_start..tail_end].iter().sum::<f64>()
                / (tail_end - tail_start) as f64;
            let ratio = (held_power / peak_power).clamp(0.0, 1.0);
            (Some(ratio), Some((held_db - peak).clamp(-60.0, 0.0)))
        } else {
            (None, None)
        }
    } else {
        (None, None)
    };

    (attack_ms, sustain_ratio, sustain_db)
}

fn median_smooth(levels: &[f64]) -> Vec<f64> {
    let half = ENVELOPE_SMOOTH_WINDOWS / 2;
    let mut scratch = Vec::with_capacity(ENVELOPE_SMOOTH_WINDOWS);
    (0..levels.len())
        .map(|i| {
            scratch.clear();
            scratch.extend_from_slice(
                &levels[i.saturating_sub(half)..(i + half + 1).min(levels.len())],
            );
            scratch.sort_by(f64::total_cmp);
            scratch[scratch.len() / 2]
        })
        .collect()
}

/// Interpolation weights over `[48 (C3), 60 (C4), 72 (C5)]` for a detected MIDI pitch.
fn pitch_weights(pitch: f64) -> [f64; 3] {
    let low = f64::from(REFERENCE_PITCHES[0]);
    let mid = f64::from(REFERENCE_PITCHES[1]);
    let high = f64::from(REFERENCE_PITCHES[2]);
    if pitch <= low {
        [1.0, 0.0, 0.0]
    } else if pitch <= mid {
        let t = (pitch - low) / (mid - low);
        [1.0 - t, t, 0.0]
    } else if pitch <= high {
        let t = (pitch - mid) / (high - mid);
        [0.0, 1.0 - t, t]
    } else {
        [0.0, 0.0, 1.0]
    }
}

/// Per-feature comparison weights for one query note inside a 93-feature block.
///
/// Release MFCCs (`48..72`) and duration-dependent scalars (`90..93`) are zeroed because a
/// continuous performance note does not share the reference trigger's fixed 600 ms note-off.
fn feature_weights(obs: &NoteTimbreObservation) -> [f64; NOTE_FEATURE_COUNT] {
    let mut w = [0.0; NOTE_FEATURE_COUNT];
    if obs.has_attack_mfcc {
        for k in 0..12 {
            w[k * 2] = 1.0;
            w[k * 2 + 1] = 0.35;
        }
    }
    if obs.has_body_mfcc {
        for k in 0..12 {
            w[24 + k * 2] = 1.5;
            w[24 + k * 2 + 1] = 0.35;
        }
    }
    // Attack spectrum (0..60 ms): [low, body, high, ln1p(centroid), flatness, concentration].
    for slot in &mut w[72..78] {
        *slot = 1.0;
    }
    // Body spectrum (60..200 ms).
    if obs.has_body_spectrum {
        for slot in &mut w[78..84] {
            *slot = 1.25;
        }
    }
    // Tail spectrum (200 ms+).
    if obs.has_tail_spectrum {
        for slot in &mut w[84..90] {
            *slot = 0.8;
        }
    }
    // When a note sits well outside C3..C5, absolute band boundaries shift with pitch; soften
    // the fixed-Hz low/body/high fractions slightly while preserving MFCC shape and flatness.
    let outside_semitones = (f64::from(REFERENCE_PITCHES[0]) - obs.pitch)
        .max(obs.pitch - f64::from(REFERENCE_PITCHES[2]))
        .max(0.0);
    if outside_semitones > 4.0 {
        let dampen = (1.0 - ((outside_semitones - 4.0) / 16.0)).clamp(0.4, 1.0);
        for base in [72usize, 78, 84] {
            w[base] *= dampen;
            w[base + 1] *= dampen;
            w[base + 2] *= dampen;
            w[base + 3] *= dampen;
        }
    }
    w
}

/// Computes an acoustic mismatch distance from `observations` to every catalog sound in
/// `raw_rows`. Smaller is closer; values are relative mismatch, never probabilities.
///
/// `catalog_axes` supplies each sound's `[brightness, attack, sustain, noise]` (0..=1) so
/// observed attack speed and sustain behavior reinforce spectral similarity when available.
pub fn audio_query_distances(
    raw_rows: &[Vec<f64>],
    catalog_axes: &[[f64; 4]],
    observations: &[NoteTimbreObservation],
    query_attack_axis: Option<f64>,
    query_sustain_axis: Option<f64>,
) -> Result<Vec<f64>, &'static str> {
    if raw_rows.is_empty() {
        return Ok(Vec::new());
    }
    if catalog_axes.len() != raw_rows.len() {
        return Err("catalog axes length must match raw feature rows");
    }
    if observations.is_empty() {
        return Err("audio query requires at least one measured note");
    }
    if raw_rows.iter().any(|row| row.len() != CATALOG_ROW_WIDTH) {
        return Err("catalog raw feature rows must match the 6x93 layout");
    }
    let stats = TimbreStandardization::fit(raw_rows)?;

    let sound_count = raw_rows.len();
    let note_count = observations.len();
    // Per-sound list of (note_distance, note_weight) for robust trimmed aggregation.
    let mut per_sound: Vec<Vec<(f64, f64)>> = (0..sound_count)
        .map(|_| Vec::with_capacity(note_count))
        .collect();

    let mut mean_soft = [0.0; NOTE_FEATURE_COUNT];
    let mut sd_soft = [0.0; NOTE_FEATURE_COUNT];
    let mut mean_loud = [0.0; NOTE_FEATURE_COUNT];
    let mut sd_loud = [0.0; NOTE_FEATURE_COUNT];

    for obs in observations {
        let pw = pitch_weights(obs.pitch);
        let fw = feature_weights(obs);
        let weight_sum: f64 = fw.iter().sum();
        if weight_sum <= 0.0 {
            continue;
        }

        // Interpolate catalog mean/sd for the soft (vel 0.45) and loud (vel 0.85) pitch planes.
        for f in 0..NOTE_FEATURE_COUNT {
            if fw[f] == 0.0 {
                continue;
            }
            let mut ms = 0.0;
            let mut ss = 0.0;
            let mut ml = 0.0;
            let mut sl = 0.0;
            for (p, &wp) in pw.iter().enumerate() {
                if wp > 0.0 {
                    let soft_idx = (p * 2) * NOTE_FEATURE_COUNT + f;
                    let loud_idx = (p * 2 + 1) * NOTE_FEATURE_COUNT + f;
                    ms += wp * stats.mean[soft_idx];
                    ss += wp * stats.sd[soft_idx];
                    ml += wp * stats.mean[loud_idx];
                    sl += wp * stats.sd[loud_idx];
                }
            }
            mean_soft[f] = ms;
            sd_soft[f] = ss;
            mean_loud[f] = ml;
            sd_loud[f] = sl;
        }

        for (sound_idx, row) in raw_rows.iter().enumerate() {
            // Interpolate the sound's soft and loud feature vectors at this note's pitch, then
            // find the closest point along the velocity segment [soft, loud].
            let mut u = [0.0; NOTE_FEATURE_COUNT];
            let mut v = [0.0; NOTE_FEATURE_COUNT];
            let mut q = [0.0; NOTE_FEATURE_COUNT];
            let mut dot_qd = 0.0;
            let mut dot_dd = 0.0;

            for f in 0..NOTE_FEATURE_COUNT {
                let w = fw[f];
                if w == 0.0 {
                    continue;
                }
                let mut raw_soft = 0.0;
                let mut raw_loud = 0.0;
                for (p, &wp) in pw.iter().enumerate() {
                    if wp > 0.0 {
                        raw_soft += wp * row[(p * 2) * NOTE_FEATURE_COUNT + f];
                        raw_loud += wp * row[(p * 2 + 1) * NOTE_FEATURE_COUNT + f];
                    }
                }
                // Standardize soft, loud, and query on the shared midpoint scale so the velocity
                // segment lives in one consistent coordinate system.
                let mean_mid = 0.5 * (mean_soft[f] + mean_loud[f]);
                let sd_mid = 0.5 * (sd_soft[f] + sd_loud[f]);
                let (us, vs, qs) = if sd_mid > 1e-7 {
                    (
                        (raw_soft - mean_mid) / sd_mid,
                        (raw_loud - mean_mid) / sd_mid,
                        (obs.features[f] - mean_mid) / sd_mid,
                    )
                } else {
                    (0.0, 0.0, 0.0)
                };
                u[f] = us;
                v[f] = vs;
                q[f] = qs;
                let d = vs - us;
                dot_qd += w * (qs - us) * d;
                dot_dd += w * d * d;
            }

            let t = if dot_dd > 1e-12 {
                (dot_qd / dot_dd).clamp(0.0, 1.0)
            } else {
                0.5
            };
            let mut dist_sq = 0.0;
            for f in 0..NOTE_FEATURE_COUNT {
                let w = fw[f];
                if w == 0.0 {
                    continue;
                }
                let proj = u[f] + t * (v[f] - u[f]);
                let diff = q[f] - proj;
                dist_sq += w * diff * diff;
            }
            let rms = (dist_sq / weight_sum).sqrt();
            per_sound[sound_idx].push((rms, obs.weight));
        }
    }

    let mut distances = Vec::with_capacity(sound_count);
    for (sound_idx, entries) in per_sound.iter_mut().enumerate() {
        let spectral = trimmed_weighted_mean(entries);
        let env = envelope_penalty(
            catalog_axes[sound_idx],
            query_attack_axis,
            query_sustain_axis,
        );
        distances.push(spectral + env);
    }
    Ok(distances)
}

/// Drops the worst 20% of note distances (when at least 5 notes were measured) so a single
/// mis-segmented ornament or breath cannot pull a matching instrument down.
fn trimmed_weighted_mean(entries: &mut [(f64, f64)]) -> f64 {
    if entries.is_empty() {
        return f64::INFINITY;
    }
    entries.sort_by(|a, b| a.0.total_cmp(&b.0));
    let keep = if entries.len() >= 5 {
        (entries.len() * 4).div_ceil(5).max(1)
    } else {
        entries.len()
    };
    let (mut sum, mut weights) = (0.0, 0.0);
    for &(dist, weight) in &entries[..keep] {
        sum += dist * weight;
        weights += weight;
    }
    if weights > 0.0 {
        sum / weights
    } else {
        entries[0].0
    }
}

/// Gentle envelope consistency term on the 0..1 map axes so decaying and sustaining timbres
/// separate when their static spectra are close.
fn envelope_penalty(axes: [f64; 4], query_attack: Option<f64>, query_sustain: Option<f64>) -> f64 {
    let mut sum = 0.0;
    let mut count = 0.0;
    if let Some(target) = query_attack {
        sum += (target - axes[1]).abs();
        count += 1.0;
    }
    if let Some(target) = query_sustain {
        sum += (target - axes[2]).abs();
        count += 1.0;
    }
    if count > 0.0 {
        0.35 * (sum / count)
    } else {
        0.0
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::timbre::timbre_features;

    fn sine_note(hz: f64, seconds: f64, gain: f32, decay_tau: Option<f64>) -> AudioBuffer {
        let rate = 44_100.0;
        let frames = (rate * seconds).round() as usize;
        let mut audio = AudioBuffer::stereo(frames, rate);
        for i in 0..frames {
            let t = i as f64 / rate;
            let env = decay_tau.map_or(1.0, |tau| (-t / tau).exp());
            let v = (f64::from(gain) * (std::f64::consts::TAU * hz * t).sin() * env) as f32;
            audio.channel_mut(0)[i] = v;
            audio.channel_mut(1)[i] = v;
        }
        audio
    }

    #[test]
    fn observation_matches_reference_features_and_distinguishes_sustain() {
        let held = sine_note(261.63, 1.0, 0.4, None);
        let plucked = sine_note(261.63, 1.0, 0.4, Some(0.10));

        let ref_features = timbre_features(&held, REFERENCE_HOLD_SECONDS)
            .unwrap()
            .unwrap();
        let obs_held = measure_note_observation(&held, 60.0, true)
            .unwrap()
            .unwrap();
        let obs_plucked = measure_note_observation(&plucked, 60.0, true)
            .unwrap()
            .unwrap();

        assert_eq!(obs_held.features.as_slice(), ref_features.as_slice());
        assert!(obs_held.has_attack_mfcc && obs_held.has_body_mfcc && obs_held.has_tail_spectrum);
        assert!(obs_held.attack_ms.unwrap() < 15.0);
        assert!(obs_held.sustain_db.unwrap() > -3.0);
        assert!(obs_plucked.sustain_db.unwrap() < -25.0);
    }

    #[test]
    fn pitch_weights_interpolate_smoothly_across_reference_octaves() {
        assert_eq!(pitch_weights(36.0), [1.0, 0.0, 0.0]);
        assert_eq!(pitch_weights(48.0), [1.0, 0.0, 0.0]);
        assert_eq!(pitch_weights(54.0), [0.5, 0.5, 0.0]);
        assert_eq!(pitch_weights(60.0), [0.0, 1.0, 0.0]);
        assert_eq!(pitch_weights(66.0), [0.0, 0.5, 0.5]);
        assert_eq!(pitch_weights(72.0), [0.0, 0.0, 1.0]);
        assert_eq!(pitch_weights(84.0), [0.0, 0.0, 1.0]);
    }
}
