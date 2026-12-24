//! Sample-free models of the General MIDI scenes: seashore, bird, telephone, helicopter,
//! applause and gunshot.
//!
//! Everything lives inline in [`Scene`], so neither starting nor running one allocates. Stereo is
//! made from non-negative panning and mid/side noise in which the middle dominates, so folding to
//! mono never cancels a source.

use std::f32::consts::{PI, TAU};

/// How often slowly moving coefficients are updated, in hertz.
const CONTROL_HZ: f32 = 1_000.0;
/// Highest fraction of the sample rate any partial or filter is allowed to reach.
const TOP: f32 = 0.45;

/// One sounding environmental effect, from note-on until the caller drops it.
pub(super) struct Scene {
    kind: Kind,
}

// Boxing the larger variants would allocate on the audio thread at note-on.
#[allow(clippy::large_enum_variant)]
enum Kind {
    Seashore(Seashore),
    Bird(Bird),
    Telephone(Telephone),
    Helicopter(Helicopter),
    Applause(Applause),
    Gunshot(Gunshot),
}

impl Scene {
    /// Starts the scene for a zero-based General MIDI `program` in `122..=127`.
    pub(super) fn new(program: u8, key: u8, rate: f32, seed: u32) -> Self {
        let rate = if rate.is_finite() {
            rate.clamp(8_000.0, 192_000.0)
        } else {
            48_000.0
        };
        let octaves = (f32::from(key.min(127)) - 60.0) / 12.0;
        let rng = Rng::new(seed ^ (u32::from(program) << 24) ^ (u32::from(key) << 16));
        let kind = match program {
            123 => Kind::Bird(Bird::new(octaves, rate, rng)),
            124 => Kind::Telephone(Telephone::new(octaves, rate, rng)),
            125 => Kind::Helicopter(Helicopter::new(octaves, rate, rng)),
            126 => Kind::Applause(Applause::new(octaves, rate, rng)),
            127 => Kind::Gunshot(Gunshot::new(octaves, rate, rng)),
            _ => Kind::Seashore(Seashore::new(octaves, rate, rng)),
        };
        Self { kind }
    }

    /// Renders one stereo sample.
    #[inline]
    pub(super) fn next(&mut self) -> (f32, f32) {
        match &mut self.kind {
            Kind::Seashore(scene) => scene.next(),
            Kind::Bird(scene) => scene.next(),
            Kind::Telephone(scene) => scene.next(),
            Kind::Helicopter(scene) => scene.next(),
            Kind::Applause(scene) => scene.next(),
            Kind::Gunshot(scene) => scene.next(),
        }
    }
}

// --- Primitives ---------------------------------------------------------------------------

/// A xorshift generator whose state is never zero.
struct Rng(u32);

impl Rng {
    fn new(seed: u32) -> Self {
        let mut z = seed.wrapping_add(0x9e37_79b9);
        z = (z ^ (z >> 16)).wrapping_mul(0x85eb_ca6b);
        z = (z ^ (z >> 13)).wrapping_mul(0xc2b2_ae35);
        Self((z ^ (z >> 16)).max(1))
    }

    #[inline]
    fn white(&mut self) -> f32 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 17;
        self.0 ^= self.0 << 5;
        self.0 as i32 as f32 * (1.0 / 2_147_483_648.0)
    }

    fn range(&mut self, low: f32, high: f32) -> f32 {
        low + (high - low) * (self.white() * 0.5 + 0.5)
    }

    /// An index below `count`.
    fn pick(&mut self, count: usize) -> usize {
        (self.range(0.0, count as f32) as usize).min(count - 1)
    }
}

/// A trapezoidal state-variable filter, stable at any clamped frequency even while it moves.
#[derive(Clone, Copy, Default)]
struct Svf {
    k: f32,
    a1: f32,
    a2: f32,
    a3: f32,
    s1: f32,
    s2: f32,
}

impl Svf {
    fn new(frequency: f32, q: f32, rate: f32) -> Self {
        let mut filter = Self::default();
        filter.tune(frequency, q, rate);
        filter
    }

    fn tune(&mut self, frequency: f32, q: f32, rate: f32) {
        let g = (PI * (frequency / rate).clamp(0.000_05, TOP)).tan();
        self.k = 1.0 / q;
        self.a1 = 1.0 / (1.0 + g * (g + self.k));
        self.a2 = g * self.a1;
        self.a3 = g * self.a2;
    }

    /// Lowpass, unity-peak bandpass and highpass outputs.
    #[inline]
    fn next(&mut self, input: f32) -> (f32, f32, f32) {
        let v3 = input - self.s2;
        let v1 = self.a1 * self.s1 + self.a2 * v3;
        let v2 = self.s2 + self.a2 * self.s1 + self.a3 * v3;
        self.s1 = 2.0 * v1 - self.s1;
        self.s2 = 2.0 * v2 - self.s2;
        (v2, self.k * v1, input - self.k * v1 - v2)
    }
}

/// Equal-power gains for a position in `-1..=1`.
fn pan(position: f32) -> (f32, f32) {
    let angle = (position.clamp(-1.0, 1.0) + 1.0) * PI * 0.25;
    (angle.cos(), angle.sin())
}

fn smoothstep(x: f32) -> f32 {
    let x = x.clamp(0.0, 1.0);
    x * x * (3.0 - 2.0 * x)
}

/// The per-sample factor of an exponential with time constant `seconds`.
fn decay(seconds: f32, rate: f32) -> f32 {
    (-1.0 / (seconds * rate)).exp()
}

/// Keeps the level of band-limited noise independent of the sample rate: white noise of a fixed
/// amplitude spreads the same power over a wider spectrum as the rate rises.
fn noise_scale(rate: f32) -> f32 {
    (rate / 48_000.0).sqrt()
}

fn control_interval(rate: f32) -> u32 {
    (rate / CONTROL_HZ).round().max(1.0) as u32
}

// --- Seashore -----------------------------------------------------------------------------

#[derive(Clone, Copy, Default)]
struct Wave {
    phase: f32,
    step: f32,
    strength: f32,
    pan: (f32, f32),
    body: Svf,
    foam: Svf,
    body_target: f32,
    foam_target: f32,
    body_gain: f32,
    foam_gain: f32,
}

impl Wave {
    /// Draws the length, size and place of the next breaker.
    fn renew(&mut self, pace: f32, rng: &mut Rng) {
        self.step = pace / (rng.range(6.0, 10.5) * CONTROL_HZ);
        self.strength = rng.range(0.6, 1.0);
        self.pan = pan(rng.range(-0.65, 0.65));
    }

    /// A slow gathering, a break at `peak`, and a long withdrawal reaching zero at the end.
    fn swell(phase: f32, peak: f32, fall: f32) -> f32 {
        if phase < peak {
            let x = phase / peak;
            x * x * (0.35 + 0.65 * x)
        } else {
            let x = (phase - peak) / (1.0 - peak);
            (-fall * x).exp() * (1.0 - x * x)
        }
    }
}

/// Three overlapping breakers over a distant, never-silent surf.
struct Seashore {
    rng: Rng,
    rate: f32,
    scale: f32,
    bright: f32,
    pace: f32,
    interval: u32,
    countdown: u32,
    smoothing: f32,
    waves: [Wave; 3],
    rumble: Svf,
    spray: Svf,
    spray_target: f32,
    spray_gain: f32,
    /// Distance through air, which rounds off the top of each channel.
    air: [Svf; 2],
}

impl Seashore {
    fn new(octaves: f32, rate: f32, mut rng: Rng) -> Self {
        let bright = (octaves * 0.35).exp2();
        let pace = (octaves * 0.2).exp2();
        let mut waves = [Wave::default(); 3];
        for (wave, phase) in waves.iter_mut().zip([0.27, 0.62, 0.02]) {
            wave.renew(pace, &mut rng);
            wave.phase = phase + rng.range(0.0, 0.05);
        }
        Self {
            rng,
            rate,
            scale: noise_scale(rate),
            bright,
            pace,
            interval: control_interval(rate),
            countdown: 0,
            smoothing: 1.0 - decay(0.012, rate),
            waves,
            rumble: Svf::new(170.0 * bright, 0.7, rate),
            spray: Svf::new(3_200.0 * bright, 0.5, rate),
            spray_target: 0.0,
            spray_gain: 0.0,
            air: [Svf::new(5_500.0 * bright, 0.6, rate); 2],
        }
    }

    fn control(&mut self) {
        let mut spray = 0.05;
        for wave in &mut self.waves {
            wave.phase += wave.step;
            if wave.phase >= 1.0 {
                wave.phase -= 1.0;
                wave.renew(self.pace, &mut self.rng);
            }
            let body = Wave::swell(wave.phase, 0.38, 5.5);
            let foam = Wave::swell(wave.phase, 0.44, 3.2);
            wave.body
                .tune((340.0 + 1_080.0 * body) * self.bright, 0.83, self.rate);
            // The hiss darkens as the water runs back over the sand.
            wave.foam
                .tune((1_700.0 + 3_300.0 * foam) * self.bright, 0.45, self.rate);
            wave.body_target = 1.30 * body * wave.strength;
            wave.foam_target = 0.43 * foam * wave.strength;
            spray += 0.13 * foam * wave.strength;
        }
        self.spray_target = spray;
    }

    #[inline]
    fn next(&mut self) -> (f32, f32) {
        if self.countdown == 0 {
            self.countdown = self.interval;
            self.control();
        }
        self.countdown -= 1;

        let noise = self.rng.white() * self.scale;
        let rumble = self.rumble.next(noise).0 * 0.09;
        let (mut left, mut right) = (rumble, rumble);
        for wave in &mut self.waves {
            wave.body_gain += (wave.body_target - wave.body_gain) * self.smoothing;
            wave.foam_gain += (wave.foam_target - wave.foam_gain) * self.smoothing;
            let noise = self.rng.white() * self.scale;
            let value =
                wave.body.next(noise).0 * wave.body_gain + wave.foam.next(noise).1 * wave.foam_gain;
            left += value * wave.pan.0;
            right += value * wave.pan.1;
        }
        self.spray_gain += (self.spray_target - self.spray_gain) * self.smoothing;
        let side = self.spray.next(self.rng.white() * self.scale).1 * self.spray_gain;
        (
            self.air[0].next(left + side).0,
            self.air[1].next(right - side).0,
        )
    }
}

// --- Bird tweet ---------------------------------------------------------------------------

const SYLLABLES: usize = 24;

#[derive(Clone, Copy, Default)]
struct Syllable {
    start: u32,
    length: u32,
    frequency: f32,
    bend: f32,
    arch: f32,
    warble_step: f32,
    warble_depth: f32,
    level: f32,
    pan: (f32, f32),
}

/// A phrase of repeated motifs, with a second bird answering from the other side.
struct Bird {
    rate: f32,
    age: u32,
    index: usize,
    count: usize,
    phase: f32,
    warble: f32,
    syllables: [Syllable; SYLLABLES],
}

impl Bird {
    fn new(octaves: f32, rate: f32, mut rng: Rng) -> Self {
        // The contours below reach at most 1.7 times the centre frequency.
        let centre = (3_000.0 * (octaves * 0.35).exp2()).min(rate * TOP / 1.7);
        let mut syllables = [Syllable::default(); SYLLABLES];
        let mut count = 0;
        let mut time = 0.004;
        let side = if rng.white() < 0.0 { -1.0 } else { 1.0 };
        let first_motif = rng.pick(4);
        for motif in 0..6 {
            let answering = motif % 3 == 2;
            let (repeats, length, bend, arch, warble_hz, warble_depth) =
                match (first_motif + motif) % 4 {
                    // Falling "tew", rising "wheet", arched "chip" and a rolled trill.
                    0 => (3, 0.105, -0.46, 0.06, 0.0, 0.0),
                    1 => (2, 0.15, 0.4, -0.08, 0.0, 0.0),
                    2 => (4, 0.052, -0.12, 0.3, 0.0, 0.0),
                    _ => (1, 0.34, -0.14, 0.05, rng.range(26.0, 38.0), 0.13),
                };
            let pitch = centre
                * if answering {
                    rng.range(1.0, 1.12)
                } else {
                    rng.range(0.82, 1.0)
                };
            let position = pan(side * if answering { 0.5 } else { -0.3 });
            for repeat in 0..repeats {
                let length = length * rng.range(0.92, 1.08);
                if count == SYLLABLES || time + length > 3.3 {
                    break;
                }
                syllables[count] = Syllable {
                    start: (time * rate) as u32,
                    length: ((length * rate) as u32).max(1),
                    frequency: pitch * (1.0 - 0.025 * repeat as f32),
                    bend,
                    arch,
                    warble_step: warble_hz / rate,
                    warble_depth,
                    level: rng.range(0.8, 1.0) * if answering { 0.4 } else { 0.75 },
                    pan: position,
                };
                count += 1;
                time += length * rng.range(1.3, 1.5);
            }
            time += rng.range(0.07, 0.2);
        }
        Self {
            rate,
            age: 0,
            index: 0,
            count,
            phase: 0.0,
            warble: 0.0,
            syllables,
        }
    }

    #[inline]
    fn next(&mut self) -> (f32, f32) {
        if self.index >= self.count {
            return (0.0, 0.0);
        }
        let note = &self.syllables[self.index];
        let age = self.age;
        self.age += 1;
        if age < note.start {
            return (0.0, 0.0);
        }
        let u = (age - note.start) as f32 / note.length as f32;
        if u >= 1.0 {
            self.index += 1;
            self.phase = 0.0;
            self.warble = 0.0;
            return (0.0, 0.0);
        }
        let mut contour = 1.0 + note.bend * (u - 0.5) + note.arch * 4.0 * u * (1.0 - u);
        let mut level = note.level * smoothstep(u * 6.0) * smoothstep((1.0 - u) * 2.2);
        if note.warble_depth > 0.0 {
            self.warble = (self.warble + note.warble_step).fract();
            let warble = (self.warble * TAU).sin();
            contour += note.warble_depth * warble;
            level *= 0.72 + 0.28 * warble;
        }
        let frequency = note.frequency * contour;
        self.phase = (self.phase + frequency / self.rate).fract();
        let (sin, cos) = (self.phase * TAU).sin_cos();
        // The second harmonic fades out before it could alias.
        let harmonic = 0.24 * (1.0 - 2.0 * frequency / (TOP * self.rate)).max(0.0);
        let value = sin * (1.0 + harmonic * cos) * level;
        (value * note.pan.0, value * note.pan.1)
    }
}

// --- Telephone ring -----------------------------------------------------------------------

const PARTIALS: usize = 5;

/// A decaying rotation: unconditionally stable, and struck without a step in its output.
#[derive(Clone, Copy, Default)]
struct Mode {
    re: f32,
    im: f32,
    cos: f32,
    sin: f32,
    level: f32,
}

impl Mode {
    #[inline]
    fn next(&mut self) -> f32 {
        let re = self.re * self.cos - self.im * self.sin;
        self.im = self.re * self.sin + self.im * self.cos;
        self.re = re;
        self.im
    }
}

/// An electromechanical ringer: one clapper alternating between two brass gongs.
struct Telephone {
    rng: Rng,
    gongs: [[Mode; PARTIALS]; 2],
    click: Svf,
    click_level: f32,
    click_decay: f32,
    scale: f32,
    strike_interval: f32,
    until_strike: f32,
    gong: usize,
    cadence: u32,
    cadence_length: u32,
    ringing_length: u32,
}

impl Telephone {
    fn new(octaves: f32, rate: f32, rng: Rng) -> Self {
        const RATIOS: [f32; PARTIALS] = [1.0, 1.98, 2.77, 4.18, 5.72];
        // The clapper excites the upper bending modes much more than the rim fundamental.
        const LEVELS: [f32; PARTIALS] = [0.058, 0.072, 0.069, 0.115, 0.31];
        const RING: [f32; PARTIALS] = [0.13, 0.11, 0.09, 0.075, 0.064];
        let pitch = (octaves * 0.23).exp2();
        let base = (1_048.0 * pitch).min(rate * TOP / 1.25);
        let mut gongs = [[Mode::default(); PARTIALS]; 2];
        for (gong, tuning) in gongs.iter_mut().zip([1.0, 1.235]) {
            for (partial, mode) in gong.iter_mut().enumerate() {
                let frequency = base * tuning * RATIOS[partial];
                if frequency >= rate * TOP {
                    continue;
                }
                let radius = decay(RING[partial], rate);
                let (sin, cos) = (TAU * frequency / rate).sin_cos();
                mode.cos = radius * cos;
                mode.sin = radius * sin;
                mode.level = LEVELS[partial];
            }
        }
        Self {
            rng,
            gongs,
            click: Svf::new(2_600.0 * pitch.sqrt(), 0.8, rate),
            click_level: 0.0,
            click_decay: decay(0.0018, rate),
            scale: noise_scale(rate),
            strike_interval: rate / (40.0 * (octaves * 0.12).exp2()),
            until_strike: 0.0,
            gong: 0,
            cadence: 0,
            cadence_length: (rate * 2.6) as u32,
            ringing_length: (rate * 1.9) as u32,
        }
    }

    #[inline]
    fn next(&mut self) -> (f32, f32) {
        if self.cadence < self.ringing_length {
            if self.until_strike <= 0.0 {
                let force = self.rng.range(0.8, 1.0);
                for mode in &mut self.gongs[self.gong] {
                    mode.re += mode.level * force * self.rng.range(0.8, 1.0);
                }
                self.click_level = 0.22 * force;
                self.gong ^= 1;
                self.until_strike += self.strike_interval * self.rng.range(0.95, 1.05);
            }
            self.until_strike -= 1.0;
        }
        self.cadence += 1;
        if self.cadence >= self.cadence_length {
            self.cadence = 0;
            self.until_strike = 0.0;
        }

        let click = self.click.next(self.rng.white() * self.scale).1 * self.click_level;
        self.click_level *= self.click_decay;
        let mut sums = [0.0; 2];
        for (sum, gong) in sums.iter_mut().zip(&mut self.gongs) {
            *sum = gong.iter_mut().map(Mode::next).sum();
        }
        (
            0.8 * sums[0] + 0.5 * sums[1] + click,
            0.5 * sums[0] + 0.8 * sums[1] + click,
        )
    }
}

// --- Helicopter ---------------------------------------------------------------------------

/// Four slightly unequal blades over a tail rotor, a turbine and the downwash.
struct Helicopter {
    rng: Rng,
    scale: f32,
    phase: f32,
    step: f32,
    blade: usize,
    blade_levels: [f32; 4],
    blade_pans: [(f32, f32); 4],
    level: f32,
    /// Blade periods per standard deviation of the pressure pulse and of the noisy slap.
    pulse_sharpness: f32,
    slap_sharpness: f32,
    cabin: Svf,
    slap: Svf,
    wash: Svf,
    side: Svf,
    tail_phase: f32,
    tail_step: f32,
    whine_phase: f32,
    whine_step: f32,
}

impl Helicopter {
    fn new(octaves: f32, rate: f32, mut rng: Rng) -> Self {
        let blade_hz = 11.5 * (octaves * 0.4).exp2();
        let bright = (octaves * 0.3).exp2();
        let blade_levels = std::array::from_fn(|_| rng.range(0.78, 1.0));
        let whine = (1_750.0 * bright).min(rate * 0.4);
        Self {
            rng,
            scale: noise_scale(rate),
            // Just ahead of the first blade, so the note speaks at once.
            phase: 0.4,
            step: blade_hz / rate,
            blade: 0,
            blade_levels,
            blade_pans: [pan(-0.3), pan(0.12), pan(0.3), pan(-0.12)],
            level: 0.9,
            pulse_sharpness: 1.0 / (0.0026 / bright * blade_hz).min(0.09),
            slap_sharpness: 1.0 / (0.013 / bright * blade_hz).min(0.13),
            cabin: Svf::new(92.0 * bright, 1.6, rate),
            slap: Svf::new(360.0 * bright, 1.5, rate),
            wash: Svf::new(520.0 * bright, 0.72, rate),
            side: Svf::new(1_300.0 * bright, 0.5, rate),
            tail_phase: 0.0,
            tail_step: blade_hz * 5.37 / rate,
            whine_phase: 0.0,
            whine_step: whine / rate,
        }
    }

    #[inline]
    fn next(&mut self) -> (f32, f32) {
        self.phase += self.step;
        if self.phase >= 1.0 {
            self.phase -= 1.0;
            self.blade = (self.blade + 1) & 3;
            self.level = self.blade_levels[self.blade] * self.rng.range(0.9, 1.0);
        }
        let offset = self.phase - 0.5;
        let x = offset * self.pulse_sharpness;
        let pulse = if x.abs() < 6.0 {
            -x * (-0.5 * x * x).exp() * self.level
        } else {
            0.0
        };
        let y = offset * self.slap_sharpness;
        let slap_env = (-0.5 * y * y).exp() * self.level;

        let thump = 0.18 * pulse + 0.43 * self.cabin.next(pulse).1;
        let noise = self.rng.white() * self.scale;
        let slap = self.slap.next(noise).1 * (0.06 + 1.5 * slap_env);
        let wash = self.wash.next(self.rng.white() * self.scale).0 * (0.70 + 0.5 * slap_env);
        let side = self.side.next(self.rng.white() * self.scale).1 * (0.05 + 0.13 * slap_env);

        self.tail_phase = (self.tail_phase + self.tail_step).fract();
        let (sin, cos) = (self.tail_phase * TAU).sin_cos();
        // sin + 0.5 sin(2x) + 0.35 sin(3x), from one evaluation.
        let tail = 0.033 * (sin * (1.0 + cos) + 0.35 * sin * (4.0 * cos * cos - 1.0));
        self.whine_phase = (self.whine_phase + self.whine_step).fract();
        let whine = 0.012 * (self.whine_phase * TAU).sin();

        let centre = thump + wash + tail + whine;
        let place = self.blade_pans[self.blade];
        (
            centre + slap * place.0 + side,
            centre + slap * place.1 - side,
        )
    }
}

// --- Applause -----------------------------------------------------------------------------

const CLAPPERS: usize = 32;
const CLAPS: usize = 16;

/// One person in the audience: the resonance of their cupped hands and where they stand.
#[derive(Clone, Copy, Default)]
struct Clapper {
    frequency: f32,
    q: f32,
    level: f32,
    fade: f32,
    pan: (f32, f32),
}

#[derive(Clone, Copy, Default)]
struct Clap {
    filter: Svf,
    level: f32,
    fade: f32,
    pan: (f32, f32),
}

/// Individually placed claps in front of a diffuse crowd.
struct Applause {
    rng: Rng,
    rate: f32,
    scale: f32,
    clappers: [Clapper; CLAPPERS],
    claps: [Clap; CLAPS],
    until_clap: f32,
    swell: f32,
    swell_rate: f32,
    crowd: Svf,
    air: [Svf; 2],
    side: Svf,
    flutter: f32,
    flutter_rate: f32,
}

impl Applause {
    fn new(octaves: f32, rate: f32, mut rng: Rng) -> Self {
        let bright = (octaves * 0.4).exp2();
        let clappers = std::array::from_fn(|_| {
            let distance = rng.range(0.0, 1.0);
            Clapper {
                // Flat palms are bright, cupped ones hollow.
                frequency: 970.0 * bright * rng.range(-0.9, 0.9).exp2(),
                q: rng.range(0.8, 2.2),
                level: 1.15 - 0.8 * distance,
                fade: decay(rng.range(0.0045, 0.011), rate),
                pan: pan(rng.range(-0.8, 0.8)),
            }
        });
        Self {
            rng,
            rate,
            // The resonances pass more noise power as their bandwidth grows up the keyboard.
            scale: noise_scale(rate) / bright.clamp(1.0, (rate / 8_000.0).max(1.0)).sqrt(),
            clappers,
            claps: [Clap::default(); CLAPS],
            until_clap: 0.0,
            swell: 0.3,
            swell_rate: 1.0 - decay(0.35, rate),
            crowd: Svf::new(1_000.0 * bright, 0.7, rate),
            air: [Svf::new(3_800.0 * bright, 0.65, rate); 2],
            side: Svf::new(1_900.0 * bright, 0.5, rate),
            flutter: 0.3,
            flutter_rate: 1.0 - decay(0.02, rate),
        }
    }

    fn start_clap(&mut self) {
        let person = self.clappers[self.rng.pick(CLAPPERS)];
        let mut quietest = 0;
        for (index, clap) in self.claps.iter().enumerate() {
            if clap.level < self.claps[quietest].level {
                quietest = index;
            }
        }
        let frequency = person.frequency * self.rng.range(0.93, 1.07);
        self.claps[quietest] = Clap {
            filter: Svf::new(frequency, person.q, self.rate),
            level: person.level * self.rng.range(0.65, 1.0),
            fade: person.fade,
            pan: person.pan,
        };
        // Exponential gaps make the claps independent; the crowd joins in over the first second.
        let gap = -self.rng.range(0.000_1, 1.0).ln();
        self.until_clap += (gap * self.rate / (190.0 * self.swell)).max(1.0);
        // The diffuse crowd is ruffled by the same randomness instead of hissing steadily.
        self.flutter += 0.12 * (1.0 - self.flutter);
    }

    #[inline]
    fn next(&mut self) -> (f32, f32) {
        self.swell += (1.0 - self.swell) * self.swell_rate;
        self.until_clap -= 1.0;
        if self.until_clap <= 0.0 {
            self.start_clap();
        }
        self.flutter += (0.3 - self.flutter) * self.flutter_rate;
        let bed = self.flutter * self.swell;
        let crowd = self.crowd.next(self.rng.white() * self.scale).1 * bed * 0.32;
        let side = self.side.next(self.rng.white() * self.scale).1 * bed * 0.18;
        let (mut left, mut right) = (crowd + side, crowd - side);
        for clap in &mut self.claps {
            if clap.level < 0.001 {
                continue;
            }
            let noise = self.rng.white() * self.scale;
            let value = clap.filter.next(noise).1 * clap.level;
            clap.level *= clap.fade;
            left += value * clap.pan.0;
            right += value * clap.pan.1;
        }
        // The room and audience absorb the sharpest part of each impact.
        (self.air[0].next(left).0, self.air[1].next(right).0)
    }
}

// --- Gunshot ------------------------------------------------------------------------------

const REFLECTIONS: usize = 6;

#[derive(Clone, Copy, Default)]
struct Reflection {
    at: u32,
    level: (f32, f32),
}

/// A supersonic crack, the muzzle blast and its pressure thump, then the landscape's answer.
struct Gunshot {
    rng: Rng,
    rate: f32,
    scale: f32,
    age: u32,
    end: u32,
    interval: u32,
    bright: f32,
    crack: Svf,
    crack_level: f32,
    crack_decay: f32,
    blast: Svf,
    blast_level: f32,
    blast_decay: f32,
    thump_phase: f32,
    thump_step: f32,
    thump_sweep: f32,
    sweep_decay: f32,
    thump_level: f32,
    thump_decay: f32,
    reflections: [Reflection; REFLECTIONS],
    reflected: usize,
    tail: Svf,
    tail_side: Svf,
    tail_target: (f32, f32),
    tail_level: (f32, f32),
    tail_decay: f32,
    tail_attack: f32,
}

impl Gunshot {
    fn new(octaves: f32, rate: f32, mut rng: Rng) -> Self {
        let bright = (octaves * 0.3).exp2();
        let size = (-octaves * 0.25).exp2();
        let mut reflections = [Reflection::default(); REFLECTIONS];
        let mut time = 0.012;
        let mut level = 0.44;
        for reflection in &mut reflections {
            let (left, right) = pan(rng.range(-0.6, 0.6));
            *reflection = Reflection {
                at: (time * rate) as u32,
                level: (left * level, right * level),
            };
            time += rng.range(0.05, 0.15);
            level *= 0.72;
        }
        Self {
            rng,
            rate,
            scale: noise_scale(rate),
            age: 0,
            end: (rate * 3.6) as u32,
            interval: control_interval(rate),
            bright,
            crack: Svf::new((4_800.0 * bright).min(rate * 0.25), 0.7, rate),
            crack_level: 0.72 * bright.clamp(0.4, 1.6),
            crack_decay: decay(0.004, rate),
            blast: Svf::new(6_000.0 * bright, 0.7, rate),
            blast_level: 2.2,
            blast_decay: decay(0.045 * size, rate),
            thump_phase: 0.0,
            thump_step: 52.0 * bright / rate,
            thump_sweep: 2.6,
            sweep_decay: decay(0.028 * size, rate),
            thump_level: 0.175,
            thump_decay: decay(0.085 * size, rate),
            reflections,
            reflected: 0,
            tail: Svf::new(1_500.0 * bright, 0.6, rate),
            tail_side: Svf::new(1_100.0 * bright, 0.6, rate),
            tail_target: (0.0, 0.0),
            tail_level: (0.0, 0.0),
            tail_decay: decay(0.21 * size.sqrt(), rate),
            tail_attack: 1.0 - decay(0.004, rate),
        }
    }

    #[inline]
    fn next(&mut self) -> (f32, f32) {
        if self.age >= self.end {
            return (0.0, 0.0);
        }
        if self.age.is_multiple_of(self.interval) {
            let time = self.age as f32 / self.rate;
            // Hot gas and distance both take the top away first.
            let blast = 540.0 + 3_850.0 * (-time / 0.022).exp();
            self.blast.tune(blast * self.bright, 0.7, self.rate);
            let tail = 260.0 + 1_500.0 * (-time / 0.45).exp();
            self.tail.tune(tail * self.bright, 0.6, self.rate);
        }
        while self.reflected < REFLECTIONS && self.reflections[self.reflected].at <= self.age {
            let level = self.reflections[self.reflected].level;
            self.tail_target.0 += level.0;
            self.tail_target.1 += level.1;
            self.reflected += 1;
        }

        let noise = self.rng.white() * self.scale;
        let crack = self.crack.next(noise).1 * self.crack_level;
        let blast = self.blast.next(noise).0 * self.blast_level;
        self.thump_phase = (self.thump_phase + self.thump_step * (1.0 + self.thump_sweep)).fract();
        let thump = (self.thump_phase * TAU).sin() * self.thump_level;
        self.crack_level *= self.crack_decay;
        self.blast_level *= self.blast_decay;
        self.thump_sweep *= self.sweep_decay;
        self.thump_level *= self.thump_decay;

        self.tail_level.0 += (self.tail_target.0 - self.tail_level.0) * self.tail_attack;
        self.tail_level.1 += (self.tail_target.1 - self.tail_level.1) * self.tail_attack;
        self.tail_target.0 *= self.tail_decay;
        self.tail_target.1 *= self.tail_decay;
        let middle = self.tail.next(self.rng.white() * self.scale).0;
        let side = 0.45 * self.tail_side.next(self.rng.white() * self.scale).0;

        let remaining = (self.end - self.age) as f32 / self.rate;
        let fade = smoothstep(remaining / 0.6);
        self.age += 1;
        let direct = crack + blast + thump;
        let left = direct + (middle + side) * self.tail_level.0;
        let right = direct + (middle - side) * self.tail_level.1;
        (left.tanh() * fade, right.tanh() * fade)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const PROGRAMS: std::ops::RangeInclusive<u8> = 122..=127;

    fn render(program: u8, key: u8, rate: f32, seed: u32, seconds: f32) -> Vec<(f32, f32)> {
        let mut scene = Scene::new(program, key, rate, seed);
        (0..(rate * seconds) as usize)
            .map(|_| scene.next())
            .collect()
    }

    fn rms(samples: &[(f32, f32)]) -> f32 {
        let power: f64 = samples
            .iter()
            .map(|(l, r)| f64::from(l * l + r * r) * 0.5)
            .sum();
        (power / samples.len() as f64).sqrt() as f32
    }

    /// RMS frequency of the mono sum, from the energy of its first difference.
    fn brightness(samples: &[(f32, f32)], rate: f32) -> f32 {
        let (mut slope, mut power) = (0.0_f64, 0.0_f64);
        for pair in samples.windows(2) {
            let (a, b) = (pair[0].0 + pair[0].1, pair[1].0 + pair[1].1);
            slope += f64::from((b - a) * (b - a));
            power += f64::from(a * a);
        }
        (slope / power).sqrt() as f32 * rate / TAU
    }

    #[test]
    fn every_rate_and_key_is_audible_finite_and_bounded() {
        for program in PROGRAMS {
            for rate in [8_000.0, 22_050.0, 48_000.0, 192_000.0] {
                for key in [0, 60, 127, 255] {
                    let samples = render(program, key, rate, 7, 2.0);
                    let peak = samples
                        .iter()
                        .map(|(l, r)| {
                            assert!(l.is_finite() && r.is_finite());
                            l.abs().max(r.abs())
                        })
                        .fold(0.0, f32::max);
                    let level = rms(&samples);
                    let case = format!("{program} key {key} at {rate}: rms {level} peak {peak}");
                    assert!(level > 0.015, "{case}");
                    assert!(peak < 3.0, "{case}");
                }
            }
        }
    }

    #[test]
    fn unusable_rates_fall_back_to_a_safe_one() {
        for rate in [0.0, -1.0, f32::NAN, f32::INFINITY] {
            for program in PROGRAMS {
                let mut scene = Scene::new(program, 60, rate, 1);
                for _ in 0..4_000 {
                    let (l, r) = scene.next();
                    assert!(l.is_finite() && r.is_finite());
                }
            }
        }
    }

    #[test]
    fn a_seed_names_one_take() {
        for program in PROGRAMS {
            let take = render(program, 60, 48_000.0, 0, 0.5);
            assert_eq!(take, render(program, 60, 48_000.0, 0, 0.5));
            assert_ne!(take, render(program, 60, 48_000.0, 1, 0.5));
        }
    }

    #[test]
    fn held_scenes_keep_sounding() {
        for program in [122, 124, 125, 126] {
            let samples = render(program, 60, 24_000.0, 3, 30.0);
            let whole = rms(&samples);
            for (second, window) in samples.chunks(24_000).enumerate() {
                let level = rms(window);
                assert!(
                    level > whole * 0.1 && level < whole * 4.0,
                    "{program} second {second}: {level} against {whole}"
                );
            }
        }
    }

    #[test]
    fn one_shots_fall_silent_within_four_seconds() {
        for program in [123, 127] {
            for key in [0, 60, 127] {
                for seed in 0..8 {
                    let rate = 16_000.0;
                    let samples = render(program, key, rate, seed, 5.0);
                    let end = (4.0 * rate) as usize;
                    assert!(samples[end..].iter().all(|&s| s == (0.0, 0.0)));
                }
            }
        }
    }

    #[test]
    fn stereo_is_real_and_survives_mono() {
        for program in PROGRAMS {
            let samples = render(program, 60, 48_000.0, 5, 3.0);
            let mid: Vec<_> = samples
                .iter()
                .map(|(l, r)| ((l + r) * 0.5, (l + r) * 0.5))
                .collect();
            let side: Vec<_> = samples
                .iter()
                .map(|(l, r)| ((l - r) * 0.5, (l - r) * 0.5))
                .collect();
            let (whole, mid, side) = (rms(&samples), rms(&mid), rms(&side));
            assert!(mid > whole * 0.8, "{program}: mid {mid} of {whole}");
            assert!(side > whole * 0.02, "{program}: side {side} of {whole}");
        }
    }

    #[test]
    fn higher_keys_are_brighter() {
        for program in PROGRAMS {
            let [low, middle, high] = [36, 60, 84]
                .map(|key| brightness(&render(program, key, 48_000.0, 2, 3.0), 48_000.0));
            assert!(
                low * 1.1 < middle && middle * 1.1 < high,
                "{program}: {low} {middle} {high}"
            );
        }
    }

    #[test]
    fn level_does_not_follow_the_sample_rate() {
        for program in PROGRAMS {
            let average = |rate| {
                (0..4)
                    .map(|seed| rms(&render(program, 60, rate, seed, 3.0)))
                    .sum::<f32>()
            };
            let ratio = average(96_000.0) / average(44_100.0);
            assert!((0.8..1.25).contains(&ratio), "{program}: {ratio}");
        }
    }

    #[test]
    fn no_scene_carries_a_steady_offset() {
        for program in PROGRAMS {
            let samples = render(program, 60, 48_000.0, 4, 3.0);
            let mean = samples.iter().map(|(l, r)| f64::from(l + r)).sum::<f64>()
                / (2.0 * samples.len() as f64);
            assert!(
                mean.abs() < f64::from(rms(&samples)) * 0.05,
                "{program}: {mean}"
            );
        }
    }

    #[test]
    fn the_blades_beat_at_their_rate() {
        // 11.5 passes a second at key 60: the energy envelope repeats at that period.
        let rate = 24_000.0;
        let samples = render(125, 60, rate, 9, 8.0);
        let envelope: Vec<f32> = samples.chunks(120).map(rms).collect();
        let mean = envelope.iter().sum::<f32>() / envelope.len() as f32;
        let similarity = |lag: usize| -> f32 {
            envelope
                .iter()
                .zip(&envelope[lag..])
                .map(|(a, b)| (a - mean) * (b - mean))
                .sum()
        };
        let best = (8..30)
            .max_by(|&a, &b| similarity(a).total_cmp(&similarity(b)))
            .unwrap();
        assert!((16..=18).contains(&best), "period of {best} x 5 ms");
    }

    #[test]
    fn the_gunshot_strikes_at_once_and_dies_away() {
        let samples = render(127, 60, 48_000.0, 6, 3.0);
        let start = rms(&samples[..2_400]);
        let later = rms(&samples[48_000..72_000]);
        let last = rms(&samples[120_000..]);
        assert!(
            start > later * 15.0 && later > last * 3.0,
            "{start} {later} {last}"
        );
    }
}
