//! Position-dependent bridge radiation and the spread of arrival times across the grand.

use std::f64::consts::{PI, TAU};

use auris_dsp::DelayLine;

use super::{Mute, TICK, body::Radiator};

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

/// A lossless scattering junction. The delay sets the round trip, the reflection
/// coefficient sets how much arrives on the first pass. The transfer function
/// (g + z^-N) / (1 + g z^-N) has unit magnitude even at a string resonance.
struct Scatter {
    line: Vec<[f32; 2]>,
    position: usize,
    reflection: f32,
}

impl Scatter {
    fn new(rate: f32, samples_at_48k: i32) -> Self {
        let length = (samples_at_48k.abs() as f32 * rate / 48_000.0).round() as usize;
        Self {
            line: vec![[0.0; 2]; length.max(1)],
            position: 0,
            reflection: 0.74 * samples_at_48k.signum() as f32,
        }
    }

    fn reset(&mut self) {
        self.line.fill([0.0; 2]);
        self.position = 0;
    }

    fn step(&mut self, mut input: [f32; 2]) -> [f32; 2] {
        for (sample, memory) in input.iter_mut().zip(&mut self.line[self.position]) {
            let out = self.reflection * *sample + *memory;
            let next = *sample - self.reflection * out;
            *memory = if next.abs() < 1e-20 { 0.0 } else { next };
            *sample = out;
        }
        self.position += 1;
        if self.position == self.line.len() {
            self.position = 0;
        }
        input
    }
}

pub(super) struct PianoRadiation {
    paths: [Scatter; 6],
    lateral: [(f32, f32); 3],
    mute: Mute,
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
            // Unequal round trips spread the initial energy over about 10 ms.
            // Signed lengths encode reflection polarity.
            paths: [17, -31, 53, 83, -131, -173].map(|n| Scatter::new(rate as f32, n)),
            lateral: [(11.0, 0.16), (37.0, 0.11), (79.0, -0.075)]
                .map(|(n, gain)| ((n * rate / 48_000.0).round() as f32, gain)),
            mute: Mute::default(),
            weighted_board: body.clone(),
            taps: taps.into_iter().map(|tap| (tap / scale) as f32).collect(),
            history: vec![[0.0; 2]; (2 * half + 1).next_power_of_two()],
            cursor: 0,
            remaining: 0,
            output_delay: [DelayLine::new(2 * half), DelayLine::new(half)],
        })
    }

    pub(super) fn reset(&mut self) {
        self.paths.iter_mut().for_each(Scatter::reset);
        self.mute.open();
        self.weighted_board.reset();
        self.history.fill([0.0; 2]);
        self.cursor = 0;
        self.remaining = 0;
        for delay in &mut self.output_delay {
            delay.reset();
        }
    }

    /// A panic must fade the energy already travelling through the board, too.
    pub(super) fn silence(&mut self, rate: f32) {
        self.mute.close(rate);
    }

    /// Discard any muted reflections before the next blow.
    pub(super) fn open(&mut self) {
        if self.mute.is_closed() {
            self.reset();
        } else {
            self.mute.open();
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
        self.replace_band(sends, mid, side, amount, width);
        // Both channels traverse the same paths to preserve keyboard placement.
        for (m, s) in mid.iter_mut().zip(side) {
            let mut pair = [*m, *s];
            for path in &mut self.paths {
                pair = path.step(pair);
            }
            let gain = self.mute.next();
            *m = pair[0] * gain;
            *s = pair[1] * gain;
        }
    }

    fn replace_band(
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
            // Opposite taps around the FIR centre are in quadrature with the
            // delayed board. A sustained partial gains width without a level
            // bias to either ear. Reuse the FIR latency for the earlier taps.
            let mut lateral = 0.0;
            for (offset, gain) in self.lateral {
                let line = &self.output_delay[0];
                lateral +=
                    gain * (line.read(half as f32 - offset) - line.read(half as f32 + offset));
            }
            filtered[1] += lateral * width * amount;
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
    fn arrivals_spread_a_blow_without_changing_its_energy_or_mono_fold() {
        for rate in [24_000, 44_100, 48_000, 96_000] {
            let mut radiation = PianoRadiation::prepare(rate as f32, &Radiator::default()).unwrap();
            let mut render = |width| {
                radiation.reset();
                let mut mid = vec![0.0; rate / 4];
                let mut side = vec![0.0; mid.len()];
                mid[0] = 1.0;
                for (m, s) in mid.chunks_mut(TICK).zip(side.chunks_mut(TICK)) {
                    radiation.process(&mut Sends::default(), m, s, 1.0, width);
                }
                (mid, side)
            };
            let (mid, side) = render(1.0);
            let energy = |x: &[f32]| x.iter().map(|v| v * v).sum::<f32>();
            assert!((energy(&mid) - 1.0).abs() < 1e-4);
            assert!((0.01..0.40).contains(&energy(&mid[..rate * 6 / 1000])));
            // Keep 99% inside the attack meter's 40 ms window and the
            // residual below -50 dB by the start of the bass pulse window.
            assert!(energy(&mid[rate / 25..]) < 0.01);
            assert!(energy(&mid[rate / 10..]) < 1e-5);
            assert!((0.07..0.12).contains(&energy(&side)));

            let cross: f32 = mid.iter().zip(&side).map(|(m, s)| m * s).sum();
            assert!(cross.abs() < 1e-5);
            let (impulse, side) = render(0.0);
            assert_eq!(impulse, mid);
            assert_eq!(energy(&side), 0.0);
        }
    }

    #[test]
    fn reopening_after_a_panic_cannot_bring_back_the_previous_blow() {
        let mut board = PianoRadiation::prepare(48_000.0, &Radiator::default()).unwrap();
        let block = |board: &mut PianoRadiation, hit| {
            let mut mid = [0.0; TICK];
            mid[0] = hit;
            board.process(&mut Sends::default(), &mut mid, &mut [0.0; TICK], 1.0, 1.0);
            mid
        };
        block(&mut board, 1.0);
        board.silence(48_000.0);
        for _ in 0..128_usize.div_ceil(TICK) {
            block(&mut board, 0.0);
        }
        board.open();
        let mut fresh = PianoRadiation::prepare(48_000.0, &Radiator::default()).unwrap();
        for i in 0..32 {
            let hit = if i == 0 { 0.25 } else { 0.0 };
            assert_eq!(block(&mut board, hit), block(&mut fresh, hit));
        }
    }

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
            radiation.replace_band(&mut sends, &mut mid, &mut side, 1.0, 1.0);
            output.extend(mid);
        }
        assert!((output[delay] - 0.187_19).abs() < 0.0001);
        assert!(output.iter().sum::<f32>().abs() < 0.001);
    }
}
