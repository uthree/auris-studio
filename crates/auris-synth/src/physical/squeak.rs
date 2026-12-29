//! The fretting hand's own noise: a fingertip dragged along a wound string.
//!
//! A wound string is a core with wire wrapped round it, so its surface is a row of ridges a
//! wire's width apart. A fingertip that slides along it while still touching it knocks on each
//! ridge it crosses, and a row of knocks at a steady rate is a tone: the hand's speed over the
//! ridges' spacing. A hand leaving a note gathers speed and stops short where the finger comes
//! down again, so the tone rises over a few hundredths of a second and is cut off — the squeak
//! a guitarist's shifting hand makes. A plain string has no ridges and makes next to none, which
//! is why the squeak belongs to the low strings.
//!
//! A hand that slides a note up or down the neck drags the same fingertip along the same ridges
//! for as long as it moves, and the tone follows the hand: that is [`Drag`], steered while the
//! slide lasts rather than shaped in advance.
//!
//! The knocks are the string's to carry: they reach the bridge and the pickup as the note does,
//! so the squeak is added where the strings are summed, ahead of the body or the electronics.

use std::f32::consts::TAU;

/// Most harmonics of the knocking that are summed; those past the band edge are left out.
const HARMONICS: usize = 3;

/// How much of the squeak is friction hiss rather than the ridges' tone.
const HISS: f32 = 0.70;

/// How far the hand's speed wanders while it slides, as a gain on noise smoothed over a few
/// milliseconds: a couple of percent, for a fingertip does not glide at an even rate.
const WOBBLE: f32 = 1.2;

/// The sound of a fingertip on ridges: their tone at the rate it crosses them, and the hiss of the
/// rubbing.
#[derive(Clone, Copy, Debug, Default)]
struct Grain {
    phase: f32,
    noise: u32,
    low: f32,
    high: f32,
    low_step: f32,
    high_step: f32,
    skin: [f32; 2],
    skin_step: f32,
    roughness: f32,
    scrape_gain: f32,
    drift_step: f32,
    pressure: f32,
    target: f32,
    wander: f32,
}

impl Grain {
    fn seeded(seed: u32, rate: f32, winding: f32) -> Self {
        let roughness = ((winding - 0.0004) / 0.00015).clamp(0.0, 1.0);
        // Match the differentiated low-pass at the centre of the measured
        // scratch band. White noise power per Hz also falls as rate rises.
        let response = |hz: f32| {
            let step = 1.0 - (-TAU * 6200.0 / hz).exp();
            let delta = 2.0 * (0.5 * TAU * 4500.0 / hz).sin();
            step * delta / (step * step + (1.0 - step) * delta * delta).sqrt()
        };
        let scrape_gain = if roughness > 0.0 {
            let hz = rate.clamp(12_000.0, 192_000.0);
            0.76 * (hz / 24_000.0).sqrt() * response(24_000.0) / response(hz)
        } else {
            0.0
        };
        Self {
            noise: seed | 1,
            low_step: 1.0 - (-TAU * 800.0 / rate).exp(),
            high_step: 1.0 - (-TAU * 6200.0 / rate).exp(),
            skin_step: 1.0 - (-TAU * 2400.0 / rate).exp(),
            // Coarse roundwounds produce a broadband scrape alongside
            // the vibration transmitted through the soft finger pad.
            roughness,
            scrape_gain,
            drift_step: 1.0 - (-96.0 / rate).exp(),
            pressure: 1.0,
            target: 1.0,
            ..Self::default()
        }
    }

    /// One sample of ridges crossed at `cycles` a sample, at `gain`.
    fn next(&mut self, cycles: f32, gain: f32) -> f32 {
        self.noise ^= self.noise << 13;
        self.noise ^= self.noise >> 17;
        self.noise ^= self.noise << 5;
        let white = self.noise as f32 / u32::MAX as f32 * 2.0 - 1.0;
        self.wander += self.drift_step * (white - self.wander);
        let cycles = cycles * (1.0 + WOBBLE * self.wander);
        // Each winding catches and releases the skin with a different force.
        self.phase += cycles.max(0.0);
        if self.phase >= 1.0 {
            self.phase = self.phase.fract();
            self.target = 1.0 + 0.55 * white;
        }
        self.pressure += self.low_step * (self.target - self.pressure);
        let mut tone = 0.0;
        for harmonic in 1..=HARMONICS {
            let order = harmonic as f32;
            if cycles * order >= 0.45 {
                break;
            }
            // Softer upper-harmonic roll-off keeps the ridge contact sounding like skin on
            // wire rather than a sawtooth chirp.
            let fade = ((0.45 - cycles * order) / 0.06).min(1.0);
            tone += fade * (TAU * order * self.phase).sin() / (order * order);
        }
        // Skin and wire transmit a band of friction noise, with less energy
        // above the contact resonance. Keep the band fixed in Hz.
        self.low += self.low_step * (white - self.low);
        let scrape = self.high_step * (white - self.high);
        self.high += scrape;
        let hiss = self.high - self.low;
        // The soft pad spreads each impact in time, smoothing both the
        // ridge pulse and the pressure fluctuations before the pickup.
        let mut force = self.pressure * (tone + HISS * 1.5 * hiss);
        for stage in &mut self.skin {
            *stage += self.skin_step * (force - *stage);
            force = *stage;
        }
        // The change in the band-limited noise emphasises the scratch
        // above the ridge tone without bypassing the pickup response.
        gain * (force + self.roughness * (self.scrape_gain * scrape - 0.62 * force))
    }
}

/// One fingertip sliding off a wound string.
#[derive(Clone, Copy, Debug, Default)]
pub(super) struct Squeak {
    fade: f32,
    fade_step: f32,
    /// How far through the slide, from zero to one.
    at: f32,
    /// What one sample adds to `at`; zero when no slide has been begun.
    step: f32,
    /// Cycles a sample of the ridges' tone at the hand's fastest.
    peak: f32,
    level: f32,
    grain: Grain,
    /// Where the string it slides on sits, from -1 on the left to 1 on the right.
    pan: f32,
}

impl Squeak {
    /// Whether a slide is still under way.
    pub(super) fn is_sounding(&self) -> bool {
        self.step > 0.0 && self.at < 1.0
    }

    /// Where the string being slid on sits in the stereo field.
    pub(super) fn pan(&self) -> f32 {
        self.pan
    }

    /// Begins a slide along ridges `winding` metres apart that reaches `speed` metres a second
    /// at its fastest and is over in `seconds`, at `level` at its fastest. `seed` picks the
    /// friction's grain.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn begin(
        &mut self,
        speed: f32,
        winding: f32,
        seconds: f32,
        level: f32,
        pan: f32,
        seed: u32,
        rate: f32,
    ) {
        *self = Self {
            at: 0.0,
            fade: 1.0,
            fade_step: 0.0,
            step: 1.0 / (seconds * rate).max(1.0),
            peak: speed / winding / rate,
            level,
            grain: Grain::seeded(seed, rate, winding),
            pan,
        };
    }

    /// Fade the previous shift as the pick meets the next string.
    pub(super) fn damp(&mut self, rate: f32) {
        self.fade_step = 1.0 / (0.002 * rate).max(1.0);
    }

    /// Stops any slide at once.
    pub(super) fn rest(&mut self) {
        *self = Self::default();
    }

    /// The next sample of the slide; zero once it is over.
    pub(super) fn next(&mut self) -> f32 {
        if !self.is_sounding() {
            return 0.0;
        }
        let at = self.at;
        self.at += self.step;
        self.fade -= self.fade_step;
        if self.fade <= 0.0 {
            self.step = 0.0;
            return 0.0;
        }
        // The hand speeds up for two thirds of the way and stops short as the finger comes
        // down: s²(1 - s), which is 4/27 at its top.
        let speed = 6.75 * at * at * (1.0 - at);
        self.grain.next(self.peak * speed, self.level * speed) * self.fade
    }
}

/// How quickly a dragged fingertip's tone and loudness follow the hand, in seconds: about as
/// long as a hand takes to change its speed.
const FOLLOW: f32 = 0.008;

/// Below this a drag has died away and is left alone.
const SILENT: f32 = 1.0e-6;

/// A fingertip dragged along a wound string for as long as the hand moves: a slide up or down the
/// neck, steered as it goes.
#[derive(Clone, Copy, Debug, Default)]
pub(super) struct Drag {
    /// Cycles a sample of the ridges' tone now, and what the hand asks for.
    cycles: f32,
    aim: f32,
    gain: f32,
    loudness: f32,
    /// What one sample moves the tone and loudness toward what is asked.
    follow: f32,
    grain: Grain,
    pan: f32,
}

impl Drag {
    /// Whether the fingertip is moving, or has not yet fallen quiet.
    pub(super) fn is_sounding(&self) -> bool {
        self.loudness > 0.0 || self.gain > SILENT
    }

    /// Where the string being slid on sits in the stereo field.
    pub(super) fn pan(&self) -> f32 {
        self.pan
    }

    /// The hand moves along ridges `winding` metres apart at `speed` metres a second, and is
    /// heard at `level`. `seed` picks the friction's grain when the hand was still.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn steer(
        &mut self,
        speed: f32,
        winding: f32,
        level: f32,
        pan: f32,
        seed: u32,
        rate: f32,
    ) {
        if !self.is_sounding() {
            *self = Self {
                cycles: speed / winding / rate,
                grain: Grain::seeded(seed, rate, winding),
                ..Self::default()
            };
        }
        self.aim = speed / winding / rate;
        self.loudness = level;
        self.pan = pan;
        self.follow = 1.0 - (-1.0 / (FOLLOW * rate)).exp();
    }

    /// The hand stops; the tone falls quiet over a moment.
    pub(super) fn ease(&mut self) {
        self.loudness = 0.0;
    }

    /// Stops at once.
    pub(super) fn rest(&mut self) {
        *self = Self::default();
    }

    /// The next sample of the drag; zero once it has fallen quiet.
    pub(super) fn next(&mut self) -> f32 {
        if !self.is_sounding() {
            self.gain = 0.0;
            return 0.0;
        }
        self.cycles += (self.aim - self.cycles) * self.follow;
        self.gain += (self.loudness - self.gain) * self.follow;
        self.grain.next(self.cycles, self.gain)
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn a_bass_scrape_keeps_its_upper_band_across_sample_rates() {
        let power = |rate: u32| {
            let mut grain = super::Grain::seeded(42, rate as f32, 0.00055);
            // Stop the ridge oscillator to measure friction alone.
            let audio: Vec<_> = (0..rate / 4).map(|_| grain.next(0.0, 1.0)).collect();
            (0..100)
                .map(|i| goertzel(&audio, f64::from(rate), 3500.0 + 28.0 * i as f64).powi(2))
                .sum::<f64>()
        };
        let reference = power(24_000);
        for rate in [48_000, 96_000] {
            let change = 10.0 * (power(rate) / reference).log10();
            assert!(change.abs() < 3.0, "{rate} Hz: {change} dB");
        }
    }

    #[test]
    fn winding_pressure_changes_at_crossings_and_is_repeatable() {
        let mut grain = super::Grain::seeded(42, 48_000.0, WINDING);
        let mut repeat = grain;
        for _ in 0..7 {
            assert_eq!(grain.next(1.0 / 7.5, 1.0), repeat.next(1.0 / 7.5, 1.0));
            assert_eq!(grain.pressure, 1.0);
        }
        assert_eq!(grain.next(1.0 / 7.5, 1.0), repeat.next(1.0 / 7.5, 1.0));
        assert!((grain.pressure - 1.0).abs() > 0.001);
    }

    use super::*;
    use crate::test_support::goertzel;

    /// A guitar's winding, four tenths of a millimetre.
    const WINDING: f32 = 4.0e-4;

    fn slide(speed: f32, seconds: f32, rate: f32) -> Vec<f32> {
        let mut squeak = Squeak::default();
        squeak.begin(speed, WINDING, seconds, 1.0, 0.0, 7, rate);
        let mut out = Vec::new();
        while squeak.is_sounding() {
            out.push(squeak.next());
        }
        out
    }

    /// The frequency, searched in 25 Hz steps from 300 Hz to 8 kHz, at which `samples` peak.
    fn strongest_hz(samples: &[f32], rate: f32) -> f32 {
        (12..320)
            .map(|step| step as f32 * 25.0)
            .max_by(|a, b| {
                let strength = |hz: f32| goertzel(samples, f64::from(rate), f64::from(hz));
                strength(*a).total_cmp(&strength(*b))
            })
            .unwrap_or(0.0)
    }

    #[test]
    fn a_slide_lasts_as_long_as_it_is_asked_and_then_is_silent() {
        let rate = 48_000.0;
        let out = slide(1.0, 0.08, rate);
        assert!(
            out.len().abs_diff((0.08 * rate) as usize) <= 1,
            "{} samples",
            out.len()
        );
        let mut squeak = Squeak::default();
        assert_eq!(squeak.next(), 0.0);
        squeak.begin(1.0, WINDING, 0.01, 1.0, 0.0, 3, rate);
        squeak.rest();
        assert!(!squeak.is_sounding());
    }

    #[test]
    fn the_squeak_rises_to_the_hands_speed_over_the_windings_and_stops_short() {
        let rate = 48_000.0;
        let out = slide(1.0, 0.1, rate);
        let length = out.len();
        // Around the hand's fastest, the tone is its speed over the ridge spacing: 2.5 kHz.
        let fastest = &out[length * 6 / 10..length * 3 / 4];
        let early = &out[length / 6..length * 3 / 10];
        let (top, low) = (strongest_hz(fastest, rate), strongest_hz(early, rate));
        let expected = 1.0 / WINDING;
        assert!(
            (top - expected).abs() < expected * 0.15,
            "{top} Hz at the fastest, {expected} expected"
        );
        assert!(
            low < top * 0.6,
            "it rises: {low} Hz early, {top} Hz at the top"
        );
        // Loudest where the hand is fastest, and quiet at both ends.
        let rms =
            |part: &[f32]| (part.iter().map(|x| x * x).sum::<f32>() / part.len() as f32).sqrt();
        assert!(rms(&out[..length / 10]) < 0.1 * rms(fastest));
        assert!(rms(&out[length * 97 / 100..]) < 0.3 * rms(fastest));
    }

    #[test]
    fn a_dragged_finger_sounds_its_speed_while_it_moves_and_falls_quiet_when_it_stops() {
        let rate = 48_000.0;
        let mut drag = Drag::default();
        assert!(!drag.is_sounding());
        drag.steer(1.0, WINDING, 1.0, 0.25, 9, rate);
        let moving: Vec<f32> = (0..4_800).map(|_| drag.next()).collect();
        let expected = 1.0 / WINDING;
        let top = strongest_hz(&moving[2_400..], rate);
        assert!(
            (top - expected).abs() < expected * 0.1,
            "{top} Hz while moving, {expected} expected"
        );
        // Faster, and the tone goes up with it.
        drag.steer(1.5, WINDING, 1.0, 0.25, 9, rate);
        let faster: Vec<f32> = (0..4_800).map(|_| drag.next()).collect();
        let higher = strongest_hz(&faster[2_400..], rate);
        assert!(
            (higher - 1.5 * expected).abs() < expected * 0.15,
            "{higher} Hz after speeding up"
        );
        assert_eq!(drag.pan(), 0.25);
        // Stopped, it is a whisper within a few tens of milliseconds and silent soon after.
        drag.ease();
        let rms =
            |part: &[f32]| (part.iter().map(|x| x * x).sum::<f32>() / part.len() as f32).sqrt();
        let mut tail = Vec::new();
        while drag.is_sounding() && tail.len() < 48_000 {
            tail.push(drag.next());
        }
        assert!(tail.len() < 7_200, "{} samples to fall quiet", tail.len());
        assert!(rms(&tail[1_440..2_400]) < 0.05 * rms(&faster));
        assert_eq!(drag.next(), 0.0);
    }

    #[test]
    fn nothing_folds_past_the_band_edge_however_fast_the_hand() {
        // At 8 kHz, a fast hand's tone is well over the band edge; every harmonic is dropped
        // and only the hiss is left, which stays bounded.
        let out = slide(3.0, 0.05, 8_000.0);
        assert!(out.iter().all(|x| x.is_finite() && x.abs() < 3.0));
    }
}
