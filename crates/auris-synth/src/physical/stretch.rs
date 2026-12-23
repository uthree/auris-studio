//! A string's longitudinal motion: what its transverse motion does to its tension, and the
//! metallic ring that comes of it.
//!
//! A string that swings sideways is stretched, and stretched the more the further it swings,
//! so its tension carries the products of its transverse partials: their sums and differences
//! in frequency. The string has modes along its length too, a few kilohertz apart in a plain
//! steel wire and lower in a wound one, whose winding adds mass without adding stiffness. Each
//! of them is driven by the products of the transverse partials whose orders differ by its own
//! number, and those whose orders add to it, and it pulls on the bridge lengthways. Driven far
//! below its resonance it passes the products on as a quiet comb a little flat of the
//! transverse partials — the *phantom partials* — and near its resonance it rings, an
//! inharmonic clang that no transverse partial explains. That clang is much of what makes a
//! grand's bass sound like wire rather than like a coil spring: without it a low note's
//! partials march on in step, and the dispersion of a stiff string sweeps through every period
//! of the note as it does through a spring.
//!
//! The forces are worked out from the transverse phasors' displacements sample by sample, and
//! each longitudinal mode is a two-pole resonator. Nothing here allocates.

use std::f32::consts::{PI, TAU};

use super::rotors::LANES;

/// Longitudinal modes followed.
pub(crate) const MODES: usize = 3;
/// Transverse partials whose products are taken: enough to reach the first longitudinal mode
/// of the lowest strings.
pub(crate) const PARTIALS: usize = 64;

/// The longitudinal motion of one note's strings.
#[derive(Clone, Debug)]
pub(crate) struct Stretch {
    /// Longitudinal modes in use; none for a note that has no longitudinal ring to speak of.
    modes: usize,
    /// Whether the longitudinal modes are still loud enough to advance.
    active: bool,
    /// Transverse partials taken into the products, and the ceiling configured at note start.
    partials: usize,
    max_partials: usize,
    /// Strings of the note, which lie side by side in the phasor pool.
    strings: usize,
    /// Each resonator's feedback: `2 r cos θ` and `r²`.
    feedback: [[f32; 2]; MODES],
    /// Each resonator's last two outputs.
    state: [[f32; 2]; MODES],
    /// What one unit of each resonator's motion pulls on the bridge.
    pull: [f32; MODES],
    /// Largest `|pull|` across the active modes, for conservative auto-sleep checks.
    max_pull: f32,
    /// Each partial's slope: its displacement times its order, taken afresh every sample.
    slope: [f32; PARTIALS + 1],
}

impl Default for Stretch {
    fn default() -> Self {
        Self {
            modes: 0,
            active: false,
            partials: 0,
            max_partials: 0,
            strings: 1,
            feedback: [[0.0; 2]; MODES],
            state: [[0.0; 2]; MODES],
            pull: [0.0; MODES],
            max_pull: 0.0,
            slope: [0.0; PARTIALS + 1],
        }
    }
}

impl Stretch {
    /// Lays out the longitudinal modes of a note whose first is at `first` hertz, over
    /// `partials` transverse partials of `strings` strings each, the modes `quality` sharp,
    /// heard at `gain`. A `gain` of zero, or a first mode above what `rate` can carry, leaves
    /// the note without one.
    pub(crate) fn set(
        &mut self,
        first: f32,
        quality: f32,
        gain: f32,
        partials: usize,
        strings: usize,
        rate: f32,
    ) {
        self.partials = partials.min(PARTIALS);
        self.max_partials = self.partials;
        self.strings = strings.max(1);
        self.modes = 0;
        self.active = false;
        self.max_pull = 0.0;
        let positive = |value: f32| value.is_finite() && value > 0.0;
        if !positive(gain) || !positive(first) || self.partials < 2 {
            return;
        }
        for mode in 0..MODES {
            let number = (mode + 1) as f32;
            let hz = first * number;
            if hz >= rate * 0.45 {
                break;
            }
            let theta = TAU * hz / rate;
            // Higher longitudinal modes in a wound string lose energy faster to winding friction
            // and couple less strongly to the bridge, giving a 1/m^2 roll-off at resonance.
            let mode_q = (quality / number).max(8.0);
            let radius = (-PI * hz / (mode_q * rate)).exp();
            self.feedback[mode] = [2.0 * radius * theta.cos(), radius * radius];
            let sign = if mode % 2 == 0 { -1.0 } else { 1.0 };
            let pull = sign * gain / number * theta * theta;
            self.pull[mode] = pull;
            self.max_pull = self.max_pull.max(pull.abs() * mode_q);
            self.modes = mode + 1;
        }
        self.active = self.modes > 0;
    }

    /// Stops the motion.
    pub(crate) fn reset(&mut self) {
        self.state = [[0.0; 2]; MODES];
    }

    /// Caps how many transverse partials feed pairwise sum/difference products during upward
    /// pitch bends so `2 * f_n` stays below Nyquist without resetting resonator state.
    pub(crate) fn limit_partials(&mut self, allowed: usize) {
        self.partials = allowed.min(self.max_partials);
    }

    /// Whether the note has active longitudinal modes worth stepping.
    pub(crate) fn is_active(&self) -> bool {
        self.active
    }

    /// Puts the longitudinal resonators to sleep once both the phase-invariant upper bound on
    /// quadratic transverse drive (`~ (partials * moving)^2 * max_pull`) and the resonator
    /// states have fallen far below `floor`.
    pub(crate) fn settle(&mut self, voice_moving: f32, floor: f32) {
        if !self.active {
            return;
        }
        let max_slope = self.partials as f32 * voice_moving;
        let drive_bound = max_slope * max_slope * self.max_pull;
        if drive_bound >= floor {
            return;
        }
        let state_peak = self
            .state
            .iter()
            .zip(self.pull.iter())
            .take(self.modes)
            .map(|([a, b], &pull)| a.abs().max(b.abs()) * pull.abs())
            .fold(0.0_f32, f32::max);
        if state_peak < floor {
            self.reset();
            self.active = false;
        }
    }

    /// One sample: takes the transverse displacements from `im`, the displacement halves of
    /// the note's phasors, and returns what the longitudinal modes pull on the bridge.
    #[inline]
    pub(crate) fn step(&mut self, im: &[[f32; LANES]]) -> f32 {
        let flat = im.as_flattened();
        let strings = self.strings;
        let partials = self.partials.min(flat.len() / strings);
        if partials < 2 {
            return 0.0;
        }
        let slopes = &mut self.slope[1..=partials];
        match strings {
            1 => {
                for (index, (slope, &sample)) in slopes.iter_mut().zip(flat).enumerate() {
                    *slope = sample * (index + 1) as f32;
                }
            }
            2 => {
                for (index, (slope, &[a, b])) in
                    slopes.iter_mut().zip(flat.as_chunks::<2>().0).enumerate()
                {
                    *slope = (a + b) * (index + 1) as f32;
                }
            }
            3 => {
                for (index, (slope, &[a, b, c])) in
                    slopes.iter_mut().zip(flat.as_chunks::<3>().0).enumerate()
                {
                    *slope = (a + b + c) * (index + 1) as f32;
                }
            }
            _ => {
                for (index, (slope, group)) in slopes
                    .iter_mut()
                    .zip(flat.chunks_exact(strings))
                    .enumerate()
                {
                    let moved: f32 = group.iter().sum();
                    *slope = moved * (index + 1) as f32;
                }
            }
        }
        let mut pulled = 0.0;
        for mode in 0..self.modes {
            let number = mode + 1;
            // Orders that differ by the mode's number, and orders that add to it.
            let mut force = 0.0;
            let reach = partials.saturating_sub(number);
            let low = &self.slope[1..=reach];
            let high = &self.slope[1 + number..1 + number + reach];
            for (&a, &b) in low.iter().zip(high) {
                force += a * b;
            }
            for order in 1..number {
                force -= 0.5 * self.slope[order] * self.slope[number - order];
            }
            let [a, b] = self.feedback[mode];
            let [last, before] = self.state[mode];
            let now = force + a * last - b * before;
            self.state[mode] = [now, last];
            pulled += self.pull[mode] * now;
        }
        if pulled.is_finite() {
            pulled
        } else {
            self.reset();
            0.0
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Amplitude of `samples` at `hz`, by a Hann-windowed single-bin transform.
    fn at(samples: &[f32], hz: f32, rate: f32) -> f32 {
        let n = samples.len() as f32;
        let (mut re, mut im) = (0.0_f32, 0.0_f32);
        for (i, sample) in samples.iter().enumerate() {
            let w = 0.5 - 0.5 * (TAU * i as f32 / n).cos();
            let phase = TAU * hz * i as f32 / rate;
            re += sample * w * phase.cos();
            im += sample * w * phase.sin();
        }
        (re * re + im * im).sqrt() * 4.0 / n
    }

    /// What the longitudinal modes make of two transverse partials of one string, `low` and
    /// `high` in order, swinging at `f` hertz each.
    fn pulled(orders: (usize, usize), f: (f32, f32), first: f32) -> Vec<f32> {
        let rate = 48_000.0;
        let mut stretch = Stretch::default();
        stretch.set(first, 40.0, 1.0, 32, 1, rate);
        let mut lanes = vec![[0.0_f32; LANES]; 32 / LANES];
        (0..24_000)
            .map(|i| {
                let t = i as f32 / rate;
                for (order, hz) in [(orders.0, f.0), (orders.1, f.1)] {
                    let at = order - 1;
                    lanes[at / LANES][at % LANES] = (TAU * hz * t).sin();
                }
                stretch.step(&lanes)
            })
            .collect()
    }

    #[test]
    fn two_partials_pull_at_their_sum_and_most_on_a_longitudinal_mode() {
        let rate = 48_000.0;
        // Partials 10 and 11 of a string at 100 Hz: their orders differ by one, so the first
        // longitudinal mode carries their sum.
        let near = pulled((10, 11), (1_000.0, 1_100.0), 2_100.0);
        let far = pulled((10, 11), (1_000.0, 1_100.0), 6_000.0);
        let sum = at(&near[4_800..], 2_100.0, rate);
        let beside = at(&near[4_800..], 1_900.0, rate);
        assert!(sum > 100.0 * beside, "sum {sum}, beside {beside}");
        // On its resonance the mode passes the product on some forty times as loud as far
        // below it, where it only follows.
        let resonant = sum / at(&far[4_800..], 2_100.0, rate);
        assert!((20.0..80.0).contains(&resonant), "resonance {resonant}");
    }

    #[test]
    fn partials_whose_orders_do_not_meet_a_mode_pull_nothing() {
        // Orders 4 and 9 differ by five and add to thirteen, and each with itself adds to an
        // order past three: no mode of the three followed is driven.
        let pulled = pulled((4, 9), (400.0, 900.0), 1_300.0);
        assert!(pulled.iter().all(|sample| sample.abs() < 1.0e-6));
    }

    #[test]
    fn higher_longitudinal_modes_ring_softer_than_the_first() {
        let rate = 48_000.0;
        // Equal-amplitude transverse pairs tuned onto the first (1.5 kHz) and second (3.0 kHz)
        // longitudinal modes; winding friction and shorter modal coupling keep the second well
        // below the first rather than multiplying it up into high-frequency buzz.
        let first = pulled((10, 11), (700.0, 800.0), 1_500.0);
        let second = pulled((10, 12), (1_400.0, 1_600.0), 1_500.0);
        let first_peak = at(&first[4_800..], 1_500.0, rate);
        let second_peak = at(&second[4_800..], 3_000.0, rate);
        let ratio = second_peak / first_peak;
        assert!(
            ratio < 0.45,
            "second longitudinal mode too strong: first {first_peak}, second {second_peak}, ratio {ratio}"
        );
    }

    #[test]
    fn settles_to_sleep_once_transverse_drive_and_resonators_die_away() {
        let mut stretch = Stretch::default();
        stretch.set(4_100.0, 22.0, 1.0, 16, 3, 48_000.0);
        assert!(stretch.is_active());
        stretch.settle(0.1, 1.0e-6);
        assert!(stretch.is_active(), "must stay active while voice is loud");
        stretch.settle(0.0, 1.0e-6);
        assert!(
            !stretch.is_active(),
            "should sleep once drive and state are both below floor"
        );
    }
}
