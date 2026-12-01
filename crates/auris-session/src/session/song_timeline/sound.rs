//! What the rendered song does over time: how strong it is, and where it changes.
//!
//! A change is found by holding the two bars before each moment against the two after it, band by
//! band. Averaging over them is what tells an arrangement changing from a drum being hit,
//! and a step in level or in colour still peaks at the moment it happens.

use auris_core::AudioBuffer;
use auris_dsp::loudness::LoudnessMeter;
use auris_dsp::spectrum::{SILENCE_DB, SpectrumAnalyzer, bands_from_bins};

/// How often the spectrum is read, in seconds.
const HOP: f64 = 0.01;

/// Hops between two points of the level curves.
const CURVE_HOPS: usize = 10;

/// Seconds between two points of the level curves.
pub(super) const CURVE_SECONDS: f64 = 0.1;

/// The stretch on each side of a moment that is held against the other, in bars. In one bar the
/// half-bar stop before a chorus is a larger change than the chorus.
const SIDE_BARS: f64 = 2.0;

/// The bounds of that stretch, in seconds.
const SIDE_SECONDS: std::ops::RangeInclusive<f64> = 1.5..=4.0;

/// Hops either side whose median change is what the music does all the time.
const AROUND: usize = 800;

/// How many times that median a change must be to stand out. Sparse music changes with every
/// note.
const STANDS_OUT: f64 = 1.5;

/// Hops either side within which only the largest change counts.
const APART: usize = 25;

/// The smallest change reported, in dB across the bands. A steady groove's own unevenness stays
/// under it.
const LEAST_CHANGE_DB: f64 = 3.0;

/// How far under the loudest band a band counts as empty, in dB.
const FLOOR_DB: f64 = 50.0;

/// The range a 0 to 1 curve covers below its loudest point, in dB.
const CURVE_RANGE_DB: f64 = 30.0;

/// How far a file may be shifted from the score and still be matched to it, in hops.
const SHIFT: isize = 500;

/// How far ahead of the next best shift the best must be, for the match to be believed. A rhythm
/// matches itself a beat away almost as well.
const CLEAR: f64 = 1.02;

/// The shift in hops under which a file is taken to be in step, with no need to be that clear: a
/// render is in step unless something says otherwise, and slow attacks alone are heard this late.
const IN_STEP: usize = 10;

/// Onsets below which a score cannot be matched to anything.
const LEAST_ONSETS: usize = 32;

const BANDS: usize = 16;
const LOW_HZ: f64 = 40.0;
const HIGH_HZ: f64 = 16_000.0;
/// The bands up to about 250 Hz, then up to about 2.5 kHz, then the rest.
const SPLIT: [usize; 2] = [5, 11];

type Power = [f64; BANDS];

/// A moment the sound changes at.
#[derive(Copy, Clone, Debug, PartialEq)]
pub(super) struct Change {
    pub(super) seconds: f64,
    /// How different the two bars after are from the two before, in dB across the bands.
    pub(super) change_db: f64,
    /// How much louder it is, in dB.
    pub(super) louder_db: f64,
    /// Whether it is more than the music around it does all the time.
    pub(super) stands_out: bool,
}

/// The curves, a point every [`CURVE_SECONDS`], and the changes in order.
pub(super) struct Measured {
    pub(super) loudness: Vec<Option<f32>>,
    /// Low, mid and high, 0 to 1.
    pub(super) bands: [Vec<f32>; 3],
    pub(super) changes: Vec<Change>,
    /// How much later the file plays the score's notes than the score has them, in seconds, when
    /// the two can be matched.
    pub(super) shift: Option<f64>,
}

/// Reads a whole song whose bars last about `bar` seconds and whose notes begin at `onsets`.
pub(super) fn measure(audio: &AudioBuffer, bar: f64, onsets: &[f64]) -> Measured {
    let side = (bar * SIDE_BARS).clamp(*SIDE_SECONDS.start(), *SIDE_SECONDS.end());
    let reach = (side / HOP).round() as usize;
    let frames = spectra(audio);
    // One running total serves every window of every moment.
    let mut totals = vec![[0.0; BANDS]];
    for frame in &frames {
        let mut sum = totals[totals.len() - 1];
        for (sum, power) in sum.iter_mut().zip(frame) {
            *sum += power;
        }
        totals.push(sum);
    }
    let mean = |from: usize, to: usize| -> Power {
        let mut mean = [0.0; BANDS];
        for (band, mean) in mean.iter_mut().enumerate() {
            *mean = ((totals[to][band] - totals[from][band]) / (to - from).max(1) as f64).max(0.0);
        }
        mean
    };

    let mut levels = [Vec::new(), Vec::new(), Vec::new()];
    for point in 0..frames.len().div_ceil(CURVE_HOPS) {
        let centre = point * CURVE_HOPS;
        let power = mean(
            centre.saturating_sub(CURVE_HOPS / 2),
            (centre + CURVE_HOPS / 2).min(frames.len()),
        );
        let (low, rest) = power.split_at(SPLIT[0]);
        let (mid, high) = rest.split_at(SPLIT[1] - SPLIT[0]);
        for (levels, bands) in levels.iter_mut().zip([low, mid, high]) {
            levels.push(bands.iter().sum::<f64>());
        }
    }
    Measured {
        loudness: loudness(audio, levels[0].len()),
        bands: levels.map(|levels| unit(&levels)),
        changes: changes(frames.len(), reach, mean),
        shift: shift(&frames, onsets),
    }
}

/// Powers as 0 to 1, where 1 is the loudest of them.
fn unit(powers: &[f64]) -> Vec<f32> {
    let top = powers.iter().copied().fold(0.0, f64::max);
    powers
        .iter()
        .map(|power| {
            if top <= 0.0 || *power <= 0.0 {
                return 0.0;
            }
            let db = 10.0 * (power / top).log10();
            ((1.0 + db / CURVE_RANGE_DB).clamp(0.0, 1.0) * 1000.0).round() as f32 / 1000.0
        })
        .collect()
}

fn spectra(audio: &AudioBuffer) -> Vec<Power> {
    let rate = audio.sample_rate();
    let count = (audio.duration_seconds() / HOP).ceil() as usize;
    let mut analyzer = SpectrumAnalyzer::new((rate * 0.043) as usize);
    let size = analyzer.size();
    let mut samples = vec![0.0; size];
    let mut bins = vec![0.0; analyzer.bin_count()];
    let mut levels = [0.0f32; BANDS];
    let mut frames = vec![[0.0; BANDS]; count];
    for channel in audio.iter_channels() {
        for (index, frame) in frames.iter_mut().enumerate() {
            let first = (index as f64 * HOP * rate) as isize - size as isize / 2;
            for (offset, sample) in samples.iter_mut().enumerate() {
                let read = usize::try_from(first + offset as isize)
                    .ok()
                    .and_then(|at| channel.get(at));
                *sample = read
                    .copied()
                    .filter(|sample| sample.is_finite())
                    .unwrap_or(0.0);
            }
            analyzer.reset();
            analyzer.push(&samples);
            analyzer.magnitudes(&mut bins);
            bands_from_bins(&bins, rate, LOW_HZ, HIGH_HZ, &mut levels);
            for (power, level) in frame.iter_mut().zip(levels) {
                if level > SILENCE_DB {
                    *power += 10f64.powf(f64::from(level) / 10.0);
                }
            }
        }
    }
    frames
}

/// The momentary loudness in LUFS centred on each point, `None` where it is silent.
fn loudness(audio: &AudioBuffer, points: usize) -> Vec<Option<f32>> {
    let rate = audio.sample_rate();
    let mut meter = LoudnessMeter::new(rate);
    let hop = ((rate * CURVE_SECONDS).round() as usize).max(1);
    let left = audio.channel(0);
    let right = audio.channel(1.min(audio.channel_count().saturating_sub(1)));
    let silence = vec![0.0; hop];
    let push = |meter: &mut LoudnessMeter, hop_index: usize| {
        let from = (hop_index * hop).min(left.len());
        let to = (from + hop).min(left.len());
        meter.push(&left[from..to], &right[from..to]);
        meter.push(&silence[to - from..], &silence[to - from..]);
    };
    // A momentary reading covers the last four hops, so it is centred two hops back.
    meter.push(&silence, &silence);
    meter.push(&silence, &silence);
    push(&mut meter, 0);
    (0..points)
        .map(|point| {
            push(&mut meter, point + 1);
            meter.momentary().map(|lufs| (lufs * 10.0).round() / 10.0)
        })
        .collect()
}

/// The largest changes among `count` hops, no two within [`APART`] of each other.
fn changes(count: usize, reach: usize, mean: impl Fn(usize, usize) -> Power) -> Vec<Change> {
    let side = |at: usize| {
        (
            mean(at.saturating_sub(reach), at),
            mean(at, (at + reach).min(count)),
        )
    };
    if count <= 2 * reach {
        return Vec::new();
    }
    let top = (0..count)
        .step_by(reach)
        .flat_map(|from| mean(from, (from + reach).min(count)))
        .fold(0.0, f64::max);
    if top <= 0.0 {
        return Vec::new();
    }
    let floor = top * 10f64.powf(-FLOOR_DB / 10.0);
    let db = |power: f64| 10.0 * power.max(floor).log10();
    let curve: Vec<f64> = (0..count)
        .map(|at| {
            // The edges of the file have nothing to be held against.
            if at < reach || count - at < reach {
                return 0.0;
            }
            let (before, after) = side(at);
            let sum: f64 = before
                .iter()
                .zip(&after)
                .map(|(before, after)| (db(*after) - db(*before)).powi(2))
                .sum();
            (sum / BANDS as f64).sqrt()
        })
        .collect();
    (0..count)
        .filter(|&at| {
            let from = at.saturating_sub(APART);
            let to = (at + APART + 1).min(count);
            curve[at] >= LEAST_CHANGE_DB
                && curve[from..at].iter().all(|other| *other < curve[at])
                && curve[at + 1..to].iter().all(|other| *other <= curve[at])
        })
        .map(|at| {
            let (before, after) = side(at);
            let total = |power: Power| db(power.iter().sum());
            Change {
                seconds: at as f64 * HOP,
                change_db: round(curve[at]),
                louder_db: round(total(after) - total(before)),
                stands_out: curve[at] >= STANDS_OUT * median(&curve, at),
            }
        })
        .collect()
}

fn round(db: f64) -> f64 {
    (db * 10.0).round() / 10.0
}

/// How far the onsets heard lie from the notes written, by sliding one over the other.
fn shift(frames: &[Power], onsets: &[f64]) -> Option<f64> {
    if onsets.len() < LEAST_ONSETS {
        return None;
    }
    let top = frames.iter().flatten().copied().fold(0.0, f64::max);
    let floor = top * 10f64.powf(-FLOOR_DB / 10.0);
    if floor <= 0.0 {
        return None;
    }
    // Compared three hops apart: the analysis window is wider than one, and smears an attack.
    let rise: Vec<f64> = (0..frames.len())
        .map(|at| {
            let (before, after) = (at.checked_sub(2), at + 1);
            let (Some(before), Some(after)) = (before, frames.get(after)) else {
                return 0.0;
            };
            frames[before]
                .iter()
                .zip(after)
                .map(|(before, after)| {
                    (10.0 * (after.max(floor) / before.max(floor)).log10()).max(0.0)
                })
                .sum()
        })
        .collect();
    let mean = rise.iter().sum::<f64>() / rise.len().max(1) as f64;
    let hops: Vec<isize> = onsets
        .iter()
        .map(|seconds| (seconds / HOP).round() as isize)
        .collect();
    let score: Vec<f64> = (-SHIFT..=SHIFT)
        .map(|shift| {
            hops.iter()
                .filter_map(|hop| rise.get(usize::try_from(hop + shift).ok()?))
                .map(|rise| rise - mean)
                .sum()
        })
        .collect();
    let best = (0..score.len()).max_by(|a, b| score[*a].total_cmp(&score[*b]))?;
    let next = score
        .iter()
        .enumerate()
        .filter(|(at, _)| at.abs_diff(best) > 10)
        .map(|(_, score)| *score)
        .fold(0.0, f64::max);
    if score[best] <= 0.0 {
        return None;
    }
    if best.abs_diff(SHIFT as usize) <= IN_STEP {
        return Some(0.0);
    }
    (score[best] >= next * CLEAR).then_some((best as isize - SHIFT) as f64 * HOP)
}

/// The median of `curve` around a hop.
fn median(curve: &[f64], at: usize) -> f64 {
    let mut around = curve[at.saturating_sub(AROUND)..(at + AROUND).min(curve.len())].to_vec();
    let middle = around.len() / 2;
    *around.select_nth_unstable_by(middle, f64::total_cmp).1
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Noise at one level up to `at` and another after it, stereo at 24 kHz.
    fn step(seconds: f64, at: f64, before: f32, after: f32) -> AudioBuffer {
        let rate = 24_000.0;
        let mut buffer = AudioBuffer::new(2, (seconds * rate) as usize, rate);
        for channel in buffer.iter_channels_mut() {
            let mut state = 1u32;
            for (frame, sample) in channel.iter_mut().enumerate() {
                state = state.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                let noise = state as f32 / u32::MAX as f32 * 2.0 - 1.0;
                let loud = (frame as f64) < at * rate;
                *sample = noise * if loud { before } else { after };
            }
        }
        buffer
    }

    #[test]
    fn a_step_in_level_is_found_where_it_is() {
        for (before, after, louder) in [(0.05, 0.5, 20.0), (0.5, 0.05, -20.0)] {
            let changes = measure(&step(8.0, 3.2, before, after), 1.0, &[]).changes;
            assert_eq!(changes.len(), 1, "{changes:?}");
            assert!((changes[0].seconds - 3.2).abs() < 0.03, "{changes:?}");
            assert!((changes[0].louder_db - louder).abs() < 1.0, "{changes:?}");
            assert!((changes[0].change_db - 20.0).abs() < 1.5, "{changes:?}");
        }
    }

    #[test]
    fn steady_sound_and_silence_do_not_change() {
        assert!(
            measure(&step(6.0, 3.0, 0.3, 0.3), 1.0, &[])
                .changes
                .is_empty()
        );
        let silent = measure(&step(6.0, 3.0, 0.0, 0.0), 1.0, &[]);
        assert!(silent.changes.is_empty());
        assert!(silent.loudness.iter().all(Option::is_none));
        assert!(silent.bands.iter().flatten().all(|level| *level == 0.0));
        // Too short to hold two sides of anything.
        assert!(
            measure(&step(0.3, 0.1, 0.1, 0.9), 1.0, &[])
                .changes
                .is_empty()
        );
    }

    #[test]
    fn the_curves_are_centred_on_their_points() {
        let measured = measure(&step(4.0, 2.0, 0.05, 0.5), 1.0, &[]);
        assert_eq!(measured.loudness.len(), 40);
        let at = |point: usize| measured.loudness[point].unwrap();
        assert!((at(30) - at(10) - 20.0).abs() < 0.5);
        // Half of the 400 ms around the step is the loud half.
        assert!((at(30) - at(20) - 3.0).abs() < 0.3, "{}", at(20));
        for curve in &measured.bands {
            assert_eq!(curve.len(), 40);
            assert!(curve[30] > 0.8 && (0.1..0.5).contains(&curve[10]));
        }
    }
}
