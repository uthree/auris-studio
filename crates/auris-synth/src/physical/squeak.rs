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
//! The knocks are the string's to carry: they reach the bridge and the pickup as the note does,
//! so the squeak is added where the strings are summed, ahead of the body or the electronics.

use std::f32::consts::TAU;

/// Spacing of the ridges on a guitar's wound string: the diameter of the wire wrapped round its
/// core, in metres. A wound E, A or D is wrapped with wire of about four tenths of a millimetre.
pub(super) const WINDING: f32 = 4.0e-4;

/// Most harmonics of the knocking that are summed; those past the band edge are left out.
const HARMONICS: usize = 6;

/// How much of the squeak is friction hiss rather than the ridges' tone.
const HISS: f32 = 0.35;

/// How far the hand's speed wanders while it slides, as a gain on noise smoothed over a few
/// milliseconds: a couple of percent, for a fingertip does not glide at an even rate.
const WOBBLE: f32 = 1.2;

/// One fingertip sliding off a wound string.
#[derive(Clone, Copy, Debug, Default)]
pub(super) struct Squeak {
    /// How far through the slide, from zero to one.
    at: f32,
    /// What one sample adds to `at`; zero when no slide has been begun.
    step: f32,
    /// Cycles a sample of the ridges' tone at the hand's fastest.
    peak: f32,
    level: f32,
    phase: f32,
    noise: u32,
    hiss: f32,
    wander: f32,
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

    /// Begins a slide that reaches `speed` metres a second at its fastest and is over in
    /// `seconds`, at `level` at its fastest. `seed` picks the friction's grain.
    pub(super) fn begin(
        &mut self,
        speed: f32,
        seconds: f32,
        level: f32,
        pan: f32,
        seed: u32,
        rate: f32,
    ) {
        *self = Self {
            at: 0.0,
            step: 1.0 / (seconds * rate).max(1.0),
            peak: speed / WINDING / rate,
            level,
            phase: 0.0,
            noise: seed | 1,
            hiss: 0.0,
            wander: 0.0,
            pan,
        };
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
        // The hand speeds up for two thirds of the way and stops short as the finger comes
        // down: s²(1 - s), which is 4/27 at its top.
        let speed = 6.75 * at * at * (1.0 - at);
        self.noise ^= self.noise << 13;
        self.noise ^= self.noise >> 17;
        self.noise ^= self.noise << 5;
        let white = self.noise as f32 / u32::MAX as f32 * 2.0 - 1.0;
        self.wander += 0.002 * (white - self.wander);
        let cycles = self.peak * speed * (1.0 + WOBBLE * self.wander);
        self.phase = (self.phase + cycles.max(0.0)).fract();
        let mut tone = 0.0;
        for harmonic in 1..=HARMONICS {
            let order = harmonic as f32;
            if cycles * order >= 0.45 {
                break;
            }
            tone += (TAU * order * self.phase).sin() / order;
        }
        // The rubbing itself: white noise with its low end taken off.
        let hiss = white - self.hiss;
        self.hiss = white;
        self.level * speed * (tone + HISS * hiss)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::goertzel;

    fn slide(speed: f32, seconds: f32, rate: f32) -> Vec<f32> {
        let mut squeak = Squeak::default();
        squeak.begin(speed, seconds, 1.0, 0.0, 7, rate);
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
        squeak.begin(1.0, 0.01, 1.0, 0.0, 3, rate);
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
    fn nothing_folds_past_the_band_edge_however_fast_the_hand() {
        // At 8 kHz, a fast hand's tone is well over the band edge; every harmonic is dropped
        // and only the hiss is left, which stays bounded.
        let out = slide(3.0, 0.05, 8_000.0);
        assert!(out.iter().all(|x| x.is_finite() && x.abs() < 3.0));
    }
}
