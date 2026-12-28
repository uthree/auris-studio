//! Curve-shaped AHDSR (Delay, Attack, Hold, Decay, Sustain, Release) envelope generator.
//!
//! Each timed slope (Attack, Decay, Release) accepts an independent curve tension in `-1..=1`:
//! `0` is linear, negative tensions bow downward (classic exponential pluck/decay) and positive
//! tensions bow upward (punchy fast-rise or slow-initial-drop).

/// De-click ramp duration when force-silencing a voice.
const KILL_SECONDS: f32 = 0.002;

/// Exponential slope scale at full curve tension (`±1.0`).
const CURVE_STRENGTH: f32 = 6.0;

/// Active stage of a [`CurvedEnvelope`].
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum EnvStage {
    /// Silent and reclaimable.
    #[default]
    Idle,
    /// Waiting before attack begins.
    Delay,
    /// Rising from `start_level` to `1.0`.
    Attack,
    /// Holding at `1.0` before decay starts.
    Hold,
    /// Falling from `1.0` to `sustain`.
    Decay,
    /// Holding `sustain` until note off.
    Sustain,
    /// Falling from `release_start` to `0.0`.
    Release,
    /// Fast linear ramp to silence after all-sound-off.
    Kill,
}

/// Parameters controlling one [`CurvedEnvelope`].
#[derive(Clone, Copy, Debug)]
pub struct EnvSettings {
    /// Pre-attack delay in seconds.
    pub delay: f32,
    /// Attack time in seconds.
    pub attack: f32,
    /// Peak hold time in seconds.
    pub hold: f32,
    /// Decay time in seconds.
    pub decay: f32,
    /// Sustain level (`0..=1`).
    pub sustain: f32,
    /// Release time in seconds.
    pub release: f32,
    /// Attack curve tension (`-1..=1`; `0` linear, `+` convex/fast rise, `-` concave/swell).
    pub attack_curve: f32,
    /// Decay curve tension (`-1..=1`; `-` exponential drop, `0` linear, `+` slow start).
    pub decay_curve: f32,
    /// Release curve tension (`-1..=1`; `-` exponential tail, `0` linear, `+` slow start).
    pub release_curve: f32,
}

impl Default for EnvSettings {
    fn default() -> Self {
        Self {
            delay: 0.0,
            attack: 0.005,
            hold: 0.0,
            decay: 0.4,
            sustain: 0.75,
            release: 0.25,
            attack_curve: 0.0,
            decay_curve: -0.55,
            release_curve: -0.55,
        }
    }
}

/// Sample-accurate AHDSR envelope with curved slopes and click-free retriggering.
#[derive(Clone, Debug)]
pub struct CurvedEnvelope {
    stage: EnvStage,
    level: f32,
    progress: f32,
    start_level: f32,
    sample_rate: f32,
    settings: EnvSettings,
    kill_step: f32,
}

impl Default for CurvedEnvelope {
    fn default() -> Self {
        Self::new(48_000.0)
    }
}

impl CurvedEnvelope {
    /// Creates an idle envelope prepared for `sample_rate`.
    pub fn new(sample_rate: f32) -> Self {
        Self {
            stage: EnvStage::Idle,
            level: 0.0,
            progress: 0.0,
            start_level: 0.0,
            sample_rate: if sample_rate > 0.0 {
                sample_rate
            } else {
                48_000.0
            },
            settings: EnvSettings::default(),
            kill_step: 0.0,
        }
    }

    /// Updates the sample rate without changing settings or current level.
    pub fn set_sample_rate(&mut self, sample_rate: f32) {
        if sample_rate.is_finite() && sample_rate > 0.0 {
            self.sample_rate = sample_rate;
        }
    }

    /// Updates envelope times and curve tensions.
    pub fn set_settings(&mut self, settings: EnvSettings) {
        self.settings = EnvSettings {
            delay: settings.delay.max(0.0),
            attack: settings.attack.max(0.0),
            hold: settings.hold.max(0.0),
            decay: settings.decay.max(0.0),
            sustain: settings.sustain.clamp(0.0, 1.0),
            release: settings.release.max(0.0),
            attack_curve: settings.attack_curve.clamp(-1.0, 1.0),
            decay_curve: settings.decay_curve.clamp(-1.0, 1.0),
            release_curve: settings.release_curve.clamp(-1.0, 1.0),
        };
    }

    /// Starts the envelope from its current level (preserving continuity on stolen voices).
    pub fn trigger(&mut self) {
        self.start_level = self.level;
        self.progress = 0.0;
        if self.settings.delay > 0.0 {
            self.stage = EnvStage::Delay;
        } else if self.settings.attack > 0.0 {
            self.stage = EnvStage::Attack;
        } else {
            self.level = 1.0;
            self.enter_post_attack();
        }
    }

    /// Begins the release stage from the current level.
    pub fn release(&mut self) {
        match self.stage {
            EnvStage::Idle | EnvStage::Release | EnvStage::Kill => {}
            _ => {
                self.start_level = self.level;
                self.progress = 0.0;
                if self.settings.release > 0.0 && self.level > 0.0 {
                    self.stage = EnvStage::Release;
                } else {
                    self.level = 0.0;
                    self.stage = EnvStage::Idle;
                }
            }
        }
    }

    /// Ramps to silence over `KILL_SECONDS` to avoid a click on all-sound-off.
    pub fn kill(&mut self) {
        if self.stage == EnvStage::Idle {
            return;
        }
        let samples = (KILL_SECONDS * self.sample_rate).max(1.0);
        self.kill_step = self.level / samples;
        self.stage = EnvStage::Kill;
    }

    /// Immediately resets to silence.
    pub fn silence(&mut self) {
        self.stage = EnvStage::Idle;
        self.level = 0.0;
        self.progress = 0.0;
        self.start_level = 0.0;
    }

    /// Current level without advancing.
    #[inline]
    pub fn level(&self) -> f32 {
        self.level
    }

    /// Current stage.
    #[inline]
    pub fn stage(&self) -> EnvStage {
        self.stage
    }

    /// Whether the envelope is still producing sound or modulation.
    #[inline]
    pub fn is_active(&self) -> bool {
        self.stage != EnvStage::Idle
    }

    /// Advances by one sample and returns the new level (`0..=1`).
    #[inline]
    pub fn process(&mut self) -> f32 {
        self.advance(1)
    }

    /// Advances by `samples` frames and returns the level at the end of the step.
    #[inline]
    pub fn advance(&mut self, samples: usize) -> f32 {
        let count = samples as f32;
        if count <= 0.0 {
            return self.level;
        }
        match self.stage {
            EnvStage::Idle => return 0.0,
            EnvStage::Delay => {
                let dur = (self.settings.delay * self.sample_rate).max(1.0);
                self.progress += count / dur;
                if self.progress >= 1.0 {
                    self.progress = 0.0;
                    self.start_level = self.level;
                    if self.settings.attack > 0.0 {
                        self.stage = EnvStage::Attack;
                    } else {
                        self.level = 1.0;
                        self.enter_post_attack();
                    }
                }
            }
            EnvStage::Attack => {
                let dur = (self.settings.attack * self.sample_rate).max(1.0);
                self.progress += count / dur;
                if self.progress >= 1.0 {
                    self.level = 1.0;
                    self.enter_post_attack();
                } else {
                    let shaped = shape_curve(self.progress, self.settings.attack_curve);
                    self.level = self.start_level + (1.0 - self.start_level) * shaped;
                }
            }
            EnvStage::Hold => {
                let dur = (self.settings.hold * self.sample_rate).max(1.0);
                self.progress += count / dur;
                self.level = 1.0;
                if self.progress >= 1.0 {
                    self.enter_decay();
                }
            }
            EnvStage::Decay => {
                let dur = (self.settings.decay * self.sample_rate).max(1.0);
                self.progress += count / dur;
                if self.progress >= 1.0 {
                    self.level = self.settings.sustain;
                    if self.settings.sustain <= 1e-4 {
                        self.level = 0.0;
                        self.stage = EnvStage::Idle;
                    } else {
                        self.stage = EnvStage::Sustain;
                    }
                } else {
                    // For a falling segment, negative tension produces a classic concave
                    // exponential drop (fast fall near 1.0, gentle tail into sustain).
                    let shaped = shape_curve(self.progress, -self.settings.decay_curve);
                    self.level = 1.0 - (1.0 - self.settings.sustain) * shaped;
                }
            }
            EnvStage::Sustain => {
                self.level = self.settings.sustain;
            }
            EnvStage::Release => {
                let dur = (self.settings.release * self.sample_rate).max(1.0);
                self.progress += count / dur;
                if self.progress >= 1.0 {
                    self.level = 0.0;
                    self.stage = EnvStage::Idle;
                } else {
                    let shaped = shape_curve(self.progress, -self.settings.release_curve);
                    self.level = self.start_level * (1.0 - shaped);
                }
            }
            EnvStage::Kill => {
                self.level -= self.kill_step * count;
                if self.level <= 0.0 {
                    self.level = 0.0;
                    self.stage = EnvStage::Idle;
                }
            }
        }
        self.level
    }

    fn enter_post_attack(&mut self) {
        self.progress = 0.0;
        if self.settings.hold > 0.0 {
            self.stage = EnvStage::Hold;
        } else {
            self.enter_decay();
        }
    }

    fn enter_decay(&mut self) {
        self.progress = 0.0;
        if self.settings.decay > 0.0 {
            self.stage = EnvStage::Decay;
        } else if self.settings.sustain <= 1e-4 {
            self.level = 0.0;
            self.stage = EnvStage::Idle;
        } else {
            self.level = self.settings.sustain;
            self.stage = EnvStage::Sustain;
        }
    }
}

/// Maps `t ∈ [0, 1]` through a smooth, strictly monotonic exponential curve controlled by
/// `tension ∈ [-1, 1]`.
///
/// * `tension == 0`: identity (`t`).
/// * `tension > 0`: convex (rises quickly above the diagonal).
/// * `tension < 0`: concave (lags below the diagonal before sweeping up).
#[inline]
pub fn shape_curve(t: f32, tension: f32) -> f32 {
    let t = t.clamp(0.0, 1.0);
    let k = -tension.clamp(-1.0, 1.0) * CURVE_STRENGTH;
    if k.abs() < 1e-4 {
        t
    } else {
        let num = (k * t).exp_m1();
        let den = k.exp_m1();
        (num / den).clamp(0.0, 1.0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shape_curve_is_exact_at_endpoints_and_monotonic() {
        for tension in [-1.0f32, -0.5, 0.0, 0.5, 1.0] {
            assert_eq!(shape_curve(0.0, tension), 0.0);
            assert!((shape_curve(1.0, tension) - 1.0).abs() < 1e-6);
            let mut prev = 0.0;
            for i in 1..=64 {
                let val = shape_curve(i as f32 / 64.0, tension);
                assert!(val >= prev - 1e-6, "tension {tension}: {val} < {prev}");
                prev = val;
            }
        }
        assert!(shape_curve(0.5, 0.8) > 0.7);
        assert!(shape_curve(0.5, -0.8) < 0.3);
    }

    #[test]
    fn ahdsr_walks_all_stages_with_expected_timing() {
        let mut env = CurvedEnvelope::new(1_000.0);
        env.set_settings(EnvSettings {
            delay: 0.01,
            attack: 0.02,
            hold: 0.01,
            decay: 0.04,
            sustain: 0.5,
            release: 0.02,
            attack_curve: 0.0,
            decay_curve: -0.5,
            release_curve: -0.5,
        });
        env.trigger();
        assert_eq!(env.stage(), EnvStage::Delay);
        for _ in 0..9 {
            assert_eq!(env.process(), 0.0);
        }
        env.process(); // finishes delay
        assert_eq!(env.stage(), EnvStage::Attack);
        for _ in 0..20 {
            env.process();
        }
        assert_eq!(env.stage(), EnvStage::Hold);
        assert!((env.level() - 1.0).abs() < 1e-5);
        for _ in 0..10 {
            env.process();
        }
        assert_eq!(env.stage(), EnvStage::Decay);
        // Halfway through a negatively curved decay should already be below the midpoint 0.75.
        for _ in 0..20 {
            env.process();
        }
        assert!(env.level() < 0.72, "decay midpoint was {}", env.level());
        for _ in 0..25 {
            env.process();
        }
        assert_eq!(env.stage(), EnvStage::Sustain);
        assert!((env.level() - 0.5).abs() < 1e-5);
        env.release();
        assert_eq!(env.stage(), EnvStage::Release);
        for _ in 0..25 {
            env.process();
        }
        assert_eq!(env.stage(), EnvStage::Idle);
        assert_eq!(env.level(), 0.0);
    }
}
