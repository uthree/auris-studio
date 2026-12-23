//! The air a player or a singer has, and what becomes of a note when it is gone.
//!
//! What sounds a pipe or a voice is air let out of a chest. As the last of it goes the pressure
//! can no longer be kept up and the note thins; when there is none the player breathes in and,
//! if the note is still to be played, starts it again. A rest is a breath, as much of one as
//! there is time for — and a breath is heard, as [`Inhale`]: a player who has spent a good part
//! of the chest draws the next one quickly through the corners of the mouth.

use auris_core::ParamDescriptor;
use auris_dsp::{Biquad, BiquadCoefficients};

use crate::players::Players;

/// What is left in the chest, as a share of what it holds, when the pressure begins to give
/// way; and how much of the pressure is left at the very end.
const FAILING: f32 = 0.12;
const SPENT: f32 = 0.5;
/// How much of what a chest holds is breathed in in a second: a quick breath through the
/// corners of the mouth.
const INHALE: f32 = 1.6;
/// How full a breath snatched in the middle of a note makes the chest.
const SNATCHED: f32 = 0.7;
/// Seconds of nothing to play before a player thinks of breathing in. A gap the tongue leaves
/// between two notes is not a breath.
const TONGUED: f32 = 0.08;
/// How full a chest must be for a rest to go by without a breath being heard: a player who has
/// used next to nothing tops up without a sound worth hearing.
const AUDIBLE_UNDER: f32 = 0.85;
/// The longest anybody goes without breathing, in seconds, however little air a note takes:
/// the body wants the breath changed before a *pianissimo* has used it.
const HELD_BREATH: f32 = 45.0;

/// The switch that has an instrument's players breathe.
pub(crate) fn breathing(id: u32, default: bool) -> ParamDescriptor {
    ParamDescriptor::toggle(id, "breathing", "Breathing", default)
}

/// How much a chest holds that can be used, in litres.
pub(crate) fn capacity(id: u32) -> ParamDescriptor {
    ParamDescriptor::new(id, "lung_capacity", "Lung Capacity (L)", 1.0, 8.0, 4.0)
}

/// The air one player has.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Chest {
    /// How full it is, from empty to all it holds.
    pub(crate) full: f32,
    /// Whether a breath is being taken with the note still to be played.
    snatching: bool,
    /// Seconds spent blowing the player's most recent note, for rapid-passage IOI pacing.
    held: f32,
}

impl Default for Chest {
    fn default() -> Self {
        Self {
            full: 1.0,
            snatching: false,
            held: 0.0,
        }
    }
}

impl Chest {
    /// Breathes in for `seconds`.
    fn fill(&mut self, seconds: f32) {
        self.full = (self.full + INHALE * seconds).min(1.0);
    }

    /// Has nothing to play for `seconds`.
    pub(crate) fn rest(&mut self, seconds: f32) {
        let thinking = if self.snatching { 0.0 } else { TONGUED };
        self.fill((seconds - thinking).max(0.0));
        self.snatching &= self.full < SNATCHED;
    }

    /// A moment of `seconds` with a note to play, through which `spent` of the chest was blown.
    /// A player breathes in with `least` of it left, until it is as full as `most`. Returns
    /// `true` at the moment a breath is done and the note is to be started again.
    pub(crate) fn blow(&mut self, spent: f32, seconds: f32, least: f32, most: f32) -> bool {
        if self.snatching {
            self.fill(seconds);
            if self.full >= most {
                self.snatching = false;
                return true;
            }
        } else {
            self.full = (self.full - spent.max(seconds / HELD_BREATH)).max(0.0);
            self.snatching = self.full <= least;
        }
        false
    }

    /// Whether this singer or player is currently drawing a breath mid-note.
    pub(crate) fn is_snatching(&self) -> bool {
        self.snatching
    }

    /// The share of the pressure asked for that the chest can still keep up.
    pub(crate) fn pressure(&self) -> f32 {
        if self.snatching {
            return 0.0;
        }
        let left = (self.full / FAILING).clamp(0.0, 1.0);
        SPENT + (1.0 - SPENT) * left * (2.0 - left)
    }
}

/// What a player's chest does for a note over one control tick.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Air {
    /// The share of the pressure asked for that is kept up.
    pub(crate) support: f32,
    /// Whether a breath has just been finished and the note is to be started again.
    pub(crate) again: bool,
}

impl Air {
    const ENDLESS: Self = Self {
        support: 1.0,
        again: false,
    };
}

/// The chests of everybody playing a wind instrument.
#[derive(Clone, Debug, Default)]
pub(crate) struct Lungs {
    section: Players,
    chests: Vec<Chest>,
}

impl Lungs {
    /// Sizes the section for `voices` voices. The only method that allocates.
    pub(crate) fn prepare(&mut self, voices: usize) {
        self.section.prepare(voices);
        self.chests = vec![Chest::default(); voices];
    }

    /// Everybody has rested.
    pub(crate) fn reset(&mut self) {
        self.section.reset();
        self.chests.fill(Chest::default());
    }

    /// Gives the note at `pitch` on `voice` to a player, and returns both the share of the
    /// pressure they can start it with and an articulation `agility` in `[0, 1]` derived from the
    /// inter-onset interval (`last_hold + rest`) and staccato brevity (`0` on cantabile melodies
    /// or after a long rest, approaching `1` in rapid sixteenth-note / staccato runs).
    pub(crate) fn start_paced(&mut self, voice: usize, pitch: f32, tick: f32) -> (f32, f32) {
        let Some((player, rested)) = self.section.take(voice, pitch) else {
            return (1.0, 0.0);
        };
        let Some(chest) = self.chests.get_mut(player) else {
            return (1.0, 0.0);
        };
        let last_hold = std::mem::take(&mut chest.held);
        let mut agility = 0.0;
        if let Some(rested) = rested {
            let rest_sec = rested as f32 * tick;
            chest.rest(rest_sec);
            if last_hold > 0.0 {
                let ioi = (last_hold + rest_sec).max(0.03);
                let pace = ((0.30 - ioi) / (0.30 - 0.12)).clamp(0.0, 1.0);
                let staccato = ((0.16 - last_hold) / (0.16 - 0.05)).clamp(0.0, 1.0)
                    * ((0.26 - rest_sec) / 0.22).clamp(0.0, 1.0);
                agility = pace.max(staccato * 0.85);
            }
        }
        (chest.pressure(), agility)
    }

    /// Gives the note at `pitch` on `voice` to a player, and returns the share of the pressure
    /// they can start it with: none, while they are in the middle of a breath. `tick` is the
    /// length of a control tick in seconds.
    #[allow(dead_code)]
    pub(crate) fn start(&mut self, voice: usize, pitch: f32, tick: f32) -> f32 {
        self.start_paced(voice, pitch, tick).0
    }

    /// The note on `voice` has moved to `pitch` under a slur.
    pub(crate) fn slur(&mut self, voice: usize, pitch: f32) {
        self.section.slur(voice, pitch);
    }

    /// The player holding the note on `voice`.
    pub(crate) fn player(&self, voice: usize) -> Option<usize> {
        self.section.on(voice)
    }

    /// The note on `voice` has been let go.
    pub(crate) fn release(&mut self, voice: usize) {
        self.section.release(voice);
    }

    /// A control tick has gone by.
    pub(crate) fn tick(&mut self) {
        self.section.rest(1);
    }

    /// How many players are breathing in, when they have to breathe at all (`capacity` is
    /// `Some`) and a control tick is `tick` seconds: those snatching a breath in the middle of a
    /// note, and those resting after one who have used enough of the chest to be heard filling
    /// it and are not yet full. A rest is breathed into once the tongue's gap is past, as
    /// [`Chest::rest`] reckons it.
    pub(crate) fn inhaling(&self, capacity: Option<f32>, tick: f32) -> usize {
        if capacity.is_none() {
            return 0;
        }
        self.chests
            .iter()
            .enumerate()
            .filter(|(player, chest)| match self.section.resting(*player) {
                Some(rested) => {
                    let thinking = if chest.snatching { 0.0 } else { TONGUED };
                    let breathing = rested as f32 * tick - thinking;
                    (chest.snatching || chest.full < AUDIBLE_UNDER)
                        && breathing > 0.0
                        && chest.full + INHALE * (breathing - tick) < 1.0
                }
                None => chest.snatching,
            })
            .count()
    }

    /// Takes the `litres` blown through `voice` over a tick of `seconds` out of its player's
    /// chest, which holds `capacity` of them — `None` while nobody has to breathe. `asked` is
    /// `false` while the player is asked for no breath at all, and takes one.
    pub(crate) fn blow(
        &mut self,
        voice: usize,
        litres: f32,
        capacity: Option<f32>,
        asked: bool,
        seconds: f32,
    ) -> Air {
        let Some(player) = self.section.on(voice) else {
            // Nobody is blowing this: it has been let go.
            return Air::ENDLESS;
        };
        let Some(chest) = self.chests.get_mut(player) else {
            return Air::ENDLESS;
        };
        if asked {
            chest.held += seconds;
        }
        let Some(capacity) = capacity else {
            chest.full = 1.0;
            chest.snatching = false;
            return Air::ENDLESS;
        };
        let again = if asked {
            let spent = litres / (capacity * build(player)).max(0.1);
            chest.blow(spent, seconds, 0.0, SNATCHED)
        } else {
            chest.snatching = false;
            chest.fill(seconds);
            false
        };
        Air {
            support: chest.pressure(),
            again,
        }
    }
}

/// Where the hiss of a breath drawn through the corners of the mouth is strongest, and how
/// broad it is.
const INHALE_HZ: f32 = 2_800.0;
const INHALE_Q: f32 = 0.5;
/// How quickly the hiss follows the breath starting and stopping, in seconds.
const INHALE_FOLLOW: f32 = 0.04;

/// What is heard of players breathing in: air drawn quickly past the lips, a broad hiss that
/// swells as the breath starts and fades when the chest is full or the next note comes.
#[derive(Clone, Debug, Default)]
pub(crate) struct Inhale {
    filter: Biquad,
    gain: f32,
    aim: f32,
    follow: f32,
    noise: u32,
}

impl Inhale {
    /// Readies the hiss for `rate`.
    pub(crate) fn prepare(&mut self, rate: f32) {
        self.filter = Biquad::new(BiquadCoefficients::bandpass(
            f64::from(rate),
            INHALE_HZ.min(rate * 0.4),
            INHALE_Q,
        ));
        self.follow = 1.0 - (-1.0 / (INHALE_FOLLOW * rate)).exp();
        self.reset();
    }

    /// Nobody is breathing in.
    pub(crate) fn reset(&mut self) {
        self.filter.reset();
        self.gain = 0.0;
        self.aim = 0.0;
        self.noise = 0x6272_6561;
    }

    /// `breaths` players are breathing in, each heard at `level`.
    pub(crate) fn draw(&mut self, breaths: usize, level: f32) {
        self.aim = level * (breaths as f32).sqrt();
    }

    /// Whether a breath is being drawn, or has yet to fade.
    pub(crate) fn is_sounding(&self) -> bool {
        self.aim > 0.0 || self.gain > 1.0e-7
    }

    /// Advances the breath hiss by one sample so frame-interleaved engines remain strictly
    /// independent of host buffer boundaries.
    pub(crate) fn next_sample(&mut self) -> f32 {
        if !self.is_sounding() {
            return 0.0;
        }
        self.noise ^= self.noise << 13;
        self.noise ^= self.noise >> 17;
        self.noise ^= self.noise << 5;
        let white = self.noise as f32 / u32::MAX as f32 * 2.0 - 1.0;
        self.gain += (self.aim - self.gain) * self.follow;
        let out = self.gain * self.filter.process_sample(white);
        if self.aim == 0.0 && self.gain <= 1.0e-7 {
            self.gain = 0.0;
            self.filter.reset();
        }
        out
    }

    /// Adds the hiss to `mid`.
    pub(crate) fn render(&mut self, mid: &mut [f32]) {
        if !self.is_sounding() {
            return;
        }
        for sample in mid.iter_mut() {
            *sample += self.next_sample();
            // Decided sample by sample, so that where a block ends changes nothing.
            if !self.is_sounding() {
                break;
            }
        }
    }
}

/// How unlike one another players' chests are, either way.
const UNLIKE: f32 = 0.12;

/// How much player `index`'s chest holds against the one the control describes, which is the
/// first player's.
fn build(index: usize) -> f32 {
    if index == 0 {
        1.0
    } else {
        1.0 + UNLIKE * (2.0 * crate::physical::body::seeded(0x6C75_6E67, index as u32) - 1.0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_chest_holds_its_pressure_until_it_is_nearly_empty_and_is_filled_before_it_blows_again() {
        let mut chest = Chest::default();
        let tick = 0.01;
        let mut ticks = 0;
        while !chest.snatching {
            if chest.full > FAILING {
                assert_eq!(chest.pressure(), 1.0);
            } else {
                assert!(chest.pressure() >= SPENT);
            }
            assert!(!chest.blow(0.005, tick, 0.0, SNATCHED));
            ticks += 1;
        }
        assert!(
            (200..=201).contains(&ticks),
            "a two-hundredth at a time: {ticks}"
        );
        let mut breath = 0.0;
        while chest.snatching {
            assert_eq!(chest.pressure(), 0.0);
            let again = chest.blow(0.005, tick, 0.0, SNATCHED);
            assert_eq!(again, !chest.snatching);
            breath += tick;
        }
        assert!((breath - SNATCHED / INHALE).abs() < 0.02, "{breath} s");
        // However little a note takes, the breath is changed in the end.
        let mut held = 0.0;
        chest = Chest::default();
        while !chest.snatching {
            chest.blow(0.0, tick, 0.0, SNATCHED);
            held += tick;
        }
        assert!((held - HELD_BREATH).abs() < 0.1, "{held} s");
    }

    #[test]
    fn what_is_left_follows_the_player_and_a_rest_puts_some_back() {
        let tick = 0.001;
        let mut lungs = Lungs::default();
        lungs.prepare(2);
        assert_eq!(lungs.start(0, 60.0, tick), 1.0);
        for _ in 0..950 {
            lungs.blow(0, 0.004, Some(4.0), true, tick);
        }
        let left = lungs.chests[0].full;
        assert!((left - 0.05).abs() < 0.01, "{left}");
        lungs.release(0);
        // A gap shorter than a thought gives nothing back, whichever voice comes next.
        (0..50).for_each(|_| lungs.tick());
        assert!(lungs.start(1, 62.0, tick) < 1.0);
        assert_eq!(lungs.chests[0].full, left);
        lungs.release(1);
        (0..500).for_each(|_| lungs.tick());
        assert_eq!(lungs.start(0, 64.0, tick), 1.0);
        let back = lungs.chests[0].full - left;
        assert!((back - INHALE * (0.5 - TONGUED)).abs() < 0.01, "{back}");
        // Told not to breathe, nobody runs out.
        for _ in 0..5_000 {
            let air = lungs.blow(0, 0.004, None, true, tick);
            assert_eq!(air, Air::ENDLESS);
        }
    }

    #[test]
    fn agility_distinguishes_rapid_tongued_runs_from_cantabile_melodies() {
        let tick = 0.001;
        let mut lungs = Lungs::default();
        lungs.prepare(2);
        assert_eq!(lungs.start_paced(0, 72.0, tick).1, 0.0);
        // Cantabile 420 ms note followed by a 50 ms breath articulation: IOI = 470 ms -> calm.
        for _ in 0..420 {
            lungs.blow(0, 0.001, Some(4.0), true, tick);
        }
        lungs.release(0);
        (0..50).for_each(|_| lungs.tick());
        assert_eq!(lungs.start_paced(0, 74.0, tick).1, 0.0);
        // Rapid 90 ms sixteenth note followed by a 30 ms tongue gap: IOI = 120 ms -> agile.
        for _ in 0..90 {
            lungs.blow(0, 0.001, Some(4.0), true, tick);
        }
        lungs.release(0);
        (0..30).for_each(|_| lungs.tick());
        assert!(lungs.start_paced(0, 76.0, tick).1 > 0.9);
    }
}
