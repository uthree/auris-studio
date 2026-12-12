//! Spectral balance, stereo image and dynamic-range metrics for rendered audio.
//!
//! Shared by `inspect_audio`, `listen` and `mix_balance` so both audio-capable and text-only
//! agents read identical objective numbers from the rendered buffer.

use auris_core::AudioBuffer;
use auris_dsp::SpectrumAnalyzer;
use serde::Serialize;
use std::f32::consts::TAU;
use std::sync::atomic::{AtomicBool, Ordering};

/// Floor below which a signal or band is treated as silent.
const SILENCE_POWER: f64 = 1e-12;
/// Floor reported in dB when a band has no measurable power.
const FLOOR_DB: f64 = -120.0;
/// FFT window size at 48 kHz (~85 ms, 11.7 Hz resolution — separates sub-bass from bass).
const FFT_SIZE: usize = 4096;
/// Active-frame threshold (-60 dBFS) so leading/trailing rests do not dilute band balance.
const ACTIVE_FRAME_POWER: f64 = 1e-6;

/// Musical six-band spectral profile, in dB relative to the signal's full-band RMS power.
///
/// Negative numbers show how far each band sits below the full-band total (for example, a band
/// carrying half the total power reads `-3.0`). Values are rounded to one decimal place on wire.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct SpectralBands {
    /// Sub-bass (20–80 Hz), dB relative to full-band RMS.
    pub sub_20_80_db: f64,
    /// Bass / warmth (80–250 Hz), dB relative to full-band RMS.
    pub bass_80_250_db: f64,
    /// Low-mid / body & mud zone (250–500 Hz), dB relative to full-band RMS.
    pub low_mid_250_500_db: f64,
    /// Midrange (500–2000 Hz), dB relative to full-band RMS.
    pub mid_500_2k_db: f64,
    /// Upper-mid / presence & harshness zone (2000–5000 Hz), dB relative to full-band RMS.
    pub upper_mid_2k_5k_db: f64,
    /// High / brilliance & air (5000–16000 Hz), dB relative to full-band RMS.
    pub high_5k_16k_db: f64,
}

/// Absolute band RMS levels used for cross-track masking and mud attribution.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct DiagnosticBands {
    /// Low-mid buildup band (150–400 Hz), absolute dBFS.
    pub low_mid_150_400_dbfs: f64,
    /// Vocal/lead intelligibility and masking band (1000–4000 Hz), absolute dBFS.
    pub presence_1k_4k_dbfs: f64,
    /// Upper-mid harshness band (2000–5000 Hz), absolute dBFS.
    pub upper_mid_2k_5k_dbfs: f64,
}

/// Objective level, dynamic, stereo and spectral measurements of one rendered buffer.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct AudioMetrics {
    /// Highest absolute sample across all channels, in dBFS (`None` when silent).
    pub peak_dbfs: Option<f64>,
    /// Full-band RMS across all channels, in dBFS (`None` when silent).
    pub rms_dbfs: Option<f64>,
    /// Crest factor (`peak_dbfs - rms_dbfs`) in dB; lower values mean denser/more limited audio.
    pub crest_factor_db: Option<f64>,
    /// Left/right stereo correlation in `-1.0..=1.0` (`1.0` mono, `0.0` wide/uncorrelated, `<0` out-of-phase).
    pub stereo_correlation: Option<f64>,
    /// Side-to-mid RMS ratio in dB (`-120` pure mono, `0` equal side and mid).
    pub stereo_width_db: Option<f64>,
    /// Measured L/R energy balance in `-1.0..=1.0` (`-1` hard left, `0` center, `+1` hard right).
    pub pan_balance: Option<f64>,
    /// Relative 6-band spectral profile over active frames.
    pub bands: Option<SpectralBands>,
    /// Absolute band levels for cross-track masking/mud/harshness checks.
    #[serde(skip_serializing)]
    pub diagnostic: Option<DiagnosticBands>,
}

fn round1(value: f64) -> f64 {
    (value * 10.0).round() / 10.0
}

fn round2(value: f64) -> f64 {
    (value * 100.0).round() / 100.0
}

fn power_to_db(power: f64) -> f64 {
    if power <= SILENCE_POWER {
        FLOOR_DB
    } else {
        round1(10.0 * power.log10())
    }
}

fn rel_band_db(band_power: f64, total_power: f64) -> f64 {
    if band_power <= SILENCE_POWER || total_power <= SILENCE_POWER {
        FLOOR_DB
    } else {
        round1(10.0 * (band_power / total_power).log10())
    }
}

fn hann(size: usize) -> Vec<f32> {
    if size <= 2 {
        return vec![1.0; size];
    }
    (0..size)
        .map(|i| 0.5 - 0.5 * (TAU * i as f32 / size as f32).cos())
        .collect()
}

/// Computes level, crest factor, stereo image and spectral band metrics for `audio`.
///
/// Returns `Err` if the audio contains non-finite samples or cancellation fires.
pub fn analyze_audio_metrics(
    audio: &AudioBuffer,
    cancel: &AtomicBool,
) -> Result<AudioMetrics, String> {
    if cancel.load(Ordering::Relaxed) {
        return Err("Audio analysis cancelled".into());
    }
    let frames = audio.frame_count();
    let channels = audio.channel_count();
    if frames == 0 || channels == 0 {
        return Ok(AudioMetrics {
            peak_dbfs: None,
            rms_dbfs: None,
            crest_factor_db: None,
            stereo_correlation: None,
            stereo_width_db: None,
            pan_balance: None,
            bands: None,
            diagnostic: None,
        });
    }

    let mut peak = 0.0_f64;
    let mut sum_sq = 0.0_f64;
    let mut total_samples = 0_usize;
    for ch in audio.iter_channels() {
        for &s in ch {
            if !s.is_finite() {
                return Err("Render contains non-finite audio samples".into());
            }
            let v = f64::from(s);
            peak = peak.max(v.abs());
            sum_sq += v * v;
            total_samples += 1;
        }
    }
    let mean_sq = sum_sq / total_samples.max(1) as f64;
    let silent = peak < 1e-6 || mean_sq <= SILENCE_POWER;
    let peak_dbfs = (!silent).then(|| round1(20.0 * peak.log10()));
    let rms_dbfs = (!silent).then(|| round1(10.0 * mean_sq.log10()));
    let crest_factor_db = match (peak_dbfs, rms_dbfs) {
        (Some(p), Some(r)) => Some(round1(p - r)),
        _ => None,
    };

    // Stereo metrics on stereo buffers (channel 0 = L, channel 1 = R).
    let (stereo_correlation, stereo_width_db, pan_balance) = if !silent && channels >= 2 {
        let left = audio.channel(0);
        let right = audio.channel(1);
        let (mut ll, mut rr, mut lr, mut mid_sq, mut side_sq) =
            (0.0_f64, 0.0_f64, 0.0_f64, 0.0_f64, 0.0_f64);
        for (&l, &r) in left.iter().zip(right.iter()) {
            let l = f64::from(l);
            let r = f64::from(r);
            ll += l * l;
            rr += r * r;
            lr += l * r;
            let m = 0.5 * (l + r);
            let s = 0.5 * (l - r);
            mid_sq += m * m;
            side_sq += s * s;
        }
        let corr = if ll > SILENCE_POWER && rr > SILENCE_POWER {
            Some(round2((lr / (ll * rr).sqrt()).clamp(-1.0, 1.0)))
        } else {
            // One channel is completely silent (hard-panned mono source).
            Some(0.0)
        };
        let width_db = if mid_sq <= SILENCE_POWER && side_sq <= SILENCE_POWER {
            None
        } else if side_sq <= SILENCE_POWER {
            Some(FLOOR_DB)
        } else if mid_sq <= SILENCE_POWER {
            Some(60.0)
        } else {
            Some(round1(10.0 * (side_sq / mid_sq).log10()))
        };
        let l_rms = (ll / frames as f64).sqrt();
        let r_rms = (rr / frames as f64).sqrt();
        let denom = l_rms + r_rms;
        let pan = (denom > 1e-9).then(|| round2(((r_rms - l_rms) / denom).clamp(-1.0, 1.0)));
        (corr, width_db, pan)
    } else if !silent {
        (Some(1.0), Some(FLOOR_DB), Some(0.0))
    } else {
        (None, None, None)
    };

    if silent {
        return Ok(AudioMetrics {
            peak_dbfs,
            rms_dbfs,
            crest_factor_db,
            stereo_correlation,
            stereo_width_db,
            pan_balance,
            bands: None,
            diagnostic: None,
        });
    }

    // Spectral band powers via Hann-windowed STFT averaged across active frames.
    // Analyze each channel separately before averaging power so opposite-polarity stereo
    // does not cancel out.
    let rate = audio.sample_rate();
    let fft_len = FFT_SIZE.min(frames.next_power_of_two()).max(256);
    let hop = (fft_len / 2).max(1);
    let mut analyzer = SpectrumAnalyzer::new(fft_len);
    let mut bins = vec![0.0_f64; analyzer.bin_count()];
    let freqs: Vec<f64> = (0..bins.len())
        .map(|i| analyzer.bin_frequency(i, rate))
        .collect();
    let mut window = hann(fft_len);

    let mut total_band_power = 0.0_f64;
    let mut sub = 0.0_f64;
    let mut bass = 0.0_f64;
    let mut low_mid = 0.0_f64;
    let mut mid = 0.0_f64;
    let mut upper_mid = 0.0_f64;
    let mut high = 0.0_f64;
    let mut diag_low_mid = 0.0_f64;
    let mut diag_presence = 0.0_f64;
    let mut diag_upper_mid = 0.0_f64;
    let mut active_frames = 0_usize;

    let mut fallback_total = 0.0_f64;
    let mut fallback_sub = 0.0_f64;
    let mut fallback_bass = 0.0_f64;
    let mut fallback_low_mid = 0.0_f64;
    let mut fallback_mid = 0.0_f64;
    let mut fallback_upper_mid = 0.0_f64;
    let mut fallback_high = 0.0_f64;
    let mut fallback_diag_low_mid = 0.0_f64;
    let mut fallback_diag_presence = 0.0_f64;
    let mut fallback_diag_upper_mid = 0.0_f64;
    let mut all_frames = 0_usize;

    let mut start = 0;
    while start < frames {
        if cancel.load(Ordering::Relaxed) {
            return Err("Audio analysis cancelled".into());
        }
        let end = (start + fft_len).min(frames);
        let valid = end - start;
        if valid < 64 && all_frames > 0 {
            break;
        }
        if valid != window.len() {
            window = hann(valid);
        }
        let mut frame_total = 0.0_f64;
        let mut f_sub = 0.0_f64;
        let mut f_bass = 0.0_f64;
        let mut f_low_mid = 0.0_f64;
        let mut f_mid = 0.0_f64;
        let mut f_upper_mid = 0.0_f64;
        let mut f_high = 0.0_f64;
        let mut f_d_low_mid = 0.0_f64;
        let mut f_d_presence = 0.0_f64;
        let mut f_d_upper_mid = 0.0_f64;

        let ch_scale = 1.0 / channels as f64;
        for ch in audio.iter_channels() {
            if !analyzer.mean_square_bins(&ch[start..end], &window, &mut bins) {
                continue;
            }
            for (&power, &hz) in bins.iter().zip(&freqs) {
                if hz < 20.0 {
                    continue;
                }
                let p = power * ch_scale;
                frame_total += p;
                if hz < 80.0 {
                    f_sub += p;
                } else if hz < 250.0 {
                    f_bass += p;
                } else if hz < 500.0 {
                    f_low_mid += p;
                } else if hz < 2000.0 {
                    f_mid += p;
                } else if hz < 5000.0 {
                    f_upper_mid += p;
                } else if hz <= 16_000.0 {
                    f_high += p;
                }
                if (150.0..400.0).contains(&hz) {
                    f_d_low_mid += p;
                }
                if (1000.0..4000.0).contains(&hz) {
                    f_d_presence += p;
                }
                if (2000.0..5000.0).contains(&hz) {
                    f_d_upper_mid += p;
                }
            }
        }
        all_frames += 1;
        fallback_total += frame_total;
        fallback_sub += f_sub;
        fallback_bass += f_bass;
        fallback_low_mid += f_low_mid;
        fallback_mid += f_mid;
        fallback_upper_mid += f_upper_mid;
        fallback_high += f_high;
        fallback_diag_low_mid += f_d_low_mid;
        fallback_diag_presence += f_d_presence;
        fallback_diag_upper_mid += f_d_upper_mid;

        if frame_total >= ACTIVE_FRAME_POWER {
            active_frames += 1;
            total_band_power += frame_total;
            sub += f_sub;
            bass += f_bass;
            low_mid += f_low_mid;
            mid += f_mid;
            upper_mid += f_upper_mid;
            high += f_high;
            diag_low_mid += f_d_low_mid;
            diag_presence += f_d_presence;
            diag_upper_mid += f_d_upper_mid;
        }
        if end == frames {
            break;
        }
        start += hop;
    }

    let (n, tot, s, ba, lm, m, um, hi, d_lm, d_pr, d_um) = if active_frames > 0 {
        (
            active_frames as f64,
            total_band_power,
            sub,
            bass,
            low_mid,
            mid,
            upper_mid,
            high,
            diag_low_mid,
            diag_presence,
            diag_upper_mid,
        )
    } else if all_frames > 0 {
        (
            all_frames as f64,
            fallback_total,
            fallback_sub,
            fallback_bass,
            fallback_low_mid,
            fallback_mid,
            fallback_upper_mid,
            fallback_high,
            fallback_diag_low_mid,
            fallback_diag_presence,
            fallback_diag_upper_mid,
        )
    } else {
        return Ok(AudioMetrics {
            peak_dbfs,
            rms_dbfs,
            crest_factor_db,
            stereo_correlation,
            stereo_width_db,
            pan_balance,
            bands: None,
            diagnostic: None,
        });
    };

    let bands = SpectralBands {
        sub_20_80_db: rel_band_db(s, tot),
        bass_80_250_db: rel_band_db(ba, tot),
        low_mid_250_500_db: rel_band_db(lm, tot),
        mid_500_2k_db: rel_band_db(m, tot),
        upper_mid_2k_5k_db: rel_band_db(um, tot),
        high_5k_16k_db: rel_band_db(hi, tot),
    };
    let diagnostic = DiagnosticBands {
        low_mid_150_400_dbfs: power_to_db(d_lm / n),
        presence_1k_4k_dbfs: power_to_db(d_pr / n),
        upper_mid_2k_5k_dbfs: power_to_db(d_um / n),
    };

    Ok(AudioMetrics {
        peak_dbfs,
        rms_dbfs,
        crest_factor_db,
        stereo_correlation,
        stereo_width_db,
        pan_balance,
        bands: Some(bands),
        diagnostic: Some(diagnostic),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sine(rate: f64, frames: usize, hz: f64, amp: f32) -> Vec<f32> {
        (0..frames)
            .map(|i| amp * (std::f64::consts::TAU * hz * i as f64 / rate).sin() as f32)
            .collect()
    }

    #[test]
    fn measures_band_energy_stereo_balance_and_crest_factor_accurately() {
        let rate = 48_000.0;
        let frames = 24_000;
        let tone_3k = sine(rate, frames, 3000.0, 0.5);
        // Mono 3 kHz sine: peak = -6.0 dBFS, RMS = -9.0 dBFS, crest = 3.0 dB, upper_mid ~ 0 dB.
        let mono = AudioBuffer::from_planar(vec![tone_3k.clone(), tone_3k.clone()], rate).unwrap();
        let metrics = analyze_audio_metrics(&mono, &AtomicBool::new(false)).unwrap();
        assert!((metrics.peak_dbfs.unwrap() - (-6.0)).abs() <= 0.2);
        assert!((metrics.rms_dbfs.unwrap() - (-9.0)).abs() <= 0.2);
        assert!((metrics.crest_factor_db.unwrap() - 3.0).abs() <= 0.2);
        assert_eq!(metrics.stereo_correlation, Some(1.0));
        assert_eq!(metrics.pan_balance, Some(0.0));
        let bands = metrics.bands.unwrap();
        assert!(bands.upper_mid_2k_5k_db > -0.5, "{bands:?}");
        assert!(bands.bass_80_250_db < -40.0, "{bands:?}");

        // Hard-panned right 300 Hz sine.
        let low = sine(rate, frames, 300.0, 0.5);
        let silence = vec![0.0_f32; frames];
        let right_only = AudioBuffer::from_planar(vec![silence, low], rate).unwrap();
        let rm = analyze_audio_metrics(&right_only, &AtomicBool::new(false)).unwrap();
        assert_eq!(rm.pan_balance, Some(1.0));
        let rb = rm.bands.unwrap();
        assert!(rb.low_mid_250_500_db > -0.5, "{rb:?}");
        assert!(rm.diagnostic.unwrap().low_mid_150_400_dbfs > -13.0);

        // Opposite polarity stereo: correlation = -1.0, band energy still measured.
        let inverted: Vec<f32> = tone_3k.iter().map(|s| -s).collect();
        let anti = AudioBuffer::from_planar(vec![tone_3k, inverted], rate).unwrap();
        let am = analyze_audio_metrics(&anti, &AtomicBool::new(false)).unwrap();
        assert_eq!(am.stereo_correlation, Some(-1.0));
        assert!(am.bands.unwrap().upper_mid_2k_5k_db > -0.5);
    }
}
