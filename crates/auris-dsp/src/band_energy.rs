//! Fixed frequency bands measured over time windows for offline sound editing.

use crate::SpectrumAnalyzer;
use auris_core::AudioBuffer;
use std::{
    f32::consts::TAU,
    sync::atomic::{AtomicBool, Ordering},
};

const MAX_WINDOWS: usize = 256;
const EDGES_HZ: [f64; 5] = [0.0, 120.0, 250.0, 2000.0, 4000.0];

/// Hann-windowed, channel-averaged band power relative to full scale squared.
pub struct BandEnergy {
    /// Lower and upper frequency of each band, capped at Nyquist.
    pub bands_hz: Vec<[f64; 2]>,
    /// Frames between window starts. The final window can contain fewer samples.
    pub window_frames: usize,
    /// One row per time window, with one column per band.
    pub mean_square: Vec<Vec<f64>>,
}

/// Measures contiguous windows of about 50 ms or longer, up to 256 windows.
///
/// The one-sided FFT preserves power in real signals. Each channel is analyzed separately
/// before averaging powers, so opposite-polarity stereo never cancels out.
pub fn measure_band_energy(
    audio: &AudioBuffer,
    window_frames: usize,
    cancelled: &AtomicBool,
) -> Option<BandEnergy> {
    let rate = audio.sample_rate();
    let frames = audio.frame_count();
    if !(8000.0..=192_000.0).contains(&rate)
        || frames == 0
        || frames as f64 > 10.0 * rate
        || audio.channel_count() > 8
        || cancelled.load(Ordering::Relaxed)
    {
        return None;
    }
    let min_frames = (rate * 0.05).round() as usize;
    let window_frames = min_frames
        .max(window_frames.min(frames))
        .max(frames.div_ceil(MAX_WINDOWS));
    let nyquist = rate * 0.5;
    let bands_hz: Vec<_> = EDGES_HZ
        .iter()
        .copied()
        .enumerate()
        .take_while(|&(_, low)| low < nyquist)
        .map(|(index, low)| {
            [
                low,
                EDGES_HZ
                    .get(index + 1)
                    .copied()
                    .unwrap_or(nyquist)
                    .min(nyquist),
            ]
        })
        .collect();
    let mut analyzer = SpectrumAnalyzer::new(window_frames);
    let mut bins = vec![0.0; analyzer.bin_count()];
    let band_by_bin: Vec<_> = (0..bins.len())
        .map(|index| {
            let hz = analyzer.bin_frequency(index, rate);
            EDGES_HZ[..bands_hz.len()].partition_point(|edge| *edge <= hz) - 1
        })
        .collect();
    let mut window = hann(window_frames);
    let mut mean_square = Vec::with_capacity(frames.div_ceil(window_frames));
    for start in (0..frames).step_by(window_frames) {
        if cancelled.load(Ordering::Relaxed) {
            return None;
        }
        let end = (start + window_frames).min(frames);
        let valid = end - start;
        if valid < window_frames {
            window = hann(valid);
        }
        let mut power = vec![0.0; bands_hz.len()];
        for channel in audio.iter_channels() {
            if channel[start..end].iter().any(|sample| !sample.is_finite()) {
                return None;
            }
            if !analyzer.mean_square_bins(&channel[start..end], &window, &mut bins) {
                return None;
            }
            for (&value, &band) in bins.iter().zip(&band_by_bin) {
                power[band] += value / audio.channel_count() as f64;
            }
        }
        mean_square.push(power);
    }
    Some(BandEnergy {
        bands_hz,
        window_frames,
        mean_square,
    })
}

fn hann(frames: usize) -> Vec<f32> {
    // No taper is meaningful for a final window of one or two samples.
    if frames <= 2 {
        return vec![1.0; frames];
    }
    (0..frames)
        .map(|index| 0.5 - 0.5 * (TAU * index as f32 / frames as f32).cos())
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn separates_a_high_transient_from_a_low_tail_in_opposite_polarity_stereo() {
        let rate = 48_000.0;
        let window = 2_400;
        let left: Vec<_> = (0..2 * window)
            .map(|frame| {
                let (hz, amplitude) = if frame < window {
                    (5_000.0, 0.4)
                } else {
                    (80.0, 0.2)
                };
                let phase = std::f64::consts::TAU * hz * (frame % window) as f64 / rate;
                (amplitude * phase.sin()) as f32
            })
            .collect();
        let right = left.iter().map(|sample| -sample).collect();
        let audio = AudioBuffer::from_planar(vec![left, right], rate).unwrap();
        let result = measure_band_energy(&audio, window, &AtomicBool::new(false)).unwrap();
        assert_eq!(result.window_frames, window);
        assert_eq!(result.bands_hz[0], [0.0, 120.0]);
        assert_eq!(result.bands_hz[4], [4_000.0, 24_000.0]);
        assert_eq!(result.mean_square.len(), 2);
        assert!((result.mean_square[0][4] - 0.08).abs() < 0.0001);
        assert!((result.mean_square[1][0] - 0.02).abs() < 0.001);
        assert!(result.mean_square[0][0] < 1e-8);
        assert!(result.mean_square[1][4] < 1e-8);
    }
}
