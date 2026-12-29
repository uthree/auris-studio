//! Drawable MSEG / LFO generators and deterministic random/chaos modulators.
//!
//! Each LFO evaluates a piecewise curved breakpoint envelope ([`MsegShape`]) compiled into a
//! fixed-size [`CompiledMseg`] so the audio callback thread performs zero allocations.
//! Random modulators support Perlin-style smooth wandering, Sample & Hold, cosine-interpolated
//! random and a Lorenz chaotic attractor, all seeded deterministically from voice/note state.

use std::borrow::Cow;
use std::f32::consts::PI;

use serde::{Deserialize, Serialize};

use super::envelope::shape_curve;

/// Maximum breakpoints in one MSEG LFO shape.
pub const MAX_MSEG_POINTS: usize = 32;

/// One control vertex of a drawable LFO / MSEG curve.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct MsegPoint {
    /// Horizontal phase position in `0.0..=1.0`.
    pub x: f32,
    /// Vertical output value in `0.0..=1.0`.
    pub y: f32,
    /// Curve tension (`-1.0..=1.0`) applied to the segment leaving this vertex.
    #[serde(default)]
    pub curve: f32,
}

impl MsegPoint {
    /// Convenience constructor for a breakpoint.
    pub const fn new(x: f32, y: f32, curve: f32) -> Self {
        Self { x, y, curve }
    }
}

/// Built-in MSEG LFO presets matching Serum and Vital defaults.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MsegPreset {
    /// Classic symmetric triangle (`0 -> 1 -> 0`), Serum/Vital default for LFO 1.
    Triangle,
    /// Smooth sine-like rise and fall.
    Sine,
    /// Falling sawtooth ramp (`1 -> 0`).
    RampDown,
    /// Rising sawtooth ramp (`0 -> 1`).
    RampUp,
    /// Sharp exponential pluck (`1 -> 0` concave).
    Pluck,
    /// Dubstep wobble arch (`0 -> 1 -> 0` bowed).
    Wobble,
    /// Four-step rhythmic gate.
    StepGate,
    /// Sidechain pump duck (`0 -> 1` bowed).
    Pump,
}

/// Serialisable drawable LFO shape stored in `PluginState::extra`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct MsegShape {
    /// Breakpoints in ascending `x` order (`0.0..=1.0`).
    pub points: Vec<MsegPoint>,
}

impl Default for MsegShape {
    fn default() -> Self {
        Self::preset(MsegPreset::Triangle)
    }
}

impl MsegShape {
    /// Returns one of the factory MSEG shapes.
    pub fn preset(preset: MsegPreset) -> Self {
        let points = match preset {
            MsegPreset::Triangle => vec![
                MsegPoint::new(0.0, 0.0, 0.0),
                MsegPoint::new(0.5, 1.0, 0.0),
                MsegPoint::new(1.0, 0.0, 0.0),
            ],
            MsegPreset::Sine => vec![
                MsegPoint::new(0.0, 0.5, 0.35),
                MsegPoint::new(0.25, 1.0, -0.35),
                MsegPoint::new(0.5, 0.5, 0.35),
                MsegPoint::new(0.75, 0.0, -0.35),
                MsegPoint::new(1.0, 0.5, 0.0),
            ],
            MsegPreset::RampDown => {
                vec![MsegPoint::new(0.0, 1.0, 0.0), MsegPoint::new(1.0, 0.0, 0.0)]
            }
            MsegPreset::RampUp => {
                vec![MsegPoint::new(0.0, 0.0, 0.0), MsegPoint::new(1.0, 1.0, 0.0)]
            }
            MsegPreset::Pluck => vec![
                MsegPoint::new(0.0, 1.0, -0.65),
                MsegPoint::new(1.0, 0.0, 0.0),
            ],
            MsegPreset::Wobble => vec![
                MsegPoint::new(0.0, 0.0, 0.4),
                MsegPoint::new(0.35, 1.0, -0.5),
                MsegPoint::new(1.0, 0.0, 0.0),
            ],
            MsegPreset::StepGate => vec![
                MsegPoint::new(0.0, 1.0, 0.0),
                MsegPoint::new(0.24, 1.0, 0.0),
                MsegPoint::new(0.25, 0.0, 0.0),
                MsegPoint::new(0.49, 0.0, 0.0),
                MsegPoint::new(0.5, 1.0, 0.0),
                MsegPoint::new(0.74, 1.0, 0.0),
                MsegPoint::new(0.75, 0.0, 0.0),
                MsegPoint::new(1.0, 0.0, 0.0),
            ],
            MsegPreset::Pump => vec![
                MsegPoint::new(0.0, 0.0, -0.55),
                MsegPoint::new(0.95, 1.0, 0.0),
                MsegPoint::new(1.0, 0.0, 0.0),
            ],
        };
        Self { points }
    }

    /// Compiles into a fixed-size, allocation-free [`CompiledMseg`].
    pub fn compile(&self) -> CompiledMseg {
        let mut pts: Vec<MsegPoint> = self
            .points
            .iter()
            .filter(|p| p.x.is_finite() && p.y.is_finite())
            .map(|p| {
                MsegPoint::new(
                    p.x.clamp(0.0, 1.0),
                    p.y.clamp(0.0, 1.0),
                    if p.curve.is_finite() {
                        p.curve.clamp(-1.0, 1.0)
                    } else {
                        0.0
                    },
                )
            })
            .collect();
        pts.sort_by(|a, b| a.x.total_cmp(&b.x));
        if pts.len() < 2 {
            return MsegShape::default().compile();
        }
        pts.truncate(MAX_MSEG_POINTS);
        let mut array = [MsegPoint::new(0.0, 0.0, 0.0); MAX_MSEG_POINTS];
        let count = pts.len();
        array[..count].copy_from_slice(&pts);
        CompiledMseg {
            points: array,
            count,
        }
    }
}

/// Fixed-capacity MSEG curve evaluated directly on the audio thread.
#[derive(Clone, Copy, Debug)]
pub struct CompiledMseg {
    points: [MsegPoint; MAX_MSEG_POINTS],
    count: usize,
}

impl Default for CompiledMseg {
    fn default() -> Self {
        MsegShape::default().compile()
    }
}

impl CompiledMseg {
    /// Evaluates the curve at `phase` (`0..=1`, wrapped for looping modes).
    #[inline]
    pub fn sample(&self, phase: f32) -> f32 {
        let count = self.count;
        if count == 0 {
            return 0.0;
        }
        let p = phase.clamp(0.0, 1.0);
        if p <= self.points[0].x {
            return self.points[0].y;
        }
        if p >= self.points[count - 1].x {
            return self.points[count - 1].y;
        }
        // Linear scan over at most 32 points is branch-predictable and cache-hot.
        for i in 0..count - 1 {
            let a = self.points[i];
            let b = self.points[i + 1];
            if p <= b.x {
                let span = b.x - a.x;
                if span <= 1e-6 {
                    return b.y;
                }
                let local = (p - a.x) / span;
                let tension = if b.y >= a.y { a.curve } else { -a.curve };
                let shaped = shape_curve(local, tension);
                return a.y + (b.y - a.y) * shaped;
            }
        }
        self.points[count - 1].y
    }
}

/// How an LFO advances and resets on note-on.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum LfoMode {
    /// Resets to phase 0 on every note-on and loops continuously.
    #[default]
    Trigger,
    /// Resets to phase 0 on note-on and stops at phase 1 (one-shot MSEG envelope).
    Envelope,
    /// Runs locked to the host timeline / bar phase across all voices.
    Sync,
    /// Free-running phase independent of note triggers.
    Free,
}

impl LfoMode {
    /// All modes in parameter order.
    pub const ALL: [Self; 4] = [Self::Trigger, Self::Envelope, Self::Sync, Self::Free];

    /// Display labels in parameter order.
    pub const CHOICES: &'static [Cow<'static, str>] = &[
        Cow::Borrowed("Trigger"),
        Cow::Borrowed("Envelope"),
        Cow::Borrowed("Sync"),
        Cow::Borrowed("Free"),
    ];

    /// Parses a discrete parameter value.
    #[inline]
    pub fn from_param(value: f32) -> Self {
        let index = (value.round().max(0.0) as usize).min(Self::ALL.len() - 1);
        Self::ALL[index]
    }
}

/// Tempo-sync divisions (`Free` uses the Hz rate knob directly).
pub const LFO_SYNC_BEATS: [Option<f32>; 14] = [
    None,            // Free (Hz)
    Some(16.0),      // 4/1
    Some(8.0),       // 2/1
    Some(4.0),       // 1/1
    Some(2.0),       // 1/2
    Some(1.0),       // 1/4
    Some(0.5),       // 1/8
    Some(0.25),      // 1/16
    Some(0.125),     // 1/32
    Some(1.5),       // 1/4D
    Some(0.75),      // 1/8D
    Some(2.0 / 3.0), // 1/4T
    Some(1.0 / 3.0), // 1/8T
    Some(1.0 / 6.0), // 1/16T
];

/// Display labels matching [`LFO_SYNC_BEATS`].
pub const LFO_SYNC_CHOICES: &[Cow<'static, str>] = &[
    Cow::Borrowed("Free (Hz)"),
    Cow::Borrowed("4/1"),
    Cow::Borrowed("2/1"),
    Cow::Borrowed("1/1"),
    Cow::Borrowed("1/2"),
    Cow::Borrowed("1/4"),
    Cow::Borrowed("1/8"),
    Cow::Borrowed("1/16"),
    Cow::Borrowed("1/32"),
    Cow::Borrowed("1/4D"),
    Cow::Borrowed("1/8D"),
    Cow::Borrowed("1/4T"),
    Cow::Borrowed("1/8T"),
    Cow::Borrowed("1/16T"),
];

/// Computes an LFO's frequency in Hz from its sync selector, Hz knob and host BPM.
#[inline]
pub fn lfo_rate_hz(sync_param: f32, rate_hz: f32, bpm: f32) -> f32 {
    let idx = (sync_param.round().max(0.0) as usize).min(LFO_SYNC_BEATS.len() - 1);
    match LFO_SYNC_BEATS[idx] {
        Some(beats) => {
            let bpm = if bpm.is_finite() && bpm > 1.0 {
                bpm
            } else {
                120.0
            };
            bpm / (60.0 * beats)
        }
        None => rate_hz.clamp(0.02, 40.0),
    }
}

/// Per-voice MSEG LFO runtime state with smoothing.
#[derive(Clone, Copy, Debug, Default)]
pub struct MsegLfoState {
    phase: f32,
    smoothed: f32,
    initialised: bool,
}

impl MsegLfoState {
    /// Resets the phase for a freshly triggered note (for Trigger and Envelope modes).
    pub fn trigger(&mut self, mode: LfoMode, shape: &CompiledMseg) {
        if matches!(mode, LfoMode::Trigger | LfoMode::Envelope) {
            self.phase = 0.0;
            self.smoothed = shape.sample(0.0);
            self.initialised = true;
        }
    }

    /// Current phase in `0..=1`.
    #[inline]
    pub fn phase(&self) -> f32 {
        self.phase
    }

    /// Advances by `dt_seconds` and returns the smoothed value in `0..=1`.
    #[inline]
    pub fn advance(
        &mut self,
        dt_seconds: f32,
        hz: f32,
        mode: LfoMode,
        smooth: f32,
        shape: &CompiledMseg,
        song_seconds: f64,
    ) -> f32 {
        match mode {
            LfoMode::Sync => {
                let cycles = song_seconds * f64::from(hz);
                self.phase = (cycles - cycles.floor()) as f32;
            }
            LfoMode::Envelope => {
                self.phase = (self.phase + dt_seconds * hz).min(1.0);
            }
            LfoMode::Trigger | LfoMode::Free => {
                self.phase += dt_seconds * hz;
                self.phase -= self.phase.floor();
            }
        }
        let raw = shape.sample(self.phase);
        if !self.initialised || smooth <= 1e-4 {
            self.smoothed = raw;
            self.initialised = true;
        } else {
            // Smooth factor `0..1` maps to a 1..120 ms smoothing time constant.
            let tau = 0.001 + 0.119 * smooth * smooth;
            let coeff = 1.0 - (-dt_seconds / tau).exp();
            self.smoothed += (raw - self.smoothed) * coeff;
        }
        self.smoothed
    }
}

/// Algorithm for a random / chaotic modulation source.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum RandomMode {
    /// Smooth cubic-Hermite wandering noise (Perlin-like).
    #[default]
    Perlin,
    /// Stepped Sample & Hold.
    SampleHold,
    /// Cosine-interpolated random walk.
    SineInterp,
    /// Lorenz chaotic attractor projected onto `-1..=1`.
    Lorenz,
}

impl RandomMode {
    /// All random modes in parameter order.
    pub const ALL: [Self; 4] = [
        Self::Perlin,
        Self::SampleHold,
        Self::SineInterp,
        Self::Lorenz,
    ];

    /// Display labels in parameter order.
    pub const CHOICES: &'static [Cow<'static, str>] = &[
        Cow::Borrowed("Perlin"),
        Cow::Borrowed("Sample & Hold"),
        Cow::Borrowed("Sine Interp"),
        Cow::Borrowed("Lorenz Chaos"),
    ];

    /// Parses a discrete parameter value.
    #[inline]
    pub fn from_param(value: f32) -> Self {
        let index = (value.round().max(0.0) as usize).min(Self::ALL.len() - 1);
        Self::ALL[index]
    }
}

/// Deterministic random / chaos modulator outputting values in `-1..=1`.
#[derive(Clone, Copy, Debug)]
pub struct RandomModulator {
    rng: u32,
    phase: f32,
    prev: f32,
    curr: f32,
    next: f32,
    after: f32,
    lorenz: [f32; 3],
    value: f32,
}

impl RandomModulator {
    /// Creates a deterministically seeded modulator.
    pub fn new(seed: u32) -> Self {
        let mut m = Self {
            rng: seed | 1,
            phase: 0.0,
            prev: 0.0,
            curr: 0.0,
            next: 0.0,
            after: 0.0,
            lorenz: [0.1, 0.0, 0.0],
            value: 0.0,
        };
        m.reset(seed);
        m
    }

    /// Resets internal state deterministically to `seed`.
    pub fn reset(&mut self, seed: u32) {
        self.rng = seed | 1;
        self.phase = 0.0;
        self.prev = next_bipolar(&mut self.rng);
        self.curr = next_bipolar(&mut self.rng);
        self.next = next_bipolar(&mut self.rng);
        self.after = next_bipolar(&mut self.rng);
        self.lorenz = [
            0.1 + 0.05 * next_bipolar(&mut self.rng),
            0.05 * next_bipolar(&mut self.rng),
            0.05 * next_bipolar(&mut self.rng),
        ];
        self.value = self.curr;
    }

    /// Current output in `-1..=1`.
    #[inline]
    pub fn value(&self) -> f32 {
        self.value
    }

    /// Advances by `dt_seconds` at `hz` under `mode` and returns `-1..=1`.
    #[inline]
    pub fn advance(&mut self, dt_seconds: f32, hz: f32, mode: RandomMode) -> f32 {
        let rate = hz.clamp(0.02, 40.0);
        if mode == RandomMode::Lorenz {
            // Classic Lorenz system (sigma=10, rho=28, beta=8/3), sub-stepped for stability.
            let step = (dt_seconds * rate * 0.45).min(0.015);
            let [mut x, mut y, mut z] = self.lorenz;
            for _ in 0..2 {
                let dx = 10.0 * (y - x);
                let dy = x * (28.0 - z) - y;
                let dz = x * y - (8.0 / 3.0) * z;
                x += dx * step;
                y += dy * step;
                z += dz * step;
            }
            if x.is_finite() && y.is_finite() && z.is_finite() && x.abs() < 100.0 {
                self.lorenz = [x, y, z];
            } else {
                self.lorenz = [0.1, 0.0, 0.0];
            }
            self.value = (self.lorenz[0] / 22.0).clamp(-1.0, 1.0);
            return self.value;
        }

        self.phase += dt_seconds * rate;
        while self.phase >= 1.0 {
            self.phase -= 1.0;
            self.prev = self.curr;
            self.curr = self.next;
            self.next = self.after;
            self.after = next_bipolar(&mut self.rng);
        }
        let t = self.phase;
        self.value = match mode {
            RandomMode::SampleHold => self.curr,
            RandomMode::SineInterp => {
                let mu = 0.5 - 0.5 * (t * PI).cos();
                self.curr + (self.next - self.curr) * mu
            }
            RandomMode::Perlin => {
                catmull_rom(self.prev, self.curr, self.next, self.after, t).clamp(-1.0, 1.0)
            }
            RandomMode::Lorenz => unreachable!(),
        };
        self.value
    }
}

/// Deterministic xorshift32 step returning `-1.0..=1.0`.
#[inline]
pub fn next_bipolar(state: &mut u32) -> f32 {
    let mut x = *state;
    x ^= x << 13;
    x ^= x >> 17;
    x ^= x << 5;
    *state = x;
    (x as f32 / u32::MAX as f32) * 2.0 - 1.0
}

#[inline]
fn catmull_rom(p0: f32, p1: f32, p2: f32, p3: f32, t: f32) -> f32 {
    let t2 = t * t;
    let t3 = t2 * t;
    0.5 * ((2.0 * p1)
        + (-p0 + p2) * t
        + (2.0 * p0 - 5.0 * p1 + 4.0 * p2 - p3) * t2
        + (-p0 + 3.0 * p1 - 3.0 * p2 + p3) * t3)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mseg_triangle_and_presets_evaluate_cleanly() {
        let tri = MsegShape::preset(MsegPreset::Triangle).compile();
        assert!((tri.sample(0.0) - 0.0).abs() < 1e-6);
        assert!((tri.sample(0.25) - 0.5).abs() < 1e-6);
        assert!((tri.sample(0.5) - 1.0).abs() < 1e-6);
        assert!((tri.sample(0.75) - 0.5).abs() < 1e-6);
        assert!((tri.sample(1.0) - 0.0).abs() < 1e-6);

        for preset in [
            MsegPreset::Triangle,
            MsegPreset::Sine,
            MsegPreset::RampDown,
            MsegPreset::RampUp,
            MsegPreset::Pluck,
            MsegPreset::Wobble,
            MsegPreset::StepGate,
            MsegPreset::Pump,
        ] {
            let compiled = MsegShape::preset(preset).compile();
            for i in 0..=32 {
                let v = compiled.sample(i as f32 / 32.0);
                assert!(v.is_finite() && (0.0..=1.0).contains(&v));
            }
        }
    }

    #[test]
    fn random_modulators_are_deterministic_and_bounded() {
        for mode in RandomMode::ALL {
            let mut a = RandomModulator::new(0x1234_5678);
            let mut b = RandomModulator::new(0x1234_5678);
            for _ in 0..500 {
                let va = a.advance(1.0 / 1_500.0, 4.0, mode);
                let vb = b.advance(1.0 / 1_500.0, 4.0, mode);
                assert_eq!(va, vb);
                assert!(va.is_finite() && (-1.0..=1.0).contains(&va));
            }
        }
    }
}
