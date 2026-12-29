//! `auris.fx.multiband` — 3-band Linkwitz-Riley upward/downward compressor (OTT style).
//!
//! Splits audio into Low / Mid / High bands using phase-coherent fourth-order Linkwitz-Riley
//! crossovers (two cascaded Butterworth sections per edge), then applies simultaneous downward
//! peak limiting and upward floor lifting per band — the signature modern synthesiser multiband
//! compressor heard in Serum, Vital and Ableton OTT.
//!
//! Watched, it publishes [`ResonanceKind::Dynamics`].

use std::sync::Arc;

use auris_core::AudioBuffer;
use auris_core::param::{ParamDescriptor, ParamId, ParamUnit, db_to_gain, gain_to_db};
use auris_core::plugin::{
    Effect, Parameterized, PluginCategory, PluginDescriptor, PrepareContext, ProcessContext,
};
use auris_core::resonance::{RESONANCE_CURVE, ResonanceKind, ResonanceMonitor};

use crate::bank::ParamBank;
use crate::biquad::{Biquad, BiquadCoefficients};
use crate::smooth::{SmoothedValue, one_pole_coefficient};
use crate::telemetry::{LOW_DB, Telemetry, level_curve, level_db};

const P_DEPTH: u32 = 0;
const P_UPWARD: u32 = 1;
const P_DOWNWARD: u32 = 2;
const P_TIME: u32 = 3;
const P_LOW_GAIN_DB: u32 = 4;
const P_MID_GAIN_DB: u32 = 5;
const P_HIGH_GAIN_DB: u32 = 6;
const P_OUTPUT_DB: u32 = 7;

const LOW_CROSS_HZ: f32 = 160.0;
const HIGH_CROSS_HZ: f32 = 2_500.0;
const BUTTERWORTH_Q: f32 = std::f32::consts::FRAC_1_SQRT_2;
const SMOOTH_SECONDS: f32 = 0.020;

/// Downward and upward thresholds per band (`[low, mid, high]`) in dBFS, matching classic OTT.
const DOWN_THRESH_DB: [f32; 3] = [-30.0, -28.0, -32.0];
const UP_THRESH_DB: [f32; 3] = [-42.0, -40.0, -44.0];
/// Maximum upward boost per band to prevent lifting silence or noise floor excessively.
const MAX_UPWARD_DB: f32 = 18.0;
/// Gate floor below which upward expansion stops lifting pure silence.
const UPWARD_GATE_DB: f32 = -72.0;

/// Per-channel Linkwitz-Riley 4th-order 3-band crossover filters.
#[derive(Clone)]
struct BandSplitter {
    lo_lp: [Biquad; 2],
    lo_hp: [Biquad; 2],
    hi_lp: [Biquad; 2],
    hi_hp: [Biquad; 2],
    /// All-pass phase match on the low band for flat summation at the upper crossover.
    lo_ap: [Biquad; 2],
}

impl BandSplitter {
    fn new(sample_rate: f64) -> Self {
        let mut s = Self {
            lo_lp: [Biquad::new(BiquadCoefficients::identity()); 2],
            lo_hp: [Biquad::new(BiquadCoefficients::identity()); 2],
            hi_lp: [Biquad::new(BiquadCoefficients::identity()); 2],
            hi_hp: [Biquad::new(BiquadCoefficients::identity()); 2],
            lo_ap: [Biquad::new(BiquadCoefficients::identity()); 2],
        };
        s.set_sample_rate(sample_rate);
        s
    }

    fn set_sample_rate(&mut self, sample_rate: f64) {
        let rate = sample_rate.max(1_000.0);
        let lo_fc = LOW_CROSS_HZ.min((rate * 0.4) as f32);
        let hi_fc = HIGH_CROSS_HZ.min((rate * 0.42) as f32);
        let lo_lp = BiquadCoefficients::lowpass(rate, lo_fc, BUTTERWORTH_Q);
        let lo_hp = BiquadCoefficients::highpass(rate, lo_fc, BUTTERWORTH_Q);
        let hi_lp = BiquadCoefficients::lowpass(rate, hi_fc, BUTTERWORTH_Q);
        let hi_hp = BiquadCoefficients::highpass(rate, hi_fc, BUTTERWORTH_Q);
        let hi_ap = BiquadCoefficients::allpass(rate, hi_fc, BUTTERWORTH_Q);
        for b in &mut self.lo_lp {
            b.set_coefficients(lo_lp);
        }
        for b in &mut self.lo_hp {
            b.set_coefficients(lo_hp);
        }
        for b in &mut self.hi_lp {
            b.set_coefficients(hi_lp);
        }
        for b in &mut self.hi_hp {
            b.set_coefficients(hi_hp);
        }
        for b in &mut self.lo_ap {
            b.set_coefficients(hi_ap);
        }
    }

    fn reset(&mut self) {
        for b in self
            .lo_lp
            .iter_mut()
            .chain(&mut self.lo_hp)
            .chain(&mut self.hi_lp)
            .chain(&mut self.hi_hp)
            .chain(&mut self.lo_ap)
        {
            b.reset();
        }
    }

    #[inline]
    fn split(&mut self, x: f32) -> [f32; 3] {
        let lo_a = self.lo_lp[0].process_sample(x);
        let lo_raw = self.lo_lp[1].process_sample(lo_a);
        let lo_ap_a = self.lo_ap[0].process_sample(lo_raw);
        let lo = self.lo_ap[1].process_sample(lo_ap_a);
        let upper_a = self.lo_hp[0].process_sample(x);
        let upper = self.lo_hp[1].process_sample(upper_a);
        let mid_a = self.hi_lp[0].process_sample(upper);
        let mid = self.hi_lp[1].process_sample(mid_a);
        let hi_a = self.hi_hp[0].process_sample(upper);
        let hi = self.hi_hp[1].process_sample(hi_a);
        [lo, mid, hi]
    }
}

/// Three-band upward/downward OTT-style multiband compressor.
pub struct MultibandCompressor {
    params: ParamBank,
    sample_rate: f32,
    splitters: Vec<BandSplitter>,
    band_env: [f32; 3],
    depth: SmoothedValue,
    output: SmoothedValue,
    band_gains: [SmoothedValue; 3],
    telemetry: Telemetry,
}

impl Default for MultibandCompressor {
    fn default() -> Self {
        Self::new()
    }
}

impl MultibandCompressor {
    /// Stable plugin registry id.
    pub const ID: &'static str = "auris.fx.multiband";

    /// Creates a new 3-band OTT-style compressor at balanced defaults.
    pub fn new() -> Self {
        let sample_rate = 48_000.0;
        let descriptors = vec![
            ParamDescriptor::percent(P_DEPTH, "depth", "Depth", 0.5)
                .with_description("Overall dry/wet blend of the multiband compression."),
            ParamDescriptor::percent(P_UPWARD, "upward", "Upward", 0.65).with_description(
                "Upward compression intensity lifting quiet detail in each band.",
            ),
            ParamDescriptor::percent(P_DOWNWARD, "downward", "Downward", 0.7)
                .with_description("Downward compression intensity taming loud peaks in each band."),
            ParamDescriptor::new(P_TIME, "time", "Time", 0.1, 2.0, 1.0)
                .with_unit(ParamUnit::Plain)
                .with_description("Attack and release time multiplier; lower values pump faster."),
            ParamDescriptor::decibels(P_LOW_GAIN_DB, "low_gain_db", "Low", -12.0, 12.0, 0.0)
                .with_description("Post-compression low band trim (< 160 Hz) in dB."),
            ParamDescriptor::decibels(P_MID_GAIN_DB, "mid_gain_db", "Mid", -12.0, 12.0, 0.0)
                .with_description("Post-compression mid band trim (160 Hz – 2.5 kHz) in dB."),
            ParamDescriptor::decibels(P_HIGH_GAIN_DB, "high_gain_db", "High", -12.0, 12.0, 0.0)
                .with_description("Post-compression high band trim (> 2.5 kHz) in dB."),
            ParamDescriptor::decibels(P_OUTPUT_DB, "output_db", "Output", -24.0, 18.0, 0.0)
                .with_description("Final output trim in dB."),
        ];
        let mut plugin = Self {
            params: ParamBank::new(descriptors),
            sample_rate,
            splitters: Vec::new(),
            band_env: [0.0; 3],
            depth: SmoothedValue::new(0.5, SMOOTH_SECONDS, sample_rate),
            output: SmoothedValue::new(1.0, SMOOTH_SECONDS, sample_rate),
            band_gains: std::array::from_fn(|_| {
                SmoothedValue::new(1.0, SMOOTH_SECONDS, sample_rate)
            }),
            telemetry: Telemetry::with_history(ResonanceKind::Dynamics, [LOW_DB, 0.0, 0.0, 0.0]),
        };
        plugin.snap_to_params();
        plugin
    }

    fn snap_to_params(&mut self) {
        self.depth.snap_to(self.params.at(P_DEPTH));
        self.output.snap_to(db_to_gain(self.params.at(P_OUTPUT_DB)));
        self.band_gains[0].snap_to(db_to_gain(self.params.at(P_LOW_GAIN_DB)));
        self.band_gains[1].snap_to(db_to_gain(self.params.at(P_MID_GAIN_DB)));
        self.band_gains[2].snap_to(db_to_gain(self.params.at(P_HIGH_GAIN_DB)));
    }

    /// Computes combined downward + upward static gain adjustment in dB for one band.
    #[inline]
    pub fn band_gain_db(level_db: f32, band: usize, upward: f32, downward: f32) -> f32 {
        if level_db <= UPWARD_GATE_DB {
            return 0.0;
        }
        let down_th = DOWN_THRESH_DB[band.min(2)];
        let up_th = UP_THRESH_DB[band.min(2)];
        let down = if level_db > down_th {
            -(level_db - down_th) * (0.85 * downward.clamp(0.0, 1.0))
        } else {
            0.0
        };
        let up = if level_db < up_th {
            // Smoothly taper upward lift toward UPWARD_GATE_DB so pure silence stays zero.
            let gate_fade = ((level_db - UPWARD_GATE_DB) / 12.0).clamp(0.0, 1.0);
            ((up_th - level_db) * (0.65 * upward.clamp(0.0, 1.0))).min(MAX_UPWARD_DB) * gate_fade
        } else {
            0.0
        };
        down + up
    }
}

impl Parameterized for MultibandCompressor {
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

impl Effect for MultibandCompressor {
    fn descriptor(&self) -> PluginDescriptor {
        PluginDescriptor::effect(
            Self::ID,
            "Multiband Comp",
            "Three-band OTT-style upward and downward dynamics processor",
            PluginCategory::Dynamics,
        )
    }

    fn prepare(&mut self, ctx: &PrepareContext) {
        self.sample_rate = ctx.sample_rate as f32;
        self.depth.set_time(SMOOTH_SECONDS, self.sample_rate);
        self.output.set_time(SMOOTH_SECONDS, self.sample_rate);
        for g in &mut self.band_gains {
            g.set_time(SMOOTH_SECONDS, self.sample_rate);
        }
        self.splitters.clear();
        self.splitters.resize_with(ctx.channel_count.max(1), || {
            BandSplitter::new(ctx.sample_rate)
        });
        self.band_env = [0.0; 3];
        self.telemetry.prepare(self.sample_rate);
        self.snap_to_params();
    }

    fn reset(&mut self) {
        for s in &mut self.splitters {
            s.reset();
        }
        self.band_env = [0.0; 3];
        self.telemetry.reset();
        self.snap_to_params();
    }

    fn process(&mut self, buffer: &mut AudioBuffer, _ctx: &ProcessContext) {
        let frames = buffer.frame_count();
        let channels = buffer.channel_count().min(self.splitters.len());
        if frames == 0 || channels == 0 {
            return;
        }
        let view = self.telemetry.open(buffer);
        let watching = self.telemetry.watching();

        self.depth.set_target(self.params.at(P_DEPTH));
        self.output
            .set_target(db_to_gain(self.params.at(P_OUTPUT_DB)));
        self.band_gains[0].set_target(db_to_gain(self.params.at(P_LOW_GAIN_DB)));
        self.band_gains[1].set_target(db_to_gain(self.params.at(P_MID_GAIN_DB)));
        self.band_gains[2].set_target(db_to_gain(self.params.at(P_HIGH_GAIN_DB)));

        let upward = self.params.at(P_UPWARD);
        let downward = self.params.at(P_DOWNWARD);
        let time_scale = self.params.at(P_TIME).clamp(0.1, 2.0);
        // Band-specific attack/release times (Low slowest, High fastest).
        let atk_c = [
            one_pole_coefficient(0.025 * time_scale, self.sample_rate),
            one_pole_coefficient(0.012 * time_scale, self.sample_rate),
            one_pole_coefficient(0.005 * time_scale, self.sample_rate),
        ];
        let rel_c = [
            one_pole_coefficient(0.180 * time_scale, self.sample_rate),
            one_pole_coefficient(0.120 * time_scale, self.sample_rate),
            one_pole_coefficient(0.080 * time_scale, self.sample_rate),
        ];

        let mut last_level_db = LOW_DB;
        let mut last_gain_db = 0.0f32;
        let mut bands_per_ch = [[0.0f32; 3]; 8];
        let used_ch = channels.min(bands_per_ch.len());

        for frame in 0..frames {
            let depth = self.depth.next_value();
            let output = self.output.next_value();
            let trim = [
                self.band_gains[0].next_value(),
                self.band_gains[1].next_value(),
                self.band_gains[2].next_value(),
            ];

            let mut band_peak = [0.0f32; 3];
            for ch in 0..used_ch {
                let sample = buffer.sample(ch, frame);
                let split = self.splitters[ch].split(sample);
                bands_per_ch[ch] = split;
                for b in 0..3 {
                    band_peak[b] = band_peak[b].max(split[b].abs());
                }
            }

            let mut band_lin = [1.0f32; 3];
            let mut avg_gain_db = 0.0f32;
            let mut max_lvl = 0.0f32;
            for b in 0..3 {
                let target = band_peak[b];
                let coeff = if target > self.band_env[b] {
                    atk_c[b]
                } else {
                    rel_c[b]
                };
                self.band_env[b] =
                    crate::settled(self.band_env[b] + (target - self.band_env[b]) * coeff);
                max_lvl = max_lvl.max(self.band_env[b]);
                let db = if self.band_env[b] > 1e-6 {
                    gain_to_db(self.band_env[b])
                } else {
                    LOW_DB
                };
                let adj_db = Self::band_gain_db(db, b, upward, downward);
                avg_gain_db += adj_db / 3.0;
                band_lin[b] = db_to_gain(adj_db) * trim[b];
            }

            for (ch, split) in bands_per_ch.iter().enumerate().take(used_ch) {
                let dry = buffer.sample(ch, frame);
                let wet =
                    (split[0] * band_lin[0] + split[1] * band_lin[1] + split[2] * band_lin[2])
                        * output;
                buffer.channel_mut(ch)[frame] = dry * (1.0 - depth) + wet * depth;
            }

            last_level_db = level_db(max_lvl);
            last_gain_db = avg_gain_db;
            if watching {
                self.telemetry
                    .record([last_level_db, last_gain_db, 0.0, 0.0]);
            }
        }

        let output_db = gain_to_db(self.output.current());
        let depth = self.depth.current();
        self.telemetry.close(buffer, view, |frame, history| {
            frame.curve =
                level_curve(|lvl| lvl + Self::band_gain_db(lvl, 1, upward, downward) + output_db);
            frame.curve_len = RESONANCE_CURVE;
            frame.trace_len = history.write([0, 1], &mut frame.trace);
            frame.values[..7].copy_from_slice(&[
                last_level_db,
                last_gain_db,
                DOWN_THRESH_DB[1],
                UP_THRESH_DB[1],
                upward,
                output_db,
                depth,
            ]);
        });
    }

    fn resonance_monitor(&self) -> Option<Arc<ResonanceMonitor>> {
        Some(self.telemetry.monitor())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SR: f64 = 48_000.0;

    #[test]
    fn ott_lifts_quiet_signals_and_tames_loud_peaks() {
        let mut comp = MultibandCompressor::new();
        comp.set_param_by_key("depth", 1.0);
        comp.set_param_by_key("upward", 1.0);
        comp.set_param_by_key("downward", 1.0);
        comp.prepare(&PrepareContext::new(SR, 4_096, 2));

        let render = |comp: &mut MultibandCompressor, amp: f32| {
            comp.reset();
            let mut buf = AudioBuffer::stereo(4_096, SR);
            for ch in buf.channels_mut() {
                for (i, s) in ch.iter_mut().enumerate() {
                    *s = (std::f32::consts::TAU * 600.0 * i as f32 / SR as f32).sin() * amp;
                }
            }
            comp.process(
                &mut buf,
                &ProcessContext::realtime(SR, 4_096, 0, 120.0, true),
            );
            let tail = &buf.channel(0)[2_048..];
            (tail.iter().map(|s| s * s).sum::<f32>() / tail.len() as f32).sqrt()
        };

        let quiet_out = render(&mut comp, 0.005); // ~ -46 dBFS -> lifted upward
        let loud_out = render(&mut comp, 0.8); // ~ -2 dBFS -> compressed downward
        assert!(
            quiet_out > 0.005,
            "quiet signal was not lifted: {quiet_out}"
        );
        assert!(
            loud_out < 0.45,
            "loud signal was not compressed: {loud_out}"
        );
    }
}
