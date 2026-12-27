//! A compact guitar amplifier and analytic speaker-cabinet approximation.
//!
//! A tone stack precedes one soft-clipping stage. Eight-times oversampling
//! suppresses folded distortion harmonics; the optional cabinet follows decimation.
//! This is a playable generic model, not a circuit or measured-IR replica of a named amp.
//!
//! Watched, it publishes [`ResonanceKind::Shaper`]: the curve is [`guitar_amp_curve`], the trace
//! recent samples on it as they reach the clipping, and so after the tone stack, and the response
//! [`guitar_amp_response_db`]. The values are the parameters in their own order, the drive and the
//! output where they have glided to.

use std::borrow::Cow;
use std::sync::Arc;

use auris_core::param::{db_to_gain, gain_to_db};
use auris_core::resonance::{RESONANCE_CURVE, ResonanceKind, ResonanceMonitor, response_hz};
use auris_core::{
    AudioBuffer, Effect, ParamDescriptor, ParamId, Parameterized, PluginCategory, PluginDescriptor,
    PrepareContext, ProcessContext,
};

use crate::telemetry::{Telemetry, TelemetryCurve, TelemetryResponse, curve, stride};
use crate::{Biquad, BiquadCoefficients, SmoothedValue, bank::ParamBank, settled};

const FACTOR: usize = 8;
const TAPS: usize = 257;
const LATENCY: usize = (TAPS - 1) / FACTOR;
const CABINET_CHOICES: [Cow<'static, str>; 3] = [
    Cow::Borrowed("Bypass"),
    Cow::Borrowed("Open"),
    Cow::Borrowed("Closed"),
];

fn kernel() -> [f32; TAPS] {
    let mut taps = std::array::from_fn(|index| {
        let x = index as f64 - (TAPS - 1) as f64 / 2.0;
        let cutoff = 0.45 / FACTOR as f64;
        let sinc = if x == 0.0 {
            2.0 * cutoff
        } else {
            (std::f64::consts::TAU * cutoff * x).sin() / (std::f64::consts::PI * x)
        };
        let phase = std::f64::consts::TAU * index as f64 / (TAPS - 1) as f64;
        (sinc * (0.42 - 0.5 * phase.cos() + 0.08 * (2.0 * phase).cos())) as f32
    });
    let sum: f32 = taps.iter().sum();
    for tap in &mut taps {
        *tap /= sum;
    }
    taps
}

#[derive(Clone)]
struct Channel {
    tone: [Biquad; 3],
    dc: Biquad,
    cabinet: [Biquad; 6],
    input: [f32; TAPS.div_ceil(FACTOR)],
    output: [f32; TAPS],
    input_cursor: usize,
    output_cursor: usize,
}

impl Default for Channel {
    fn default() -> Self {
        Self {
            tone: Default::default(),
            dc: Default::default(),
            cabinet: Default::default(),
            input: [0.0; TAPS.div_ceil(FACTOR)],
            output: [0.0; TAPS],
            input_cursor: 0,
            output_cursor: 0,
        }
    }
}

// Use a single knee so the tone stack controls coloration independently of a
// second clipping stage. Zero dB drive keeps unity small-signal gain.
fn saturate(input: f32, drive: f32) -> f32 {
    (input * drive).tanh()
}

/// What the preamp makes of every sample from -1 to 1, as `[in, out]`.
pub fn guitar_amp_curve(drive_db: f32) -> TelemetryCurve {
    let drive = db_to_gain(drive_db);
    curve(|along| {
        let sample = 2.0 * along - 1.0;
        [sample, saturate(sample, drive)]
    })
}

/// The colour of the amplifier: what the tone stack and the speaker do to each frequency, in
/// decibels at [`response_hz`]. `cabinet` is the parameter's value, zero for no speaker.
pub fn guitar_amp_response_db(
    bass_db: f32,
    middle_db: f32,
    treble_db: f32,
    cabinet: f32,
    sample_rate: f64,
) -> TelemetryResponse {
    let tone = tone_stack(sample_rate, [bass_db, middle_db, treble_db]);
    let speaker = if cabinet >= 0.5 {
        speaker(sample_rate, cabinet)
    } else {
        [BiquadCoefficients::identity(); 6]
    };
    std::array::from_fn(|index| {
        let hz = response_hz(index);
        tone.iter()
            .chain(&speaker)
            .map(|filter| filter.magnitude_db(hz, sample_rate))
            .sum()
    })
}

/// The tone controls, in the order the signal meets them.
fn tone_stack(rate: f64, [bass, middle, treble]: [f32; 3]) -> [BiquadCoefficients; 3] {
    [
        BiquadCoefficients::low_shelf(rate, 150.0, 0.707, bass),
        BiquadCoefficients::peaking(rate, 750.0, 0.8, middle),
        BiquadCoefficients::high_shelf(rate, 3000.0, 0.707, treble),
    ]
}

/// The speaker in its box, open-backed or closed.
fn speaker(rate: f64, cabinet: f32) -> [BiquadCoefficients; 6] {
    let closed = cabinet >= 1.5;
    [
        BiquadCoefficients::highpass(rate, if closed { 85.0 } else { 65.0 }, 0.707),
        BiquadCoefficients::peaking(rate, if closed { 140.0 } else { 110.0 }, 1.0, 3.0),
        BiquadCoefficients::peaking(rate, 400.0, 0.9, -3.0),
        BiquadCoefficients::peaking(rate, 1600.0, 0.7, 2.0),
        BiquadCoefficients::lowpass(rate, if closed { 3800.0 } else { 4800.0 }, 0.707),
        BiquadCoefficients::lowpass(rate, if closed { 3800.0 } else { 4800.0 }, 0.707),
    ]
}

impl Channel {
    fn next(&mut self, input: f32, drive: f32, taps: &[f32; TAPS], cabinet: bool) -> f32 {
        let input = self.tone.iter_mut().fold(settled(input), |sample, filter| {
            filter.process_sample(sample)
        });
        self.input[self.input_cursor] = input;
        let mut sample = 0.0;
        for phase in 0..FACTOR {
            let mut interpolated = 0.0;
            for (delay, tap) in taps.iter().skip(phase).step_by(FACTOR).enumerate() {
                let index = (self.input_cursor + self.input.len() - delay) % self.input.len();
                interpolated += *tap * self.input[index];
            }
            self.output[self.output_cursor] = self
                .dc
                .process_sample(saturate(interpolated * FACTOR as f32, drive));
            if phase == 0 {
                for (delay, tap) in taps.iter().enumerate() {
                    sample += *tap * self.output[(self.output_cursor + TAPS - delay) % TAPS];
                }
            }
            self.output_cursor = (self.output_cursor + 1) % TAPS;
        }
        self.input_cursor = (self.input_cursor + 1) % self.input.len();
        // Decimate at phase zero. Compensate the fixed FIR delay through the Effect API.
        let filtered = self
            .cabinet
            .iter_mut()
            .fold(sample, |sample, filter| filter.process_sample(sample));
        if cabinet { filtered } else { sample }
    }

    /// The last sample to come out of the tone stack, which is the next to be clipped.
    fn driven(&self) -> f32 {
        self.input[(self.input_cursor + self.input.len() - 1) % self.input.len()]
    }

    fn reset(&mut self) {
        self.input.fill(0.0);
        self.output.fill(0.0);
        self.input_cursor = 0;
        self.output_cursor = 0;
        self.dc.reset();
        for filter in self.tone.iter_mut().chain(&mut self.cabinet) {
            filter.reset();
        }
    }
}

/// Oversampled guitar saturation, tone controls and optional speaker coloration.
///
/// Use after a DI instrument or recording. Drive near 0 dB supplies a clean starting
/// point, 12 dB crunch and 28 dB a more sustained lead; input level affects the result.
pub struct GuitarAmp {
    params: ParamBank,
    channels: Vec<Channel>,
    taps: [f32; TAPS],
    rate: f64,
    drive: SmoothedValue,
    output: SmoothedValue,
    telemetry: Telemetry,
    /// What was last published of the filters, until one of them changes.
    response: Option<TelemetryResponse>,
}

impl Default for GuitarAmp {
    fn default() -> Self {
        Self::new()
    }
}

impl GuitarAmp {
    /// Stable plugin identifier stored in projects.
    pub const ID: &str = "auris.fx.guitar_amp";

    /// Builds an amplifier; per-channel state is allocated in `prepare`.
    pub fn new() -> Self {
        Self {
            params: ParamBank::new(vec![
                ParamDescriptor::decibels(0u32, "drive_db", "Drive", 0.0, 48.0, 12.0)
                    .with_description("Preamp input gain driving tube-style saturation (0-6 clean, 18-24 rhythm, 28-34 lead)."),
                ParamDescriptor::decibels(1u32, "bass_db", "Bass", -12.0, 12.0, 0.0)
                    .with_description("Low-shelf tone control around 150 Hz."),
                ParamDescriptor::decibels(2u32, "mid_db", "Middle", -12.0, 12.0, 0.0)
                    .with_description("Midrange peaking tone control around 750 Hz."),
                ParamDescriptor::decibels(3u32, "treble_db", "Treble", -12.0, 12.0, 0.0)
                    .with_description("High-shelf tone control around 3 kHz."),
                ParamDescriptor::new(4u32, "cabinet", "Cabinet", 0.0, 2.0, 1.0)
                    .with_choices(&CABINET_CHOICES)
                    .with_description("Speaker cabinet filter: Off (direct), Open (brighter), or Closed (tighter low end)."),
                ParamDescriptor::decibels(5u32, "output_db", "Output", -30.0, 12.0, -6.0)
                    .with_description("Post-cabinet output level trim."),
            ]),
            channels: Vec::new(),
            taps: kernel(),
            rate: 48_000.0,
            drive: SmoothedValue::new(10.0_f32.powf(12.0 / 20.0), 0.02, 48_000.0),
            output: SmoothedValue::new(10.0_f32.powf(-6.0 / 20.0), 0.02, 48_000.0),
            telemetry: Telemetry::new(ResonanceKind::Shaper),
            response: None,
        }
    }

    fn configure(&mut self) {
        let tone = tone_stack(self.rate, [1, 2, 3].map(|index| self.params.at(index)));
        let cabinet = speaker(self.rate, self.params.at(4));
        self.response = None;
        for channel in &mut self.channels {
            for (filter, coefficients) in channel.tone.iter_mut().zip(tone) {
                filter.set_coefficients(coefficients);
            }
            for (filter, coefficients) in channel.cabinet.iter_mut().zip(cabinet) {
                filter.set_coefficients(coefficients);
            }
            channel.dc.set_coefficients(BiquadCoefficients::highpass(
                self.rate * FACTOR as f64,
                25.0,
                0.707,
            ));
        }
    }
}

impl Parameterized for GuitarAmp {
    fn parameters(&self) -> &[ParamDescriptor] {
        self.params.descriptors()
    }
    fn param(&self, id: ParamId) -> f32 {
        self.params.get(id)
    }
    fn set_param(&mut self, id: ParamId, value: f32) {
        if self.params.set(id, value) {
            self.drive
                .set_target(10.0_f32.powf(self.params.at(0) / 20.0));
            self.output
                .set_target(10.0_f32.powf(self.params.at(5) / 20.0));
            if (1..=4).contains(&id.0) {
                self.configure();
            }
        }
    }
}

impl Effect for GuitarAmp {
    fn descriptor(&self) -> PluginDescriptor {
        PluginDescriptor::effect(
            Self::ID,
            "Guitar Amp",
            "Oversampled amplifier, tone stack and open/closed speaker cabinet",
            PluginCategory::Distortion,
        )
    }
    fn prepare(&mut self, ctx: &PrepareContext) {
        self.rate = if ctx.sample_rate.is_finite() {
            ctx.sample_rate.clamp(8000.0, 192000.0)
        } else {
            48000.0
        };
        self.channels = vec![Channel::default(); ctx.channel_count];
        self.drive.set_time(0.02, self.rate as f32);
        self.output.set_time(0.02, self.rate as f32);
        self.telemetry.prepare(self.rate as f32);
        self.configure();
        self.reset();
    }
    fn reset(&mut self) {
        self.telemetry.reset();
        for channel in &mut self.channels {
            channel.reset();
        }
        self.drive.snap_to(10.0_f32.powf(self.params.at(0) / 20.0));
        self.output.snap_to(10.0_f32.powf(self.params.at(5) / 20.0));
    }
    fn process(&mut self, buffer: &mut AudioBuffer, ctx: &ProcessContext) {
        let mut view = self.telemetry.open(buffer);
        let frames = buffer.frame_count().min(ctx.block_frames);
        let cabinet = self.params.at(4) >= 0.5;
        let stride = stride(frames);
        for frame in 0..frames {
            let drive = self.drive.next_value();
            let output = self.output.next_value();
            for (state, samples) in self.channels.iter_mut().zip(buffer.channels_mut()) {
                samples[frame] = state.next(samples[frame], drive, &self.taps, cabinet) * output;
            }
            if let Some(view) = &mut view
                && frame % stride == 0
                && !self.channels.is_empty()
            {
                // The channels in turn, so that a sound on one side only is still seen.
                let sample = self.channels[view.trace_len % self.channels.len()].driven();
                view.trace[view.trace_len] = [sample, saturate(sample, drive)];
                view.trace_len += 1;
            }
        }

        let rate = self.rate;
        let [bass, middle, treble, cabinet] = [1, 2, 3, 4].map(|index| self.params.at(index));
        let [drive_db, output_db] =
            [self.drive, self.output].map(|gain| gain_to_db(gain.current()));
        self.telemetry.close(buffer, view, |frame, _| {
            frame.curve = guitar_amp_curve(drive_db);
            frame.curve_len = RESONANCE_CURVE;
            frame.response = *self
                .response
                .get_or_insert_with(|| guitar_amp_response_db(bass, middle, treble, cabinet, rate));
            frame.values[..6]
                .copy_from_slice(&[drive_db, bass, middle, treble, cabinet, output_db]);
        });
    }
    fn resonance_monitor(&self) -> Option<Arc<ResonanceMonitor>> {
        Some(self.telemetry.monitor())
    }
    fn latency_frames(&self) -> usize {
        LATENCY
    }
    fn tail_frames(&self) -> usize {
        (self.rate * 0.2) as usize + LATENCY
    }
}

#[cfg(test)]
mod tests;
