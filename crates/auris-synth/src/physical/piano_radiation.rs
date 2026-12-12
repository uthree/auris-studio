//! High-frequency radiation from the piano bridge, weighted by strike position.

use std::f64::consts::{PI, TAU};

use auris_dsp::DelayLine;

use super::{TICK, body::Radiator};

const LOW_HZ: f64 = 3_700.0;
const HIGH_HZ: f64 = 8_200.0;
const HALF_SECONDS: f64 = 0.002;

/// How much of the soundboard output this bridge position replaces with direct radiation.
#[derive(Clone, Copy, Debug, Default)]
pub(super) struct Blend {
    board: f32,
    direct: f32,
}

impl Blend {
    pub(super) fn at(key: u8) -> Self {
        let pitch = f32::from(key);
        // Sustain the measured middle-register fit and taper over six keys at either end.
        let depth = ((pitch - 43.0).min(81.0 - pitch) / 6.0).clamp(0.0, 1.0);
        let low = ((pitch - 50.0) / 10.0).clamp(0.0, 1.0);
        let high = ((pitch - 60.0) / 10.0).clamp(0.0, 1.0);
        Self {
            board: depth * (1.0 - 0.75 * high),
            direct: depth * (0.25 + 0.5 * low - 0.25 * high),
        }
    }

    pub(super) fn active(self) -> bool {
        self.board > 0.0
    }
}

/// Sums weighted bridge signals before the body makes their positions indistinguishable.
#[derive(Default)]
pub(super) struct Sends {
    board_mid: [f32; TICK],
    board_side: [f32; TICK],
    direct: [[f32; 2]; TICK],
}

impl Sends {
    pub(super) fn add(&mut self, frame: usize, mid: f32, side: f32, blend: Blend) {
        self.board_mid[frame] += mid * blend.board;
        self.board_side[frame] += side * blend.board;
        self.direct[frame][0] += mid * blend.direct;
        self.direct[frame][1] += side * blend.direct;
    }
}

pub(super) struct PianoRadiation {
    weighted_board: Radiator,
    /// Symmetric FIR taps, starting at the centre and moving outward.
    taps: Vec<f32>,
    history: Vec<[f32; 2]>,
    cursor: usize,
    remaining: usize,
    output_delay: [DelayLine; 2],
}

impl PianoRadiation {
    /// Designs the audition's windowed-sinc filter at the host rate.
    pub(super) fn prepare(rate: f32, body: &Radiator) -> Option<Self> {
        let rate = f64::from(rate);
        let top = HIGH_HZ.min(0.45 * rate);
        if top <= LOW_HZ {
            return None;
        }
        let half = (HALF_SECONDS * rate).round() as usize;
        let centre = TAU * (top + LOW_HZ) / (2.0 * rate);
        let mut taps = Vec::with_capacity(half + 1);
        let mut scale = 0.0;
        for lag in 0..=half {
            let distance = lag as f64;
            let window = 0.54 + 0.46 * (PI * distance / half as f64).cos();
            let tap = if lag == 0 {
                2.0 * (top - LOW_HZ) / rate
            } else {
                let angle = TAU * distance / rate;
                window * ((angle * top).sin() - (angle * LOW_HZ).sin()) / (PI * distance)
            };
            scale += if lag == 0 {
                tap
            } else {
                2.0 * tap * (centre * distance).cos()
            };
            taps.push(tap);
        }
        Some(Self {
            weighted_board: body.clone(),
            taps: taps.into_iter().map(|tap| (tap / scale) as f32).collect(),
            history: vec![[0.0; 2]; (2 * half + 1).next_power_of_two()],
            cursor: 0,
            remaining: 0,
            output_delay: [DelayLine::new(half), DelayLine::new(half)],
        })
    }

    pub(super) fn reset(&mut self) {
        self.weighted_board.reset();
        self.history.fill([0.0; 2]);
        self.cursor = 0;
        self.remaining = 0;
        for delay in &mut self.output_delay {
            delay.reset();
        }
    }

    pub(super) fn tick(&mut self) {
        self.weighted_board.tick();
    }

    /// Adds the band-limited difference between the replacement and the share of the original
    /// board it replaces. Delaying the whole piano by the filter's group delay keeps the two
    /// paths aligned, including the unaffected keys and the case.
    pub(super) fn process(
        &mut self,
        sends: &mut Sends,
        mid: &mut [f32],
        side: &mut [f32],
        amount: f32,
        width: f32,
    ) {
        let frames = mid.len().min(side.len());
        self.weighted_board.process(
            &mut sends.board_mid[..frames],
            &mut sends.board_side[..frames],
            1.0,
            width,
        );
        let half = self.taps.len() - 1;
        let mask = self.history.len() - 1;
        for (i, (mid, side)) in mid.iter_mut().zip(side).enumerate() {
            let direct = sends.direct[i];
            let replacement = [
                amount * (direct[0] - sends.board_mid[i]),
                amount * (direct[1] - sends.board_side[i]),
            ];
            self.history[self.cursor] = replacement;
            if replacement != [0.0; 2] {
                self.remaining = 2 * half + 1;
            }
            let mut filtered = [0.0; 2];
            if self.remaining > 0 {
                let centre = self.cursor.wrapping_sub(half);
                let [mid, side] = self.history[centre & mask];
                filtered = [mid * self.taps[0], side * self.taps[0]];
                for (offset, &tap) in self.taps.iter().enumerate().skip(1) {
                    let recent = self.history[centre.wrapping_add(offset) & mask];
                    let older = self.history[centre.wrapping_sub(offset) & mask];
                    filtered[0] += tap * (recent[0] + older[0]);
                    filtered[1] += tap * (recent[1] + older[1]);
                }
                self.remaining -= 1;
            }
            self.cursor = (self.cursor + 1) & mask;
            for ((sample, correction), delay) in [mid, side]
                .into_iter()
                .zip(filtered)
                .zip(&mut self.output_delay)
            {
                let delayed = delay.read(half as f32);
                delay.write(*sample);
                *sample = delayed + correction;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_radiation_filter_peaks_at_its_group_delay_and_rejects_dc() {
        let mut radiation = PianoRadiation::prepare(48_000.0, &Radiator::default()).unwrap();
        let delay = 96;
        let mut output = Vec::new();
        for block in 0..8 {
            let mut sends = Sends::default();
            let (mut mid, mut side) = ([0.0; TICK], [0.0; TICK]);
            if block == 0 {
                sends.direct[0] = [1.0, 0.5];
            }
            radiation.process(&mut sends, &mut mid, &mut side, 1.0, 1.0);
            output.extend(mid);
        }
        assert!((output[delay] - 0.187_19).abs() < 0.0001);
        assert!(output.iter().sum::<f32>().abs() < 0.001);
    }
}
