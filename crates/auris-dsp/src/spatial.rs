//! `auris.fx.spatial` — 3D binaural spatializer using the SADIE II HRTF dataset.
//!
//! Places a sound source at listener-relative 3D coordinates `(x, y, z)` in an audio
//! right-handed coordinate system:
//!
//! * `+X` — right (`-X` left), in metres
//! * `+Y` — front (`-Y` back), in metres
//! * `+Z` — up (`-Z` down), in metres
//!
//! Direction cues come from minimum-phase FIR pairs and separated interaural time differences
//! (ITD) derived from the SADIE II Subject D1 (Neumann KU100) measurements (Apache-2.0; see
//! `licenses/sadie-ii.txt`). Distance cues combine inverse-distance attenuation clamped near
//! the head with a distance-dependent air-absorption low-pass filter.

mod hrtf;

use std::sync::Arc;

use auris_core::AudioBuffer;
use auris_core::param::{ParamDescriptor, ParamId, ParamUnit};
use auris_core::plugin::{
    Effect, Parameterized, PluginCategory, PluginDescriptor, PrepareContext, ProcessContext,
};
use auris_core::resonance::{ResonanceKind, ResonanceMonitor};

use crate::bank::ParamBank;
use crate::biquad::{Biquad, BiquadCoefficients};
use crate::delay_line::DelayLine;
use crate::smooth::{SmoothedValue, one_pole_coefficient};
use crate::telemetry::{Telemetry, TelemetryCurve, stride};

use hrtf::{HrtfTable, MAX_TAPS, REFERENCE_DISTANCE_M};
pub use hrtf::{SphericalDirection, cartesian_to_spherical};

const P_X: u32 = 0;
const P_Y: u32 = 1;
const P_Z: u32 = 2;
const P_MIX: u32 = 3;

/// Ramp time for coordinate and mix changes.
const SMOOTHING_SECONDS: f32 = 0.020;

/// Minimum distance used for inverse-distance attenuation, preventing infinite gain at the origin.
const MIN_DISTANCE_M: f32 = 0.25;

/// Maximum near-field boost allowed by distance attenuation (about +8 dB).
const MAX_DISTANCE_GAIN: f32 = 2.5;

/// Butterworth Q for the air-absorption low-pass filter.
const AIR_LPF_Q: f32 = std::f32::consts::FRAC_1_SQRT_2;

/// Number of samples between HRTF / air-filter target refreshes (must be a power of two).
const UPDATE_STRIDE: u64 = 16;

/// Ring buffer mask for the FIR history (`MAX_TAPS` is 256, a power of two).
const HISTORY_MASK: usize = MAX_TAPS - 1;

/// Smoothing horizon for the stereo likeness meter, in seconds.
const LIKENESS_SECONDS: f32 = 0.1;

/// Inverse-distance gain relative to the 1.2 m SADIE II reference distance.
///
/// At `distance_m == 1.2`, the gain is `1.0` (0 dB). Closer sources are clamped at
/// `MIN_DISTANCE_M` (0.25 m) and capped at `MAX_DISTANCE_GAIN` (2.5) so placing a source at
/// `(0, 0, 0)` stays bounded.
pub fn distance_attenuation(distance_m: f32) -> f32 {
    if !distance_m.is_finite() {
        return 1.0;
    }
    let effective = distance_m.max(MIN_DISTANCE_M);
    (REFERENCE_DISTANCE_M / effective).min(MAX_DISTANCE_GAIN)
}

/// Air-absorption low-pass cutoff frequency in Hz for a source at `distance_m` metres.
///
/// At or closer than the 1.2 m reference distance the cutoff stays at 20 kHz; farther sources
/// roll off smoothly down to 2.5 kHz.
pub fn air_absorption_cutoff_hz(distance_m: f32) -> f32 {
    if !distance_m.is_finite() {
        return 20_000.0;
    }
    let extra = (distance_m - REFERENCE_DISTANCE_M).max(0.0);
    (20_000.0 * (-0.12 * extra).exp()).clamp(2_500.0, 20_000.0)
}

/// Running stereo correlation probe used when telemetry is watched.
#[derive(Clone, Copy, Default)]
struct Likeness {
    left: f32,
    right: f32,
    both: f32,
}

impl Likeness {
    #[inline]
    fn feed(&mut self, left: f32, right: f32, keep: f32) {
        self.left = crate::settled(self.left * keep + left * left);
        self.right = crate::settled(self.right * keep + right * right);
        self.both = crate::settled(self.both * keep + left * right);
    }

    fn get(&self) -> f32 {
        let power = (self.left * self.right).sqrt();
        if power > 1.0e-9 {
            (self.both / power).clamp(-1.0, 1.0)
        } else {
            0.0
        }
    }
}

fn pairs(buffer: &AudioBuffer, into: &mut TelemetryCurve) -> usize {
    let taken = (0..buffer.frame_count()).step_by(stride(buffer.frame_count()));
    let len = taken.len();
    let left = buffer.channel(0);
    let right = buffer.channel(buffer.channel_count().min(2) - 1);
    for (point, frame) in into.iter_mut().zip(taken) {
        *point = [left[frame], right[frame]].map(crate::settled);
    }
    len
}

/// Binaural 3D spatializer driven by listener-relative `(x, y, z)` coordinates.
pub struct Spatial {
    params: ParamBank,
    sample_rate: f64,
    table: HrtfTable,
    x: SmoothedValue,
    y: SmoothedValue,
    z: SmoothedValue,
    mix: SmoothedValue,
    air_lpf: Biquad,
    history: [f32; MAX_TAPS],
    history_write: usize,
    fir_left: [f32; MAX_TAPS],
    fir_right: [f32; MAX_TAPS],
    delay_left: SmoothedValue,
    delay_right: SmoothedValue,
    dist_gain: SmoothedValue,
    itd_left: DelayLine,
    itd_right: DelayLine,
    sample_counter: u64,
    likeness: [Likeness; 2],
    telemetry: Telemetry,
}

impl Default for Spatial {
    fn default() -> Self {
        Self::new()
    }
}

impl Spatial {
    /// A new spatializer placed straight ahead at the 1.2 m reference distance, 100% wet.
    pub fn new() -> Self {
        let sample_rate = 48_000.0;
        let descriptors = vec![
            ParamDescriptor::new(P_X, "x", "X (Left / Right)", -10.0, 10.0, 0.0)
                .with_description(
                    "Listener-relative horizontal position in metres; negative is left, positive is right.",
                ),
            ParamDescriptor::new(P_Y, "y", "Y (Back / Front)", -10.0, 10.0, REFERENCE_DISTANCE_M)
                .with_description(
                    "Listener-relative depth in metres; positive is in front, negative is behind.",
                ),
            ParamDescriptor::new(P_Z, "z", "Z (Down / Up)", -10.0, 10.0, 0.0)
                .with_description(
                    "Listener-relative height in metres; positive is above, negative is below.",
                ),
            ParamDescriptor::percent(P_MIX, "mix", "Mix", 1.0)
                .with_unit(ParamUnit::Percent)
                .with_description(
                    "Balance between the dry input and the binaurally spatialized output.",
                ),
        ];

        let table = HrtfTable::for_sample_rate(sample_rate);
        let max_itd = (table.max_itd_samples().ceil() as usize).saturating_add(4);
        let sr_f32 = sample_rate as f32;

        let mut plugin = Self {
            params: ParamBank::new(descriptors),
            sample_rate,
            table,
            x: SmoothedValue::new(0.0, SMOOTHING_SECONDS, sr_f32),
            y: SmoothedValue::new(REFERENCE_DISTANCE_M, SMOOTHING_SECONDS, sr_f32),
            z: SmoothedValue::new(0.0, SMOOTHING_SECONDS, sr_f32),
            mix: SmoothedValue::new(1.0, SMOOTHING_SECONDS, sr_f32),
            air_lpf: Biquad::new(BiquadCoefficients::identity()),
            history: [0.0; MAX_TAPS],
            history_write: 0,
            fir_left: [0.0; MAX_TAPS],
            fir_right: [0.0; MAX_TAPS],
            delay_left: SmoothedValue::new(0.0, SMOOTHING_SECONDS, sr_f32),
            delay_right: SmoothedValue::new(0.0, SMOOTHING_SECONDS, sr_f32),
            dist_gain: SmoothedValue::new(1.0, SMOOTHING_SECONDS, sr_f32),
            itd_left: DelayLine::new(max_itd),
            itd_right: DelayLine::new(max_itd),
            sample_counter: 0,
            likeness: [Likeness::default(); 2],
            telemetry: Telemetry::new(ResonanceKind::Stereo),
        };
        plugin.snap_to_params();
        plugin
    }

    /// Updates target HRTF taps, ITD delays, distance gain, and air-absorption filter for `(x, y, z)`.
    fn update_spatial_state(&mut self, x: f32, y: f32, z: f32, snap: bool) {
        let dir = cartesian_to_spherical(x, y, z);
        let (dl, dr) = self.table.sample(
            dir.azimuth_deg,
            dir.elevation_deg,
            &mut self.fir_left,
            &mut self.fir_right,
        );
        let gain = distance_attenuation(dir.distance_m);
        let cutoff = air_absorption_cutoff_hz(dir.distance_m);
        let coeffs = if cutoff >= 19_950.0 {
            BiquadCoefficients::identity()
        } else {
            BiquadCoefficients::lowpass(self.sample_rate, cutoff, AIR_LPF_Q)
        };
        self.air_lpf.set_coefficients(coeffs);

        if snap {
            self.delay_left.snap_to(dl);
            self.delay_right.snap_to(dr);
            self.dist_gain.snap_to(gain);
        } else {
            self.delay_left.set_target(dl);
            self.delay_right.set_target(dr);
            self.dist_gain.set_target(gain);
        }
    }

    fn snap_to_params(&mut self) {
        let x = self.params.at(P_X);
        let y = self.params.at(P_Y);
        let z = self.params.at(P_Z);
        self.x.snap_to(x);
        self.y.snap_to(y);
        self.z.snap_to(z);
        self.mix.snap_to(self.params.at(P_MIX));
        self.update_spatial_state(x, y, z, true);
    }

    /// Convolves the current ring-buffer history with the left and right minimum-phase FIR taps.
    #[inline]
    fn convolve_ears(&self) -> (f32, f32) {
        let taps = self.table.taps();
        let mut sum_l = 0.0f32;
        let mut sum_r = 0.0f32;
        let mut idx = self.history_write;
        for k in 0..taps {
            let sample = self.history[idx];
            sum_l += sample * self.fir_left[k];
            sum_r += sample * self.fir_right[k];
            idx = idx.wrapping_sub(1) & HISTORY_MASK;
        }
        (crate::settled(sum_l), crate::settled(sum_r))
    }
}

impl Parameterized for Spatial {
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

impl Effect for Spatial {
    fn descriptor(&self) -> PluginDescriptor {
        PluginDescriptor::effect(
            "auris.fx.spatial",
            "Spatial 3D",
            "Places sound in 3D space around the listener using SADIE II HRTF binaural filtering",
            PluginCategory::Utility,
        )
    }

    fn prepare(&mut self, ctx: &PrepareContext) {
        let sr = if ctx.sample_rate.is_finite() && ctx.sample_rate > 0.0 {
            ctx.sample_rate
        } else {
            48_000.0
        };
        if (sr - self.sample_rate).abs() > 0.5 {
            self.table = HrtfTable::for_sample_rate(sr);
        }
        self.sample_rate = sr;
        let sr_f32 = sr as f32;
        self.x.set_time(SMOOTHING_SECONDS, sr_f32);
        self.y.set_time(SMOOTHING_SECONDS, sr_f32);
        self.z.set_time(SMOOTHING_SECONDS, sr_f32);
        self.mix.set_time(SMOOTHING_SECONDS, sr_f32);
        self.delay_left.set_time(SMOOTHING_SECONDS, sr_f32);
        self.delay_right.set_time(SMOOTHING_SECONDS, sr_f32);
        self.dist_gain.set_time(SMOOTHING_SECONDS, sr_f32);

        let max_itd = (self.table.max_itd_samples().ceil() as usize).saturating_add(4);
        self.itd_left.resize(max_itd);
        self.itd_right.resize(max_itd);
        self.telemetry.prepare(sr_f32);
        self.reset();
    }

    fn reset(&mut self) {
        self.air_lpf.reset();
        self.history.fill(0.0);
        self.history_write = 0;
        self.itd_left.reset();
        self.itd_right.reset();
        self.sample_counter = 0;
        self.likeness = [Likeness::default(); 2];
        self.telemetry.reset();
        self.snap_to_params();
    }

    fn tail_frames(&self) -> usize {
        self.table.taps() + self.table.max_itd_samples().ceil() as usize + 2
    }

    fn resonance_monitor(&self) -> Option<Arc<ResonanceMonitor>> {
        Some(self.telemetry.monitor())
    }

    fn process(&mut self, buffer: &mut AudioBuffer, _ctx: &ProcessContext) {
        let frames = buffer.frame_count();
        let channels = buffer.channel_count();
        if frames == 0 || channels == 0 {
            return;
        }

        let mut view = self.telemetry.open(buffer);
        let watching = view.is_some();
        let keep = one_pole_coefficient(LIKENESS_SECONDS, self.sample_rate as f32);

        if let Some(frame) = view.as_mut() {
            frame.curve_len = pairs(buffer, &mut frame.curve);
        }

        self.x.set_target(self.params.at(P_X));
        self.y.set_target(self.params.at(P_Y));
        self.z.set_target(self.params.at(P_Z));
        self.mix.set_target(self.params.at(P_MIX));

        if channels == 1 {
            let mono_ch = buffer.channel_mut(0);
            for sample_slot in mono_ch.iter_mut() {
                let x_s = self.x.next_value();
                let y_s = self.y.next_value();
                let z_s = self.z.next_value();
                let mix_s = self.mix.next_value();
                if self.sample_counter & (UPDATE_STRIDE - 1) == 0 {
                    self.update_spatial_state(x_s, y_s, z_s, false);
                }
                self.sample_counter = self.sample_counter.wrapping_add(1);

                let dl = self.delay_left.next_value();
                let dr = self.delay_right.next_value();
                let gain = self.dist_gain.next_value();

                let dry = *sample_slot;
                let conditioned = crate::settled(self.air_lpf.process_sample(dry) * gain);
                self.history_write = (self.history_write + 1) & HISTORY_MASK;
                self.history[self.history_write] = conditioned;

                let (conv_l, conv_r) = self.convolve_ears();
                self.itd_left.write(conv_l);
                self.itd_right.write(conv_r);
                let wet_l = self.itd_left.read(1.0 + dl);
                let wet_r = self.itd_right.read(1.0 + dr);
                let wet = 0.5 * (wet_l + wet_r);
                let out = dry * (1.0 - mix_s) + wet * mix_s;
                *sample_slot = out;

                if watching {
                    self.likeness[0].feed(dry, dry, keep);
                    self.likeness[1].feed(out, out, keep);
                }
            }
        } else {
            let (left_slice, rest) = buffer.channels_mut().split_at_mut(1);
            let left_ch = &mut left_slice[0];
            let right_ch = &mut rest[0];

            for n in 0..frames {
                let x_s = self.x.next_value();
                let y_s = self.y.next_value();
                let z_s = self.z.next_value();
                let mix_s = self.mix.next_value();
                if self.sample_counter & (UPDATE_STRIDE - 1) == 0 {
                    self.update_spatial_state(x_s, y_s, z_s, false);
                }
                self.sample_counter = self.sample_counter.wrapping_add(1);

                let dl = self.delay_left.next_value();
                let dr = self.delay_right.next_value();
                let gain = self.dist_gain.next_value();

                let dry_l = left_ch[n];
                let dry_r = right_ch[n];
                let mono = 0.5 * (dry_l + dry_r);

                let conditioned = crate::settled(self.air_lpf.process_sample(mono) * gain);
                self.history_write = (self.history_write + 1) & HISTORY_MASK;
                self.history[self.history_write] = conditioned;

                let (conv_l, conv_r) = self.convolve_ears();
                self.itd_left.write(conv_l);
                self.itd_right.write(conv_r);
                let wet_l = self.itd_left.read(1.0 + dl);
                let wet_r = self.itd_right.read(1.0 + dr);

                let out_l = dry_l * (1.0 - mix_s) + wet_l * mix_s;
                let out_r = dry_r * (1.0 - mix_s) + wet_r * mix_s;
                left_ch[n] = out_l;
                right_ch[n] = out_r;

                if watching {
                    self.likeness[0].feed(dry_l, dry_r, keep);
                    self.likeness[1].feed(out_l, out_r, keep);
                }
            }
        }

        let x_now = self.x.current();
        let y_now = self.y.current();
        let z_now = self.z.current();
        let dir = cartesian_to_spherical(x_now, y_now, z_now);
        let [going_in, coming_out] = self.likeness.map(|likeness| likeness.get());
        self.telemetry.close(buffer, view, |frame, _| {
            frame.trace_len = pairs(buffer, &mut frame.trace);
            frame.values = [
                x_now,
                y_now,
                z_now,
                dir.distance_m,
                going_in,
                coming_out,
                dir.azimuth_deg,
                dir.elevation_deg,
            ];
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SR: f64 = 48_000.0;

    fn render_impulse(x: f32, y: f32, z: f32, sr: f64) -> AudioBuffer {
        let mut fx = Spatial::new();
        fx.set_param_by_key("x", x);
        fx.set_param_by_key("y", y);
        fx.set_param_by_key("z", z);
        fx.prepare(&PrepareContext::new(sr, 512, 2));

        let mut buf = AudioBuffer::stereo(512, sr);
        buf.channel_mut(0)[0] = 1.0;
        buf.channel_mut(1)[0] = 1.0;
        fx.process(&mut buf, &ProcessContext::realtime(sr, 512, 0, 120.0, true));
        buf
    }

    fn rms(samples: &[f32]) -> f32 {
        let energy: f32 = samples.iter().map(|s| s * s).sum();
        (energy / samples.len() as f32).sqrt()
    }

    fn peak_index(samples: &[f32]) -> usize {
        samples
            .iter()
            .enumerate()
            .max_by(|(_, a), (_, b)| a.abs().total_cmp(&b.abs()))
            .map(|(i, _)| i)
            .unwrap_or(0)
    }

    #[test]
    fn coordinate_conversion_matches_audio_right_handed_convention() {
        // +Y is front (az=0, el=0)
        let front = cartesian_to_spherical(0.0, 1.2, 0.0);
        assert!((front.azimuth_deg - 0.0).abs() < 1e-4);
        assert!((front.elevation_deg - 0.0).abs() < 1e-4);
        assert!((front.distance_m - 1.2).abs() < 1e-4);

        // -X is left (SOFA az=90)
        let left = cartesian_to_spherical(-2.0, 0.0, 0.0);
        assert!((left.azimuth_deg - 90.0).abs() < 1e-4);
        assert!((left.elevation_deg - 0.0).abs() < 1e-4);

        // +X is right (SOFA az=270)
        let right = cartesian_to_spherical(2.0, 0.0, 0.0);
        assert!((right.azimuth_deg - 270.0).abs() < 1e-4);

        // -Y is back (az=180)
        let back = cartesian_to_spherical(0.0, -1.0, 0.0);
        assert!((back.azimuth_deg - 180.0).abs() < 1e-4);

        // +Z is directly above (el=+90)
        let up = cartesian_to_spherical(0.0, 0.0, 3.0);
        assert!((up.elevation_deg - 90.0).abs() < 1e-4);
    }

    #[test]
    fn front_source_is_perfectly_symmetric_between_ears() {
        let buf = render_impulse(0.0, 1.2, 0.0, SR);
        for (l, r) in buf.channel(0).iter().zip(buf.channel(1).iter()) {
            assert!((l - r).abs() < 1e-6, "front L={l} R={r} differed");
        }
        // Unit broadband energy at the 1.2 m reference distance.
        let energy: f32 = buf.channel(0).iter().map(|s| s * s).sum();
        assert!((energy - 1.0).abs() < 0.05, "front energy was {energy}");
    }

    #[test]
    fn right_source_arrives_earlier_and_louder_at_right_ear() {
        // +X = right in audio right-handed coordinates.
        let buf = render_impulse(1.2, 0.0, 0.0, SR);
        let rms_l = rms(buf.channel(0));
        let rms_r = rms(buf.channel(1));
        assert!(
            rms_r > rms_l * 2.5,
            "expected right ear louder for +X source: L={rms_l}, R={rms_r}"
        );
        let peak_l = peak_index(buf.channel(0));
        let peak_r = peak_index(buf.channel(1));
        assert!(
            peak_l > peak_r + 20,
            "expected left ear delayed by ITD for +X source: peak_l={peak_l}, peak_r={peak_r}"
        );
    }

    #[test]
    fn left_source_mirrors_right_source_exactly() {
        let right = render_impulse(1.5, 0.8, 0.4, SR);
        let left = render_impulse(-1.5, 0.8, 0.4, SR);
        for n in 0..right.frame_count() {
            assert!(
                (right.channel(0)[n] - left.channel(1)[n]).abs() < 1e-5,
                "mirror mismatch L/R at frame {n}"
            );
            assert!(
                (right.channel(1)[n] - left.channel(0)[n]).abs() < 1e-5,
                "mirror mismatch R/L at frame {n}"
            );
        }
    }

    #[test]
    fn farther_source_is_quieter_and_has_less_high_frequency_energy() {
        let near = render_impulse(0.0, 1.2, 0.0, SR);
        let far = render_impulse(0.0, 6.0, 0.0, SR);

        let rms_near = rms(near.channel(0));
        let rms_far = rms(far.channel(0));
        // Inverse-distance alone is 1.2 / 6.0 = 0.2; air absorption attenuates slightly further.
        assert!(
            rms_far < rms_near * 0.22,
            "expected far source attenuated: near={rms_near}, far={rms_far}"
        );
        assert!(
            rms_far > rms_near * 0.10,
            "far source attenuated too much: near={rms_near}, far={rms_far}"
        );

        // Compare high-frequency energy ratio via first-difference energy (high-pass proxy).
        let hf_ratio = |s: &[f32]| -> f32 {
            let total: f32 = s.iter().map(|v| v * v).sum();
            let diff: f32 = s.windows(2).map(|w| (w[1] - w[0]).powi(2)).sum();
            diff / total.max(1e-12)
        };
        assert!(
            hf_ratio(far.channel(0)) < hf_ratio(near.channel(0)) * 0.85,
            "expected air absorption to reduce HF ratio at 6 m"
        );
    }

    #[test]
    fn resampling_works_at_44100_and_96000_hz() {
        for sr in [44_100.0, 96_000.0] {
            let buf = render_impulse(1.2, 0.0, 0.0, sr);
            assert!(buf.channels().iter().flatten().all(|s| s.is_finite()));
            assert!(
                rms(buf.channel(1)) > rms(buf.channel(0)) * 2.0,
                "ILD failed at {sr} Hz"
            );
        }
    }
}
