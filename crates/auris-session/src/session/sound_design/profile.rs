//! Bounded time series and quiet intervals on the source sample clock.

use super::{SoundBuffer, check};
use auris_core::AudioBuffer;
use auris_dsp::band_energy::measure_band_energy;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::sync::atomic::AtomicBool;

const MAX_WINDOWS: usize = 256;
const MAX_QUIET_REGIONS: usize = 128;
const QUIET_HOP_MS: f64 = 5.0;

/// Optional time-resolved measurements for cut selection and sound comparison.
#[derive(Debug, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ProfileOptions {
    /// Requested broadband RMS/peak window in milliseconds, 5..250 (default 10).
    /// Longer inputs may use a larger actual window to keep at most 256 points.
    #[schemars(range(min = 5, max = 250))]
    pub window_ms: Option<u32>,
    /// RMS at or below this level counts as quiet in a 5 ms window, -120..0 dBFS (default -55).
    #[schemars(range(min = -120, max = 0))]
    pub silence_threshold_dbfs: Option<f64>,
    /// Shortest quiet region to return, 5..1000 ms (default 20).
    #[schemars(range(min = 5, max = 1000))]
    pub minimum_silence_ms: Option<u32>,
    /// Include fixed-band RMS levels at 50 ms or longer (default true).
    pub include_bands: Option<bool>,
}

impl ProfileOptions {
    pub(super) fn validate(&self) -> Result<(), String> {
        if self.window_ms.is_some_and(|ms| !(5..=250).contains(&ms))
            || self
                .silence_threshold_dbfs
                .is_some_and(|db| !(-120.0..=0.0).contains(&db))
            || self
                .minimum_silence_ms
                .is_some_and(|ms| !(5..=1000).contains(&ms))
        {
            return Err("Use window_ms 5..250, silence_threshold_dbfs -120..0 and minimum_silence_ms 5..1000".into());
        }
        Ok(())
    }
}

#[derive(Default)]
struct Levels {
    sum_squares: f64,
    peak: f64,
}

fn levels(audio: &AudioBuffer, start: usize, end: usize) -> Levels {
    let mut levels = Levels::default();
    for channel in audio.iter_channels() {
        for &sample in &channel[start..end] {
            let sample = f64::from(sample);
            levels.peak = levels.peak.max(sample.abs());
            levels.sum_squares += sample.powi(2);
        }
    }
    levels
}

fn power_dbfs(value: f64) -> Option<f64> {
    (value > 0.0).then(|| (100.0 * value.log10()).round() / 10.0)
}

pub(super) fn measure(
    source: &SoundBuffer,
    options: &ProfileOptions,
    cancelled: &AtomicBool,
) -> Result<Value, String> {
    let audio = &source.audio;
    let rate = audio.sample_rate();
    let frames = audio.frame_count();
    let channels = audio.channel_count();
    let frames_for_ms = |ms: f64| (ms * rate / 1000.0).round() as usize;
    let hop = frames_for_ms(QUIET_HOP_MS);
    let window = frames_for_ms(f64::from(options.window_ms.unwrap_or(10)))
        .max(frames.div_ceil(MAX_WINDOWS))
        .div_ceil(hop)
        * hop;
    let threshold_dbfs = options.silence_threshold_dbfs.unwrap_or(-55.0);
    let quiet_power = 10.0_f64.powf(threshold_dbfs / 10.0);
    let minimum_silence_ms = options.minimum_silence_ms.unwrap_or(20);
    let minimum_frames = (f64::from(minimum_silence_ms) * rate / 1000.0).ceil() as usize;
    let mut rms = Vec::with_capacity(frames.div_ceil(window));
    let mut peak = Vec::with_capacity(rms.capacity());
    let mut quiet_regions = Vec::new();
    let mut quiet_region_count = 0;
    let mut quiet_start = None;
    let mut window_levels = Levels::default();
    let mut window_start = 0;
    for start in (0..frames).step_by(hop) {
        check(cancelled)?;
        let end = (start + hop).min(frames);
        let measurement = levels(audio, start, end);
        window_levels.sum_squares += measurement.sum_squares;
        window_levels.peak = window_levels.peak.max(measurement.peak);
        if end.is_multiple_of(window) || end == frames {
            let count = ((end - window_start) * channels) as f64;
            rms.push(power_dbfs(window_levels.sum_squares / count));
            peak.push(power_dbfs(window_levels.peak.powi(2)));
            window_levels = Levels::default();
            window_start = end;
        }
        let quiet = measurement.sum_squares / ((end - start) * channels) as f64 <= quiet_power;
        if quiet {
            quiet_start.get_or_insert(start);
        }
        if (!quiet || end == frames)
            && let Some(from) = quiet_start.take()
        {
            let to = if quiet { end } else { start };
            if to - from >= minimum_frames {
                quiet_region_count += 1;
                if quiet_regions.len() < MAX_QUIET_REGIONS {
                    quiet_regions
                        .push(json!({"start":source.position(from),"end":source.position(to)}));
                }
            }
        }
    }
    let mut report = json!({
        "sample_rate":rate,
        "start":source.position(0),"end":source.position(frames),
        "broadband":{"window_frames":window,"rms_dbfs":rms,"peak_dbfs":peak},
        "quiet":{"window_frames":hop,"threshold_dbfs":threshold_dbfs,
                 "minimum_ms":minimum_silence_ms,"region_count":quiet_region_count,
                 "truncated":quiet_regions.len() < quiet_region_count,"regions":quiet_regions}
    });
    if options.include_bands.unwrap_or(true) {
        let measured = measure_band_energy(audio, window, cancelled)
            .ok_or("Could not measure band energy for this sound")?;
        let band_rms: Vec<_> = measured
            .mean_square
            .into_iter()
            .map(|row| row.into_iter().map(power_dbfs).collect::<Vec<_>>())
            .collect();
        report["bands"] = json!({
            "window_frames":measured.window_frames,"bounds_hz":measured.bands_hz,"rms_dbfs":band_rms
        });
    }
    Ok(report)
}
