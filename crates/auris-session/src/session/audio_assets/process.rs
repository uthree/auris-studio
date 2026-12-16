//! What `audio_assets process` does to the samples once the window is cut out.
//!
//! The steps run in a fixed order — reverse, pitch, stretch, fades, normalise — because each one
//! means something only before or after another: a fade written before a reverse would end up at
//! the wrong end, and a peak measured before a pitch change is the peak of a different waveform.

use std::sync::atomic::{AtomicBool, Ordering};

use auris_core::AudioBuffer;
use auris_core::project::{MAX_STRETCH, MIN_STRETCH};
use auris_dsp::stretch::time_stretch_cancellable;
use auris_io::import::{MAX_IMPORT_SAMPLES, resample_buffer_cancellable};

use super::check;

/// Widest pitch change one process accepts, in semitones either way.
///
/// Two octaves is what varispeed can do inside the stretcher's own 4:1 limit, which is the bound
/// a length-keeping shift runs into first.
pub const MAX_PITCH_SEMITONES: f32 = 24.0;

/// The sample-level steps of one process, after the crop.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct AudioProcessing {
    /// Reverse each channel.
    pub reverse: bool,
    /// Transpose by this many semitones.
    pub pitch_semitones: Option<f32>,
    /// Keep the length through a pitch change (a pitch shift) instead of letting it follow the
    /// speed (varispeed, as a tape or a sampler does).
    pub keep_length: bool,
    /// Make it this many times as long without moving its pitch.
    pub stretch: Option<f64>,
    /// A linear fade from silence over the first this many seconds.
    pub fade_in_seconds: Option<f64>,
    /// A linear fade to silence over the last this many seconds.
    pub fade_out_seconds: Option<f64>,
    /// Scale so the loudest sample reaches this many dBFS.
    pub normalize_peak_db: Option<f32>,
}

impl AudioProcessing {
    /// Whether any step changes the samples.
    pub fn is_identity(&self) -> bool {
        !self.reverse
            && self
                .pitch_semitones
                .is_none_or(|semitones| semitones == 0.0)
            && self.stretch.is_none_or(|ratio| ratio == 1.0)
            && self.fade_in_seconds.is_none_or(|seconds| seconds == 0.0)
            && self.fade_out_seconds.is_none_or(|seconds| seconds == 0.0)
            && self.normalize_peak_db.is_none()
    }

    /// Refuses values no step can honour, before any work is done.
    pub fn validate(&self) -> Result<(), String> {
        if let Some(semitones) = self.pitch_semitones
            && (!semitones.is_finite() || semitones.abs() > MAX_PITCH_SEMITONES)
        {
            return Err(format!(
                "pitch_semitones must be within ±{MAX_PITCH_SEMITONES}"
            ));
        }
        if let Some(ratio) = self.stretch
            && (!ratio.is_finite() || !(MIN_STRETCH..=MAX_STRETCH).contains(&ratio))
        {
            return Err(format!(
                "stretch must be within {MIN_STRETCH}..={MAX_STRETCH}"
            ));
        }
        for (name, value) in [
            ("fade_in_seconds", self.fade_in_seconds),
            ("fade_out_seconds", self.fade_out_seconds),
        ] {
            if value.is_some_and(|seconds| !seconds.is_finite() || seconds < 0.0) {
                return Err(format!("{name} must be zero or more"));
            }
        }
        if self
            .normalize_peak_db
            .is_some_and(|db| !db.is_finite() || db > 0.0)
        {
            return Err("normalize_peak_db must be at most 0 dBFS".into());
        }
        Ok(())
    }

    pub(super) fn validate_extent(&self, frames: usize, channels: usize) -> Result<(), String> {
        let factor = self.pitch_factor();
        let input = frames as f64;
        let pitched = if self.keep_length {
            input
        } else {
            (input / factor).ceil()
        };
        let intermediate = if self.keep_length {
            (input * factor).ceil()
        } else {
            pitched
        };
        let output = (pitched * self.stretch.unwrap_or(1.0)).ceil();
        if input.max(intermediate).max(output) * channels as f64 > MAX_IMPORT_SAMPLES as f64 {
            return Err("The processed audio would exceed the audio import size limit".into());
        }
        Ok(())
    }

    fn pitch_factor(&self) -> f64 {
        2f64.powf(f64::from(self.pitch_semitones.unwrap_or(0.0)) / 12.0)
    }
}

/// Plays `buffer` at `factor` times its speed: higher and shorter above one, as a tape does.
fn varispeed(
    mut buffer: AudioBuffer,
    factor: f64,
    cancelled: impl Fn() -> bool,
) -> Result<AudioBuffer, String> {
    let rate = buffer.sample_rate();
    buffer.set_sample_rate(rate * factor);
    resample_buffer_cancellable(&buffer, rate, cancelled).map_err(|error| error.to_string())
}

/// Runs the steps of `processing` over `buffer`, in their fixed order.
pub fn process_audio(
    buffer: AudioBuffer,
    processing: &AudioProcessing,
) -> Result<AudioBuffer, String> {
    process_audio_cancellable(buffer, processing, &AtomicBool::new(false))
}

pub(super) fn process_audio_cancellable(
    mut buffer: AudioBuffer,
    processing: &AudioProcessing,
    cancelled: &AtomicBool,
) -> Result<AudioBuffer, String> {
    check(cancelled)?;
    processing.validate()?;
    processing.validate_extent(buffer.frame_count(), buffer.channel_count())?;
    let stopped = || cancelled.load(Ordering::Relaxed);
    let stretch = |input: &AudioBuffer, ratio| {
        time_stretch_cancellable(input, ratio, stopped)
            .ok_or_else(|| "Audio operation cancelled".to_owned())
    };
    let rate = buffer.sample_rate();
    if processing.reverse {
        for channel in 0..buffer.channel_count() {
            check(cancelled)?;
            buffer.channel_mut(channel).reverse();
        }
    }
    if processing
        .pitch_semitones
        .is_some_and(|semitones| semitones != 0.0)
    {
        let factor = processing.pitch_factor();
        if processing.keep_length {
            // Stretch to the length varispeed will then take back off: the pitch moves and the
            // duration comes out where it started.
            buffer = stretch(&buffer, factor)?;
        }
        buffer = varispeed(buffer, factor, stopped)?;
    }
    if let Some(ratio) = processing.stretch.filter(|r| *r != 1.0) {
        buffer = stretch(&buffer, ratio)?;
    }
    let frames = buffer.frame_count();
    let fade_frames = |seconds: Option<f64>| {
        seconds.map_or(0, |seconds| ((seconds * rate).round() as usize).min(frames))
    };
    let (fade_in, fade_out) = (
        fade_frames(processing.fade_in_seconds),
        fade_frames(processing.fade_out_seconds),
    );
    for channel in 0..buffer.channel_count() {
        check(cancelled)?;
        let samples = buffer.channel_mut(channel);
        for (index, sample) in samples.iter_mut().take(fade_in).enumerate() {
            *sample *= index as f32 / fade_in as f32;
        }
        for (index, sample) in samples.iter_mut().rev().take(fade_out).enumerate() {
            *sample *= index as f32 / fade_out as f32;
        }
    }
    if let Some(target) = processing.normalize_peak_db {
        let peak = buffer.peak();
        if peak <= 0.0 {
            return Err("the audio is silent, so there is no level to normalise".into());
        }
        let amplitude = 10.0_f32.powf(target / 20.0);
        for channel in 0..buffer.channel_count() {
            check(cancelled)?;
            for sample in buffer.channel_mut(channel) {
                *sample = (*sample / peak) * amplitude;
            }
        }
    }
    Ok(buffer)
}

#[cfg(test)]
mod tests {
    use super::*;
    use auris_core::param::gain_to_db;

    const RATE: f64 = 48_000.0;

    fn sine(hz: f64, seconds: f64) -> AudioBuffer {
        let frames = (seconds * RATE) as usize;
        let samples = (0..frames)
            .map(|i| (std::f64::consts::TAU * hz * i as f64 / RATE).sin() as f32 * 0.5)
            .collect();
        AudioBuffer::from_planar(vec![samples], RATE).unwrap()
    }

    /// Frequency by counting rising zero crossings over the middle of the buffer.
    fn frequency(buffer: &AudioBuffer) -> f64 {
        let samples = buffer.channel(0);
        let (from, to) = (samples.len() / 4, samples.len() * 3 / 4);
        let crossings = samples[from..to]
            .windows(2)
            .filter(|pair| pair[0] < 0.0 && pair[1] >= 0.0)
            .count();
        crossings as f64 / ((to - from) as f64 / RATE)
    }

    #[test]
    fn varispeed_up_an_octave_doubles_the_pitch_and_halves_the_length() {
        let out = process_audio(
            sine(440.0, 1.0),
            &AudioProcessing {
                pitch_semitones: Some(12.0),
                ..Default::default()
            },
        )
        .unwrap();
        assert!((frequency(&out) - 880.0).abs() < 8.0, "{}", frequency(&out));
        assert!((out.frame_count() as f64 - RATE / 2.0).abs() < 64.0);
    }

    #[test]
    fn a_pitch_shift_keeps_the_length() {
        let out = process_audio(
            sine(440.0, 1.0),
            &AudioProcessing {
                pitch_semitones: Some(-7.0),
                keep_length: true,
                ..Default::default()
            },
        )
        .unwrap();
        let expected = 440.0 * 2f64.powf(-7.0 / 12.0);
        assert!(
            (frequency(&out) - expected).abs() < 6.0,
            "{}",
            frequency(&out)
        );
        assert!(
            (out.frame_count() as f64 - RATE).abs() < 256.0,
            "{}",
            out.frame_count()
        );
    }

    #[test]
    fn a_stretch_keeps_the_pitch() {
        let out = process_audio(
            sine(440.0, 1.0),
            &AudioProcessing {
                stretch: Some(1.5),
                ..Default::default()
            },
        )
        .unwrap();
        assert!((frequency(&out) - 440.0).abs() < 6.0);
        assert!((out.frame_count() as f64 - RATE * 1.5).abs() < 256.0);
    }

    #[test]
    fn fades_and_normalisation_shape_the_ends_and_the_level() {
        let out = process_audio(
            sine(100.0, 1.0),
            &AudioProcessing {
                fade_in_seconds: Some(0.1),
                fade_out_seconds: Some(0.1),
                normalize_peak_db: Some(-3.0),
                ..Default::default()
            },
        )
        .unwrap();
        assert_eq!(out.sample(0, 0), 0.0);
        assert!(out.sample(0, out.frame_count() - 1).abs() < 1e-6);
        assert!((gain_to_db(out.peak()) + 3.0).abs() < 0.01);
    }

    #[test]
    fn out_of_range_requests_are_refused() {
        for bad in [
            AudioProcessing {
                pitch_semitones: Some(30.0),
                ..Default::default()
            },
            AudioProcessing {
                stretch: Some(10.0),
                ..Default::default()
            },
            AudioProcessing {
                normalize_peak_db: Some(3.0),
                ..Default::default()
            },
        ] {
            assert!(process_audio(sine(440.0, 0.1), &bad).is_err());
        }
        assert!(AudioProcessing::default().is_identity());
    }
}
