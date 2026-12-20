//! Bounded sampling shared by automation and MIDI curve edits.
use serde::{Deserialize, Serialize};

/// Shape over each cycle. Sine starts at the low endpoint.
#[derive(Clone, Copy, Debug, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Wave {
    /// Ascending or descending ramp.
    Ramp,
    /// Quadratic ease-in.
    EaseIn,
    /// Quadratic ease-out.
    EaseOut,
    /// Smooth periodic rise and fall.
    Sine,
    /// Piecewise linear rise and fall.
    Triangle,
    /// Two levels with a transition at half of each cycle.
    Square,
    /// Seeded bounded walk.
    Walk,
}

/// A compact request for native values over an inclusive empty tick span.
#[derive(Debug, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Generator {
    /// First tick. Clip-relative for MIDI and absolute for automation.
    pub start_tick: i64,
    /// Last tick, inclusive.
    pub end_tick: i64,
    /// First endpoint in native units.
    pub from: f32,
    /// Second endpoint in native units.
    pub to: f32,
    /// Shape per cycle.
    pub wave: Wave,
    /// Positive cycle count. Ramps and walks use one pass.
    pub cycles: Option<u32>,
    /// Subdivisions per cycle, a multiple of four. Default 16.
    pub resolution: Option<u32>,
    /// Required only for walk.
    pub seed: Option<u64>,
}

impl Generator {
    pub(super) fn sample(
        &self,
        limit: i64,
        range: (f32, f32),
        mut at: impl FnMut(i64) -> f32,
    ) -> Result<Vec<(i64, f32)>, String> {
        let cycles = self.cycles.unwrap_or(1);
        let steps = self.resolution.unwrap_or(16);
        let n = cycles.checked_mul(steps).ok_or("Too many samples")?;
        let valid = |v: f32| (range.0..=range.1).contains(&v) && v.is_finite();
        if !valid(self.from)
            || !valid(self.to)
            || self.start_tick < 0
            || self.end_tick > limit
            || self.end_tick <= self.start_tick
            || self.end_tick - self.start_tick < i64::from(n)
            || n == 0
            || n > 4092
            || !steps.is_multiple_of(4)
        {
            return Err("Use endpoints in range, 1..4092 subdivisions total, resolution divisible by four and at least one tick per subdivision".into());
        }
        if cycles != 1 && !matches!(self.wave, Wave::Sine | Wave::Triangle | Wave::Square) {
            return Err("Only sine, triangle and square repeat".into());
        }
        if self.seed.is_some() != matches!(self.wave, Wave::Walk) {
            return Err("Supply seed exactly for walk".into());
        }
        let mut state = self.seed.unwrap_or(0);
        let mut walk = 0.0_f64;
        let mut points = std::collections::BTreeMap::new();
        if self.start_tick > 0 {
            points.insert(self.start_tick - 1, at(self.start_tick - 1));
        }
        let mut previous = self.from;
        for i in 0..=n {
            let tick = self.start_tick
                + ((i128::from(self.end_tick - self.start_tick) * i128::from(i)) / i128::from(n))
                    as i64;
            let x = f64::from(i) / f64::from(steps);
            let t = match self.wave {
                Wave::Ramp => x,
                Wave::EaseIn => x * x,
                Wave::EaseOut => x * (2. - x),
                Wave::Sine => 0.5 - 0.5 * (std::f64::consts::TAU * x).cos(),
                Wave::Triangle => 1. - (2. * x.fract() - 1.).abs(),
                Wave::Square => {
                    if x.fract() < 0.5 {
                        0.
                    } else {
                        1.
                    }
                }
                Wave::Walk => {
                    if i > 0 {
                        state = state
                            .wrapping_mul(6364136223846793005)
                            .wrapping_add(1442695040888963407);
                        walk = (walk + ((state >> 32) as f64 / f64::from(u32::MAX) - 0.5) * 0.5)
                            .clamp(0., 1.);
                    }
                    walk
                }
            };
            let value = (f64::from(self.from) * (1. - t) + f64::from(self.to) * t) as f32;
            if matches!(self.wave, Wave::Square) && previous != value {
                points.insert(tick - 1, previous);
            }
            points.insert(tick, value);
            previous = value;
        }
        if self.end_tick < limit {
            points.insert(self.end_tick + 1, at(self.end_tick + 1));
        }
        if points.len() > 4096 {
            return Err("Reduce cycles or resolution to fit 4096 points".into());
        }
        Ok(points.into_iter().collect())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn sampled_wave_is_bounded_repeatable_and_pinned() {
        let mut g = Generator {
            start_tick: 8,
            end_tick: 40,
            from: -1.,
            to: 1.,
            wave: Wave::Sine,
            cycles: Some(2),
            resolution: Some(8),
            seed: None,
        };
        let sample = |g: &Generator| g.sample(60, (-1., 1.), |_| 0.25).unwrap();
        let points = sample(&g);
        assert_eq!(points[0], (7, 0.25));
        assert_eq!(points[5], (16, 1.));
        assert_eq!(points[9], (24, -1.));
        assert_eq!(points.last(), Some(&(41, 0.25)));
        g.wave = Wave::Square;
        assert!(sample(&g).contains(&(15, -1.)));
        g.wave = Wave::Walk;
        g.seed = Some(7);
        g.cycles = None;
        assert_eq!(sample(&g), sample(&g));
        g.end_tick = 10;
        assert!(g.sample(60, (-1., 1.), |_| 0.).is_err());
    }
}
