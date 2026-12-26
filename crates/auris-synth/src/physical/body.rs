//! Where a string's vibration becomes sound: the body it is mounted on, as a bank of modes.
//!
//! A string moves almost no air. What is heard is the soundboard, the top plate or the shell it
//! drives through the bridge, and that is a plate with hundreds of resonances of its own. The few
//! lowest are far enough apart to be heard one by one — a guitar's air resonance and its top
//! plate, a violin's two corpus modes — and are written out here by frequency. Above them the
//! modes crowd together, and what matters is how dense they are, how quickly they die and how
//! loud the crowd is across the spectrum, so that is what a [`BodySpec`] says about them. The
//! crowd is then laid out by a seeded hash, the same on every machine and in every render.
//!
//! This is what an equaliser cannot do. Every partial of every note is weighed by the mode it
//! happens to fall on, so two neighbouring notes differ in colour the way they do on wood; a
//! vibrato sweeps each partial across the resonances and its harmonics shimmer one against
//! another; and a pluck or a hammer blow, which is a sudden change of force at the bridge, sets
//! the low modes ringing on their own — the knock of the box.
//!
//! Every mode is heard in the same sense, the sense in which the bridge feels it, and under
//! them the bridge radiates a little by itself, before any mode has answered. That is what
//! keeps a body from refusing a note. Modes heard in opposite senses cancel wherever a partial
//! is as far from one as from the other, and a seeded crowd of them has a dozen such holes: a
//! key whose fundamental falls into one is all but silent beside its neighbours. Heard in one
//! sense, over something no mode can cancel, the troughs between two resonances are shallow,
//! every key is as loud as the next, and a blow reaches the air at once.
//!
//! The two halves of a body do not radiate alike, and that is the instrument's own width. Each
//! mode *leans* to one side by a seeded amount that grows with frequency, as a plate's motion
//! breaks up into smaller and smaller patches. The lean is heard only in the difference between
//! the channels, so the mono downmix is exactly the body without it.

use std::f32::consts::TAU;

use auris_dsp::{Biquad, BiquadCoefficients};

use super::calibration::dial;
use super::dials;
use super::rotors::{LANES, pole};

/// One resonance a maker tunes and a listener can pick out.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Signature {
    /// Centre frequency, before the body's size scales it.
    pub hz: f32,
    /// Quality factor: the centre frequency over the half-power bandwidth.
    pub q: f32,
    /// Level of its peak, in decibels above the body's average.
    pub db: f32,
    /// How far it leans to one side, from -1 to 1.
    pub lean: f32,
}

/// The modes above the signature ones, described rather than listed.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Crowd {
    /// Where the crowd starts and where the table stops, before scaling.
    pub span: (f32, f32),
    /// Mean spacing between neighbours at the two ends of the span, in hertz.
    pub spacing: (f32, f32),
    /// Quality factor at the two ends of the span.
    pub q: (f32, f32),
    /// The most a mode leans to one side, reached at the top of the span.
    pub lean: f32,
    /// Chooses this body's own layout.
    pub seed: u32,
    /// Spread of individual mode radiation gains around the local mean, in octaves of amplitude
    /// (zero keeps the default gentle 0.8..1.2 spread).
    pub variation: f32,
}

/// What a body is, from which its modes are laid out for a sample rate.
#[derive(Clone, Copy, Debug)]
pub(crate) struct BodySpec {
    /// The low modes, by name.
    pub signature: &'static [Signature],
    /// Everything above them.
    pub crowd: Crowd,
    /// Average level over frequency: `(hertz, decibels)` corners joined straight on a
    /// logarithmic frequency axis, flat beyond the ends.
    pub tilt: &'static [(f32, f32)],
    /// Level of what the bridge radiates by itself, before any mode has answered, relative
    /// to the body's average. It is the floor of every trough between two resonances.
    pub direct_db: f32,
    /// The band the bridge radiates in by itself, before scaling: its level falls away at six
    /// decibels an octave below the first frequency and above the second.
    pub direct_span: (f32, f32),
    /// Frequency below which the body stops radiating, before scaling. Under its lowest
    /// resonance a box moves air out of one opening and in at another, and the two cancel:
    /// its output falls away at twelve decibels an octave.
    pub floor_hz: f32,
    /// Frequency above which the top plate and bridge stop radiating efficiently, before scaling
    /// (zero disables the extra roll-off). Above the bridge hill a wooden plate's radiation drops
    /// faster than the 6 dB/octave skirt of a mode bank alone.
    pub ceiling_hz: f32,
    /// Band over which the body's average level is brought to unity.
    pub reference: (f32, f32),
}

/// Most modes one body may hold. A wider spacing is chosen before this is exceeded.
const MAX_MODES: usize = 192;

fn hash(seed: u32, index: u32) -> u32 {
    let mut x = seed ^ index.wrapping_mul(0x9E37_79B9);
    x ^= x >> 16;
    x = x.wrapping_mul(0x7FEB_352D);
    x ^= x >> 15;
    x = x.wrapping_mul(0x846C_A68B);
    x ^ (x >> 16)
}

/// A seeded number in `0.0..1.0`, the same for the same two arguments everywhere.
pub(crate) fn seeded(seed: u32, index: u32) -> f32 {
    (hash(seed, index) >> 8) as f32 / (1_u32 << 24) as f32
}

fn db(value: f32) -> f32 {
    10.0_f32.powf(value / 20.0)
}

/// A value running from `ends.0` at `span.0` to `ends.1` at `span.1`, geometrically in both.
fn along(span: (f32, f32), ends: (f32, f32), hz: f32) -> f32 {
    let t = ((hz / span.0).ln() / (span.1 / span.0).ln()).clamp(0.0, 1.0);
    ends.0 * (ends.1 / ends.0).powf(t)
}

impl BodySpec {
    /// The body's average level at `hz`, in decibels, when its frequencies are scaled by `scale`.
    pub(crate) fn tilt_db(&self, hz: f32, scale: f32) -> f32 {
        let hz = hz / scale;
        // A calibration run's octave dials, which are all zero in an application build.
        let octave = (hz / 50.0).max(1.0).log2().clamp(0.0, 9.0);
        let index = (octave as usize).min(8);
        let low = dial(dials::TILT + index, 0.0);
        let high = dial(dials::TILT + index + 1, 0.0);
        let turned = low + (high - low) * (octave - index as f32);
        let Some(first) = self.tilt.first() else {
            return turned;
        };
        if hz <= first.0 {
            return first.1 + turned;
        }
        for pair in self.tilt.windows(2) {
            let (low, high) = (pair[0], pair[1]);
            if hz <= high.0 {
                let t = (hz / low.0).ln() / (high.0 / low.0).ln();
                return low.1 + (high.1 - low.1) * t + turned;
            }
        }
        self.tilt.last().map_or(0.0, |corner| corner.1) + turned
    }

    /// How readily the bridge takes energy from a string at `hz`, from zero to about one: the
    /// signature modes' share of the bridge's conductance, largest on the strongest of them.
    ///
    /// A partial that falls on a body resonance is passed to the air faster, so it is both
    /// louder and shorter than its neighbours. The body filter makes it louder; this is what
    /// makes it shorter.
    pub(crate) fn conductance(&self, hz: f32, scale: f32) -> f32 {
        let strongest = self
            .signature
            .iter()
            .map(|mode| db(mode.db))
            .fold(0.0_f32, f32::max)
            .max(1.0e-6);
        self.signature
            .iter()
            .map(|mode| {
                let centre = mode.hz * scale;
                let detuning = mode.q * (hz / centre - centre / hz);
                db(mode.db) / strongest / (1.0 + detuning * detuning)
            })
            .sum::<f32>()
            .min(1.5)
    }

    /// Lays the modes out below `limit` hertz, beside what the bridge radiates by itself.
    fn modes(&self, scale: f32, limit: f32, rate: f32, direct: &Direct) -> Vec<ModeSpec> {
        let mut modes: Vec<ModeSpec> = self
            .signature
            .iter()
            .filter(|mode| mode.hz * scale < limit)
            .map(|mode| ModeSpec {
                hz: mode.hz * scale,
                q: mode.q,
                gain: db(mode.db),
                lean: mode.lean,
            })
            .collect();
        let crowd = self.crowd;
        let span = (crowd.span.0 * scale, (crowd.span.1 * scale).min(limit));
        if span.1 <= span.0 {
            return modes;
        }
        // Count the crowd at its natural spacing first, and thin it if it would not fit.
        let natural = |hz: f32| along(span, crowd.spacing, hz) * scale;
        let mut count = 0_usize;
        let mut hz = span.0;
        while hz < span.1 && count < 100_000 {
            hz += natural(hz);
            count += 1;
        }
        let room = MAX_MODES.saturating_sub(modes.len()).max(1);
        let thinning = (count as f32 / room as f32).max(1.0);
        let mut hz = span.0;
        let mut index = 0_u32;
        while hz < span.1 && modes.len() < MAX_MODES {
            let spacing = natural(hz) * thinning;
            let centre = hz + spacing * (0.5 + 0.6 * (seeded(crowd.seed, index * 4) - 0.5));
            let q = along(span, crowd.q, centre);
            // Resonances of unit peak, `centre / q` wide and `spacing` apart and all heard in
            // one sense, come to `π/2 · overlap` on average, and their mean square to
            // `2 coth(π · overlap) − 1` times the square of that. What the bridge radiates by
            // itself adds to the first. The peak that brings the two onto the tilt together
            // is the root of a quadratic; `level` below then corrects it for a crowd that is
            // not evenly spaced.
            let overlap = f64::from(centre / (q * spacing)).max(1.0e-3);
            let (direct_re, direct_im) = direct.response(centre, rate);
            let wanted = f64::from(db(self.tilt_db(centre, scale)));
            let spread = 2.0 / (std::f64::consts::PI * overlap).tanh() - 1.0;
            let short = wanted * wanted - (direct_re * direct_re + direct_im * direct_im);
            let inside = direct_re * direct_re + spread * short.max(0.0);
            let mean = ((inside.sqrt() - direct_re) / spread).max(0.05 * wanted);
            let level = (mean / (std::f64::consts::FRAC_PI_2 * overlap)) as f32;
            let size = if crowd.variation > 0.0 {
                2.0_f32.powf(crowd.variation * (seeded(crowd.seed, index * 4 + 2) - 0.5))
            } else {
                0.8 + 0.4 * seeded(crowd.seed, index * 4 + 2)
            };
            let reach = ((centre / span.0).ln() / (span.1 / span.0).ln()).clamp(0.0, 1.0);
            let lean = crowd.lean * reach.sqrt() * (2.0 * seeded(crowd.seed, index * 4 + 3) - 1.0);
            if centre < limit {
                modes.push(ModeSpec {
                    hz: centre,
                    q,
                    gain: size * level,
                    lean,
                });
            }
            hz += spacing;
            index += 1;
        }
        modes
    }
}

#[derive(Clone, Copy, Debug, Default)]
struct ModeSpec {
    hz: f32,
    q: f32,
    /// Peak gain.
    gain: f32,
    lean: f32,
}

/// What the bridge radiates by itself: a gain, and the two one-pole filters that bound its band.
#[derive(Clone, Copy, Debug, Default)]
struct Direct {
    gain: f32,
    /// Pole of the low-pass at the top of the band.
    top: f32,
    /// Pole of the low-pass at the bottom of the band, whose output is taken away.
    bottom: f32,
}

impl Direct {
    fn of(spec: &BodySpec, scale: f32, rate: f32) -> Self {
        let pole = |hz: f32| (-TAU * (hz * scale).min(rate * 0.45) / rate).exp();
        Self {
            gain: db(spec.direct_db),
            top: pole(spec.direct_span.1),
            bottom: pole(spec.direct_span.0),
        }
    }

    /// Complex response at `hz`. Its real half is positive at every frequency, as every
    /// mode's is, which is why nothing in a body can cancel anything else in it.
    fn response(&self, hz: f32, rate: f32) -> (f64, f64) {
        let omega = f64::from(TAU) * f64::from(hz) / f64::from(rate);
        let (sin_w, cos_w) = omega.sin_cos();
        // (1 - p) / (1 - p e^{-jω}): a one-pole low-pass.
        let low = |pole: f32| {
            let pole = f64::from(pole);
            let (den_re, den_im) = (1.0 - pole * cos_w, pole * sin_w);
            let norm = den_re * den_re + den_im * den_im;
            ((1.0 - pole) * den_re / norm, -(1.0 - pole) * den_im / norm)
        };
        let (top_re, top_im) = low(self.top);
        let (bottom_re, bottom_im) = low(self.bottom);
        let (pass_re, pass_im) = (1.0 - bottom_re, -bottom_im);
        let gain = f64::from(self.gain);
        (
            gain * (top_re * pass_re - top_im * pass_im),
            gain * (top_re * pass_im + top_im * pass_re),
        )
    }
}

/// A mode as the sums below need it: its pole, and its gain on the real half.
struct Pole {
    cosine: f64,
    sine: f64,
    gain: f64,
}

fn poles(modes: &[ModeSpec], rate: f32) -> Vec<Pole> {
    modes
        .iter()
        .map(|mode| {
            let nepers = std::f32::consts::PI * mode.hz / mode.q;
            let (cosine, sine) = pole(mode.hz, nepers, rate);
            let (cosine, sine) = (f64::from(cosine), f64::from(sine));
            Pole {
                cosine,
                sine,
                gain: f64::from(mode.gain) * 2.0 * (1.0 - cosine.hypot(sine)),
            }
        })
        .collect()
}

/// Complex response of a body at `hz`: its modes, each heard on its real half at its peak
/// gain, and what the bridge radiates by itself.
fn response(poles: &[Pole], direct: &Direct, hz: f32, rate: f32) -> (f64, f64) {
    let omega = f64::from(TAU) * f64::from(hz) / f64::from(rate);
    let (sin_w, cos_w) = omega.sin_cos();
    let (mut total_re, mut total_im) = direct.response(hz, rate);
    for pole in poles {
        let c = pole.cosine;
        // 1 / (1 - p e^{-jω}) for the pole and for its conjugate, halved: the real half.
        for s in [pole.sine, -pole.sine] {
            let (den_re, den_im) = (1.0 - (c * cos_w + s * sin_w), c * sin_w - s * cos_w);
            let norm = den_re * den_re + den_im * den_im;
            total_re += 0.5 * pole.gain * den_re / norm;
            total_im -= 0.5 * pole.gain * den_im / norm;
        }
    }
    (total_re, total_im)
}

/// The real half of the bridge's mobility on a logarithmic grid up to `limit`, each point
/// divided by the mean over a third of an octave either side. Allocates.
///
/// Mobility is not radiation: a mode the board barely radiates still drains the strings that
/// drive it. So every mode counts here as a resonance of unit peak, and the tilt and what the
/// bridge radiates by itself — both of them about radiation — are left out.
fn conductance_grid(modes: &[ModeSpec], limit: f32) -> Vec<f32> {
    let points = ((limit / CONDUCTANCE_FROM).log2() * CONDUCTANCE_STEPS).max(0.0) as usize + 1;
    let real: Vec<f64> = (0..points)
        .map(|point| {
            let hz = f64::from(CONDUCTANCE_FROM * (point as f32 / CONDUCTANCE_STEPS).exp2());
            modes
                .iter()
                .map(|mode| {
                    let centre = f64::from(mode.hz);
                    let detuning = f64::from(mode.q) * (hz / centre - centre / hz);
                    1.0 / (1.0 + detuning * detuning)
                })
                .sum::<f64>()
        })
        .collect();
    // A running sum, so that every point's mean costs two lookups.
    let mut sums = Vec::with_capacity(points + 1);
    sums.push(0.0_f64);
    for value in &real {
        sums.push(sums.last().copied().unwrap_or(0.0) + value);
    }
    let reach = (CONDUCTANCE_SPAN * CONDUCTANCE_STEPS) as usize;
    real.iter()
        .enumerate()
        .map(|(point, value)| {
            let (from, to) = (point.saturating_sub(reach), (point + reach + 1).min(points));
            let mean = (sums[to] - sums[from]) / (to - from) as f64;
            if mean > 1.0e-12 {
                (value / mean) as f32
            } else {
                1.0
            }
        })
        .collect()
}

/// Brings the crowd's local average onto the tilt.
///
/// The first guess takes each mode's neighbours to be evenly spaced and all alike. They are
/// not: the spacing is seeded, the tilt changes across a mode's own skirts, and at either end of
/// the crowd there are neighbours on one side only. So the body as laid out is measured — its
/// mean square over a band either side of each mode — and each mode is brought towards what the
/// tilt asks for there. A few rounds settle it.
fn level(
    spec: &BodySpec,
    modes: &mut [ModeSpec],
    crowd_from: usize,
    direct: &Direct,
    scale: f32,
    rate: f32,
) {
    const ROUNDS: usize = 4;
    const PROBES: i32 = 3;
    let crowd_from = crowd_from.min(modes.len());
    for _ in 0..ROUNDS {
        let laid = poles(modes, rate);
        let factors: Vec<f32> = modes[crowd_from..]
            .iter()
            .map(|mode| {
                let (mut heard, mut wanted) = (0.0_f64, 0.0_f64);
                for step in -PROBES..=PROBES {
                    let hz = mode.hz * 2.0_f32.powf(0.1 * step as f32);
                    if hz >= rate * 0.49 {
                        continue;
                    }
                    let (re, im) = response(&laid, direct, hz, rate);
                    heard += re * re + im * im;
                    let asked = f64::from(db(spec.tilt_db(hz, scale)));
                    wanted += asked * asked;
                }
                if heard > 0.0 {
                    ((wanted / heard).sqrt() as f32).clamp(0.5, 2.0)
                } else {
                    1.0
                }
            })
            .collect();
        for (mode, factor) in modes[crowd_from..].iter_mut().zip(factors) {
            mode.gain *= factor;
        }
    }
}

type Lane = [f32; LANES];

/// A body, prepared for a sample rate: its modes, and the state of the two signals in it.
///
/// The *mid* signal is the instrument as a listener in front of it hears it. The *side* signal
/// is what the right ear hears more of than the left: the notes a player has to the right, and
/// the half of each mode that leans that way. Both pass through the same modes, each with its
/// own state, so placing a note never changes its colour.
#[derive(Clone, Debug, Default)]
pub(crate) struct Radiator {
    cosine: Vec<Lane>,
    sine: Vec<Lane>,
    gain: Vec<Lane>,
    /// Gain times lean: what a mode adds to the side from the mid signal alone.
    leaning: Vec<Lane>,
    mid_re: Vec<Lane>,
    mid_im: Vec<Lane>,
    side_re: Vec<Lane>,
    side_im: Vec<Lane>,
    groups: usize,
    /// What the bridge radiates by itself, and the state of its two filters for mid and side.
    direct: Direct,
    direct_state: [[f32; 2]; 2],
    /// Two one-pole high-pass stages on each output: the floor of what the body radiates.
    floor_state: [[f32; 2]; 2],
    floor_pole: f32,
    /// Second-order Butterworth low-pass on each output (mid, side): the high-frequency radiation
    /// roll-off of a wooden plate and bridge above the bridge hill.
    ceiling: [Biquad; 2],
    ceiling_coeff: BiquadCoefficients,
    has_ceiling: bool,
    /// Gain of the unprocessed signal when the body control is turned down.
    dry_gain: f32,
    /// Control ticks since each signal last had anything in it.
    idle: [u32; 2],
    /// Whether each signal was given anything since the last tick.
    heard: [bool; 2],
    /// Whether each signal's modes are all at rest, and so not advanced.
    asleep: [bool; 2],
    count: usize,
    /// What was laid out, and how: the body, the scale of its frequencies, the sample rate,
    /// and what its level was divided by to bring its average to unity.
    spec: Option<&'static BodySpec>,
    scale: f32,
    rate: f32,
    average: f32,
    /// Every mode as laid out, at the scale it was laid out for, with its gain already brought
    /// to the body's average: what [`Radiator::rescale`] moves without laying the body out again.
    laid: Vec<ModeSpec>,
    /// The scale [`Radiator::prepare`] laid the modes out at.
    laid_scale: f32,
    /// What the bridge radiates by itself, before rescaling moved its band.
    laid_direct: f32,
    /// The bridge's conductance against its own local average, on a logarithmic grid of
    /// [`CONDUCTANCE_STEPS`] a octave from [`CONDUCTANCE_FROM`] hertz, at the scale `prepare`
    /// laid the body out for.
    conductance: Vec<f32>,
}

/// Lowest frequency the conductance grid starts at.
const CONDUCTANCE_FROM: f32 = 20.0;
/// Points of the conductance grid in an octave: a tenth of the narrowest mode's width.
const CONDUCTANCE_STEPS: f32 = 240.0;
/// Octaves either side over which the conductance is averaged to find its trend.
const CONDUCTANCE_SPAN: f32 = 1.0 / 3.0;

/// Silent control ticks after which a body's state is checked for having died away.
const IDLE_TICKS: u32 = 16;

impl Radiator {
    /// Lays out `spec` for `rate`, with every frequency multiplied by `scale`. Allocates.
    pub(crate) fn prepare(&mut self, spec: &'static BodySpec, scale: f32, rate: f32) {
        let limit = (rate * 0.45).min(20_000.0);
        let mut direct = Direct::of(spec, scale, rate);
        let mut modes = spec.modes(scale, limit, rate, &direct);
        let crowd_from = spec
            .signature
            .iter()
            .filter(|mode| mode.hz * scale < limit)
            .count();
        level(spec, &mut modes, crowd_from, &direct, scale, rate);
        // Unity average over the reference band, measured on the laid-out body itself.
        let reference = (
            spec.reference.0 * scale,
            (spec.reference.1 * scale).min(limit),
        );
        let mut power = 0.0_f64;
        const PROBES: usize = 160;
        let laid = poles(&modes, rate);
        for probe in 0..PROBES {
            let hz = reference.0
                * (reference.1 / reference.0).powf((probe as f32 + 0.5) / PROBES as f32);
            let level = f64::from(db(spec.tilt_db(hz, scale)));
            let (re, im) = response(&laid, &direct, hz, rate);
            power += (re * re + im * im) / (level * level);
        }
        let average = (power / PROBES as f64).sqrt().max(1.0e-9) as f32;
        for mode in &mut modes {
            mode.gain /= average;
        }
        direct.gain /= average;
        let groups = modes.len().div_ceil(LANES).max(1);
        for lanes in [
            &mut self.cosine,
            &mut self.sine,
            &mut self.gain,
            &mut self.leaning,
            &mut self.mid_re,
            &mut self.mid_im,
            &mut self.side_re,
            &mut self.side_im,
        ] {
            lanes.clear();
            lanes.resize(groups, [0.0; LANES]);
        }
        for (index, mode) in modes.iter().enumerate() {
            let (group, lane) = (index / LANES, index % LANES);
            // A mode `hz / q` wide at half power decays at `π hz / q` nepers a second.
            let nepers = std::f32::consts::PI * mode.hz / mode.q;
            let (cosine, sine) = pole(mode.hz, nepers, rate);
            // Peak gain of an undriven phasor's real half is `1 / (2 (1 - radius))`.
            let radius = cosine.hypot(sine);
            let gain = mode.gain * 2.0 * (1.0 - radius);
            self.cosine[group][lane] = cosine;
            self.sine[group][lane] = sine;
            self.gain[group][lane] = gain;
            self.leaning[group][lane] = gain * mode.lean;
        }
        self.groups = groups;
        self.count = modes.len();
        self.direct = direct;
        self.spec = Some(spec);
        self.scale = scale;
        self.rate = rate;
        self.average = average;
        self.laid_direct = direct.gain;
        self.laid = modes;
        self.laid_scale = scale;
        self.floor_pole = (-TAU * (spec.floor_hz * scale).min(rate * 0.2) / rate).exp();
        self.has_ceiling = spec.ceiling_hz > 0.0;
        self.ceiling_coeff = if self.has_ceiling {
            BiquadCoefficients::lowpass(
                f64::from(rate),
                (spec.ceiling_hz * scale).min(rate * 0.45),
                std::f32::consts::FRAC_1_SQRT_2,
            )
        } else {
            BiquadCoefficients::identity()
        };
        for filter in &mut self.ceiling {
            filter.set_coefficients(self.ceiling_coeff);
        }
        self.dry_gain = 1.0;
        self.conductance = conductance_grid(&self.laid, limit);
        self.reset();
    }

    /// How readily the bridge takes energy at `hz`, against what it takes on average around
    /// there: above one on a mode of the body, below it between modes.
    ///
    /// The bridge drains a partial through the real half of its mobility, which is made of the
    /// same crowd of modes that radiates it. Where those modes stand apart — a few hertz wide
    /// and tens of hertz from each other, as a board's low modes are — one partial falls on a
    /// mode and dies quickly while its neighbour falls between two and rings on, and the
    /// strings of a unison lock together on the one and beat on the other. Higher up the modes
    /// overlap and the ratio stays near one. The trend is left to whoever calls this, which is
    /// why it is a ratio. Looks up a table, so it may be asked for on the audio thread.
    pub(crate) fn conductance(&self, hz: f32) -> f32 {
        let moved = self.scale / self.laid_scale.max(1.0e-6);
        let at = (hz / moved / CONDUCTANCE_FROM).max(1.0e-6).log2() * CONDUCTANCE_STEPS;
        if at.is_nan() || at < 0.0 {
            return 1.0;
        }
        let index = at as usize;
        let frac = at - index as f32;
        match (self.conductance.get(index), self.conductance.get(index + 1)) {
            (Some(a), Some(b)) => a + (b - a) * frac,
            _ => 1.0,
        }
    }

    /// Modes laid out.
    pub(crate) fn len(&self) -> usize {
        self.count
    }

    /// Moves every mode by `factor` from where [`Radiator::prepare`] laid it, without laying the
    /// body out again: a box made bigger or smaller. Allocates nothing, so it may be asked for on
    /// the audio thread; what is ringing keeps ringing, at its new pitch.
    ///
    /// Each mode keeps its quality factor, so its width in semitones and its peak are unchanged,
    /// and the crowd keeps its density on a logarithmic axis — which is why the body's average
    /// stays where `prepare` put it. A mode moved above the highest frequency a body is laid out
    /// for falls silent, and one moved back below it sounds again.
    pub(crate) fn rescale(&mut self, factor: f32) {
        let Some(spec) = self.spec else {
            return;
        };
        let factor = if factor.is_finite() {
            factor.clamp(0.05, 20.0)
        } else {
            1.0
        };
        let scale = self.laid_scale * factor;
        let rate = self.rate;
        let limit = (rate * 0.45).min(20_000.0);
        for (index, mode) in self.laid.iter().enumerate() {
            let (group, lane) = (index / LANES, index % LANES);
            let hz = mode.hz * factor;
            let (cosine, sine, gain) = if hz < limit {
                let nepers = std::f32::consts::PI * hz / mode.q;
                let (cosine, sine) = pole(hz, nepers, rate);
                let radius = cosine.hypot(sine);
                (cosine, sine, mode.gain * 2.0 * (1.0 - radius))
            } else {
                (0.0, 0.0, 0.0)
            };
            if let (Some(c), Some(s), Some(g), Some(l)) = (
                self.cosine.get_mut(group),
                self.sine.get_mut(group),
                self.gain.get_mut(group),
                self.leaning.get_mut(group),
            ) {
                c[lane] = cosine;
                s[lane] = sine;
                g[lane] = gain;
                l[lane] = gain * mode.lean;
            }
        }
        let mut direct = Direct::of(spec, scale, rate);
        direct.gain = self.laid_direct;
        self.direct = direct;
        self.scale = scale;
        self.floor_pole = (-TAU * (spec.floor_hz * scale).min(rate * 0.2) / rate).exp();
        self.has_ceiling = spec.ceiling_hz > 0.0;
        self.ceiling_coeff = if self.has_ceiling {
            BiquadCoefficients::lowpass(
                f64::from(rate),
                (spec.ceiling_hz * scale).min(rate * 0.45),
                std::f32::consts::FRAC_1_SQRT_2,
            )
        } else {
            BiquadCoefficients::identity()
        };
        for filter in &mut self.ceiling {
            filter.set_coefficients(self.ceiling_coeff);
        }
    }

    /// Centre frequency of mode `index` as the body now stands, or zero past the last.
    pub(crate) fn mode_hz(&self, index: usize) -> f32 {
        self.laid.get(index).map_or(0.0, |mode| {
            mode.hz * self.scale / self.laid_scale.max(1.0e-6)
        })
    }

    /// The body's level at `hz` in decibels, its floor included, relative to its average: the
    /// curve a display draws of what the body does to a signal.
    pub(crate) fn response_db(&self, hz: f32) -> f32 {
        if self.spec.is_none()
            || hz.partial_cmp(&0.0) != Some(std::cmp::Ordering::Greater)
            || hz >= self.rate * 0.5
        {
            return -60.0;
        }
        let omega = f64::from(TAU) * f64::from(hz) / f64::from(self.rate);
        let (sin_w, cos_w) = omega.sin_cos();
        // Each floor stage is `1 - (1 - p) / (1 - p e^{-jω})`, a one-pole high-pass.
        let pole = f64::from(self.floor_pole);
        let (den_re, den_im) = (1.0 - pole * cos_w, pole * sin_w);
        let norm = den_re * den_re + den_im * den_im;
        let (low_re, low_im) = ((1.0 - pole) * den_re / norm, -(1.0 - pole) * den_im / norm);
        let floor = (1.0 - low_re).powi(2) + low_im * low_im;
        let power = self.power_at(hz) * floor * floor;
        let ceiling_db = if self.has_ceiling {
            self.ceiling_coeff.magnitude_db(hz, f64::from(self.rate))
        } else {
            0.0
        };
        (10.0 * power.max(1.0e-12).log10()) as f32 + ceiling_db
    }

    /// How much louder than the notes beside it this body makes a note at `hz`: the level of
    /// the note's first harmonics through the body, against what its tilt alone would make of
    /// them. One is a note the body neither favours nor refuses.
    ///
    /// A body's low resonances are a few semitones wide and a few times as loud as what lies
    /// between them, and a note that sits on one is that much louder than its neighbours.
    /// Every player of such an instrument learns which notes those are and plays them more
    /// gently; this is what they have learned. It walks the modes once and does not allocate,
    /// so it can be asked for a note as it starts.
    pub(crate) fn favour(&self, hz: f32) -> f32 {
        let Some(spec) = self.spec else {
            return 1.0;
        };
        let (mut heard, mut expected) = (0.0_f64, 0.0_f64);
        for harmonic in 1..=6_u32 {
            let at = hz * harmonic as f32;
            if at >= self.rate * 0.45 {
                break;
            }
            // A string's harmonics fall away as their number, and their power as its square.
            let weight = 1.0 / f64::from(harmonic * harmonic);
            let level = f64::from(db(spec.tilt_db(at, self.scale)) / self.average.max(1.0e-9));
            heard += weight * self.power_at(at);
            expected += weight * level * level;
        }
        if heard <= 0.0 || expected <= 0.0 {
            return 1.0;
        }
        ((heard / expected).sqrt() as f32).clamp(0.25, 4.0)
    }

    /// Squared magnitude of the body's response at `hz`, before the floor.
    fn power_at(&self, hz: f32) -> f64 {
        let omega = f64::from(TAU) * f64::from(hz) / f64::from(self.rate);
        let (sin_w, cos_w) = omega.sin_cos();
        let (mut re, mut im) = self.direct.response(hz, self.rate);
        let poles = self
            .cosine
            .iter()
            .zip(self.sine.iter())
            .zip(self.gain.iter());
        for ((cosine, sine), gain) in poles.take(self.groups) {
            for lane in 0..LANES {
                let (c, gain) = (f64::from(cosine[lane]), f64::from(gain[lane]));
                for s in [f64::from(sine[lane]), -f64::from(sine[lane])] {
                    let (den_re, den_im) = (1.0 - (c * cos_w + s * sin_w), c * sin_w - s * cos_w);
                    let norm = den_re * den_re + den_im * den_im;
                    re += 0.5 * gain * den_re / norm;
                    im -= 0.5 * gain * den_im / norm;
                }
            }
        }
        re * re + im * im
    }

    /// Stops the body ringing.
    pub(crate) fn reset(&mut self) {
        for lanes in [
            &mut self.mid_re,
            &mut self.mid_im,
            &mut self.side_re,
            &mut self.side_im,
        ] {
            lanes.fill([0.0; LANES]);
        }
        self.direct_state = [[0.0; 2]; 2];
        self.floor_state = [[0.0; 2]; 2];
        for filter in &mut self.ceiling {
            filter.reset();
        }
        self.idle = [0; 2];
        self.heard = [false; 2];
        self.asleep = [true; 2];
    }

    /// Marks a control tick. A signal left silent for long enough has its modes looked at, and
    /// is put to sleep once they have all died away, so a body nobody is playing costs nothing
    /// and its arithmetic never reaches the denormal range. Counting ticks rather than calls
    /// keeps a render the same whatever block size the host asks for.
    pub(crate) fn tick(&mut self) {
        for index in 0..2 {
            if std::mem::take(&mut self.heard[index]) {
                self.idle[index] = 0;
            } else if !self.asleep[index] {
                self.idle[index] += 1;
                if self.idle[index] >= IDLE_TICKS {
                    self.idle[index] = 0;
                    self.asleep[index] = !self.settle(index == 1);
                }
            }
        }
    }

    /// Passes a block through the body in place.
    ///
    /// `amount` runs from the bare bridge signal at zero to the body alone at one, and `width`
    /// scales how much of each mode's lean reaches the side. Blocks longer than
    /// [`Radiator::BLOCK`] are cut to it; callers render in control ticks far shorter.
    pub(crate) fn process(&mut self, mid: &mut [f32], side: &mut [f32], amount: f32, width: f32) {
        let frames = mid.len().min(side.len()).min(Self::BLOCK);
        let (mut mid_in, mut side_in) = ([0.0_f32; Self::BLOCK], [0.0_f32; Self::BLOCK]);
        mid_in[..frames].copy_from_slice(&mid[..frames]);
        side_in[..frames].copy_from_slice(&side[..frames]);
        for (index, block) in [&mid_in, &side_in].into_iter().enumerate() {
            if block[..frames].iter().any(|sample| *sample != 0.0) {
                self.heard[index] = true;
                self.asleep[index] = false;
            }
        }
        if self.asleep == [true; 2] {
            return;
        }
        let amount = amount.clamp(0.0, 1.0);
        let dry = self.passes(amount);
        let (mid_awake, side_awake) = (!self.asleep[0], !self.asleep[1]);
        for frame in 0..frames {
            let (push_mid, push_side) = (mid_in[frame], side_in[frame]);
            let mut heard_mid = [0.0_f32; LANES];
            let mut heard_side = [0.0_f32; LANES];
            if mid_awake {
                let state = self.mid_re.iter_mut().zip(self.mid_im.iter_mut());
                let poles = self.cosine.iter().zip(self.sine.iter());
                let ears = self.gain.iter().zip(self.leaning.iter());
                for (((re, im), (cosine, sine)), (gain, leaning)) in
                    state.zip(poles).zip(ears).take(self.groups)
                {
                    for lane in 0..LANES {
                        let turned = cosine[lane] * re[lane] - sine[lane] * im[lane] + push_mid;
                        im[lane] = sine[lane] * re[lane] + cosine[lane] * im[lane];
                        re[lane] = turned;
                        heard_mid[lane] += gain[lane] * turned;
                        heard_side[lane] += leaning[lane] * turned;
                    }
                }
            }
            let mut placed = [0.0_f32; LANES];
            if side_awake {
                let state = self.side_re.iter_mut().zip(self.side_im.iter_mut());
                let poles = self.cosine.iter().zip(self.sine.iter());
                for (((re, im), (cosine, sine)), gain) in
                    state.zip(poles).zip(self.gain.iter()).take(self.groups)
                {
                    for lane in 0..LANES {
                        let turned = cosine[lane] * re[lane] - sine[lane] * im[lane] + push_side;
                        im[lane] = sine[lane] * re[lane] + cosine[lane] * im[lane];
                        re[lane] = turned;
                        placed[lane] += gain[lane] * turned;
                    }
                }
            }
            // What the bridge radiates by itself, in its own band.
            let mut direct = [0.0_f32; 2];
            for ((out, push), [top, bottom]) in direct
                .iter_mut()
                .zip([push_mid, push_side])
                .zip(self.direct_state.iter_mut())
            {
                *top = push + self.direct.top * (*top - push);
                *bottom = *top + self.direct.bottom * (*bottom - *top);
                *out = (*top - *bottom) * self.direct.gain;
            }
            let mut body = [
                heard_mid.iter().sum::<f32>() + direct[0],
                placed.iter().sum::<f32>() + direct[1] + width * heard_side.iter().sum::<f32>(),
            ];
            for (signal, stages) in body.iter_mut().zip(self.floor_state.iter_mut()) {
                for low in stages {
                    *low = *signal + self.floor_pole * (*low - *signal);
                    *signal -= *low;
                }
            }
            if self.has_ceiling {
                for (signal, filter) in body.iter_mut().zip(self.ceiling.iter_mut()) {
                    *signal = filter.process_sample(*signal);
                }
            }
            mid[frame] = dry * push_mid + amount * body[0];
            side[frame] = dry * push_side + amount * body[1];
        }
    }

    /// Longest block [`Radiator::process`] takes at once.
    pub(crate) const BLOCK: usize = 64;

    /// How much of the bare bridge signal [`Radiator::process`] passes untouched at `amount`.
    pub(crate) fn passes(&self, amount: f32) -> f32 {
        (1.0 - amount.clamp(0.0, 1.0)) * self.dry_gain
    }

    fn halves(&mut self, side: bool) -> (&mut Vec<Lane>, &mut Vec<Lane>) {
        if side {
            (&mut self.side_re, &mut self.side_im)
        } else {
            (&mut self.mid_re, &mut self.mid_im)
        }
    }

    /// Whether either signal still has modes moving.
    #[cfg(test)]
    fn is_ringing(&self) -> bool {
        self.asleep != [true; 2]
    }

    /// Puts to exact rest the groups that have died away, and says whether any is still moving.
    fn settle(&mut self, side: bool) -> bool {
        let mut ringing = false;
        let (re, im) = self.halves(side);
        for (re, im) in re.iter_mut().zip(im.iter_mut()) {
            let moving: f32 = re.iter().chain(im.iter()).map(|value| value.abs()).sum();
            if moving.is_finite() && moving > 1.0e-12 {
                ringing = true;
            } else {
                *re = [0.0; LANES];
                *im = [0.0; LANES];
            }
        }
        if !ringing {
            self.direct_state[usize::from(side)] = [0.0; 2];
            self.floor_state[usize::from(side)] = [0.0; 2];
            self.ceiling[usize::from(side)].reset();
        }
        ringing
    }

    /// Displacement of the body's first `out.len()` modes, mid signal only, for a display.
    pub(crate) fn observe(&self, out: &mut [f32]) {
        for (index, value) in out.iter_mut().enumerate() {
            let (group, lane) = (index / LANES, index % LANES);
            *value = if index < self.count {
                self.mid_im.get(group).map_or(0.0, |lanes| lanes[lane])
                    * self.gain.get(group).map_or(0.0, |lanes| lanes[lane]).abs()
            } else {
                0.0
            };
        }
    }
}

/// A grand piano's soundboard: no mode a listener could name, and a great many of them.
pub(crate) const SOUNDBOARD: BodySpec = BodySpec {
    signature: &[],
    crowd: Crowd {
        span: (46.0, 5_200.0),
        spacing: (13.0, 48.0),
        q: (20.0, 55.0),
        // A piano's width is its keyboard's; the board adds only a little of its own.
        lean: 0.3,
        seed: 0x0050_1A40,
        variation: 0.0,
    },
    // A board radiates less efficiently at its lowest fundamentals than around a kilohertz,
    // yet a concert grand still carries real bass weight down to C1 — especially at soft
    // touches where upper partials fade out and the fundamental and second partial carry the
    // tone. Above a few kilohertz its ribs divide it into patches too small to move much air.
    tilt: &[
        (32.0, -15.5),
        (55.0, -9.5),
        (95.0, -4.5),
        (150.0, -1.0),
        (260.0, 0.0),
        (450.0, 0.0),
        (1_000.0, 1.0),
        (1_800.0, 0.6),
        (4_000.0, -4.5),
        (8_000.0, -10.5),
    ],
    direct_db: -4.5,
    direct_span: (70.0, 4_500.0),
    floor_hz: 28.0,
    ceiling_hz: 0.0,
    reference: (150.0, 2_500.0),
};

/// A flat-top guitar: the air in the box, the top plate, and the plates' higher modes.
///
/// Its levels are read off a recorded classical guitar: the level of every partial of its
/// notes below 1.5 kHz, less what the bare string gives that partial, with one offset fitted
/// out of each note. Against the level between 150 and 350 Hz that guitar stands about 5 dB
/// lower from 400 Hz to 1.5 kHz, which is why the bridge radiates by itself only up to
/// 500 Hz here and the plates' modes above 350 Hz are as low as they are; and it has no
/// trough between its air resonance and its top plate's, which a narrow air mode would dig.
/// Its lowest two notes are weaker still than this box makes them, by 12 dB at the open
/// sixth string's fundamental.
pub(crate) const GUITAR: BodySpec = BodySpec {
    signature: &[
        Signature {
            hz: 109.0,
            q: 10.0,
            db: 0.0,
            lean: 0.0,
        },
        Signature {
            hz: 204.0,
            q: 22.0,
            db: 8.0,
            lean: 0.0,
        },
        Signature {
            hz: 244.0,
            q: 28.0,
            db: 1.0,
            lean: 0.15,
        },
        Signature {
            hz: 302.0,
            q: 30.0,
            db: -1.0,
            lean: 0.5,
        },
        Signature {
            hz: 392.0,
            q: 32.0,
            db: -2.0,
            lean: -0.3,
        },
        Signature {
            hz: 468.0,
            q: 35.0,
            db: -5.0,
            lean: 0.4,
        },
        Signature {
            hz: 545.0,
            q: 35.0,
            db: -3.0,
            lean: -0.5,
        },
        Signature {
            hz: 610.0,
            q: 38.0,
            db: -5.0,
            lean: 0.3,
        },
    ],
    crowd: Crowd {
        span: (660.0, 6_500.0),
        spacing: (32.0, 78.0),
        q: (38.0, 60.0),
        lean: 0.7,
        seed: 0x6017_A200,
        variation: 0.0,
    },
    tilt: &[
        (70.0, -14.0),
        (95.0, -2.0),
        (180.0, 0.0),
        (400.0, 0.0),
        (800.0, -5.0),
        (1_600.0, -6.0),
        (3_000.0, -6.0),
        (6_000.0, -13.0),
    ],
    direct_db: -5.0,
    direct_span: (170.0, 500.0),
    floor_hz: 100.0,
    ceiling_hz: 0.0,
    reference: (100.0, 3_000.0),
};

/// A violin body: its air mode (A0), the two main wood modes (B1- and B1+), the recessed
/// transition band around 600–1400 Hz, the broad bridge hill from 2 to 5 kHz, and the
/// high-frequency radiation roll-off above it.
///
/// Calibrated against the University of Iowa anechoic violin recordings (training split):
/// radiation drops sharply below A0 so the G string's fundamental does not boom, 550–1300 Hz
/// stays recessed rather than nasal, the bridge hill carries upper presence up to 5 kHz for
/// the E string's upper partials, and modes above 1 kHz vary widely in radiation gain so
/// adjacent partials show realistic corpus peaks and troughs.
pub(crate) const VIOLIN: BodySpec = BodySpec {
    signature: &[
        Signature {
            hz: 278.0,
            q: 16.0,
            db: 5.5,
            lean: 0.0,
        },
        Signature {
            hz: 360.0,
            q: 18.0,
            db: 1.5,
            lean: 0.25,
        },
        Signature {
            hz: 456.0,
            q: 22.0,
            db: 7.0,
            lean: -0.2,
        },
        Signature {
            hz: 536.0,
            q: 28.0,
            db: 2.0,
            lean: 0.25,
        },
        Signature {
            hz: 710.0,
            q: 28.0,
            db: -5.5,
            lean: -0.4,
        },
        Signature {
            hz: 845.0,
            q: 28.0,
            db: -2.0,
            lean: 0.45,
        },
        Signature {
            hz: 980.0,
            q: 26.0,
            db: -3.0,
            lean: -0.45,
        },
    ],
    crowd: Crowd {
        span: (1_070.0, 7_800.0),
        spacing: (68.0, 132.0),
        q: (30.0, 44.0),
        lean: 0.75,
        seed: 0x0710_1140,
        variation: 2.0,
    },
    tilt: &[
        (185.0, -11.5),
        (235.0, -4.5),
        (278.0, 2.5),
        (455.0, 2.5),
        (560.0, -4.5),
        (720.0, -3.5),
        (1_050.0, -3.0),
        (1_450.0, -4.0),
        (1_950.0, 0.0),
        (2_500.0, 1.0),
        (3_200.0, 0.5),
        (4_150.0, 2.0),
        (5_400.0, -2.5),
        (7_500.0, -9.0),
        (10_000.0, -16.0),
    ],
    direct_db: -12.5,
    direct_span: (270.0, 2_000.0),
    floor_hz: 205.0,
    ceiling_hz: 6_400.0,
    reference: (250.0, 4_000.0),
};

/// A viola body: a deeper, darker alto corpus than a scaled-down violin, with strong low-mid
/// warmth from 160 to 450 Hz and a gentler, lower bridge hill.
///
/// Calibrated against the University of Iowa anechoic viola recordings: scaling the violin
/// down by 0.84 left the viola's C and G strings 15–20 dB weak below 300 Hz while boosting
/// 2–4 kHz far past the real instrument.
pub(crate) const VIOLA: BodySpec = BodySpec {
    signature: &[
        Signature {
            hz: 158.0,
            q: 9.0,
            db: 4.5,
            lean: 0.0,
        },
        Signature {
            hz: 232.0,
            q: 11.0,
            db: 5.5,
            lean: 0.15,
        },
        Signature {
            hz: 312.0,
            q: 12.0,
            db: 4.5,
            lean: -0.2,
        },
        Signature {
            hz: 412.0,
            q: 13.0,
            db: 4.5,
            lean: 0.25,
        },
        Signature {
            hz: 525.0,
            q: 16.0,
            db: 1.5,
            lean: -0.35,
        },
        Signature {
            hz: 660.0,
            q: 20.0,
            db: -1.0,
            lean: 0.4,
        },
        Signature {
            hz: 840.0,
            q: 22.0,
            db: 0.0,
            lean: -0.4,
        },
    ],
    crowd: Crowd {
        span: (940.0, 5_600.0),
        spacing: (48.0, 96.0),
        q: (20.0, 32.0),
        lean: 0.7,
        seed: 0x0710_A410,
        variation: 1.6,
    },
    tilt: &[
        (110.0, -5.0),
        (150.0, 2.5),
        (250.0, 4.0),
        (400.0, 2.5),
        (600.0, -1.0),
        (1_000.0, 0.5),
        (1_550.0, -4.5),
        (2_200.0, -8.5),
        (3_500.0, -10.5),
        (5_500.0, -14.0),
        (8_000.0, -20.0),
    ],
    direct_db: -9.5,
    direct_span: (160.0, 1_500.0),
    floor_hz: 115.0,
    ceiling_hz: 3_600.0,
    reference: (140.0, 950.0),
};

/// A cello body: deep air and plate warmth around 100–200 Hz, recessed 900–1800 Hz midrange so
/// low notes sound woody rather than reedy, and a restrained bridge hill near 2.2 kHz.
pub(crate) const CELLO: BodySpec = BodySpec {
    signature: &[
        Signature {
            hz: 96.0,
            q: 11.0,
            db: 4.5,
            lean: 0.0,
        },
        Signature {
            hz: 136.0,
            q: 16.0,
            db: 6.5,
            lean: 0.2,
        },
        Signature {
            hz: 178.0,
            q: 18.0,
            db: 8.0,
            lean: -0.2,
        },
        Signature {
            hz: 245.0,
            q: 20.0,
            db: 2.5,
            lean: 0.25,
        },
        Signature {
            hz: 345.0,
            q: 22.0,
            db: 5.5,
            lean: -0.35,
        },
        Signature {
            hz: 470.0,
            q: 24.0,
            db: 0.5,
            lean: 0.4,
        },
    ],
    crowd: Crowd {
        span: (540.0, 4_600.0),
        spacing: (30.0, 76.0),
        q: (20.0, 30.0),
        lean: 0.65,
        seed: 0xCE11_0B0D,
        variation: 1.6,
    },
    tilt: &[
        (65.0, -14.0),
        (95.0, 1.5),
        (165.0, 5.5),
        (250.0, 1.0),
        (360.0, 3.5),
        (650.0, 0.5),
        (1_100.0, -2.5),
        (1_650.0, -3.5),
        (2_200.0, 0.5),
        (3_200.0, -7.0),
        (5_000.0, -14.0),
        (7_000.0, -20.0),
    ],
    direct_db: -12.0,
    direct_span: (100.0, 900.0),
    floor_hz: 66.0,
    ceiling_hz: 3_800.0,
    reference: (95.0, 1_800.0),
};

/// A contrabass / upright bass body: broad low-Q Helmholtz and top-plate warmth from 85 to
/// 200 Hz, a recessed 700–900 Hz region, and smooth high-frequency roll-off.
pub(crate) const CONTRABASS: BodySpec = BodySpec {
    signature: &[
        Signature {
            hz: 60.0,
            q: 9.0,
            db: 4.5,
            lean: 0.0,
        },
        Signature {
            hz: 92.0,
            q: 12.0,
            db: 9.0,
            lean: 0.15,
        },
        Signature {
            hz: 128.0,
            q: 14.0,
            db: 7.0,
            lean: -0.2,
        },
        Signature {
            hz: 180.0,
            q: 16.0,
            db: 6.5,
            lean: 0.25,
        },
        Signature {
            hz: 265.0,
            q: 18.0,
            db: 0.5,
            lean: -0.3,
        },
    ],
    crowd: Crowd {
        span: (310.0, 2_800.0),
        spacing: (22.0, 60.0),
        q: (15.0, 24.0),
        lean: 0.55,
        seed: 0xBA55_B0D7,
        variation: 1.4,
    },
    tilt: &[
        (42.0, -14.0),
        (58.0, 0.0),
        (95.0, 8.0),
        (175.0, 6.0),
        (300.0, -1.0),
        (520.0, 0.5),
        (780.0, -5.0),
        (1_150.0, 1.0),
        (2_200.0, -7.0),
        (4_000.0, -16.0),
        (6_000.0, -24.0),
    ],
    direct_db: -11.0,
    direct_span: (65.0, 600.0),
    floor_hz: 45.0,
    ceiling_hz: 2_600.0,
    reference: (60.0, 1_000.0),
};

/// A hammered dulcimer's shallow trapezoid: a small box, and a bright one.
pub(crate) const DULCIMER: BodySpec = BodySpec {
    signature: &[
        Signature {
            hz: 155.0,
            q: 12.0,
            db: 4.0,
            lean: 0.0,
        },
        Signature {
            hz: 240.0,
            q: 20.0,
            db: 3.0,
            lean: 0.2,
        },
        Signature {
            hz: 330.0,
            q: 25.0,
            db: 1.0,
            lean: -0.3,
        },
    ],
    crowd: Crowd {
        span: (400.0, 7_000.0),
        spacing: (36.0, 88.0),
        q: (30.0, 50.0),
        lean: 0.7,
        seed: 0x0D01_C1AE,
        variation: 0.0,
    },
    tilt: &[
        (100.0, -12.0),
        (150.0, 0.0),
        (2_500.0, 0.0),
        (5_000.0, -4.0),
        (8_000.0, -10.0),
    ],
    direct_db: -3.0,
    direct_span: (160.0, 5_000.0),
    floor_hz: 130.0,
    ceiling_hz: 0.0,
    reference: (150.0, 4_000.0),
};

/// A thirteen-string koto: a hundred and eighty centimetres of paulownia hollowed into a long
/// arch. The air in it and the bending of the board along its length are low and well apart,
/// and paulownia is light and loses little, so its many upper modes carry a pick's edge out to
/// nearly five kilohertz.
///
/// The frequencies are chosen for a body of that size, not measured on one.
pub(crate) const KOTO: BodySpec = BodySpec {
    signature: &[
        Signature {
            hz: 96.0,
            q: 9.0,
            db: 2.0,
            lean: 0.0,
        },
        Signature {
            hz: 182.0,
            q: 13.0,
            db: 4.0,
            lean: 0.1,
        },
        Signature {
            hz: 315.0,
            q: 15.0,
            db: 3.0,
            lean: -0.2,
        },
        Signature {
            hz: 520.0,
            q: 18.0,
            db: 1.5,
            lean: 0.25,
        },
    ],
    crowd: Crowd {
        span: (640.0, 6_200.0),
        spacing: (38.0, 96.0),
        q: (26.0, 40.0),
        lean: 0.6,
        seed: 0x0C07_0013,
        variation: 0.8,
    },
    tilt: &[
        (60.0, -14.0),
        (92.0, -1.0),
        (190.0, 0.5),
        (520.0, 0.0),
        (1_200.0, -1.0),
        (2_600.0, 0.5),
        (4_800.0, -2.0),
        (7_000.0, -12.0),
        (10_000.0, -20.0),
    ],
    direct_db: -6.0,
    direct_span: (150.0, 3_200.0),
    floor_hz: 78.0,
    ceiling_hz: 7_500.0,
    reference: (120.0, 4_000.0),
};

/// A shamisen's *dou*: a square frame with skin stretched over both faces.
///
/// It is a drum that a string happens to stand on. The skin's modes are few, broad and spread
/// far apart, because a light membrane hands its energy to the air at once, and there is no
/// wooden plate to fill in between them; that is the bark of it.
pub(crate) const SHAMISEN: BodySpec = BodySpec {
    signature: &[
        Signature {
            hz: 215.0,
            q: 7.0,
            db: 3.0,
            lean: 0.0,
        },
        Signature {
            hz: 375.0,
            q: 9.0,
            db: 5.0,
            lean: 0.1,
        },
        Signature {
            hz: 590.0,
            q: 10.0,
            db: 5.0,
            lean: -0.15,
        },
        Signature {
            hz: 1_180.0,
            q: 8.0,
            db: 4.0,
            lean: 0.2,
        },
        Signature {
            hz: 2_150.0,
            q: 7.0,
            db: 3.0,
            lean: -0.25,
        },
    ],
    crowd: Crowd {
        span: (2_600.0, 7_000.0),
        spacing: (210.0, 420.0),
        q: (9.0, 13.0),
        lean: 0.45,
        seed: 0x05A3_15E2,
        variation: 0.6,
    },
    tilt: &[
        (110.0, -14.0),
        (210.0, 0.0),
        (600.0, 0.5),
        (2_200.0, 0.0),
        (4_200.0, -2.0),
        (6_500.0, -9.0),
        (10_000.0, -20.0),
    ],
    direct_db: -8.0,
    direct_span: (240.0, 3_600.0),
    floor_hz: 150.0,
    ceiling_hz: 7_800.0,
    reference: (200.0, 3_500.0),
};

/// A ukulele: a koa or mahogany box so small that its air resonates where a guitar's top plate
/// does, warm through the middle and with little to say above three or four kilohertz.
pub(crate) const UKULELE: BodySpec = BodySpec {
    signature: &[
        Signature {
            hz: 178.0,
            q: 11.0,
            db: 3.0,
            lean: 0.0,
        },
        Signature {
            hz: 345.0,
            q: 14.0,
            db: 5.0,
            lean: 0.1,
        },
        Signature {
            hz: 480.0,
            q: 18.0,
            db: 1.0,
            lean: -0.3,
        },
        Signature {
            hz: 620.0,
            q: 20.0,
            db: 0.5,
            lean: 0.3,
        },
    ],
    crowd: Crowd {
        span: (720.0, 5_200.0),
        spacing: (55.0, 130.0),
        q: (24.0, 34.0),
        lean: 0.6,
        seed: 0x0A1A_0808,
        variation: 0.6,
    },
    tilt: &[
        (110.0, -14.0),
        (175.0, -1.0),
        (350.0, 1.0),
        (700.0, 0.0),
        (1_500.0, -2.0),
        (3_600.0, -3.5),
        (6_500.0, -11.0),
    ],
    direct_db: -6.0,
    direct_span: (240.0, 2_800.0),
    floor_hz: 140.0,
    ceiling_hz: 5_600.0,
    reference: (170.0, 2_500.0),
};

/// A sitar: a *tumba*, the gourd, closed by the *tabli*, a thin arched plate of teak, on a
/// long hollow neck.
///
/// The gourd's air and the plate's first two bends are low and well apart. The plate is small,
/// hard and lightly barred, so its upper modes go on carrying what the *jawari* makes of the
/// string to seven kilohertz, an octave past where a guitar's top has stopped.
///
/// The frequencies are chosen for a body of that size, not measured on one.
pub(crate) const SITAR: BodySpec = BodySpec {
    signature: &[
        Signature {
            hz: 104.0,
            q: 10.0,
            db: 1.5,
            lean: 0.0,
        },
        Signature {
            hz: 196.0,
            q: 13.0,
            db: 4.0,
            lean: 0.1,
        },
        Signature {
            hz: 338.0,
            q: 15.0,
            db: 3.0,
            lean: -0.2,
        },
        Signature {
            hz: 545.0,
            q: 18.0,
            db: 2.0,
            lean: 0.25,
        },
    ],
    crowd: Crowd {
        span: (660.0, 8_800.0),
        spacing: (44.0, 125.0),
        q: (24.0, 38.0),
        lean: 0.6,
        seed: 0x0517_A213,
        variation: 0.8,
    },
    tilt: &[
        (60.0, -14.0),
        (100.0, -1.0),
        (200.0, 0.5),
        (550.0, 0.0),
        (1_200.0, -1.0),
        (2_600.0, 1.0),
        (5_000.0, 0.5),
        (7_200.0, -4.0),
        (11_000.0, -18.0),
    ],
    direct_db: -6.0,
    direct_span: (150.0, 5_200.0),
    floor_hz: 80.0,
    ceiling_hz: 9_600.0,
    reference: (120.0, 4_000.0),
};

/// A five-string banjo: a head of Mylar or calfskin stretched over a maple rim, with the air of
/// the pot behind it.
///
/// The bridge stands on the head and on nothing else. A circular membrane's modes are not a
/// plate's and not harmonic: they lie at the zeros of the Bessel functions, 1, 1.594, 2.136,
/// 2.296, 2.653 and 2.918 times the first, and because a membrane weighs next to nothing each
/// of them is broad and loses what it is given to the air at once. Under them breathes the pot;
/// over them the rim and the bridge itself ring between one and three kilohertz, which is
/// the bark.
pub(crate) const BANJO: BodySpec = BodySpec {
    signature: &[
        // The head, from its (0,1) mode up.
        Signature {
            hz: 245.0,
            q: 8.0,
            db: 4.0,
            lean: 0.0,
        },
        Signature {
            hz: 245.0 * 1.594,
            q: 9.0,
            db: 4.5,
            lean: 0.15,
        },
        Signature {
            hz: 245.0 * 2.136,
            q: 10.0,
            db: 3.0,
            lean: -0.15,
        },
        Signature {
            hz: 245.0 * 2.296,
            q: 10.0,
            db: 3.5,
            lean: 0.1,
        },
        Signature {
            hz: 245.0 * 2.653,
            q: 11.0,
            db: 2.5,
            lean: -0.2,
        },
        Signature {
            hz: 245.0 * 2.918,
            q: 11.0,
            db: 2.5,
            lean: 0.2,
        },
        // The air of the pot, breathing through the ring behind the head.
        Signature {
            hz: 172.0,
            q: 7.0,
            db: -2.0,
            lean: 0.0,
        },
        // The maple rim.
        Signature {
            hz: 1_120.0,
            q: 12.0,
            db: 3.5,
            lean: 0.2,
        },
        Signature {
            hz: 1_760.0,
            q: 11.0,
            db: 3.5,
            lean: -0.25,
        },
    ],
    crowd: Crowd {
        span: (2_050.0, 8_200.0),
        spacing: (170.0, 380.0),
        q: (10.0, 14.0),
        lean: 0.45,
        seed: 0x0BA4_7005,
        variation: 0.6,
    },
    tilt: &[
        (120.0, -15.0),
        (240.0, -2.0),
        (700.0, 0.5),
        (1_200.0, 2.5),
        (3_000.0, 4.0),
        (4_200.0, 1.0),
        (6_500.0, -8.0),
        (10_000.0, -20.0),
    ],
    direct_db: -8.0,
    direct_span: (240.0, 4_200.0),
    floor_hz: 170.0,
    ceiling_hz: 8_400.0,
    reference: (200.0, 3_800.0),
};

/// An oud: a deep bowl of thin walnut ribs, shaped like half a pear, under a belly of cedar or
/// spruce two millimetres thick with a carved rose for the air to pass.
///
/// So much air behind so light a belly puts its lowest resonance under a hundred hertz, as low as
/// a guitar's with a box half as deep again; the belly answers warmly up to half a kilohertz,
/// and with gut or nylon to drive it there is little above three.
pub(crate) const OUD: BodySpec = BodySpec {
    signature: &[
        Signature {
            hz: 96.0,
            q: 9.0,
            db: 3.5,
            lean: 0.0,
        },
        Signature {
            hz: 205.0,
            q: 13.0,
            db: 4.0,
            lean: 0.1,
        },
        Signature {
            hz: 390.0,
            q: 15.0,
            db: 3.0,
            lean: -0.2,
        },
        Signature {
            hz: 575.0,
            q: 18.0,
            db: 1.0,
            lean: 0.25,
        },
    ],
    crowd: Crowd {
        span: (680.0, 5_600.0),
        spacing: (42.0, 115.0),
        q: (22.0, 32.0),
        lean: 0.6,
        seed: 0x000D_0096,
        variation: 0.7,
    },
    tilt: &[
        (55.0, -13.0),
        (94.0, 0.0),
        (205.0, 1.5),
        (400.0, 1.0),
        (900.0, -1.0),
        (2_000.0, -3.0),
        (3_600.0, -8.0),
        (6_000.0, -17.0),
    ],
    direct_db: -6.0,
    direct_span: (160.0, 2_200.0),
    floor_hz: 66.0,
    ceiling_hz: 4_300.0,
    reference: (100.0, 2_600.0),
};

/// An erhu's *qintong*: a hexagonal tube of hardwood a hand long, python skin stretched over
/// its front, its back open.
///
/// The bridge stands on the skin, not on wood. A skin nine centimetres across hands what it is
/// given to the air at once, so its modes — the membrane's (0,1), (1,1), (2,1) and (0,2), the
/// air inside lowering the first of them — are broad, few and far apart, and behind them the
/// tube is a quarter-wave resonator on the air the skin closes it with. Nothing radiates under
/// the skin's first mode, which is why an erhu's low notes are heard by their harmonics, and
/// together the two put a formant between 900 Hz and 3 kHz where a violin's body is recessed:
/// the nasal, sung quality of the instrument.
pub(crate) const ERHU: BodySpec = BodySpec {
    signature: &[
        // The skin's (0,1), lowered by the air it has to move.
        Signature {
            hz: 430.0,
            q: 7.0,
            db: 2.5,
            lean: 0.0,
        },
        // The tube's own quarter wave.
        Signature {
            hz: 770.0,
            q: 8.0,
            db: 4.5,
            lean: 0.05,
        },
        // (1,1).
        Signature {
            hz: 905.0,
            q: 11.0,
            db: 5.0,
            lean: -0.2,
        },
        // (2,1) and (0,2), a semitone apart.
        Signature {
            hz: 1_205.0,
            q: 12.0,
            db: 5.5,
            lean: 0.3,
        },
        Signature {
            hz: 1_300.0,
            q: 10.0,
            db: 4.0,
            lean: -0.1,
        },
        Signature {
            hz: 1_520.0,
            q: 12.0,
            db: 3.0,
            lean: 0.35,
        },
        Signature {
            hz: 1_980.0,
            q: 11.0,
            db: 3.5,
            lean: -0.35,
        },
        Signature {
            hz: 2_480.0,
            q: 10.0,
            db: 5.0,
            lean: 0.3,
        },
        Signature {
            hz: 2_900.0,
            q: 9.0,
            db: 4.0,
            lean: -0.3,
        },
    ],
    crowd: Crowd {
        span: (3_250.0, 7_500.0),
        spacing: (260.0, 480.0),
        q: (9.0, 13.0),
        lean: 0.5,
        seed: 0x0E2B_5C1A,
        variation: 0.8,
    },
    tilt: &[
        (190.0, -15.0),
        (290.0, -8.0),
        (430.0, -2.0),
        (700.0, 1.5),
        (900.0, 3.5),
        (1_300.0, 4.0),
        (2_000.0, 2.5),
        (2_800.0, 3.5),
        (3_600.0, -1.0),
        (5_000.0, -7.0),
        (7_000.0, -14.0),
        (10_000.0, -24.0),
    ],
    direct_db: -9.0,
    direct_span: (400.0, 3_200.0),
    floor_hz: 250.0,
    ceiling_hz: 6_800.0,
    reference: (400.0, 3_500.0),
};

/// A morin khuur's box: a trapezoid of spruce and birch two hands deep, with sound holes in
/// its top.
///
/// Larger than a violin and shallower than a cello for its size, so its air sounds near 160 Hz
/// and its plates fill the octaves above with wood rather than with a bridge hill: warm from
/// 160 Hz to 1.8 kHz and falling away steadily after.
pub(crate) const MORIN_KHUUR: BodySpec = BodySpec {
    signature: &[
        Signature {
            hz: 162.0,
            q: 10.0,
            db: 4.5,
            lean: 0.0,
        },
        Signature {
            hz: 246.0,
            q: 13.0,
            db: 5.0,
            lean: 0.15,
        },
        Signature {
            hz: 330.0,
            q: 15.0,
            db: 3.5,
            lean: -0.2,
        },
        Signature {
            hz: 428.0,
            q: 17.0,
            db: 4.0,
            lean: 0.25,
        },
        Signature {
            hz: 560.0,
            q: 19.0,
            db: 2.0,
            lean: -0.3,
        },
        Signature {
            hz: 705.0,
            q: 20.0,
            db: 1.0,
            lean: 0.35,
        },
        Signature {
            hz: 880.0,
            q: 22.0,
            db: 1.5,
            lean: -0.4,
        },
    ],
    crowd: Crowd {
        span: (1_000.0, 5_400.0),
        spacing: (58.0, 118.0),
        q: (22.0, 32.0),
        lean: 0.65,
        seed: 0x30B1_4C02,
        variation: 1.2,
    },
    tilt: &[
        (80.0, -13.0),
        (115.0, -5.0),
        (160.0, 1.0),
        (250.0, 3.5),
        (420.0, 3.0),
        (700.0, 1.5),
        (1_100.0, 0.0),
        (1_800.0, -2.5),
        (2_600.0, -6.5),
        (4_000.0, -11.5),
        (6_000.0, -18.0),
        (9_000.0, -26.0),
    ],
    direct_db: -8.0,
    direct_span: (170.0, 1_600.0),
    floor_hz: 92.0,
    ceiling_hz: 4_200.0,
    reference: (150.0, 1_800.0),
};

/// A hurdy-gurdy's body: a vaulted back of staves like a lute's under a flat top that carries
/// the wheel, the keybox and both bridges.
///
/// The bowl's air sounds low and the top is small and heavily loaded, so the plate modes are
/// spread through the middle, where the instrument's boxy, reedy colour lies, and it stays
/// bright to five kilohertz: the band the buzzing bridge is heard in.
pub(crate) const HURDY_GURDY: BodySpec = BodySpec {
    signature: &[
        Signature {
            hz: 138.0,
            q: 9.0,
            db: 3.0,
            lean: 0.0,
        },
        Signature {
            hz: 222.0,
            q: 13.0,
            db: 4.0,
            lean: 0.1,
        },
        Signature {
            hz: 305.0,
            q: 15.0,
            db: 2.0,
            lean: -0.2,
        },
        Signature {
            hz: 392.0,
            q: 16.0,
            db: 3.5,
            lean: 0.25,
        },
        Signature {
            hz: 520.0,
            q: 18.0,
            db: 3.0,
            lean: -0.3,
        },
        Signature {
            hz: 655.0,
            q: 18.0,
            db: 1.5,
            lean: 0.35,
        },
        Signature {
            hz: 810.0,
            q: 20.0,
            db: 3.0,
            lean: -0.4,
        },
    ],
    crowd: Crowd {
        span: (920.0, 7_200.0),
        spacing: (64.0, 150.0),
        q: (20.0, 30.0),
        lean: 0.6,
        seed: 0x6D1E_77A5,
        variation: 1.0,
    },
    tilt: &[
        (95.0, -14.0),
        (138.0, -2.0),
        (220.0, 1.5),
        (400.0, 2.0),
        (800.0, 3.0),
        (1_500.0, 2.5),
        (2_500.0, 1.5),
        (3_800.0, 0.0),
        (5_200.0, -5.0),
        (7_500.0, -13.0),
        (10_000.0, -22.0),
    ],
    direct_db: -8.0,
    direct_span: (200.0, 3_000.0),
    floor_hz: 108.0,
    ceiling_hz: 7_000.0,
    reference: (150.0, 4_000.0),
};

/// A harpsichord's soundboard: three millimetres of spruce, a third of a piano's, over a closed
/// case with a rose cut in it.
///
/// So light a board answers a wire at once and lets it go as quickly: its modes are broad, the
/// air in the case is heard under the lowest of them, and they stay close together and strong
/// up to where a quill's edge is, well past where a piano's ribs have divided it.
///
/// The frequencies are chosen for a board of that size, not measured on one.
pub(crate) const HARPSICHORD: BodySpec = BodySpec {
    signature: &[
        Signature {
            hz: 86.0,
            q: 7.0,
            db: 0.5,
            lean: 0.0,
        },
        Signature {
            hz: 142.0,
            q: 9.0,
            db: 2.0,
            lean: 0.0,
        },
        Signature {
            hz: 214.0,
            q: 10.0,
            db: 1.5,
            lean: 0.1,
        },
        Signature {
            hz: 305.0,
            q: 12.0,
            db: 1.0,
            lean: -0.15,
        },
    ],
    crowd: Crowd {
        span: (380.0, 9_000.0),
        spacing: (32.0, 105.0),
        q: (18.0, 32.0),
        lean: 0.5,
        seed: 0x0C1A_7EC1,
        variation: 0.6,
    },
    tilt: &[
        (45.0, -14.0),
        (80.0, -3.0),
        (150.0, -1.5),
        (900.0, 0.0),
        (2_600.0, 3.5),
        (5_000.0, 3.0),
        (8_000.0, -2.5),
        (12_000.0, -13.0),
    ],
    direct_db: -5.0,
    direct_span: (130.0, 6_000.0),
    floor_hz: 55.0,
    ceiling_hz: 11_000.0,
    reference: (110.0, 5_000.0),
};

/// An open-backed guitar speaker cabinet: the cone on the air in the box, the box's panels,
/// and the cone breaking up at the top before it stops moving air at all.
///
/// Not an instrument's body — nothing in the physical instruments is mounted on one — but the
/// same kind of thing, and what the body effect offers for an electric part. Its modes are far
/// broader than wood's: paper and a loosely sealed box lose energy quickly, which is why a
/// cabinet colours a note without being heard to ring after it.
pub(crate) const CABINET: BodySpec = BodySpec {
    signature: &[
        Signature {
            hz: 95.0,
            q: 5.0,
            db: 4.0,
            lean: 0.0,
        },
        Signature {
            hz: 190.0,
            q: 9.0,
            db: 1.0,
            lean: 0.1,
        },
        Signature {
            hz: 330.0,
            q: 12.0,
            db: -2.0,
            lean: 0.3,
        },
        Signature {
            hz: 520.0,
            q: 12.0,
            db: 1.0,
            lean: -0.3,
        },
        Signature {
            hz: 1_450.0,
            q: 6.0,
            db: 3.0,
            lean: 0.2,
        },
        Signature {
            hz: 2_600.0,
            q: 5.0,
            db: 4.0,
            lean: -0.4,
        },
    ],
    crowd: Crowd {
        span: (700.0, 5_000.0),
        spacing: (60.0, 180.0),
        q: (10.0, 16.0),
        lean: 0.5,
        seed: 0x0CAB_1E7A,
        variation: 0.0,
    },
    tilt: &[
        (60.0, -18.0),
        (90.0, -2.0),
        (200.0, 0.0),
        (1_200.0, 0.0),
        (2_800.0, 2.0),
        (4_200.0, -6.0),
        (6_000.0, -20.0),
        (9_000.0, -36.0),
    ],
    // A cone radiates by itself only while it moves as one piece; above a kilohertz or so it
    // is the breakup modes that are heard, and above them nothing much at all.
    direct_db: -20.0,
    direct_span: (120.0, 1_200.0),
    floor_hz: 75.0,
    ceiling_hz: 0.0,
    reference: (100.0, 4_000.0),
};

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::{goertzel, peak, rms};

    fn impulse(body: &mut Radiator, frames: usize, side: f32, width: f32) -> (Vec<f32>, Vec<f32>) {
        let (mut mid_out, mut side_out) = (Vec::new(), Vec::new());
        for start in (0..frames).step_by(Radiator::BLOCK) {
            let mut mid = [0.0; Radiator::BLOCK];
            let mut placed = [0.0; Radiator::BLOCK];
            if start == 0 {
                mid[0] = 1.0;
                placed[0] = side;
            }
            body.tick();
            body.process(&mut mid, &mut placed, 1.0, width);
            mid_out.extend_from_slice(&mid);
            side_out.extend_from_slice(&placed);
        }
        (mid_out, side_out)
    }

    #[test]
    fn a_board_drains_a_low_partial_unevenly_and_a_high_one_alike() {
        let board = prepared(&SOUNDBOARD, 1.0, 48_000.0);
        let spread = |from: f32, to: f32| {
            let values: Vec<f32> = (0..400)
                .map(|step| board.conductance(from * (to / from).powf(step as f32 / 400.0)))
                .collect();
            let (low, high) = values.iter().fold((f32::MAX, 0.0_f32), |(low, high), v| {
                (low.min(*v), high.max(*v))
            });
            let mean = values.iter().sum::<f32>() / values.len() as f32;
            (low, high, mean)
        };
        // Below a hundred hertz the board's modes stand apart: a partial on one is drained
        // several times as fast as the trend, one between two at a fifth of it.
        let (low, high, mean) = spread(50.0, 100.0);
        assert!(high > 3.0 && low < 0.3, "low {low}, high {high}");
        assert!((0.8..1.25).contains(&mean), "mean {mean}");
        // At a few kilohertz they overlap, and every partial is drained about alike.
        let (low, high, _) = spread(3_000.0, 4_000.0);
        assert!(low > 0.5 && high < 1.6, "low {low}, high {high}");
    }

    fn prepared(spec: &'static BodySpec, scale: f32, rate: f32) -> Radiator {
        let mut body = Radiator::default();
        body.prepare(spec, scale, rate);
        body
    }

    #[test]
    fn every_body_is_stable_and_dies_away_at_every_rate() {
        for spec in [
            &SOUNDBOARD,
            &GUITAR,
            &VIOLIN,
            &VIOLA,
            &CELLO,
            &CONTRABASS,
            &DULCIMER,
            &KOTO,
            &HARPSICHORD,
            &SHAMISEN,
            &UKULELE,
            &SITAR,
            &BANJO,
            &OUD,
            &ERHU,
            &MORIN_KHUUR,
            &HURDY_GURDY,
            &CABINET,
        ] {
            for rate in [8_000.0, 44_100.0, 48_000.0, 96_000.0, 192_000.0] {
                for scale in [1.0, 0.23] {
                    let mut body = prepared(spec, scale, rate);
                    let (mid, side) = impulse(&mut body, rate as usize * 2, 0.0, 1.0);
                    assert!(mid.iter().chain(&side).all(|sample| sample.is_finite()));
                    assert!(peak(&mid) < 4.0, "peak {}", peak(&mid));
                    let tail = &mid[(rate * 1.9) as usize..];
                    assert!(peak(tail) < 1.0e-4, "still ringing at {}", peak(tail));
                }
            }
        }
    }

    #[test]
    fn a_guitar_rings_on_its_air_and_top_plate_and_is_weak_between_and_below() {
        let mut body = prepared(&GUITAR, 1.0, 48_000.0);
        let (mid, _) = impulse(&mut body, 48_000, 0.0, 0.0);
        let at = |hz: f64| goertzel(&mid, 48_000.0, hz);
        // The air resonance is a broad one, and stands over what lies either side of it.
        assert!(
            at(109.0) > at(140.0) * 2.0,
            "air {} vs {}",
            at(109.0),
            at(140.0)
        );
        assert!(at(109.0) > at(82.0) * 2.5, "{} vs {}", at(109.0), at(82.0));
        assert!(at(204.0) > at(150.0) * 2.5);
        assert!(
            at(109.0) > at(50.0) * 8.0,
            "nothing radiates below the air mode"
        );
        // From 400 Hz to 1.5 kHz the box is quieter than from 150 to 350 Hz, and not silent.
        let level = |from: f64, to: f64| -> f64 {
            let steps = 24;
            let power: f64 = (0..steps)
                .map(|step| {
                    at(from * (to / from).powf((f64::from(step) + 0.5) / f64::from(steps))).powi(2)
                })
                .sum();
            (power / f64::from(steps)).sqrt()
        };
        let (low, middle) = (level(150.0, 350.0), level(400.0, 1_500.0));
        assert!(
            middle < low * 0.75 && middle > low * 0.3,
            "150 to 350 Hz {low}, 400 Hz to 1.5 kHz {middle}"
        );
        // The knock of the box: a tap rings for a good part of a second, low.
        let late = &mid[4_800..9_600];
        assert!(rms(late) > 1.0e-5);
        assert!(goertzel(late, 48_000.0, 204.0) > goertzel(late, 48_000.0, 2_000.0) * 5.0);
    }

    #[test]
    fn the_crowd_follows_the_tilt_on_average_whatever_its_density() {
        for (spec, scale) in [(&SOUNDBOARD, 1.0), (&VIOLIN, 1.0), (&VIOLIN, 0.375)] {
            let mut body = prepared(spec, scale, 48_000.0);
            let (mid, _) = impulse(&mut body, 96_000, 0.0, 0.0);
            // Third-octave power against the tilt, at centres inside the crowd.
            for centre in [1_500.0_f32, 2_500.0, 4_000.0] {
                let centre = centre * scale.max(0.5);
                let mut power = 0.0;
                const BINS: usize = 60;
                for bin in 0..BINS {
                    let hz = centre * 2.0_f32.powf((bin as f32 / BINS as f32 - 0.5) / 1.5);
                    // An impulse has unit amplitude at every frequency; undo Goertzel's 2/N.
                    let level = goertzel(&mid, 48_000.0, f64::from(hz)) * mid.len() as f64 / 2.0;
                    power += level * level;
                }
                let measured = 10.0 * (power / BINS as f64).log10();
                let expected = f64::from(spec.tilt_db(centre, scale));
                assert!(
                    (measured - expected).abs() < 4.5,
                    "{centre} Hz at scale {scale}: {measured:.1} dB, tilt {expected:.1} dB"
                );
            }
        }
    }

    #[test]
    fn the_lean_is_heard_only_in_the_side_and_only_as_wide_as_asked() {
        let mut centred = prepared(&VIOLIN, 1.0, 48_000.0);
        let mut wide = prepared(&VIOLIN, 1.0, 48_000.0);
        let (mid_centred, side_centred) = impulse(&mut centred, 9_600, 0.0, 0.0);
        let (mid_wide, side_wide) = impulse(&mut wide, 9_600, 0.0, 1.0);
        assert_eq!(
            mid_centred, mid_wide,
            "width must not colour the mid signal"
        );
        assert_eq!(peak(&side_centred), 0.0);
        assert!(rms(&side_wide) > rms(&mid_wide) * 0.1);
        assert!(rms(&side_wide) < rms(&mid_wide) * 0.8);
        // The low modes do not lean: below the crowd the side is far under the mid.
        let low = |audio: &[f32]| goertzel(audio, 48_000.0, 275.0);
        assert!(low(&side_wide) < low(&mid_wide) * 0.05);
    }

    #[test]
    fn no_body_refuses_a_note() {
        // A semitone at a time from below the body's range to five kilohertz: what comes out,
        // against what the tilt asks for there.
        let apart = |body: &Radiator, spec: &BodySpec, hz: f32| {
            let asked = f64::from(spec.tilt_db(hz, 1.0)) - 20.0 * f64::from(body.average).log10();
            10.0 * body.power_at(hz).log10() - asked
        };
        for spec in [&SOUNDBOARD, &GUITAR, &VIOLIN, &DULCIMER, &HARPSICHORD] {
            let body = prepared(spec, 1.0, 48_000.0);
            let mut hz = spec.reference.0 * 0.75;
            while hz < 5_000.0 {
                let apart = apart(&body, spec, hz);
                assert!(
                    apart > -9.0,
                    "{hz} Hz is {apart:.1} dB under what was asked"
                );
                hz *= 2.0_f32.powf(1.0 / 12.0);
            }
        }
        // A soundboard is all crowd and no resonance a listener could name: every key comes
        // out within a few decibels of the next, from the second octave to the top.
        let board = prepared(&SOUNDBOARD, 1.0, 48_000.0);
        let mut total = 0.0;
        for key in 36..=108 {
            let hz = 440.0 * 2.0_f32.powf((key as f32 - 69.0) / 12.0);
            let apart = apart(&board, &SOUNDBOARD, hz);
            assert!(
                apart.abs() < 5.0,
                "key {key} is {apart:.1} dB from the tilt"
            );
            total += apart * apart;
        }
        let rough = (total / 73.0).sqrt();
        assert!(rough < 2.2, "the keys are {rough:.2} dB rms from the tilt");
    }

    #[test]
    fn a_player_is_told_which_notes_a_body_favours() {
        let guitar = prepared(&GUITAR, 1.0, 48_000.0);
        // On the air resonance, and in the trough between it and the top plate's.
        assert!(guitar.favour(102.0) > 1.4, "{}", guitar.favour(102.0));
        assert!(guitar.favour(146.0) < 0.9, "{}", guitar.favour(146.0));
        // A soundboard favours nothing much.
        let board = prepared(&SOUNDBOARD, 1.0, 48_000.0);
        for hz in [131.0, 262.0, 523.0, 1_047.0, 2_093.0] {
            let favour = board.favour(hz);
            assert!((0.75..1.35).contains(&favour), "{hz} Hz: {favour}");
        }
        // A body that has not been laid out has no opinion.
        assert_eq!(Radiator::default().favour(440.0), 1.0);
    }

    #[test]
    fn a_placed_note_keeps_its_colour() {
        // The side input is the mid input scaled: what comes out must be scaled the same.
        let mut body = prepared(&GUITAR, 1.0, 48_000.0);
        let (mid, side) = impulse(&mut body, 9_600, 0.5, 0.0);
        for (m, s) in mid.iter().zip(&side) {
            assert!((s - 0.5 * m).abs() < 1.0e-6);
        }
    }

    #[test]
    fn a_body_turned_down_passes_the_bridge_signal_and_a_silent_one_comes_to_rest() {
        let mut body = prepared(&SOUNDBOARD, 1.0, 48_000.0);
        let mut mid = [0.25; 32];
        let mut side = [0.1; 32];
        body.process(&mut mid, &mut side, 0.0, 1.0);
        assert_eq!(mid, [0.25; 32]);
        assert_eq!(side, [0.1; 32]);
        body.reset();
        let _ = impulse(&mut body, 48_000 * 4, 0.3, 1.0);
        assert!(!body.is_ringing());
    }

    #[test]
    fn a_body_holds_as_many_modes_as_it_has_room_for_and_no_more() {
        for (spec, scale) in [(&SOUNDBOARD, 1.0), (&GUITAR, 1.0), (&VIOLIN, 0.23)] {
            let body = prepared(spec, scale, 96_000.0);
            assert!(body.len() > 60 && body.len() <= MAX_MODES, "{}", body.len());
        }
    }

    #[test]
    fn a_string_loses_most_to_the_bridge_where_the_body_resonates() {
        assert!(GUITAR.conductance(204.0, 1.0) > 0.9);
        assert!(GUITAR.conductance(150.0, 1.0) < 0.2);
        assert!(GUITAR.conductance(1_500.0, 1.0) < 0.1);
        // Scaling the body moves its resonances with it.
        assert!(VIOLIN.conductance(456.0 * 0.375, 0.375) > 0.9);
    }
}
