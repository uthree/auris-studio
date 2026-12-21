//! `auris.fx.pitch_shift` — moves the pitch without changing the timing, in real time.
//!
//! The classic two-tap delay-line shifter: a read head that moves through a short delay line at
//! a different speed from the write head plays the signal back transposed, and it has to jump
//! back when it runs out of line. Two heads half a window apart, each faded out as it nears its
//! jump, hide the jumps. It is not transparent — a sustained tone through it beats faintly at the
//! window rate, and a big shift down smears transients — but it costs nothing and it is what a
//! monster voice, a chipmunk or a detuned double has always been made with.
//!
//! [`crate::stretch`] is the offline, better-sounding way to move a recording's pitch; this is
//! the one that can sit on a track and be automated.

use auris_core::AudioBuffer;
use auris_core::param::{ParamDescriptor, ParamId};
use auris_core::plugin::{
    Effect, Parameterized, PluginCategory, PluginDescriptor, PrepareContext, ProcessContext,
};

use crate::bank::ParamBank;
use crate::delay_line::DelayLine;
use crate::smooth::SmoothedValue;

const P_SEMITONES: u32 = 0;
const P_CENTS: u32 = 1;
const P_WINDOW_MS: u32 = 2;
const P_MIX: u32 = 3;

/// The longest window, in milliseconds; the delay line is sized for it in `prepare`.
const MAX_WINDOW_MS: f32 = 100.0;

/// How long a mix change takes to glide, in seconds.
const MIX_SMOOTHING_SECONDS: f32 = 0.020;

/// A two-tap delay-line pitch shifter.
pub struct PitchShifter {
    params: ParamBank,
    sample_rate: f32,
    lines: Vec<DelayLine>,
    mix: SmoothedValue,
    /// Where the first head is in its sweep across the window, `0..1`.
    phase: f32,
}

impl Default for PitchShifter {
    fn default() -> Self {
        Self::new()
    }
}

impl PitchShifter {
    /// A new pitch shifter: up an octave, fully wet.
    pub fn new() -> Self {
        let descriptors = vec![
            ParamDescriptor::new(P_SEMITONES, "semitones", "Semitones", -24.0, 24.0, 12.0)
                .with_steps(49)
                .with_description("Coarse pitch shift in whole semitones (−24 to +24) without changing timing."),
            ParamDescriptor::new(P_CENTS, "cents", "Cents", -100.0, 100.0, 0.0)
                .with_description("Fine pitch shift in cents (100 cents = 1 semitone); small values create thick detuned doubling."),
            ParamDescriptor::new(
                P_WINDOW_MS,
                "window_ms",
                "Window",
                20.0,
                MAX_WINDOW_MS,
                50.0,
            )
            .with_description("Crossfade grain window length in milliseconds; shorter preserves transients, longer smooths sustained tones."),
            ParamDescriptor::percent(P_MIX, "mix", "Mix", 1.0)
                .with_description("Dry/wet balance between the original pitch (0%) and shifted voice (100%)."),
        ];
        let sample_rate = 48_000.0;
        let mut plugin = Self {
            params: ParamBank::new(descriptors),
            sample_rate,
            lines: Vec::new(),
            mix: SmoothedValue::new(1.0, MIX_SMOOTHING_SECONDS, sample_rate),
            phase: 0.0,
        };
        plugin.mix.snap_to(plugin.params.at(P_MIX));
        plugin
    }

    fn ratio(&self) -> f32 {
        let semitones = self.params.at(P_SEMITONES) + self.params.at(P_CENTS) / 100.0;
        (semitones / 12.0).exp2()
    }

    fn window_samples(&self) -> f32 {
        let window = self.params.at(P_WINDOW_MS) * self.sample_rate / 1_000.0;
        let capacity = self.lines.first().map_or(0, DelayLine::max_delay_samples) as f32;
        window.min(capacity - 2.0).max(1.0)
    }
}

impl Parameterized for PitchShifter {
    fn parameters(&self) -> &[ParamDescriptor] {
        self.params.descriptors()
    }

    fn param(&self, id: ParamId) -> f32 {
        self.params.get(id)
    }

    fn set_param(&mut self, id: ParamId, value: f32) {
        self.params.set(id, value);
    }
}

impl Effect for PitchShifter {
    fn descriptor(&self) -> PluginDescriptor {
        PluginDescriptor::effect(
            "auris.fx.pitch_shift",
            "Pitch Shifter",
            "Moves the pitch without changing the timing, with two crossfaded delay taps",
            PluginCategory::Modulation,
        )
    }

    fn prepare(&mut self, ctx: &PrepareContext) {
        self.sample_rate = ctx.sample_rate as f32;
        let capacity = (MAX_WINDOW_MS * self.sample_rate / 1_000.0).ceil() as usize + 4;
        self.lines.clear();
        self.lines
            .resize_with(ctx.channel_count.max(1), || DelayLine::new(capacity));
        self.mix.set_time(MIX_SMOOTHING_SECONDS, self.sample_rate);
        self.mix.snap_to(self.params.at(P_MIX));
        self.phase = 0.0;
    }

    fn reset(&mut self) {
        for line in &mut self.lines {
            line.reset();
        }
        self.phase = 0.0;
        self.mix.snap_to(self.params.at(P_MIX));
    }

    fn tail_frames(&self) -> usize {
        (MAX_WINDOW_MS * self.sample_rate / 1_000.0).ceil() as usize
    }

    fn process(&mut self, buffer: &mut AudioBuffer, _ctx: &ProcessContext) {
        if self.lines.is_empty() {
            return;
        }
        self.mix.set_target(self.params.at(P_MIX));
        let window = self.window_samples();
        // The heads' delay shrinks by `ratio - 1` samples per sample: faster than the writer
        // reads higher, slower reads lower.
        let step = (1.0 - self.ratio()) / window;
        let channels = buffer.channel_count().min(self.lines.len());
        for frame in 0..buffer.frame_count() {
            let mix = self.mix.next_value();
            let first = self.phase;
            let second = (first + 0.5).fract();
            // A sine-squared pair sums to one, so the crossfade holds the level steady.
            let fade_first = (std::f32::consts::PI * first).sin().powi(2);
            let fade_second = 1.0 - fade_first;
            for (channel, line) in self.lines.iter_mut().enumerate().take(channels) {
                let dry = buffer.channel(channel)[frame];
                line.write(dry);
                let wet = line.read(1.0 + first * window) * fade_first
                    + line.read(1.0 + second * window) * fade_second;
                buffer.channel_mut(channel)[frame] = dry + (wet - dry) * mix;
            }
            self.phase = (self.phase + step).rem_euclid(1.0);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SR: f64 = 48_000.0;

    fn shifted(semitones: f32, hz: f64) -> f64 {
        let frames = 48_000;
        let mut shifter = PitchShifter::new();
        shifter.set_param_by_key("semitones", semitones);
        shifter.prepare(&PrepareContext::new(SR, frames, 1));
        let mut buffer = AudioBuffer::new(1, frames, SR);
        for (n, sample) in buffer.channel_mut(0).iter_mut().enumerate() {
            *sample = (std::f64::consts::TAU * hz * n as f64 / SR).sin() as f32 * 0.5;
        }
        shifter.process(
            &mut buffer,
            &ProcessContext::realtime(SR, frames, 0, 120.0, true),
        );
        // The strongest partial, by correlation, among candidates a semitone grid apart.
        (-30..=30)
            .map(|step| hz * 2f64.powf(f64::from(step) / 12.0))
            .map(|candidate| {
                let (mut re, mut im) = (0.0f64, 0.0f64);
                for (n, sample) in buffer.channel(0)[4_800..].iter().enumerate() {
                    let angle = std::f64::consts::TAU * candidate * n as f64 / SR;
                    re += f64::from(*sample) * angle.cos();
                    im += f64::from(*sample) * angle.sin();
                }
                (candidate, re * re + im * im)
            })
            .max_by(|a, b| a.1.total_cmp(&b.1))
            .unwrap()
            .0
    }

    #[test]
    fn the_strongest_partial_moves_by_the_interval_asked_for() {
        assert!((shifted(12.0, 440.0) - 880.0).abs() < 1.0);
        assert!((shifted(-5.0, 440.0) - 440.0 * 2f64.powf(-5.0 / 12.0)).abs() < 1.0);
        assert!((shifted(0.0, 440.0) - 440.0).abs() < 1.0);
    }
}
