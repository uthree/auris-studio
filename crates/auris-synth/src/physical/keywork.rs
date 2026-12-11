//! What a wind player's fingers are heard doing: the pads of a woodwind's keys coming down on
//! their tone holes, and the pistons of a brass instrument's valves.
//!
//! A pad is a felt disc on a metal cup, and it lands on the rim of its hole with a small knock:
//! the cup and its arm ring for a few milliseconds, high and short. Closing a hole, the spring
//! or the finger drives the pad down onto the rim and the knock is clear; opening one, the pad
//! only lifts away and the sound is mostly the key's own rattle, softer. A change of note moves
//! a finger or several, never quite together, so a leap is a little flurry of knocks a few
//! milliseconds apart where a step is one. A valve is the same thing at another pitch: a piston
//! meeting its felt or cork stop.
//!
//! The knocks are the mechanism's, not the air column's, and are heard from where the keys are:
//! they are added after the instrument's own sound, beside it.

use super::body::seeded;
use crate::lungs::{Inhale, Lungs};

/// Most knocks that can be under way at once.
const KNOCKS: usize = 8;

/// The most fingers one change moves.
const MOST_FINGERS: usize = 4;

/// Semitones of a leap for each finger it moves beyond the first.
const PER_FINGER: f32 = 3.0;

/// How far apart, at most, the fingers of one change land, in seconds.
const SPREAD: f32 = 0.012;

/// How loud a pad lifted off its hole is against one driven onto it.
const OPENING: f32 = 0.45;

/// How a mechanism sounds: the pitch its knock rings at, how long that takes to die away by
/// sixty decibels, and how much of the knock is a tick of noise rather than that ring.
#[derive(Clone, Copy, Debug)]
pub(super) struct Mechanism {
    pub hz: f32,
    pub ring: f32,
    pub tick: f32,
}

/// A woodwind's keys: a pad's cup and arm, high and quick.
pub(super) const PADS: Mechanism = Mechanism {
    hz: 2_400.0,
    ring: 0.012,
    tick: 0.5,
};

/// A brass instrument's pistons on their stops: lower and duller than a pad.
pub(super) const VALVES: Mechanism = Mechanism {
    hz: 1_300.0,
    ring: 0.02,
    tick: 0.3,
};

#[derive(Clone, Copy, Debug, Default)]
struct Knock {
    /// Samples before it lands; it is idle when it has landed and rung out.
    wait: u32,
    level: f32,
    pan: f32,
    /// Two damped inharmonic modes (cup/frame body and upper mechanical click) plus filtered
    /// felt/wood contact noise so key and pedal knocks sound mechanical rather than pitched.
    re: f32,
    im: f32,
    cosine: f32,
    sine: f32,
    re2: f32,
    im2: f32,
    cosine2: f32,
    sine2: f32,
    tick: f32,
    tick_level: f32,
    tick_keep: f32,
    noise_lp: f32,
    lp_pole: f32,
    noise: u32,
    sounding: bool,
}

/// A concert harp's pedals: a steel rod moved by the foot from one notch of its slot to the
/// next, knocking the wooden base. Lower and longer than a valve. Nothing about it is measured.
pub(super) const HARP_PEDALS: Mechanism = Mechanism {
    hz: 420.0,
    ring: 0.05,
    tick: 0.6,
};

/// A harpist's palm laid on a swinging string: a dull slap, gone at once. Not measured either.
pub(super) const HARP_HAND: Mechanism = Mechanism {
    hz: 260.0,
    ring: 0.02,
    tick: 0.25,
};

/// The knocks of a player's fingers on their keys or valves.
#[derive(Clone, Debug, Default)]
pub(super) struct Keywork {
    knocks: [Knock; KNOCKS],
    rate: f32,
    /// What a sample keeps of a knock's ring, and of its tick of noise.
    keep: f32,
    tick_keep: f32,
}

impl Keywork {
    /// Readies the mechanism for `rate`.
    pub(super) fn prepare(&mut self, rate: f32) {
        self.rate = rate;
        self.reset();
    }

    /// Lifts every finger: nothing is under way.
    pub(super) fn reset(&mut self) {
        self.knocks = [Knock::default(); KNOCKS];
    }

    /// The fingering moves from the note at `from` to the one at `to`, on a mechanism that
    /// sounds as `mechanism` does, at `level`, from `pan`. `seed` spreads the fingers.
    pub(super) fn change(
        &mut self,
        from: f32,
        to: f32,
        mechanism: Mechanism,
        level: f32,
        pan: f32,
        seed: u32,
    ) {
        let apart = (to - from).abs();
        if apart < 0.5 || level <= 0.0 || self.rate <= 0.0 {
            return;
        }
        let fingers = (1 + (apart / PER_FINGER) as usize).min(MOST_FINGERS);
        // Going down closes holes; going up opens them.
        let level = if to < from { level } else { level * OPENING };
        for finger in 0..fingers {
            let delay = seeded(seed, 60 + finger as u32) * SPREAD;
            self.queue(mechanism, level, pan, seed, finger as u32, delay);
        }
    }

    /// One part of the mechanism lands on its stop, at `level`, from `pan`, after `delay`
    /// seconds. `seed` varies its pitch and strength a little, as no two knocks are alike.
    pub(super) fn strike(
        &mut self,
        mechanism: Mechanism,
        level: f32,
        pan: f32,
        seed: u32,
        delay: f32,
    ) {
        if level <= 0.0 || self.rate <= 0.0 {
            return;
        }
        self.queue(mechanism, level, pan, seed, 0, delay);
    }

    fn queue(
        &mut self,
        mechanism: Mechanism,
        level: f32,
        pan: f32,
        seed: u32,
        part: u32,
        delay: f32,
    ) {
        let keep = (-6.9 / (mechanism.ring * self.rate)).exp();
        let keep2 = (-6.9 / ((mechanism.ring * 0.45).max(0.002) * self.rate)).exp();
        let tick_seconds = (mechanism.ring * 0.22).clamp(0.002, 0.012);
        let tick_keep = (-6.9 / (tick_seconds * self.rate)).exp();
        self.keep = keep;
        self.tick_keep = tick_keep;
        let detune = 1.0 + 0.15 * (seeded(seed, 70 + part) - 0.5);
        let hz1 = (mechanism.hz * detune).min(self.rate * 0.44);
        let hz2 = (mechanism.hz * 1.63 * detune).min(self.rate * 0.44);
        let turn1 = std::f32::consts::TAU * hz1 / self.rate;
        let turn2 = std::f32::consts::TAU * hz2 / self.rate;
        let lp_hz = (mechanism.hz * 2.2).clamp(450.0, self.rate * 0.42);
        let lp_pole = (-std::f32::consts::TAU * lp_hz / self.rate).exp();
        let Some(slot) = self.knocks.iter_mut().find(|knock| !knock.sounding) else {
            return;
        };
        *slot = Knock {
            wait: 1 + (delay.max(0.0) * self.rate) as u32,
            level: level * (0.7 + 0.3 * seeded(seed, 80 + part)),
            pan,
            re: 0.0,
            im: 0.0,
            cosine: turn1.cos() * keep,
            sine: turn1.sin() * keep,
            re2: 0.0,
            im2: 0.0,
            cosine2: turn2.cos() * keep2,
            sine2: turn2.sin() * keep2,
            tick: 0.0,
            tick_level: (mechanism.tick * 1.35).min(1.2),
            tick_keep,
            noise_lp: 0.0,
            lp_pole,
            noise: seed.wrapping_add(part.wrapping_mul(0x9E37_79B9)) | 1,
            sounding: true,
        };
    }

    /// Whether anything is still to land or ringing.
    pub(super) fn is_sounding(&self) -> bool {
        self.knocks.iter().any(|knock| knock.sounding)
    }

    /// Adds the knocks to `mid` and `side`, `width` being how far the stereo field is spread.
    pub(super) fn render(&mut self, mid: &mut [f32], side: &mut [f32], width: f32) {
        for knock in self.knocks.iter_mut().filter(|knock| knock.sounding) {
            let pan = knock.pan * width;
            for (to_mid, to_side) in mid.iter_mut().zip(side.iter_mut()) {
                if knock.wait > 0 {
                    knock.wait -= 1;
                    if knock.wait == 0 {
                        // The pad or stop lands: two damped inharmonic body modes plus a
                        // band-limited felt/wood contact burst.
                        knock.im += knock.level * 0.62;
                        knock.im2 += knock.level * 0.35;
                        knock.tick = knock.level * knock.tick_level;
                    }
                    continue;
                }
                let (re, im) = (knock.re, knock.im);
                knock.re = re * knock.cosine - im * knock.sine;
                knock.im = re * knock.sine + im * knock.cosine;
                let (re2, im2) = (knock.re2, knock.im2);
                knock.re2 = re2 * knock.cosine2 - im2 * knock.sine2;
                knock.im2 = re2 * knock.sine2 + im2 * knock.cosine2;
                knock.noise ^= knock.noise << 13;
                knock.noise ^= knock.noise >> 17;
                knock.noise ^= knock.noise << 5;
                let white = knock.noise as f32 / u32::MAX as f32 * 2.0 - 1.0;
                knock.noise_lp += (1.0 - knock.lp_pole) * (white - knock.noise_lp);
                let heard = knock.im + knock.im2 + knock.tick * knock.noise_lp;
                knock.tick *= knock.tick_keep;
                *to_mid += heard;
                *to_side += heard * pan;
                // Decided sample by sample, so that where a block ends changes nothing.
                if knock.im.abs() + knock.re.abs() + knock.im2.abs() + knock.re2.abs() + knock.tick
                    < 1.0e-7
                {
                    knock.sounding = false;
                    break;
                }
            }
        }
    }
}

/// What is heard of a wind section's players besides their notes: the keys or valves their
/// fingers work, and the breaths they draw.
#[derive(Clone, Debug, Default)]
pub(super) struct Fingers {
    keys: Keywork,
    inhale: Inhale,
    /// The note each player's fingers are set for, once they have played one.
    fingered: Vec<Option<f32>>,
}

impl Fingers {
    /// Readies both for `rate`, and `players` players. The only method that allocates.
    pub(super) fn prepare(&mut self, rate: f32, players: usize) {
        self.keys.prepare(rate);
        self.inhale.prepare(rate);
        self.fingered = vec![None; players];
    }

    /// Nothing is under way and no note has been fingered.
    pub(super) fn reset(&mut self) {
        self.keys.reset();
        self.inhale.reset();
        self.fingered.fill(None);
    }

    /// The fingers of `player` set the note at `pitch`. On an instrument with keys or valves,
    /// `mechanism`, the change from that player's note before is heard at `level`, from `pan`.
    /// The notes of a chord are other players' and move nobody's fingers but their own.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn finger(
        &mut self,
        player: Option<usize>,
        pitch: f32,
        mechanism: Option<Mechanism>,
        level: f32,
        pan: f32,
        seed: u32,
    ) {
        let Some(fingered) = player.and_then(|player| self.fingered.get_mut(player)) else {
            return;
        };
        if let (Some(from), Some(mechanism)) = (*fingered, mechanism) {
            self.keys.change(from, pitch, mechanism, level, pan, seed);
        }
        *fingered = Some(pitch);
    }

    /// A control tick of `seconds`: whoever is breathing in among `lungs`, which hold
    /// `capacity` litres when the players have to breathe, is heard at `level`.
    pub(super) fn tick(&mut self, lungs: &Lungs, capacity: Option<f32>, seconds: f32, level: f32) {
        self.inhale.draw(lungs.inhaling(capacity, seconds), level);
    }

    /// Adds what is heard to `mid` and `side`, `width` being how far the field is spread.
    pub(super) fn render(&mut self, mid: &mut [f32], side: &mut [f32], width: f32) {
        if self.keys.is_sounding() {
            self.keys.render(mid, side, width);
        }
        self.inhale.render(mid);
    }
}
