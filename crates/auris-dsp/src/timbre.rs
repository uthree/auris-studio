//! Offline timbre descriptors and deterministic grouping; no trained weights or audio-thread work.

use std::collections::HashMap;
use std::sync::{Arc, Mutex, OnceLock};

use auris_core::AudioBuffer;
use realfft::{ComplexToReal, RealFftPlanner, RealToComplex, num_complex::Complex};

use crate::drum_analysis::{AcousticCharacter, analyze_drum_audio};

#[path = "timbre_character.rs"]
mod character;
pub use character::{TimbreCharacter, timbre_character};

#[path = "timbre_query.rs"]
mod query;
pub use query::{
    NOTE_FEATURE_COUNT, NoteTimbreObservation, REFERENCE_PITCHES, REFERENCE_VELOCITIES,
    TimbreStandardization, audio_query_distances, measure_note_observation,
};

/// Internal timbre extraction shared by reference-note indexing and audio-query observations.
pub(crate) struct RawTimbre {
    pub(crate) features: Vec<f64>,
    pub(crate) region_frames: [usize; 3],
    pub(crate) onset_seconds: f64,
    pub(crate) duration_from_onset: f64,
}

/// Measures gain-independent MFCC statistics, spectra and envelope over attack, body and release.
///
/// `release_seconds` is the known note-off time in this recording. Stereo powers are summed,
/// never waveforms, so opposite-phase channels remain audible to the analysis. Returns `None`
/// for silence. Inputs obey the same finite PCM, duration and rate bounds as drum analysis.
pub fn timbre_features(
    audio: &AudioBuffer,
    release_seconds: f64,
) -> Result<Option<Vec<f64>>, &'static str> {
    if !release_seconds.is_finite()
        || release_seconds <= 0.0
        || release_seconds >= audio.frame_count() as f64 / audio.sample_rate()
    {
        return Err("timbre analysis requires note-off inside the recording");
    }
    Ok(extract_raw_timbre(audio, release_seconds)?.map(|raw| raw.features))
}

struct TimbrePlan {
    n: usize,
    fft: Arc<dyn RealToComplex<f64>>,
    window: Vec<f64>,
    /// Each mel band stores its first non-zero bin and the non-zero weights from there.
    filters: Vec<(usize, Vec<f64>)>,
    dct: [[f64; 32]; 12],
}

fn timbre_plan(rate: f64) -> Arc<TimbrePlan> {
    static CACHE: OnceLock<Mutex<HashMap<u64, Arc<TimbrePlan>>>> = OnceLock::new();
    let cache = CACHE.get_or_init(|| Mutex::new(HashMap::new()));
    let key = rate.to_bits();
    if let Ok(guard) = cache.lock()
        && let Some(plan) = guard.get(&key)
    {
        return Arc::clone(plan);
    }
    let n = ((rate * 0.046).round() as usize).next_power_of_two();
    let fft = RealFftPlanner::<f64>::new().plan_fft_forward(n);
    let window: Vec<_> = (0..n)
        .map(|i| 0.5 - 0.5 * (std::f64::consts::TAU * i as f64 / n as f64).cos())
        .collect();
    let mel = |hz: f64| 2595.0 * (1.0 + hz / 700.0).log10();
    let hz = |m: f64| 700.0 * (10.0f64.powf(m / 2595.0) - 1.0);
    let edges: Vec<_> = (0..34)
        .map(|i| hz(mel(40.0) + (mel((rate / 2.0).min(10_000.0)) - mel(40.0)) * i as f64 / 33.0))
        .collect();
    let bin_count = n / 2 + 1;
    let filters: Vec<(usize, Vec<f64>)> = edges
        .windows(3)
        .map(|e| {
            let mut start = None;
            let mut weights = Vec::new();
            for i in 0..bin_count {
                let f = i as f64 * rate / n as f64;
                let w = ((f - e[0]) / (e[1] - e[0]))
                    .min((e[2] - f) / (e[2] - e[1]))
                    .clamp(0.0, 1.0);
                if w > 0.0 {
                    if start.is_none() {
                        start = Some(i);
                    }
                    weights.push(w);
                } else if start.is_some() {
                    break;
                }
            }
            (start.unwrap_or(0), weights)
        })
        .collect();
    let inv_sqrt_32 = 1.0 / 32.0f64.sqrt();
    let dct = std::array::from_fn(|k| {
        std::array::from_fn(|m| {
            (std::f64::consts::PI * (k + 1) as f64 * (m as f64 + 0.5) / 32.0).cos() * inv_sqrt_32
        })
    });
    let plan = Arc::new(TimbrePlan {
        n,
        fft,
        window,
        filters,
        dct,
    });
    if let Ok(mut guard) = cache.lock() {
        if guard.len() >= 16 {
            guard.clear();
        }
        guard.insert(key, Arc::clone(&plan));
    }
    plan
}

struct PeriodicityPlan {
    forward: Arc<dyn RealToComplex<f64>>,
    inverse: Arc<dyn ComplexToReal<f64>>,
    window: Vec<f64>,
}

type PeriodicityPlanCache = Mutex<HashMap<(usize, usize), Arc<PeriodicityPlan>>>;

fn periodicity_plan(n: usize, len: usize) -> Arc<PeriodicityPlan> {
    static CACHE: OnceLock<PeriodicityPlanCache> = OnceLock::new();
    let cache = CACHE.get_or_init(|| Mutex::new(HashMap::new()));
    let key = (n, len);
    if let Ok(guard) = cache.lock()
        && let Some(plan) = guard.get(&key)
    {
        return Arc::clone(plan);
    }
    let mut planner = RealFftPlanner::<f64>::new();
    let forward = planner.plan_fft_forward(len);
    let inverse = planner.plan_fft_inverse(len);
    let window = (0..n)
        .map(|i| 0.5 - 0.5 * (std::f64::consts::TAU * i as f64 / (n - 1) as f64).cos())
        .collect();
    let plan = Arc::new(PeriodicityPlan {
        forward,
        inverse,
        window,
    });
    if let Ok(mut guard) = cache.lock() {
        if guard.len() >= 16 {
            guard.clear();
        }
        guard.insert(key, Arc::clone(&plan));
    }
    plan
}

pub(crate) fn extract_raw_timbre(
    audio: &AudioBuffer,
    release_seconds: f64,
) -> Result<Option<RawTimbre>, &'static str> {
    let measured = analyze_drum_audio(audio)?;
    if measured.character == AcousticCharacter::Silent {
        return Ok(None);
    }
    let rate = audio.sample_rate();
    let plan = timbre_plan(rate);
    let n = plan.n;
    let hop = n / 2;
    let mut input = vec![0.0; n];
    let mut spectrum = plan.fft.make_output_vec();
    let mut scratch = plan.fft.make_scratch_vec();
    let mut power = vec![0.0; n / 2 + 1];
    let mut regions: [Vec<[f64; 12]>; 3] = Default::default();
    let mut texture = Texture::default();
    let scale = n as f64 * n as f64 * 3.0 / 16.0 * audio.channel_count() as f64;
    let silence_floor = measured.peak.powi(2) * scale * 1e-6;
    let frames = audio.frame_count();
    for start in (0..frames).step_by(hop) {
        power.fill(0.0);
        let avail = (frames - start).min(n);
        for channel in audio.channels() {
            for i in 0..avail {
                input[i] = f64::from(channel[start + i]) * plan.window[i];
            }
            input[avail..].fill(0.0);
            plan.fft
                .process_with_scratch(&mut input, &mut spectrum, &mut scratch)
                .expect("timbre real FFT buffer sizes match");
            for (p, b) in power.iter_mut().zip(&spectrum) {
                *p += b.norm_sqr();
            }
        }
        let total: f64 = power.iter().sum();
        // Parseval for a one-sided FFT and a Hann window (mean square 3/8).
        // Ignore frames below -60 dB relative to peak before normalizing the spectrum.
        if total <= silence_floor {
            continue;
        }
        let inv_total = 1.0 / total;
        let mut logs = [0.0f64; 32];
        for (log, (start_bin, weights)) in logs.iter_mut().zip(&plan.filters) {
            let energy: f64 = weights
                .iter()
                .zip(&power[*start_bin..])
                .map(|(w, p)| w * p)
                .sum();
            *log = (energy * inv_total).max(1e-10).ln();
        }
        let coefficients = std::array::from_fn(|k| {
            // Omit coefficient zero: absolute spectral energy is not a timbre coordinate.
            logs.iter()
                .zip(&plan.dct[k])
                .map(|(value, basis)| value * basis)
                .sum::<f64>()
        });
        let time = (start + n / 2) as f64 / rate;
        let region = if time >= release_seconds {
            2
        } else if time < measured.onset_seconds + 0.1 {
            0
        } else {
            1
        };
        if region != 2 && time >= measured.onset_seconds {
            texture.observe(&power, total, rate / n as f64, region);
        }
        regions[region].push(coefficients);
    }
    let region_frames = [regions[0].len(), regions[1].len(), regions[2].len()];
    let mut features = Vec::with_capacity(NOTE_FEATURE_COUNT);
    for region in &regions {
        for k in 0..12 {
            let mean =
                region.iter().map(|frame| frame[k]).sum::<f64>() / region.len().max(1) as f64;
            let variance = region
                .iter()
                .map(|frame| (frame[k] - mean).powi(2))
                .sum::<f64>()
                / region.len().max(1) as f64;
            features.extend([mean, variance.sqrt()]);
        }
    }
    for spectrum in [&measured.attack, &measured.body, &measured.tail] {
        features.extend([
            spectrum.low,
            spectrum.body,
            spectrum.high,
            spectrum.centroid_hz.ln_1p(),
            spectrum.flatness,
            spectrum.concentration,
        ]);
    }
    features.extend([
        measured.onset_seconds,
        measured.energy_duration_seconds,
        measured.sustained_energy,
    ]);
    features.extend(texture.finish());
    features.extend(periodicity(audio, release_seconds));
    let duration_from_onset = (audio.frame_count() as f64 / rate - measured.onset_seconds).max(0.0);
    Ok(Some(RawTimbre {
        features,
        region_frames,
        onset_seconds: measured.onset_seconds,
        duration_from_onset,
    }))
}

// Median normalized autocorrelation over active 80 ms frames, and their duty
// cycle. A missing held signal is unknown, not evidence of broadband noise.
fn periodicity(audio: &AudioBuffer, release: f64) -> [f64; 2] {
    let stride = (audio.sample_rate() / 12000.).round().max(1.) as usize;
    let rate = audio.sample_rate() / stride as f64;
    let n = (0.08 * rate).round() as usize;
    let len = (2 * n).next_power_of_two();
    let end = ((release * audio.sample_rate()) as usize).min(audio.frame_count());
    let channel = audio
        .channels()
        .iter()
        .max_by(|a, b| {
            let energy = |s: &[f32]| s[..end].iter().map(|x| x * x).sum::<f32>();
            energy(a).total_cmp(&energy(b))
        })
        .unwrap();
    let data: Vec<_> = channel[..end]
        .chunks_exact(stride)
        .map(|v| v.iter().map(|&x| f64::from(x)).sum::<f64>() / stride as f64)
        .collect();
    let frames: Vec<_> = data
        .windows(n)
        .step_by(n / 4)
        .map(|w| {
            let mean = w.iter().sum::<f64>() / n as f64;
            (w, mean, w.iter().map(|v| (v - mean).powi(2)).sum::<f64>())
        })
        .collect();
    let peak = frames.iter().map(|f| f.2).fold(0., f64::max);
    if peak == 0. {
        return [1., 1.];
    }
    let plan = periodicity_plan(n, len);
    let mut input = vec![0.0; len];
    let mut spectrum = plan.forward.make_output_vec();
    let mut fwd_scratch = plan.forward.make_scratch_vec();
    let mut inv_scratch = plan.inverse.make_scratch_vec();
    let mut autocorr = plan.inverse.make_output_vec();
    let mut values = Vec::new();
    let min_lag = (rate * 0.001).round() as usize;
    let max_lag = n / 4;
    for &(frame, mean, energy) in &frames {
        if energy <= peak * 0.01 {
            continue;
        }
        for i in 0..n {
            input[i] = (frame[i] - mean) * plan.window[i];
        }
        input[n..].fill(0.0);
        plan.forward
            .process_with_scratch(&mut input, &mut spectrum, &mut fwd_scratch)
            .expect("periodicity forward real FFT buffer sizes match");
        for bin in &mut spectrum {
            *bin = Complex::new(bin.norm_sqr(), 0.);
        }
        plan.inverse
            .process_with_scratch(&mut spectrum, &mut autocorr, &mut inv_scratch)
            .expect("periodicity inverse real FFT buffer sizes match");
        let denom = autocorr[0].max(1e-30);
        values.push(
            autocorr[min_lag..max_lag]
                .iter()
                .map(|&v| v / denom)
                .fold(0., f64::max),
        );
    }
    values.sort_by(f64::total_cmp);
    let k = values.len();
    [
        (values[k / 2] + values[(k - 1) / 2]) / 2.,
        k as f64 / frames.len() as f64,
    ]
}

#[derive(Default)]
struct Texture {
    roughness: f64,
    frames: usize,
    last_peak: Option<f64>,
    motion: f64,
    steps: usize,
    brightness: [f64; 2],
    counts: [usize; 2],
    attack_diffusion: f64,
}

impl Texture {
    fn observe(&mut self, power: &[f64], total: f64, bin_hz: f64, region: usize) {
        let mut peaks: Vec<_> = power
            .windows(3)
            .enumerate()
            .filter(|(i, w)| {
                w[1] > w[0]
                    && w[1] >= w[2]
                    && w[1] > total * 0.001
                    && (40.0..=10000.0).contains(&((*i + 1) as f64 * bin_hz))
            })
            .map(|(i, w)| {
                let offset = 0.5 * (w[0] - w[2]) / (w[0] - 2. * w[1] + w[2]);
                ((i as f64 + 1. + offset) * bin_hz, (w[1] / total).sqrt())
            })
            .collect();
        peaks.sort_unstable_by(|a, b| b.1.total_cmp(&a.1));
        peaks.truncate(16);
        // Nearby partials beat within a critical band. Weight by relative amplitude.
        for (i, &(f, a)) in peaks.iter().enumerate() {
            for &(g, b) in &peaks[..i] {
                let x = (f - g).abs() / (25. + 0.1 * f.min(g));
                self.roughness += a * b * x * (1. - x).exp();
            }
        }
        self.frames += 1;
        // Follow a salient partial. Reject octave switches and diffuse noise.
        let current = peaks.first().filter(|p| p.1 > 0.2).map(|p| p.0);
        if let (Some(prev), Some(now)) = (self.last_peak, current) {
            let step = 12. * (now / prev).log2().abs();
            if step <= 6. {
                self.motion += step;
                self.steps += 1;
            }
        }
        self.last_peak = current;
        let high = (2000. / bin_hz).ceil() as usize;
        self.brightness[region] +=
            (power[high.min(power.len())..].iter().sum::<f64>() / total).sqrt();
        self.counts[region] += 1;
        if region == 0 {
            self.attack_diffusion += 1. - peaks.iter().map(|p| p.1 * p.1).sum::<f64>();
        }
    }

    fn finish(self) -> [f64; 4] {
        let attack = self.counts[0].max(1) as f64;
        let contrast = if self.counts.contains(&0) {
            0.
        } else {
            self.brightness[0] / attack - self.brightness[1] / self.counts[1] as f64
        };
        [
            self.roughness / self.frames.max(1) as f64,
            (self.motion / self.steps.max(1) as f64).ln_1p(),
            contrast,
            self.attack_diffusion / attack,
        ]
    }
}

/// Scaled features and deterministic memberships fitted in that space.
#[derive(Clone, Debug)]
pub struct TimbreGroups {
    /// Coordinates centered and scaled per feature; use these for nearest-neighbor queries.
    pub standardized: Vec<Vec<f64>>,
    /// Zero-based groups fitted in the full feature space.
    pub clusters: Vec<usize>,
}

#[path = "timbre_clusters.rs"]
mod clustering;

/// Maximum number of groups in a refined library timbre map.
pub const MAX_TIMBRE_CLUSTERS: usize = 24;

/// Most sounds [`group_timbres`] accepts: one library map, plugin presets included.
pub const MAX_GROUPED_TIMBRES: usize = 1024;

/// Groups a library catalogue and refines populous groups.
///
/// Starts with up to twelve coarse groups, then bisects groups larger than twice the average
/// coarse population (at least twelve sounds). Splits need two children of at least three sounds
/// and a five-percent reduction in within-group squared error. At most 24 groups are returned;
/// identical or weakly separable sounds may stay together above the population target.
pub fn group_timbres_refined(
    rows: &[Vec<f64>],
    initial_clusters: usize,
) -> Result<TimbreGroups, &'static str> {
    let mut groups = group_timbres(rows, initial_clusters.clamp(1, 12))?;
    groups.clusters =
        clustering::refine(&groups.standardized, groups.clusters, MAX_TIMBRE_CLUSTERS);
    Ok(groups)
}

mod hierarchy;

/// Selects a Ward hierarchy cut by penalized mean silhouette, preserving search weights.
/// Evaluates up to twelve broad groups, then scores local cuts within large groups
/// up to the supplied total ceiling (at most [`MAX_TIMBRE_CLUSTERS`]).
/// No duplicate coordinates are separated.
pub fn group_scaled_timbres(
    data: Vec<Vec<f64>>,
    ceiling: usize,
) -> Result<TimbreGroups, &'static str> {
    group_scaled_with(data, ceiling, hierarchy::select)
}

/// Estimates the number of families from local neighbour density, then cuts
/// one Ward tree. Useful for repeated measurements where small changes can
/// otherwise trigger an extra level of subdivision. Keeps search coordinates.
pub fn group_scaled_by_density(
    data: Vec<Vec<f64>>,
    ceiling: usize,
) -> Result<TimbreGroups, &'static str> {
    group_scaled_with(data, ceiling, hierarchy::density_cut)
}

fn group_scaled_with(
    data: Vec<Vec<f64>>,
    ceiling: usize,
    select: fn(&[Vec<f64>], usize) -> Vec<usize>,
) -> Result<TimbreGroups, &'static str> {
    let width = data.first().map_or(0, Vec::len);
    if data.len() > MAX_GROUPED_TIMBRES
        || width > 2048
        || data
            .iter()
            .any(|r| r.len() != width || r.iter().any(|x| !x.is_finite()))
    {
        return Err("invalid or excessive timbre matrix");
    }
    let clusters = select(&data, ceiling.clamp(1, MAX_TIMBRE_CLUSTERS));
    Ok(TimbreGroups {
        standardized: data,
        clusters,
    })
}

/// Centers and scales the full feature space for acoustic nearest-neighbor search.
/// Constant features become zero; malformed or excessive matrices are rejected.
pub fn standardize_timbres(rows: &[Vec<f64>]) -> Result<Vec<Vec<f64>>, &'static str> {
    let dims = rows.first().map_or(0, Vec::len);
    if rows.len() > 100_000
        || dims > 2048
        || rows
            .iter()
            .any(|r| r.len() != dims || r.iter().any(|v| !v.is_finite()))
    {
        return Err("invalid or excessive timbre matrix");
    }
    let mut data = rows.to_vec();
    for d in 0..dims {
        let mean = rows.iter().map(|r| r[d]).sum::<f64>() / rows.len().max(1) as f64;
        let sd = (rows.iter().map(|r| (r[d] - mean).powi(2)).sum::<f64>()
            / rows.len().max(1) as f64)
            .sqrt();
        for row in &mut data {
            row[d] = if sd > 1e-7 { (row[d] - mean) / sd } else { 0.0 };
        }
    }

    Ok(data)
}

/// Standardizes a bounded catalogue and groups it reproducibly. Empty input has no groups.
///
/// Constant features become zero. k-means starts from farthest-first seeds with stable ties,
/// so the same catalogue always gives the same groups.
pub fn group_timbres(rows: &[Vec<f64>], clusters: usize) -> Result<TimbreGroups, &'static str> {
    if rows.len() > MAX_GROUPED_TIMBRES {
        return Err("invalid or excessive timbre matrix");
    }
    let data = standardize_timbres(rows)?;
    let references: Vec<_> = data.iter().map(Vec::as_slice).collect();
    let groups = kmeans(&references, clusters.clamp(1, rows.len().max(1)));
    Ok(TimbreGroups {
        standardized: data,
        clusters: groups,
    })
}

fn distance(a: &[f64], b: &[f64]) -> f64 {
    a.iter().zip(b).map(|(a, b)| (a - b).powi(2)).sum()
}
fn kmeans(rows: &[&[f64]], k: usize) -> Vec<usize> {
    let Some(first) = rows.first() else {
        return Vec::new();
    };
    let mut centers = vec![first.to_vec()];
    while centers.len() < k {
        let farthest = rows
            .iter()
            .max_by(|a, b| {
                let nearest = |r: &[f64]| {
                    centers
                        .iter()
                        .map(|c| distance(r, c))
                        .fold(f64::INFINITY, f64::min)
                };
                nearest(a).total_cmp(&nearest(b))
            })
            .unwrap();
        if centers.iter().any(|c| distance(c, farthest) < 1e-12) {
            break;
        }
        centers.push(farthest.to_vec());
    }
    lloyd(rows, centers)
}

fn lloyd(rows: &[&[f64]], mut centers: Vec<Vec<f64>>) -> Vec<usize> {
    let Some(first) = rows.first() else {
        return Vec::new();
    };
    let mut labels = vec![usize::MAX; rows.len()];
    for _ in 0..60 {
        let next: Vec<_> = rows
            .iter()
            .map(|r| {
                (0..centers.len())
                    .min_by(|&a, &b| distance(r, &centers[a]).total_cmp(&distance(r, &centers[b])))
                    .unwrap()
            })
            .collect();
        if next == labels {
            break;
        }
        labels = next;
        let mut sums = vec![vec![0.0; first.len()]; centers.len()];
        let mut counts = vec![0; centers.len()];
        for (row, &label) in rows.iter().zip(&labels) {
            counts[label] += 1;
            for (sum, value) in sums[label].iter_mut().zip(row.iter()) {
                *sum += value;
            }
        }
        for i in 0..centers.len() {
            if counts[i] > 0 {
                for v in &mut sums[i] {
                    *v /= counts[i] as f64;
                }
                centers[i] = sums[i].clone();
            }
        }
    }
    labels
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn acoustic_standardization_scales_beyond_the_grouping_limit_and_zeroes_constants() {
        let rows = (0..2048)
            .map(|i| vec![f64::from(i), 7.0])
            .collect::<Vec<_>>();
        let normalized = standardize_timbres(&rows).unwrap();
        let mean = normalized.iter().map(|r| r[0]).sum::<f64>() / 2048.0;
        let variance = normalized.iter().map(|r| r[0] * r[0]).sum::<f64>() / 2048.0;
        assert!(mean.abs() < 1e-12 && (variance - 1.0).abs() < 1e-12);
        assert!(normalized.iter().all(|r| r[1] == 0.0));
        assert!(group_timbres(&rows, 2).is_err());
        assert!(standardize_timbres(&[vec![f64::NAN]]).is_err());
        assert!(standardize_timbres(&[vec![1.0], vec![]]).is_err());
    }

    fn tone(gain: f32, anti_phase: bool) -> AudioBuffer {
        let mut audio = AudioBuffer::stereo(16_000, 16_000.0);
        for i in 0..16_000 {
            let value = gain * (std::f32::consts::TAU * 440.0 * i as f32 / 16_000.0).sin();
            audio.channel_mut(0)[i] = value;
            audio.channel_mut(1)[i] = if anti_phase { -value } else { value };
        }
        audio
    }

    #[test]
    fn texture_distinguishes_beating_glides_and_bright_attacks() {
        let base = timbre_features(&tone(0.5, false), 0.6).unwrap().unwrap();
        let mut audio = tone(0.5, false);
        for channel in 0..2 {
            for (i, sample) in audio.channel_mut(channel).iter_mut().enumerate() {
                let t = i as f32 / 16000.;
                let phase = std::f32::consts::TAU * t;
                *sample = ((440. + 120. * t) * phase).sin() * 0.5
                    + ((500. + 120. * t) * phase).sin() * 0.3;
                if t < 0.1 {
                    *sample += (3500. * phase).sin() * 0.4;
                }
            }
        }
        let changed = timbre_features(&audio, 0.6).unwrap().unwrap();
        assert!(changed[93] > base[93] + 0.08);
        assert!(changed[94] > base[94] + 0.1);
        assert!(changed[95] > base[95] + 0.2);
        assert!(changed[96] > base[96]);
    }

    #[test]
    fn faint_residue_does_not_supply_a_release_spectrum() {
        let mut audio = tone(0.5, false);
        for channel in 0..2 {
            for sample in &mut audio.channel_mut(channel)[8_000..] {
                *sample *= 0.0001;
            }
        }
        let raw = extract_raw_timbre(&audio, 0.6).unwrap().unwrap();
        assert!(raw.region_frames[1] > 0);
        assert_eq!(raw.region_frames[2], 0);
    }

    #[test]
    fn periodicity_separates_noise_from_short_pitched_notes() {
        let mut sound = tone(0.5, true);
        let full = periodicity(&sound, 0.6);
        assert!(full[0] > 0.9 && full[1] == 1.);
        for ch in 0..2 {
            sound.channel_mut(ch)[1600..].fill(0.);
        }
        let short = periodicity(&sound, 0.6);
        assert!(short[0] > 0.8 && short[1] < 0.4);
        let mut state = 1u32;
        for v in sound.channel_mut(0) {
            state = state.wrapping_mul(1664525).wrapping_add(1013904223);
            *v = state as i32 as f32 / i32::MAX as f32;
        }
        assert!(periodicity(&sound, 0.6)[0] < 0.3);
    }

    #[test]
    fn descriptors_ignore_gain_and_stereo_polarity() {
        let a = timbre_features(&tone(0.5, false), 0.6).unwrap().unwrap();
        let b = timbre_features(&tone(0.05, true), 0.6).unwrap().unwrap();
        assert_eq!(a.len(), NOTE_FEATURE_COUNT);
        assert!(distance(&a, &b) < 1e-6);
        assert!(
            timbre_features(&AudioBuffer::stereo(16_000, 16_000.0), 0.6)
                .unwrap()
                .is_none()
        );
        let mut invalid = tone(0.5, false);
        invalid.channel_mut(0)[2] = f32::NAN;
        assert!(timbre_features(&invalid, 0.6).is_err());
    }

    /// A full library map — every sound the index measures, at the real feature width — is
    /// grouped, and one more sound is refused.
    #[test]
    fn a_full_library_map_is_grouped() {
        let row = |i: usize| -> Vec<f64> {
            (0..6 * NOTE_FEATURE_COUNT)
                .map(|d| ((i * 7919 + d * 104_729) % 1000) as f64 / 1000.0 + (i % 5) as f64)
                .collect()
        };
        let rows: Vec<_> = (0..MAX_GROUPED_TIMBRES).map(row).collect();
        let grouped = group_timbres_refined(&rows, 12).unwrap();
        assert_eq!(grouped.clusters.len(), MAX_GROUPED_TIMBRES);
        assert!(grouped.clusters.iter().all(|c| *c < MAX_TIMBRE_CLUSTERS));
        let mut more = rows;
        more.push(row(MAX_GROUPED_TIMBRES));
        assert!(group_timbres_refined(&more, 12).is_err());
    }

    #[test]
    fn grouping_separates_clusters_repeatably() {
        let rows = vec![vec![0.0], vec![0.1], vec![10.0], vec![10.1]];
        let grouped = group_timbres(&rows, 2).unwrap();
        assert_eq!(grouped.clusters[0], grouped.clusters[1]);
        assert_eq!(grouped.clusters[2], grouped.clusters[3]);
        assert_ne!(grouped.clusters[0], grouped.clusters[2]);
        assert_eq!(grouped.clusters, group_timbres(&rows, 2).unwrap().clusters);
    }

    #[test]
    fn constant_empty_and_invalid_catalogues_are_handled() {
        assert!(group_timbres(&[], 4).unwrap().clusters.is_empty());
        let single = group_timbres(&[vec![1.0; 3]; 1], 5).unwrap();
        assert_eq!(single.standardized, vec![vec![0.0; 3]]);
        assert_eq!(single.clusters, vec![0]);
        assert!(group_timbres(&[vec![f64::INFINITY]], 1).is_err());
        assert!(group_timbres(&[vec![1.0], vec![]], 1).is_err());
        assert!(group_timbres_refined(&[], 12).unwrap().clusters.is_empty());
    }

    #[test]
    fn refinement_preserves_full_feature_similarity() {
        let rows: Vec<_> = (0..40)
            .map(|i| vec![(i as f64 * 0.2).sin(), (i as f64 * 0.4).cos()])
            .collect();
        let coarse = group_timbres(&rows, 6).unwrap();
        let refined = group_timbres_refined(&rows, 6).unwrap();
        assert_eq!(refined.standardized, coarse.standardized);
    }

    #[test]
    fn descriptors_separate_tone_from_noise_and_capture_decay() {
        let sustained = tone(0.5, false);
        let mut noise = sustained.clone();
        let mut decaying = sustained.clone();
        let mut seed = 73u32;
        for i in 0..16_000 {
            seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            let value = (seed as f64 / u32::MAX as f64 - 0.5) as f32;
            for channel in 0..2 {
                noise.channel_mut(channel)[i] = value;
                decaying.channel_mut(channel)[i] *= (-(i as f64) / 800.0).exp() as f32;
            }
        }
        let a = timbre_features(&sustained, 0.6).unwrap().unwrap();
        let b = timbre_features(&noise, 0.6).unwrap().unwrap();
        let c = timbre_features(&decaying, 0.6).unwrap().unwrap();
        assert!(distance(&a[..72], &b[..72]) > 10.0);
        assert!(
            a[91] > c[91] * 5.0,
            "energy duration distinguishes sustain from decay"
        );
        assert!(
            a[92] > c[92] + 0.5,
            "the sustained energy feature follows the envelope"
        );
    }
}
