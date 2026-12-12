//! Development model: the audible stiff-string modes also move the point the hammer feels.

use std::f32::consts::TAU;

use super::hammer::Blow;

/// One mode's contribution to the contact displacement and response to a held force.
#[derive(Clone, Copy, Debug, Default)]
pub(super) struct ContactMode {
    pub(super) projection: f32,
    pub(super) drive: f32,
    pub(super) reach: f32,
    pub(super) push_re: f32,
    pub(super) push_im: f32,
}

impl ContactMode {
    pub(super) fn tune(&mut self, hz: f32, rate: f32) {
        self.reach = 0.0;
        self.push_re = 0.0;
        self.push_im = 0.0;
        if hz <= 0.0 || hz >= rate * 0.49 {
            return;
        }
        // Integrate the force over a sample. Neglect damping in this small forcing term;
        // the homogeneous rotation still applies the full measured decay.
        let omega = TAU * hz;
        let angle = omega / rate;
        self.reach = self.projection / omega;
        self.push_re = self.drive * angle.sin() / angle;
        self.push_im = self.drive * 2.0 * (0.5 * angle).sin().powi(2) / angle;
    }
}

#[derive(Clone, Debug, Default)]
pub(super) struct CoupledHammer {
    pub(super) modes: Vec<ContactMode>,
    blow: Option<Blow>,
    dt: f32,
    place: f32,
    speed: f32,
    elapsed: f32,
    met: bool,
    memory: f32,
    memory_step: f32,
}

impl CoupledHammer {
    pub(super) fn prepare(&mut self, capacity: usize) {
        self.modes.resize(capacity, ContactMode::default());
    }

    pub(super) fn throw(&mut self, blow: Blow, rate: f32, history: bool) {
        self.blow = Some(blow);
        self.dt = 1.0 / rate;
        self.place = 0.0;
        self.speed = blow.speed;
        self.elapsed = 0.0;
        self.met = false;
        self.memory = 0.0;
        // A single exponential relaxation in the felt's compression history.
        self.memory_step = if history {
            -(-self.dt / 0.000_35).exp_m1()
        } else {
            0.0
        };
        self.modes.fill(ContactMode::default());
    }

    pub(super) fn rest(&mut self) {
        self.blow = None;
    }

    pub(super) fn is_striking(&self) -> bool {
        self.blow.is_some()
    }

    pub(super) fn modal_mass(&self) -> Option<f32> {
        // For an ideal string of wave impedance Z and period P, its mass is ZP/2.
        // A sine mode normalised to unit antinode displacement carries half that mass.
        self.blow.map(|blow| blow.impedance * blow.period / 4.0)
    }

    pub(super) fn step(&mut self, string: f32, free_string: f32, compliance: f32) -> f32 {
        let Some(blow) = self.blow else {
            return 0.0;
        };
        let dt = self.dt;
        let hammer_compliance = 0.5 * dt * dt / blow.mass;
        let compliance = compliance + hammer_compliance;
        let start = self.place - string;
        let free_end = self.place + dt * self.speed - free_string;
        let free_mid = 0.5 * (start + free_end);
        let pressure = |force: f32| {
            let end = free_end - compliance * force;
            let compression = (0.5 * (start + end)).max(0.0).powf(blow.exponent);
            let closing = (end - start) / dt;
            let spring = (compression - 0.5 * self.memory).max(0.0);
            blow.stiffness * spring * (1.0 + blow.loss * closing).max(0.0)
        };
        // Both the spring and the nonnegative velocity multiplier decrease with force.
        // At the upper bracket the midpoint compression has fallen to zero.
        let mut low = 0.0;
        let mut high = pressure(0.0).min(2.0 * free_mid.max(0.0) / compliance);
        if high > 0.0 {
            for _ in 0..14 {
                let force = 0.5 * (low + high);
                if force < pressure(force) {
                    low = force;
                } else {
                    high = force;
                }
            }
        }
        let force = 0.5 * (low + high);
        let end = free_end - compliance * force;
        let compression = (0.5 * (start + end)).max(0.0).powf(blow.exponent);
        self.memory += self.memory_step * (compression - self.memory);
        self.place += dt * self.speed - hammer_compliance * force;
        self.speed -= dt * force / blow.mass;
        self.elapsed += dt;
        self.met |= force > 0.0;
        if (self.met && self.speed < 0.0 && end < -0.000_2) || self.elapsed >= 0.014 {
            self.rest();
        }
        force
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::physical::rotors::{Rotor, Rotors, pole};

    const RATE: f32 = 48_000.0;
    const BLOW: Blow = Blow {
        speed: 3.0,
        mass: 0.008,
        stiffness: 2.0e9,
        exponent: 2.5,
        loss: 0.1,
        impedance: 8.0,
        period: 1.0 / 261.6,
        position: 0.12,
    };

    #[test]
    fn the_same_mode_changes_contact_and_drives_the_bridge() {
        let mut hammer = CoupledHammer::default();
        hammer.prepare(1);
        hammer.throw(BLOW, RATE, false);
        hammer.modes[0] = ContactMode {
            drive: 60.0 / RATE,
            projection: 1.0 / (60.0 * hammer.modal_mass().unwrap()),
            ..ContactMode::default()
        };
        hammer.modes[0].tune(261.6, RATE);
        let mut rotors = Rotors::default();
        rotors.prepare(1);
        let (cosine, sine) = pole(261.6, 0.0, RATE);
        rotors.set(
            0,
            Rotor {
                cosine,
                sine,
                listen_im: 1.0,
                ..Rotor::default()
            },
        );
        rotors.set_len(1);

        let mut fixed = CoupledHammer::default();
        fixed.throw(BLOW, RATE, false);
        let mut bridge = 0.0;
        let (force, string) = rotors.ring_contact(&mut hammer, &mut bridge, |_| 0.0);
        assert!(force > 0.0);
        assert!(string > 0.0 && bridge > 0.0);
        assert!((string - bridge * hammer.modes[0].reach).abs() < 1.0e-12);
        assert_eq!(bridge, rotors.at(0).1);

        let (mut coupled_impulse, mut fixed_impulse) = (force, fixed.step(0.0, 0.0, 0.0));
        // Feedback during compression is larger than the force solver's rounding error.
        for _ in 0..23 {
            coupled_impulse += rotors.ring_contact(&mut hammer, &mut 0.0, |_| 0.0).0;
            fixed_impulse += fixed.step(0.0, 0.0, 0.0);
        }
        assert!(coupled_impulse < fixed_impulse * 0.95);
    }

    #[test]
    fn history_softens_the_unloading_and_the_hammer_detaches() {
        let mut elastic = CoupledHammer::default();
        let mut history = CoupledHammer::default();
        elastic.throw(BLOW, RATE, false);
        history.throw(BLOW, RATE, true);
        let (mut elastic_peak, mut history_peak) = (0.0_f32, 0.0_f32);
        for _ in 0..(RATE * 0.015) as usize {
            let a = elastic.step(0.0, 0.0, 0.0);
            let b = history.step(0.0, 0.0, 0.0);
            assert!(a.is_finite() && a >= 0.0);
            assert!(b.is_finite() && b >= 0.0);
            elastic_peak = elastic_peak.max(a);
            history_peak = history_peak.max(b);
        }
        assert!(history_peak > 0.0 && history_peak < elastic_peak);
        assert!(elastic.elapsed < 0.014 && history.elapsed < 0.014);
        assert!(!elastic.is_striking() && !history.is_striking());
    }
}
