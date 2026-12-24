//! One-shot stage and performance noises: orchestra hit, reverse cymbal, fret squeak and breath.
//!
//! Everything a note needs is fixed when it starts and lives inline in [`Stage`], so rendering
//! neither allocates nor locks. Each sound ends by itself; the owner applies velocity, output
//! gain and the note-off fade.

use std::f32::consts::{PI, TAU};

use auris_dsp::{Biquad, BiquadCoefficients};

/// General MIDI program numbers, counted from zero.
const ORCHESTRA_HIT: u8 = 55;
const REVERSE_CYMBAL: u8 = 119;
const FRET_NOISE: u8 = 120;

/// How often moving filters are redesigned, in updates per second.
const CONTROL_HZ: f32 = 1_500.0;
/// No partial is started above this fraction of the sample rate.
const BAND_LIMIT: f32 = 0.45;

const SAWS: usize = 15;
const DRUM_MODES: usize = 6;
const CYMBAL_MODES: usize = 32;
const TOUCH_MODES: usize = 3;

/// The per-sample factor of an exponential decay with time constant `seconds`.
fn decay(seconds: f32, rate: f32) -> f32 {
    (-1.0 / (seconds * rate)).exp()
}

/// The per-sample step of a one-pole approach with time constant `seconds`.
fn approach(seconds: f32, rate: f32) -> f32 {
    1.0 - decay(seconds, rate)
}

fn lowpass(rate: f32, frequency: f32, q: f32) -> BiquadCoefficients {
    BiquadCoefficients::lowpass(f64::from(rate), frequency, q)
}

fn highpass(rate: f32, frequency: f32, q: f32) -> Biquad {
    Biquad::new(BiquadCoefficients::highpass(f64::from(rate), frequency, q))
}

fn bandpass(rate: f32, frequency: f32, q: f32) -> Biquad {
    Biquad::new(BiquadCoefficients::bandpass(f64::from(rate), frequency, q))
}

/// A seeded xorshift generator.
struct Random(u32);

impl Random {
    fn new(seed: u32, program: u8, key: u8) -> Self {
        let mut state = seed ^ (u32::from(program) << 8 | u32::from(key)).wrapping_mul(0x9e37_79b9);
        state = (state ^ (state >> 16)).wrapping_mul(0x85eb_ca6b);
        state ^= state >> 13;
        // Zero is the one state xorshift cannot leave.
        Self(if state == 0 { 0x6d2b_79f5 } else { state })
    }

    /// The next value, uniform between -1 and 1.
    #[inline]
    fn bipolar(&mut self) -> f32 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 17;
        self.0 ^= self.0 << 5;
        self.0 as i32 as f32 * (1.0 / 2_147_483_648.0)
    }

    /// The next value, uniform between `low` and `high`.
    fn between(&mut self, low: f32, high: f32) -> f32 {
        low + (high - low) * (0.5 + 0.5 * self.bipolar())
    }
}

/// Slow noise with a standard deviation near one at every sample rate.
struct Drift {
    state: f32,
    step: f32,
    gain: f32,
}

impl Drift {
    fn new(frequency: f32, rate: f32) -> Self {
        let step = 1.0 - (-TAU * frequency / rate).exp();
        Self {
            state: 0.0,
            step,
            gain: (3.0 * (2.0 - step) / step).sqrt(),
        }
    }

    #[inline]
    fn next(&mut self, white: f32) -> f32 {
        self.state += (white - self.state) * self.step;
        self.state * self.gain
    }
}

/// A resonance as a rotating vector. Its radius may shrink, or grow for reversed sounds.
#[derive(Copy, Clone, Default)]
struct Mode {
    x: f32,
    y: f32,
    cosine: f32,
    sine: f32,
    left: f32,
    /// The right channel reads the vector at an angle, which widens it without cancelling in mono.
    right: f32,
    right_quadrature: f32,
}

impl Mode {
    fn new(frequency: f32, radius: f32, rate: f32, amplitude: f32, phase: f32) -> Self {
        if frequency >= rate * BAND_LIMIT {
            return Self::default();
        }
        let (sine, cosine) = (TAU * frequency / rate).sin_cos();
        Self {
            x: amplitude * phase.cos(),
            y: amplitude * phase.sin(),
            cosine: radius * cosine,
            sine: radius * sine,
            left: 1.0,
            right: 1.0,
            right_quadrature: 0.0,
        }
    }

    /// Places the mode: `pan` from -1 to 1, `angle` the phase difference between the channels.
    /// A struck mode wants no angle, since its right channel would then start with a step.
    fn placed(mut self, pan: f32, angle: f32) -> Self {
        let (sine, cosine) = angle.sin_cos();
        self.left *= 1.0 - pan.max(0.0);
        self.right_quadrature = self.right * (1.0 + pan.min(0.0)) * sine;
        self.right *= (1.0 + pan.min(0.0)) * cosine;
        self
    }

    /// Changes the radius the vector is multiplied by at each step.
    fn scale_radius(&mut self, factor: f32) {
        self.cosine *= factor;
        self.sine *= factor;
    }

    #[inline]
    fn next(&mut self) -> (f32, f32) {
        let output = (
            self.y * self.left,
            self.y * self.right + self.x * self.right_quadrature,
        );
        let x = self.x * self.cosine - self.y * self.sine;
        self.y = self.x * self.sine + self.y * self.cosine;
        self.x = x;
        output
    }
}

#[inline]
fn sum(modes: &mut [Mode]) -> (f32, f32) {
    modes.iter_mut().fold((0.0, 0.0), |(left, right), mode| {
        let (l, r) = mode.next();
        (left + l, right + r)
    })
}

/// One desk of the orchestra: a band-limited sawtooth with its own entry, tuning and seat.
#[derive(Copy, Clone, Default)]
struct Saw {
    phase: f32,
    increment: f32,
    /// How far off pitch the player lands, as a fraction, before settling.
    scoop: f32,
    wait: u32,
    level: f32,
    attack: f32,
    left: f32,
    right: f32,
}

impl Saw {
    #[inline]
    fn next(&mut self, settling: f32) -> (f32, f32) {
        if self.wait > 0 {
            self.wait -= 1;
            return (0.0, 0.0);
        }
        self.level += (1.0 - self.level) * self.attack;
        let step = self.increment * (1.0 + self.scoop * settling);
        self.phase += step;
        if self.phase >= 1.0 {
            self.phase -= 1.0;
        }
        // PolyBLEP: round the wrap over the two samples around it.
        let mut value = 2.0 * self.phase - 1.0;
        if self.phase < step {
            let t = self.phase / step - 1.0;
            value += t * t;
        } else if self.phase > 1.0 - step {
            let t = (self.phase - 1.0) / step + 1.0;
            value -= t * t;
        }
        let value = value * self.level;
        (value * self.left, value * self.right)
    }
}

/// Desks as (ratio to the played note, gain). Octaves and fifths only, so that the hit has no
/// major or minor of its own and can be transposed over any harmony. Most of the weight sits on the
/// played octave and the one above, where violins and trumpets carry a tutti; basses only support.
const STRING_DESKS: [(f32, f32); 10] = [
    (0.25, 0.18),
    (0.5, 0.4),
    (0.5, 0.4),
    (1.0, 0.7),
    (1.0, 0.7),
    (1.0, 0.7),
    (1.5, 0.4),
    (2.0, 0.85),
    (2.0, 0.85),
    (4.0, 0.65),
];
const BRASS_DESKS: [(f32, f32); SAWS - STRING_DESKS.len()] = [
    (0.5, 0.32),
    (0.75, 0.22),
    (1.0, 0.95),
    (1.0, 0.85),
    (2.0, 0.95),
];

/// A tutti stab: strings and brass, with timpani, bass drum and a clash of cymbal behind them.
struct Orchestra {
    saws: [Saw; SAWS],
    drums: [Mode; DRUM_MODES],
    string_filters: [Biquad; 2],
    brass_filters: [Biquad; 2],
    strike_filters: [Biquad; 2],
    crash_filters: [Biquad; 2],
    rate: f32,
    floor: f32,
    interval: u32,
    until_control: u32,
    time: f32,
    settling: f32,
    settling_decay: f32,
    stab: f32,
    stab_decay: f32,
    ring: f32,
    ring_decay: f32,
    /// What is left of the instant in which the beaters press into the skins.
    contact: f32,
    contact_decay: f32,
    strike: f32,
    strike_decay: f32,
    crash: f32,
    crash_decay: f32,
}

impl Orchestra {
    fn new(key: u8, rate: f32, random: &mut Random) -> Self {
        let root = 440.0 * ((f32::from(key) - 69.0) / 12.0).exp2();
        let mut saws = [Saw::default(); SAWS];
        for (index, (saw, (ratio, gain))) in saws
            .iter_mut()
            .zip(STRING_DESKS.into_iter().chain(BRASS_DESKS))
            .enumerate()
        {
            let brass = index >= STRING_DESKS.len();
            // Keep the pitch class but stay inside what can be heard and represented.
            let mut frequency = root * ratio;
            while frequency < 30.0 {
                frequency *= 2.0;
            }
            while frequency > rate * 0.24 {
                frequency *= 0.5;
            }
            let cents = random.between(-1.0, 1.0) * if brass { 5.0 } else { 11.0 };
            let pan = random.between(-1.0, 1.0) * if brass { 0.35 } else { 0.7 };
            let gain = gain * if brass { 0.15 } else { 0.115 };
            let (attack, latest) = if brass {
                (0.008, 0.012)
            } else {
                (0.005, 0.016)
            };
            *saw = Saw {
                phase: random.between(0.0, 1.0),
                increment: frequency * (cents / 1_200.0).exp2() / rate,
                scoop: random.between(-0.012, 0.004),
                wait: (random.between(0.0, latest) * rate) as u32,
                level: 0.0,
                attack: approach(attack * random.between(0.8, 1.3), rate),
                left: gain * (1.0 - pan).sqrt(),
                right: gain * (1.0 + pan).sqrt(),
            };
        }

        // The timpanist has one octave of drums, and plays the root in it.
        let mut drum = root;
        while drum >= 116.0 {
            drum *= 0.5;
        }
        while drum < 58.0 {
            drum *= 2.0;
        }
        // (frequency, gain, decay): the preferred timpani modes, then the bass drum. The skins
        // are damped with the stab, so they mark the attack without outlasting the players.
        let shapes = [
            (drum, 0.095, 0.20),
            (drum * 1.5, 0.056, 0.15),
            (drum * 1.99, 0.036, 0.11),
            (drum * 2.44, 0.022, 0.08),
            (drum * 2.89, 0.014, 0.06),
            (47.0, 0.084, 0.065),
        ];
        let drums = shapes.map(|(frequency, gain, seconds)| {
            Mode::new(frequency, decay(seconds, rate), rate, gain, 0.0)
                .placed(random.between(-0.12, 0.12), 0.0)
        });

        Self {
            saws,
            drums,
            string_filters: Default::default(),
            brass_filters: Default::default(),
            strike_filters: [bandpass(rate, 1_900.0, 0.6); 2],
            crash_filters: [highpass(rate, 4_800.0, 0.7); 2],
            rate,
            floor: (root * 2.0).min(6_000.0),
            interval: (rate / CONTROL_HZ) as u32,
            until_control: 0,
            time: 0.0,
            settling: 1.0,
            settling_decay: decay(0.022, rate),
            stab: 0.9,
            stab_decay: decay(0.14, rate),
            ring: 0.1,
            ring_decay: decay(0.40, rate),
            contact: 1.0,
            contact_decay: decay(0.0006, rate),
            strike: 0.40,
            strike_decay: decay(0.025, rate),
            crash: 0.06,
            crash_decay: decay(0.10, rate),
        }
    }

    /// Bow noise fades out of the strings while the brass blooms open and then darkens.
    fn control(&mut self) {
        let strings = 1_100.0 + 8_500.0 * (-self.time / 0.20).exp();
        let bloom = (1.0 - (-self.time / 0.020).exp()) * (-self.time / 0.20).exp();
        let brass = 700.0 + 9_000.0 * bloom;
        let strings = lowpass(self.rate, strings.max(self.floor), 0.65);
        let brass = lowpass(self.rate, brass.max(self.floor), 0.95);
        for filter in &mut self.string_filters {
            filter.set_coefficients(strings);
        }
        for filter in &mut self.brass_filters {
            filter.set_coefficients(brass);
        }
        self.time += self.interval as f32 / self.rate;
    }

    #[inline]
    fn next(&mut self, random: &mut Random, white: f32) -> (f32, f32) {
        if self.until_control == 0 {
            self.control();
            self.until_control = self.interval;
        }
        self.until_control -= 1;

        let mut sections = [(0.0, 0.0); 2];
        let (strings, brass) = self.saws.split_at_mut(STRING_DESKS.len());
        for (section, saws) in sections.iter_mut().zip([strings, brass]) {
            for saw in saws {
                let (left, right) = saw.next(self.settling);
                section.0 += left;
                section.1 += right;
            }
        }
        let envelope = self.stab + self.ring;
        let drums = sum(&mut self.drums);
        let common = random.bipolar() * white;
        let side = random.bipolar() * white * 0.5;
        let pressed = 1.0 - self.contact;
        let (strike, crash) = (self.strike * pressed, self.crash * pressed);
        let mut channel = |index: usize, strings: f32, brass: f32, drums: f32, noise: f32| {
            let tone = self.string_filters[index].process_sample(strings)
                + self.brass_filters[index].process_sample(brass);
            tone * envelope
                + drums * pressed
                + self.strike_filters[index].process_sample(noise) * strike
                + self.crash_filters[index].process_sample(noise) * crash
        };
        let output = (
            channel(0, sections[0].0, sections[1].0, drums.0, common + side),
            channel(1, sections[0].1, sections[1].1, drums.1, common - side),
        );
        self.settling *= self.settling_decay;
        self.stab *= self.stab_decay;
        self.ring *= self.ring_decay;
        self.contact *= self.contact_decay;
        self.strike *= self.strike_decay;
        self.crash *= self.crash_decay;
        output
    }
}

/// A cymbal played backwards: every mode grows at the rate it would have died away, the bright
/// ones fastest, until the moment of the stroke, where the sound is cut off.
struct ReverseCymbal {
    modes: [Mode; CYMBAL_MODES],
    /// What turns each growing mode into a rapidly closing one.
    closing: [f32; CYMBAL_MODES],
    bright_filters: [Biquad; 2],
    body_filters: [Biquad; 2],
    bright: f32,
    bright_factor: f32,
    body: f32,
    body_factor: f32,
    close: f32,
    fade: f32,
    fade_step: f32,
    until_stroke: u32,
}

impl ReverseCymbal {
    fn new(key: u8, rate: f32, random: &mut Random) -> Self {
        let octaves = (f32::from(key) - 60.0) / 12.0;
        // Half tracking keeps both ends of the keyboard recognisable as metal.
        let pitch = (octaves * 0.5).exp2().clamp(0.4, 2.2);
        let length = (1.75 * (-octaves * 0.4).exp2()).clamp(0.65, 2.7);
        let stretch = length / 1.75;
        let close = decay(0.03, rate);
        let mut closing = [1.0; CYMBAL_MODES];
        let mut modes = [Mode::default(); CYMBAL_MODES];
        for (index, (mode, closing)) in modes.iter_mut().zip(&mut closing).enumerate() {
            let position = index as f32 / (CYMBAL_MODES - 1) as f32;
            let frequency =
                310.0 * pitch * (1.0 + index as f32 * 0.55).powf(1.35) * random.between(0.96, 1.04);
            let seconds = stretch * (0.90 - 0.32 * position) * random.between(0.85, 1.15);
            let growth = 1.0 / decay(seconds, rate);
            // The plate radiates poorly below its first few kilohertz, and air and hysteresis take
            // the top, so the middle modes carry the wash.
            let hump = position / 0.36;
            let radiation = 0.25 + hump * (1.0 - hump).exp();
            let peak = 0.05 * radiation * (-position).exp() * random.between(0.6, 1.2);
            *closing = close / growth;
            *mode = Mode::new(
                frequency,
                growth,
                rate,
                peak * (-length / seconds).exp(),
                random.between(-PI, PI),
            )
            .placed(random.between(-0.45, 0.45), random.between(-1.1, 1.1));
        }
        let (bright_time, body_time) = (0.50 * stretch, 0.78 * stretch);
        Self {
            modes,
            closing,
            bright_filters: [highpass(rate, 6_200.0 * pitch.min(1.5), 0.6); 2],
            body_filters: [bandpass(rate, 3_300.0 * pitch, 0.5); 2],
            bright: 0.06 * (-length / bright_time).exp(),
            bright_factor: 1.0 / decay(bright_time, rate),
            body: 0.15 * (-length / body_time).exp(),
            body_factor: 1.0 / decay(body_time, rate),
            close,
            fade: 0.0,
            fade_step: approach(0.05, rate),
            until_stroke: (length * rate) as u32,
        }
    }

    #[inline]
    fn next(&mut self, random: &mut Random, white: f32) -> (f32, f32) {
        if self.until_stroke > 0 {
            self.until_stroke -= 1;
            if self.until_stroke == 0 {
                for (mode, closing) in self.modes.iter_mut().zip(self.closing) {
                    mode.scale_radius(closing);
                }
                self.bright_factor = self.close;
                self.body_factor = self.close;
            }
        }
        let metal = sum(&mut self.modes);
        let common = random.bipolar() * white;
        let side = random.bipolar() * white * 0.65;
        let mut channel = |index: usize, metal: f32, noise: f32| {
            metal
                + self.bright_filters[index].process_sample(noise) * self.bright
                + self.body_filters[index].process_sample(noise) * self.body
        };
        let left = channel(0, metal.0, common + side) * self.fade;
        let right = channel(1, metal.1, common - side) * self.fade;
        self.fade += (1.0 - self.fade) * self.fade_step;
        self.bright *= self.bright_factor;
        self.body *= self.body_factor;
        (left, right)
    }
}

/// Fingertips sliding along wound strings: a squeak at the rate the windings pass, rough scrape
/// around it, and the soft knocks of the hand landing and lifting on the body.
struct FretNoise {
    touch: [Mode; TOUCH_MODES],
    squeak_filter: Biquad,
    scrape_filter: Biquad,
    side_filter: Biquad,
    wobble: Drift,
    grain: Drift,
    phase: f32,
    /// Windings per sample at full speed.
    windings: f32,
    bend: f32,
    pan: f32,
    progress: f32,
    step: f32,
}

impl FretNoise {
    fn new(key: u8, rate: f32, random: &mut Random) -> Self {
        let octaves = (f32::from(key) - 60.0) / 12.0;
        let pitch = (octaves * 0.5).exp2().clamp(0.4, 2.4);
        let windings = 1_300.0 * pitch * random.between(0.92, 1.08);
        let length = (0.32 * (-octaves * 0.25).exp2()).clamp(0.12, 0.38) * random.between(0.9, 1.1);
        // Air, top and back of a guitar body, struck by the hand.
        let touch = [
            (108.0, 0.098, 0.045),
            (205.0, 0.078, 0.035),
            (410.0, 0.046, 0.022),
        ]
        .map(|(frequency, gain, seconds)| {
            Mode::new(
                frequency * random.between(0.95, 1.05),
                decay(seconds, rate),
                rate,
                gain,
                0.0,
            )
            .placed(random.between(-0.15, 0.15), 0.0)
        });
        Self {
            touch,
            squeak_filter: bandpass(rate, windings * 1.15, 0.9),
            scrape_filter: bandpass(rate, (windings * 1.7).max(1_900.0), 1.0),
            side_filter: bandpass(rate, 4_200.0, 0.6),
            wobble: Drift::new(35.0, rate),
            grain: Drift::new(140.0, rate),
            phase: 0.0,
            windings: windings / rate,
            bend: random.between(0.2, 0.45) * if random.bipolar() < 0.0 { -1.0 } else { 1.0 },
            pan: random.between(-0.25, 0.25),
            progress: 0.0,
            step: 1.0 / (length * rate),
        }
    }

    #[inline]
    fn next(&mut self, random: &mut Random, white: f32) -> (f32, f32) {
        let mut tone = 0.0;
        let mut noise = 0.0;
        let mut side = 0.0;
        if self.progress < 1.0 {
            // The hand starts from rest and comes to rest again.
            let force = 4.0 * self.progress * (1.0 - self.progress);
            let speed = force.max(0.0).sqrt();
            let wobble = self.wobble.next(random.bipolar()) * 0.035;
            let grain = (0.75 + 0.4 * self.grain.next(random.bipolar())).clamp(0.0, 1.8);
            let bend = 1.0 + self.bend * (self.progress - 0.5);
            let step = self.windings * (0.5 + 0.5 * speed) * bend * (1.0 + wobble);
            let step = step.clamp(0.0, BAND_LIMIT);
            self.phase += step;
            if self.phase >= 1.0 {
                self.phase -= 1.0;
            }
            let sine = (TAU * self.phase).sin();
            tone = sine;
            if step < BAND_LIMIT * 0.5 {
                // The second harmonic, sin 2x shifted a quarter turn, with its offset removed.
                tone += 0.35 * (1.0 - 2.0 * sine * sine);
            }
            tone *= force * grain * 0.12;
            noise = random.bipolar() * white * speed * grain * 0.27;
            side = random.bipolar() * white * speed * 0.035;

            self.progress += self.step;
            if self.progress >= 1.0 {
                for mode in &mut self.touch {
                    mode.x += 0.018;
                }
            }
        }
        let squeak = self.squeak_filter.process_sample(tone + noise * 0.35)
            + self.scrape_filter.process_sample(noise);
        let side = self.side_filter.process_sample(side);
        let touch = sum(&mut self.touch);
        let pan = self.pan * (2.0 * self.progress.min(1.0) - 1.0);
        (
            touch.0 + squeak * (1.0 - pan) + side,
            touch.1 + squeak * (1.0 + pan) - side,
        )
    }
}

/// A breath of air: turbulence that swells as the chest pushes, shaped by a mouth that closes as
/// the breath runs out.
struct Breath {
    formants: [Biquad; 3],
    air_filter: Biquad,
    side_filter: Biquad,
    turbulence: Drift,
    rate: f32,
    mouth: f32,
    interval: u32,
    until_control: u32,
    time: f32,
    /// Seconds from the start to the strongest flow.
    swell: f32,
    /// Seconds from the strongest flow to silence.
    fall: f32,
    envelope: f32,
    /// What is added to the envelope at each sample until the next control update.
    envelope_step: f32,
}

impl Breath {
    fn new(key: u8, rate: f32, random: &mut Random) -> Self {
        let octaves = (f32::from(key) - 60.0) / 12.0;
        let mouth = (octaves * 0.45).exp2().clamp(0.5, 2.2) * random.between(0.95, 1.05);
        Self {
            formants: [
                bandpass(rate, 480.0 * mouth, 1.2),
                bandpass(rate, 1_200.0 * mouth, 2.0),
                bandpass(rate, 2_100.0 * mouth, 2.4),
            ],
            air_filter: bandpass(rate, 3_800.0 * mouth.min(1.5), 0.5),
            side_filter: bandpass(rate, 1_800.0 * mouth, 0.5),
            turbulence: Drift::new(14.0, rate),
            rate,
            mouth,
            interval: (rate / CONTROL_HZ) as u32,
            until_control: 0,
            time: 0.0,
            swell: random.between(0.42, 0.48),
            fall: random.between(0.56, 0.64),
            envelope: 0.0,
            envelope_step: 0.0,
        }
    }

    /// The flow at `time`: a quarter sine up to the peak, then a raised cosine down to silence.
    fn flow(&self, time: f32) -> f32 {
        if time < self.swell {
            (0.5 * PI * time / self.swell).sin()
        } else {
            let fallen = ((time - self.swell) / self.fall).min(1.0);
            0.5 + 0.5 * (PI * fallen).cos()
        }
    }

    #[inline]
    fn next(&mut self, random: &mut Random, white: f32) -> (f32, f32) {
        if self.until_control == 0 {
            let open = (-self.time / 0.35).exp();
            self.formants[1].set_coefficients(BiquadCoefficients::bandpass(
                f64::from(self.rate),
                self.mouth * (950.0 + 250.0 * open),
                2.0,
            ));
            self.time += self.interval as f32 / self.rate;
            self.envelope_step = (self.flow(self.time) - self.envelope) / self.interval as f32;
            self.until_control = self.interval;
        }
        self.until_control -= 1;

        let flutter = (1.0 + 0.17 * self.turbulence.next(random.bipolar())).clamp(0.4, 1.7);
        let envelope = self.envelope * flutter;
        let noise = random.bipolar() * white * envelope;
        let side = random.bipolar() * white * envelope * 0.12;
        let [low, middle, high] = &mut self.formants;
        let mid = low.process_sample(noise) * 0.75
            + middle.process_sample(noise) * 0.42
            + high.process_sample(noise) * 0.09
            + self.air_filter.process_sample(noise) * 0.012;
        let side = self.side_filter.process_sample(side);
        self.envelope += self.envelope_step;
        (mid + side, mid - side)
    }
}

/// The sounding program. Held inline because boxing it would allocate at note-on.
#[allow(clippy::large_enum_variant)]
enum Sound {
    Orchestra(Orchestra),
    ReverseCymbal(ReverseCymbal),
    FretNoise(FretNoise),
    Breath(Breath),
}

/// One note of General MIDI program 55, 119, 120 or 121, counted from zero.
pub(super) struct Stage {
    sound: Sound,
    random: Random,
    /// Scales white noise so that its density, and not its total power, is the same at every rate.
    white: f32,
    /// Samples until the sound has died away and rendering can stop.
    remaining: u32,
}

impl Stage {
    /// Starts a note. The same arguments always produce the same samples.
    pub(super) fn new(program: u8, key: u8, rate: f32, seed: u32) -> Self {
        let rate = if rate.is_finite() {
            rate.clamp(8_000.0, 192_000.0)
        } else {
            48_000.0
        };
        let key = key.min(127);
        let mut random = Random::new(seed, program, key);
        let (sound, seconds) = match program {
            ORCHESTRA_HIT => (
                Sound::Orchestra(Orchestra::new(key, rate, &mut random)),
                5.0,
            ),
            REVERSE_CYMBAL => {
                let cymbal = ReverseCymbal::new(key, rate, &mut random);
                let seconds = cymbal.until_stroke as f32 / rate + 0.4;
                (Sound::ReverseCymbal(cymbal), seconds)
            }
            FRET_NOISE => (
                Sound::FretNoise(FretNoise::new(key, rate, &mut random)),
                0.9,
            ),
            _ => (Sound::Breath(Breath::new(key, rate, &mut random)), 3.5),
        };
        Self {
            sound,
            random,
            white: (rate / 48_000.0).sqrt(),
            remaining: (seconds * rate) as u32,
        }
    }

    /// Renders one stereo sample.
    #[inline]
    pub(super) fn next(&mut self) -> (f32, f32) {
        if self.remaining == 0 {
            return (0.0, 0.0);
        }
        self.remaining -= 1;
        match &mut self.sound {
            Sound::Orchestra(sound) => sound.next(&mut self.random, self.white),
            Sound::ReverseCymbal(sound) => sound.next(&mut self.random, self.white),
            Sound::FretNoise(sound) => sound.next(&mut self.random, self.white),
            Sound::Breath(sound) => sound.next(&mut self.random, self.white),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const RATE: f32 = 48_000.0;
    const PROGRAMS: [u8; 4] = [55, 119, 120, 121];

    fn render(program: u8, key: u8, rate: f32, seed: u32, seconds: f32) -> Vec<(f32, f32)> {
        let mut stage = Stage::new(program, key, rate, seed);
        (0..(seconds * rate) as usize)
            .map(|_| stage.next())
            .collect()
    }

    fn mono(samples: &[(f32, f32)]) -> Vec<f32> {
        samples.iter().map(|(l, r)| 0.5 * (l + r)).collect()
    }

    fn rms(samples: &[f32]) -> f32 {
        (samples.iter().map(|s| s * s).sum::<f32>() / samples.len() as f32).sqrt()
    }

    /// The magnitude of one frequency under a Hann window.
    fn magnitude(samples: &[f32], frequency: f32, rate: f32) -> f64 {
        let (mut re, mut im) = (0.0_f64, 0.0_f64);
        for (index, &sample) in samples.iter().enumerate() {
            let window = 0.5 - 0.5 * (TAU * index as f32 / samples.len() as f32).cos();
            let angle =
                std::f64::consts::TAU * f64::from(frequency) * index as f64 / f64::from(rate);
            re += f64::from(sample * window) * angle.cos();
            im += f64::from(sample * window) * angle.sin();
        }
        (re * re + im * im).sqrt() / samples.len() as f64
    }

    /// The root mean square frequency, from the ratio of slope to level.
    fn brightness(samples: &[f32], rate: f32) -> f32 {
        let slopes: Vec<f32> = samples.windows(2).map(|w| w[1] - w[0]).collect();
        rate / PI * (rms(&slopes) / (2.0 * rms(samples))).min(1.0).asin()
    }

    #[test]
    fn every_rate_and_key_stays_bounded_and_audible() {
        for program in PROGRAMS {
            for rate in [8_000.0, 44_100.0, 192_000.0] {
                for key in [0, 24, 60, 96, 127] {
                    let samples = render(program, key, rate, 7, 4.0);
                    let peak = samples
                        .iter()
                        .map(|(l, r)| {
                            assert!(l.is_finite() && r.is_finite());
                            l.abs().max(r.abs())
                        })
                        .fold(0.0, f32::max);
                    assert!(
                        (0.04..1.6).contains(&peak),
                        "program {program}, key {key}, rate {rate}: peak {peak}"
                    );
                }
            }
        }
    }

    #[test]
    fn a_seed_names_one_take() {
        for program in PROGRAMS {
            let first = render(program, 60, RATE, 3, 0.5);
            assert_eq!(first, render(program, 60, RATE, 3, 0.5));
            assert_ne!(first, render(program, 60, RATE, 4, 0.5));
        }
    }

    #[test]
    fn every_sound_starts_softly_and_ends_by_itself() {
        for program in PROGRAMS {
            for key in [0, 60, 127] {
                let samples = mono(&render(program, key, RATE, 11, 4.0));
                assert!(samples[0].abs() < 0.03, "{program}: {}", samples[0]);
                let loudest = samples.chunks(2_400).map(rms).fold(0.0, f32::max);
                let tail = rms(&samples[samples.len() - 2_400..]);
                assert!(tail < loudest * 0.001, "{program}: {tail} of {loudest}");
            }
        }
    }

    #[test]
    fn stereo_is_wide_but_survives_mono() {
        for program in PROGRAMS {
            for seed in 0..6 {
                let samples = render(program, 60, RATE, seed, 2.0);
                let side: Vec<f32> = samples.iter().map(|(l, r)| 0.5 * (l - r)).collect();
                let ratio = rms(&side) / rms(&mono(&samples));
                assert!((0.02..0.8).contains(&ratio), "{program}: side/mid {ratio}");
            }
        }
    }

    #[test]
    fn level_does_not_depend_on_the_sample_rate() {
        for program in PROGRAMS {
            let level = |rate| rms(&mono(&render(program, 60, rate, 5, 2.0)));
            let ratio = level(96_000.0) / level(44_100.0);
            assert!((0.75..1.33).contains(&ratio), "{program}: {ratio}");
        }
    }

    #[test]
    fn orchestra_hit_follows_the_played_note() {
        for key in [48, 60, 67, 72] {
            let samples = mono(&render(55, key, RATE, 9, 0.6));
            let root = 440.0 * ((f32::from(key) - 69.0) / 12.0).exp2();
            let body = &samples[2_400..];
            let played = magnitude(body, root, RATE);
            for semitones in [-1.0_f32, 1.0, 3.0, 4.0] {
                let other = magnitude(body, root * (semitones / 12.0).exp2(), RATE);
                assert!(
                    played > other * 6.0,
                    "key {key}, {semitones}: {played} {other}"
                );
            }
        }
    }

    #[test]
    fn orchestra_hit_strikes_at_once_and_then_darkens() {
        let samples = mono(&render(55, 60, RATE, 2, 1.0));
        let stab = &samples[960..5_760];
        let ring = &samples[28_800..38_400];
        let ratio = rms(stab) / rms(ring);
        assert!(ratio > 4.0, "{ratio}");
        assert!(brightness(stab, RATE) > brightness(ring, RATE) * 1.3);
    }

    #[test]
    fn reverse_cymbal_swells_brightens_and_stops() {
        let samples = mono(&render(119, 60, RATE, 1, 2.5));
        let at = |seconds: f32| &samples[(seconds * RATE) as usize..][..4_800];
        let levels = [0.2, 0.7, 1.2, 1.6].map(|seconds| rms(at(seconds)));
        assert!(levels.windows(2).all(|w| w[1] > w[0] * 1.6), "{levels:?}");
        assert!(brightness(at(1.6), RATE) > brightness(at(0.2), RATE) * 1.15);
        assert!(rms(at(2.0)) < levels[3] * 0.01);
    }

    #[test]
    fn fret_noise_is_a_short_high_scrape_that_rises_with_the_key() {
        let energy = |samples: &[f32]| samples.iter().map(|s| s * s).sum::<f32>();
        let mut colours = [0.0; 2];
        for seed in 0..6 {
            for (colour, key) in colours.iter_mut().zip([48, 72]) {
                let samples = mono(&render(120, key, RATE, seed, 1.0));
                assert!(energy(&samples[..19_200]) > energy(&samples) * 0.99);
                *colour += brightness(&samples[..9_600], RATE) / 6.0;
            }
        }
        assert!(colours[0] > 1_000.0, "{colours:?}");
        assert!(colours[1] > colours[0] * 1.25, "{colours:?}");
    }

    #[test]
    fn breath_swells_in_and_has_no_pitch() {
        let samples = mono(&render(121, 60, RATE, 1, 2.0));
        let onset = rms(&samples[..480]);
        let full = rms(&samples[4_800..9_600]);
        assert!(onset < full * 0.2, "{onset} {full}");
        assert!(rms(&samples[48_000..52_800]) < full * 0.3);
        // A noise has no line that stands far above its surroundings.
        let spectrum: Vec<f64> = (0..200)
            .map(|index| magnitude(&samples[..24_000], 300.0 + 10.0 * index as f32, RATE))
            .collect();
        let mean = spectrum.iter().sum::<f64>() / spectrum.len() as f64;
        let highest = spectrum.iter().copied().fold(0.0, f64::max);
        assert!(highest < mean * 5.0, "{highest} {mean}");
    }
}
