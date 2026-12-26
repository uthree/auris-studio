//! The steady push of a string held aside, and the bridge being relieved of it.
//!
//! A finger or a pick that holds a string aside leans it on the bridge with a steady force, and
//! the body gives under that as it would under a thumb. Let go, the string is the partials it
//! was shaped into, and at that moment they add up to exactly the push that was there: nothing
//! jumps. What the bridge feels from then on is therefore not the partials but the partials
//! *less the push that is gone*, and that difference, a step as high as the push, is what a
//! body's air and its top plate ring to. It is the thump under the first tenth of a second of
//! a plucked note, well below the note's own fundamental, where no partial could put it.
//!
//! Partials alone say that the bridge was at rest and was kicked. On a recorded classical
//! guitar, the University of Iowa's, E4 to B4, the band from 70 Hz to 0.72 of the fundamental
//! holds 10 dB less than the note over the first 80 ms at a middling pluck and 8 dB less at a
//! hard one; partials alone left it 31 dB under.
//!
//! A step never ends, and nothing here could carry one that did not. So it dies away, over
//! [`BODY_SECONDS`]: slowly enough that no body can tell, a corner under 4 Hz where the lowest
//! of them rings at 60, and what it stands for is the hand leaning the next string aside,
//! played backwards. A pickup on the bridge itself hears the force and not a body's answer to
//! it, and passes no steady force at all: it has the same step through the high-pass its
//! crystal and its preamplifier make, at [`PICKUP_HZ`].
//!
//! One of these belongs to a bridge and not to a string. What has been taken off the bridge
//! stays off it whatever becomes of the string afterwards: stopped by a finger, silenced, or
//! given to another note.

use std::f32::consts::TAU;

use super::TICK;
use super::body::Radiator;

/// How long the step takes to die away on its way to a body, as a time constant in seconds.
const BODY_SECONDS: f32 = 0.045;
/// The corner, in hertz, under which a pickup on the bridge hears nothing.
const PICKUP_HZ: f32 = 35.0;
/// Below this what is left of a step is taken to be nothing, before its arithmetic can reach
/// the denormal range.
const REST: f32 = 1.0e-9;

/// What a bridge has been relieved of and has not yet forgotten.
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct Preload {
    /// The push still missing as a body hears it, on the mid and the side signal.
    body: [f32; 2],
    /// The same as a pickup on the bridge hears it.
    pickup: [f32; 2],
    /// One sample's decay of each.
    slow: f32,
    fast: f32,
    /// How many times over a body is handed what leaves the bridge.
    thump: f32,
}

/// `value`, or nothing once it is too small to matter.
#[inline]
fn settled(value: f32) -> f32 {
    if value.abs() < REST { 0.0 } else { value }
}

impl Preload {
    /// Sets the two decays for a sample rate, and forgets what was held.
    ///
    /// `thump` is how many times over a body is handed the push that leaves the bridge: one,
    /// unless a recording says that body makes less of a step than the instrument it stands
    /// for. A pickup on the bridge is never handed anything but the push itself.
    pub(crate) fn prepare(&mut self, rate: f32, thump: f32) {
        self.slow = (-1.0 / (BODY_SECONDS * rate)).exp();
        self.fast = (-TAU * PICKUP_HZ / rate).exp();
        self.thump = thump;
        self.reset();
    }

    /// Forgets what was held: a bridge nothing has leant on.
    pub(crate) fn reset(&mut self) {
        self.body = [0.0; 2];
        self.pickup = [0.0; 2];
    }

    /// Advances one sample in which `lifted` more came off the bridge, on the mid and the side
    /// signal. Returns the push that is missing as a body hears it, and as a pickup does.
    #[inline]
    fn next(&mut self, lifted: [f32; 2]) -> ([f32; 2], [f32; 2]) {
        for (held, lifted) in self.body.iter_mut().zip(lifted) {
            *held = settled(*held * self.slow + self.thump * lifted);
        }
        for (held, lifted) in self.pickup.iter_mut().zip(lifted) {
            *held = settled(*held * self.fast + lifted);
        }
        (self.body, self.pickup)
    }

    /// Whether nothing is missing from the bridge any more.
    fn is_at_rest(&self) -> bool {
        self.body == [0.0; 2] && self.pickup == [0.0; 2]
    }

    /// Passes a block of bridge signal through `body` in place, as [`Radiator::process`] does,
    /// less the push the strings were let go from.
    ///
    /// `lifted` is the force that came off the bridge in each sample, on the mid and the side
    /// signal: for each string being let go, its steady push times how much further the finger
    /// let it go in that sample. The body hears the step that adds up to; the share of the
    /// bridge signal that `amount` passes untouched hears it as a pickup would.
    pub(crate) fn radiate(
        &mut self,
        body: &mut Radiator,
        lifted: &[[f32; TICK]; 2],
        mid: &mut [f32],
        side: &mut [f32],
        amount: f32,
        width: f32,
    ) {
        let frames = mid.len().min(side.len()).min(TICK);
        let lifting = lifted
            .iter()
            .any(|signal| signal[..frames].iter().any(|force| *force != 0.0));
        if !lifting && self.is_at_rest() {
            body.process(mid, side, amount, width);
            return;
        }
        let passes = body.passes(amount);
        // What the untouched share is owed: the body's step taken back, and the pickup's given.
        let mut owed = [[0.0_f32; TICK]; 2];
        for frame in 0..frames {
            let (to_body, to_pickup) = self.next([lifted[0][frame], lifted[1][frame]]);
            mid[frame] -= to_body[0];
            side[frame] -= to_body[1];
            owed[0][frame] = passes * (to_body[0] - to_pickup[0]);
            owed[1][frame] = passes * (to_body[1] - to_pickup[1]);
        }
        body.process(mid, side, amount, width);
        for frame in 0..frames {
            mid[frame] += owed[0][frame];
            side[frame] += owed[1][frame];
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::body::GUITAR;
    use super::*;
    use crate::test_support::{goertzel, peak};

    const RATE: f32 = 48_000.0;

    fn prepared() -> Preload {
        let mut preload = Preload::default();
        preload.prepare(RATE, 1.0);
        preload
    }

    #[test]
    fn a_body_hears_the_step_nearly_whole_and_a_pickup_only_its_edge() {
        let mut preload = prepared();
        let mut heard = Vec::new();
        for frame in 0..9_600 {
            let lifted = if frame == 0 { [1.0, 0.25] } else { [0.0; 2] };
            heard.push(preload.next(lifted));
        }
        // The whole push is missing at once, and placed where the string is.
        assert_eq!(heard[0], ([1.0, 0.25], [1.0, 0.25]));
        // Ten milliseconds on, a body still misses four fifths of it and a pickup a ninth.
        let (body, pickup) = heard[480];
        assert!((body[0] - (-0.010_f32 / BODY_SECONDS).exp()).abs() < 1.0e-3);
        assert!((body[0] - 0.8).abs() < 0.01, "{}", body[0]);
        assert!((pickup[0] - 0.111).abs() < 0.005, "{}", pickup[0]);
        assert!((body[1] - 0.25 * body[0]).abs() < 1.0e-6);
        // Both forget it exactly, well before a note is over.
        assert!(!preload.is_at_rest());
        for _ in 0..48_000 {
            preload.next([0.0; 2]);
        }
        assert!(preload.is_at_rest());
    }

    #[test]
    fn what_is_let_go_a_little_at_a_time_adds_up_to_the_push() {
        // A finger that takes two milliseconds over it leaves the step one that took none
        // would have, less what has died away meanwhile.
        let let_go = |frame: usize| 0.5 - 0.5 * (std::f32::consts::PI * frame as f32 / 96.0).cos();
        let mut preload = prepared();
        let mut last = ([0.0; 2], [0.0; 2]);
        for frame in 0..96 {
            last = preload.next([0.6 * (let_go(frame + 1) - let_go(frame)), 0.0]);
        }
        let (body, pickup) = last;
        assert!((0.58..0.6).contains(&body[0]), "{}", body[0]);
        assert!((0.45..0.55).contains(&pickup[0]), "{}", pickup[0]);
    }

    /// The mid signal of a push of `force` let go at once on a guitar's bridge with nothing
    /// else on it, through the body at `amount`, which is handed the step `thump` times over.
    fn thumped(thump: f32, amount: f32, force: f32, frames: usize) -> Vec<f32> {
        let mut body = Radiator::default();
        body.prepare(&GUITAR, 1.0, RATE);
        let mut preload = Preload::default();
        preload.prepare(RATE, thump);
        let mut out = Vec::with_capacity(frames + TICK);
        while out.len() < frames {
            let mut lifted = [[0.0_f32; TICK]; 2];
            if out.is_empty() {
                lifted[0][0] = force;
            }
            let (mut mid, mut side) = ([0.0_f32; TICK], [0.0_f32; TICK]);
            body.tick();
            preload.radiate(&mut body, &lifted, &mut mid, &mut side, amount, 0.0);
            out.extend_from_slice(&mid);
        }
        out.truncate(frames);
        out
    }

    #[test]
    fn a_bare_bridge_has_the_pickups_edge_of_the_step() {
        // With the body turned all the way down the bridge signal is all there is, and of the
        // step it has what a pickup would: a pulse over in a few hundredths of a second.
        let bare = thumped(1.0, 0.0, 1.0, 4_800);
        assert!((bare[0] + 1.0).abs() < 1.0e-6, "{}", bare[0]);
        let edge = -(-TAU * PICKUP_HZ * 0.005).exp();
        assert!((bare[240] - edge).abs() < 2.0e-3, "{}", bare[240]);
        assert!(peak(&bare[2_400..]) < 1.0e-4, "{}", peak(&bare[2_400..]));
    }

    #[test]
    fn a_body_rings_to_the_step_at_its_low_resonances_and_holds_nothing_steady() {
        let body = thumped(1.0, 1.0, 1.0, 9_600);
        let size = peak(&body);
        // A push of one moves the body by half of one at most, and by a tenth once its low
        // resonances are all that is left of it.
        assert!((0.4..0.6).contains(&size), "{size}");
        let ringing = peak(&body[480..960]);
        assert!((0.08..0.14).contains(&ringing), "{ringing}");
        let mean = body.iter().sum::<f32>() / body.len() as f32;
        assert!(mean.abs() < 1.0e-3 * size, "mean {mean} of {size}");
        // More at the air resonance than an octave under it or between it and the top plate,
        // and more again at the top plate.
        let level = |hz: f64| goertzel(&body[..4_800], f64::from(RATE), hz);
        let (air, top) = (level(109.0), level(204.0));
        assert!(air > 4.0 * level(54.5), "{air} against {}", level(54.5));
        assert!(air > 2.0 * level(150.0), "{air} against {}", level(150.0));
        assert!(top > 1.5 * air, "{top} against {air}");
        // It is gone in the time the body takes to stop, not the time the step takes to die.
        assert!(
            peak(&body[7_200..]) < 0.01 * size,
            "{}",
            peak(&body[7_200..])
        );
        // And it is as large as the push: twice the push, twice the thump.
        let twice = thumped(1.0, 1.0, 2.0, 9_600);
        for (one, two) in body.iter().zip(&twice) {
            assert!((two - 2.0 * one).abs() < 1.0e-4 * size, "{one} {two}");
        }
    }

    #[test]
    fn a_body_handed_the_step_twice_over_thumps_twice_as_hard_and_a_pickup_no_harder() {
        let mut preload = Preload::default();
        preload.prepare(RATE, 2.0);
        assert_eq!(preload.next([1.0, 0.25]), ([2.0, 0.5], [1.0, 0.25]));
        let (once, twice) = (thumped(1.0, 1.0, 1.0, 9_600), thumped(2.0, 1.0, 1.0, 9_600));
        let size = peak(&once);
        for (one, two) in once.iter().zip(&twice) {
            assert!((two - 2.0 * one).abs() < 1.0e-4 * size, "{one} {two}");
        }
        // The bare bridge has the push itself whatever the body is handed.
        let (plain, handed) = (thumped(1.0, 0.0, 1.0, 4_800), thumped(2.0, 0.0, 1.0, 4_800));
        for (one, two) in plain.iter().zip(&handed) {
            assert!((two - one).abs() < 1.0e-6, "{one} {two}");
        }
        // Half and half, each share has its own.
        let mixed = thumped(2.0, 0.5, 1.0, 4_800);
        for ((mix, body), bridge) in mixed.iter().zip(&twice).zip(&plain) {
            assert!(
                (mix - 0.5 * (body + bridge)).abs() < 1.0e-5,
                "{mix} {body} {bridge}"
            );
        }
    }
}
