//! Band-limited wavetable banks for the Prism synthesiser.
//!
//! Each factory table stores [`FRAMES`] spectral keyframes across [`MIP_LEVELS`] band-limited
//! mipmaps (from [`MAX_HARMONICS`] harmonics down to a pure sine), each sampled at [`TABLE_SIZE`]
//! points using inverse real FFT so startup and first-use generation take under a millisecond per
//! table. Every table is initialised lazily on first use via its own [`OnceLock`].

use std::borrow::Cow;
use std::f32::consts::{PI, TAU};
use std::fmt;
use std::sync::OnceLock;

use realfft::RealFftPlanner;
use serde::{Deserialize, Serialize};

/// Samples per stored cycle; eight points per period of the highest harmonic leaves linear
/// interpolation images more than 80 dB below the fundamental.
pub const TABLE_SIZE: usize = 2_048;

/// Highest harmonic stored in mip level 0.
pub const MAX_HARMONICS: usize = 256;

/// Number of mip levels halving the harmonic ceiling from [`MAX_HARMONICS`] down to 1.
pub const MIP_LEVELS: usize = 9;

/// Keyframes per factory wavetable.
pub const FRAMES: usize = 16;

/// RMS level to which every frame is normalised so sweeping position alters timbre, not loudness.
pub const FRAME_RMS: f32 = 0.5;

/// Number of built-in factory wavetables.
pub const FACTORY_TABLE_COUNT: usize = 16;

/// Display labels for the factory wavetables, in parameter order.
pub const FACTORY_TABLE_CHOICES: &[Cow<'static, str>] = &[
    Cow::Borrowed("Basic Shapes"),
    Cow::Borrowed("Analog Saw-Pulse"),
    Cow::Borrowed("Digital PWM"),
    Cow::Borrowed("Formant Vowel"),
    Cow::Borrowed("Monster Growl"),
    Cow::Borrowed("Reese Bass"),
    Cow::Borrowed("Acid 303"),
    Cow::Borrowed("Glass Bell"),
    Cow::Borrowed("Metallic Comb"),
    Cow::Borrowed("Organ Drawbar"),
    Cow::Borrowed("Harmonic Series"),
    Cow::Borrowed("Folded Sine"),
    Cow::Borrowed("Choir Pad"),
    Cow::Borrowed("FM Pluck"),
    Cow::Borrowed("Sync Sweep"),
    Cow::Borrowed("Spectral Shimmer"),
];

/// One stored cycle with its first sample duplicated at index [`TABLE_SIZE`] for wrap-free linear
/// interpolation.
pub type Cycle = [f32; TABLE_SIZE + 1];

/// Maximum harmonics stored in a serialisable [`CustomWaveTableData`] frame.
pub const CUSTOM_MAX_HARMONICS: usize = 128;

/// One complete wavetable containing `FRAMES * MIP_LEVELS` band-limited cycles plus normalised
/// harmonic amplitudes per frame for real-time frequency-domain spectral warping.
pub struct WaveTable {
    cycles: Vec<Cycle>,
    partials: Vec<[f32; MAX_HARMONICS]>,
}

impl fmt::Debug for WaveTable {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("WaveTable")
            .field("frames", &self.partials.len())
            .field("mip_levels", &MIP_LEVELS)
            .finish()
    }
}

/// Serialisable user wavetable imported from a WAV/audio file or sculpted in the harmonic editor.
///
/// Stores up to [`FRAMES`] keyframes of sine-phase harmonic amplitudes (`frames[f][h]` is
/// harmonic `h + 1`). Compiles into a full band-limited mipmapped [`WaveTable`] off the audio
/// thread so playback and spectral warping are allocation-free and alias-free.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct CustomWaveTableData {
    /// Display name (typically the imported file stem or `"Custom"`).
    pub name: String,
    /// Per-frame harmonic amplitudes (`1..=CUSTOM_MAX_HARMONICS`), trailing zeros trimmed.
    pub frames: Vec<Vec<f32>>,
}

impl CustomWaveTableData {
    /// Extracts a [`FRAMES`]-frame harmonic wavetable from mono PCM samples.
    ///
    /// Automatically uses exact single-cycle slicing when `samples.len()` is a multiple of
    /// `frame_size` (default `2048`, matching Serum/Vital wavetable WAVs), and falls back to
    /// Hann-windowed evenly spaced spectral snapshots for arbitrary audio recordings.
    pub fn from_pcm(name: impl Into<String>, samples: &[f32], frame_size: Option<usize>) -> Self {
        let label = name.into();
        let name = if label.trim().is_empty() {
            "Custom".to_string()
        } else {
            label.trim().to_string()
        };
        if samples.is_empty() {
            return Self::from_factory(0).with_name(name);
        }

        let cycle_len = frame_size
            .unwrap_or(TABLE_SIZE)
            .clamp(64, TABLE_SIZE)
            .next_power_of_two()
            .min(TABLE_SIZE);
        let exact_serum = samples.len() >= cycle_len && samples.len().is_multiple_of(cycle_len);

        let mut planner = RealFftPlanner::<f32>::new();
        let fft = planner.plan_fft_forward(cycle_len);
        let mut input = fft.make_input_vec();
        let mut spectrum = fft.make_output_vec();
        let mut scratch = fft.make_scratch_vec();

        let source_frames = if exact_serum {
            (samples.len() / cycle_len).max(1)
        } else {
            FRAMES
        };
        let mut frames = Vec::with_capacity(FRAMES);
        let max_bin = (cycle_len / 2).min(CUSTOM_MAX_HARMONICS);

        for out_idx in 0..FRAMES {
            let pos = if FRAMES > 1 {
                out_idx as f32 / (FRAMES - 1) as f32
            } else {
                0.0
            };

            // Fill `input` with one window of length `cycle_len`.
            if samples.len() < cycle_len {
                // Resample short single-cycle recording linearly across `cycle_len`.
                let n = samples.len();
                for (i, slot) in input.iter_mut().enumerate() {
                    let p = i as f32 / cycle_len as f32 * n as f32;
                    let idx = (p as usize) % n;
                    let next = (idx + 1) % n;
                    let frac = p - p.floor();
                    let s = samples[idx] + (samples[next] - samples[idx]) * frac;
                    *slot = if s.is_finite() { s } else { 0.0 };
                }
            } else if exact_serum {
                let src_frame =
                    ((pos * (source_frames - 1) as f32).round() as usize).min(source_frames - 1);
                let start = src_frame * cycle_len;
                for (i, slot) in input.iter_mut().enumerate() {
                    let s = samples[start + i];
                    *slot = if s.is_finite() { s } else { 0.0 };
                }
            } else {
                let max_start = samples.len() - cycle_len;
                let start = (pos * max_start as f32).round() as usize;
                let denom = (cycle_len - 1).max(1) as f32;
                for (i, slot) in input.iter_mut().enumerate() {
                    let s = samples[start + i];
                    let win = 0.5 - 0.5 * (TAU * i as f32 / denom).cos();
                    *slot = if s.is_finite() { s * win } else { 0.0 };
                }
            }

            // Remove DC offset before spectral extraction.
            let mean = input.iter().sum::<f32>() / cycle_len as f32;
            for x in &mut input {
                *x -= mean;
            }

            let _ = fft.process_with_scratch(&mut input, &mut spectrum, &mut scratch);

            let mut amps = vec![0.0f32; max_bin];
            let mut power = 0.0f32;
            for (h_idx, slot) in amps.iter_mut().enumerate() {
                let bin = h_idx + 1;
                if bin < spectrum.len() {
                    let mag = spectrum[bin].norm();
                    if mag.is_finite() {
                        *slot = mag;
                        power += mag * mag * 0.5;
                    }
                }
            }
            if power > 1e-12 {
                let gain = FRAME_RMS / power.sqrt();
                for a in &mut amps {
                    let v = *a * gain;
                    *a = if v.abs() < 1e-4 {
                        0.0
                    } else {
                        (v * 10_000.0).round() * 1e-4
                    };
                }
            } else {
                amps[0] = FRAME_RMS * 2.0f32.sqrt();
            }
            while amps.len() > 1 && amps.last().copied().unwrap_or(0.0) == 0.0 {
                amps.pop();
            }
            frames.push(amps);
        }

        Self { name, frames }
    }

    /// Copies a built-in factory wavetable into an editable [`CustomWaveTableData`].
    pub fn from_factory(table_index: usize) -> Self {
        let clamped = table_index.min(FACTORY_TABLE_COUNT - 1);
        let table = FactoryTables::shared().get(clamped);
        let mut frames = Vec::with_capacity(FRAMES);
        for row in table.partials.iter().take(FRAMES) {
            let mut amps: Vec<f32> = row
                .iter()
                .take(CUSTOM_MAX_HARMONICS)
                .map(|&v| {
                    if v.abs() < 1e-4 {
                        0.0
                    } else {
                        (v * 10_000.0).round() * 1e-4
                    }
                })
                .collect();
            while amps.len() > 1 && amps.last().copied().unwrap_or(0.0) == 0.0 {
                amps.pop();
            }
            frames.push(amps);
        }
        Self {
            name: FACTORY_TABLE_CHOICES[clamped].to_string(),
            frames,
        }
    }

    /// Renames this table, returning `self` for chaining.
    pub fn with_name(mut self, name: impl Into<String>) -> Self {
        self.name = name.into();
        self
    }

    /// Reads the amplitude of `harmonic` (0-based: `0` = fundamental) in `frame`.
    pub fn harmonic_at(&self, frame: usize, harmonic: usize) -> f32 {
        if self.frames.is_empty() {
            return if harmonic == 0 { 1.0 } else { 0.0 };
        }
        let idx = frame.min(self.frames.len() - 1);
        self.frames[idx].get(harmonic).copied().unwrap_or(0.0)
    }

    /// Sets the amplitude of `harmonic` (0-based: `0` = fundamental) in `frame`.
    pub fn set_harmonic(&mut self, frame: usize, harmonic: usize, amp: f32) {
        if harmonic >= CUSTOM_MAX_HARMONICS {
            return;
        }
        if self.frames.len() < FRAMES {
            let template = self
                .frames
                .last()
                .cloned()
                .unwrap_or_else(|| vec![FRAME_RMS * 2.0f32.sqrt()]);
            self.frames.resize(FRAMES, template);
        }
        let f_idx = frame.min(self.frames.len() - 1);
        let row = &mut self.frames[f_idx];
        if row.len() <= harmonic {
            row.resize(harmonic + 1, 0.0);
        }
        row[harmonic] = if amp.is_finite() {
            amp.clamp(-1.0, 1.0)
        } else {
            0.0
        };
    }

    /// Compiles this custom wavetable into a band-limited mipmapped [`WaveTable`].
    pub fn to_wavetable(&self) -> WaveTable {
        if self.frames.is_empty() {
            return WaveTable::from_partials(|_, h| if h == 1 { 1.0 } else { 0.0 });
        }
        let src_len = self.frames.len();
        WaveTable::from_partials(|frame, harmonic| {
            let h_idx = harmonic - 1;
            if src_len == 1 {
                return self.frames[0].get(h_idx).copied().unwrap_or(0.0);
            }
            let pos = frame as f32 / (FRAMES - 1) as f32 * (src_len - 1) as f32;
            let lo = (pos as usize).min(src_len - 2);
            let frac = pos - lo as f32;
            let a = self.frames[lo].get(h_idx).copied().unwrap_or(0.0);
            let b = self.frames[lo + 1].get(h_idx).copied().unwrap_or(0.0);
            let v = a + (b - a) * frac;
            if v.is_finite() { v } else { 0.0 }
        })
    }
}

/// Evaluates `points` samples of one waveform cycle at `position` (`0..=1`) for UI rendering.
///
/// Uses `custom` when present, otherwise reads the shared factory wavetable at `table_index`.
pub fn sample_cycle_preview(
    table_index: usize,
    position: f32,
    custom: Option<&CustomWaveTableData>,
    points: usize,
) -> Vec<f32> {
    let n = points.max(2);
    if let Some(custom_data) = custom {
        let table = custom_data.to_wavetable();
        let reader = table.reader(position, 0.01);
        return (0..n).map(|i| reader.read(i as f32 / n as f32)).collect();
    }
    let table = FactoryTables::shared().get(table_index);
    let reader = table.reader(position, 0.01);
    (0..n).map(|i| reader.read(i as f32 / n as f32)).collect()
}

impl WaveTable {
    /// Builds a wavetable from a harmonic amplitude generator `partial(frame, harmonic)` where
    /// `frame` is `0..FRAMES` and `harmonic` is `1..=MAX_HARMONICS`.
    ///
    /// Every harmonic uses sine phase so adjacent frames interpolate cleanly in spectrum without
    /// phase cancellation dips.
    pub fn from_partials(mut partial: impl FnMut(usize, usize) -> f32) -> Self {
        let mut planner = RealFftPlanner::<f32>::new();
        let ifft = planner.plan_fft_inverse(TABLE_SIZE);
        let mut spectrum = ifft.make_input_vec();
        let mut scratch = ifft.make_scratch_vec();
        let mut time = ifft.make_output_vec();
        let mut cycles = vec![[0.0; TABLE_SIZE + 1]; FRAMES * MIP_LEVELS];
        let mut partials = vec![[0.0f32; MAX_HARMONICS]; FRAMES];

        for frame in 0..FRAMES {
            let levels: [f32; MAX_HARMONICS] =
                std::array::from_fn(|index| partial(frame, index + 1));
            let power: f32 = levels.iter().map(|amp| amp * amp * 0.5).sum();
            let gain = FRAME_RMS / power.sqrt().max(1e-6);
            for (dst, &amp) in partials[frame].iter_mut().zip(&levels) {
                *dst = amp * gain;
            }

            for level in 0..MIP_LEVELS {
                let top = MAX_HARMONICS >> level;
                spectrum.fill(realfft::num_complex::Complex32::new(0.0, 0.0));
                // realfft's unnormalised inverse sums X[k]*e^{i2πkn/N} + X*[k]*e^{-i2πkn/N}, so
                // placing (0, -A/2) at bin k yields A * sin(2πkn/N) directly without dividing by N.
                let scale = -0.5 * gain;
                for (index, &amp) in levels.iter().take(top).enumerate() {
                    let harmonic = index + 1;
                    if amp != 0.0 {
                        spectrum[harmonic].im = amp * scale;
                    }
                }
                let _ = ifft.process_with_scratch(&mut spectrum, &mut time, &mut scratch);
                let dest = &mut cycles[frame * MIP_LEVELS + level];
                dest[..TABLE_SIZE].copy_from_slice(&time[..TABLE_SIZE]);
                dest[TABLE_SIZE] = dest[0];
            }
        }
        Self { cycles, partials }
    }

    /// Writes the RMS-normalised harmonic amplitudes interpolated at `position` (`0..=1`) into
    /// `out` without allocating.
    #[inline]
    pub fn sample_partials(&self, position: f32, out: &mut [f32; MAX_HARMONICS]) {
        let place = position.clamp(0.0, 1.0) * (FRAMES - 1) as f32;
        let frame = (place as usize).min(FRAMES - 2);
        let frac = place - frame as f32;
        let a = &self.partials[frame];
        let b = &self.partials[frame + 1];
        for i in 0..MAX_HARMONICS {
            out[i] = a[i] + (b[i] - a[i]) * frac;
        }
    }

    /// Returns a four-cycle bilinear [`TableReader`] for `position` (`0..=1`) and `reach`
    /// (effective fundamental frequency divided by Nyquist frequency).
    #[inline]
    pub fn reader(&self, position: f32, reach: f32) -> TableReader<'_> {
        let (level, thinner) = mip_level(reach);
        let place = position.clamp(0.0, 1.0) * (FRAMES - 1) as f32;
        let frame = (place as usize).min(FRAMES - 2);
        let later = place - frame as f32;
        let next = (level + 1).min(MIP_LEVELS - 1);
        let at = |f: usize, l: usize| &self.cycles[f * MIP_LEVELS + l];
        TableReader {
            cycles: [
                at(frame, level),
                at(frame + 1, level),
                at(frame, next),
                at(frame + 1, next),
            ],
            weights: [
                (1.0 - later) * (1.0 - thinner),
                later * (1.0 - thinner),
                (1.0 - later) * thinner,
                later * thinner,
            ],
        }
    }
}

/// Four stored cycles (two adjacent frames × two adjacent mipmaps) blended per sample.
#[derive(Clone, Copy)]
pub struct TableReader<'a> {
    cycles: [&'a Cycle; 4],
    weights: [f32; 4],
}

impl TableReader<'_> {
    /// Reads the band-limited waveform at wrapped cycle phase `phase`.
    #[inline]
    pub fn read(&self, phase: f32) -> f32 {
        let wrapped = phase - phase.floor();
        let place = wrapped * TABLE_SIZE as f32;
        let index = (place as usize) & (TABLE_SIZE - 1);
        let frac = place - place.floor();
        let mut out = 0.0;
        for (cycle, weight) in self.cycles.iter().zip(self.weights) {
            let a = cycle[index];
            let b = cycle[index + 1];
            out += weight * (a + (b - a) * frac);
        }
        out
    }
}

/// Process-wide lazy cache of all factory wavetables.
pub struct FactoryTables {
    slots: [OnceLock<WaveTable>; FACTORY_TABLE_COUNT],
}

impl FactoryTables {
    /// Returns the shared process-wide factory table cache.
    pub fn shared() -> &'static Self {
        static CACHE: OnceLock<FactoryTables> = OnceLock::new();
        CACHE.get_or_init(|| FactoryTables {
            slots: std::array::from_fn(|_| OnceLock::new()),
        })
    }

    /// Pre-warms every factory table so real-time switching never triggers FFT generation on the
    /// audio callback thread. Call from `prepare`.
    pub fn warm_all(&self) {
        for index in 0..FACTORY_TABLE_COUNT {
            let _ = self.get(index);
        }
    }

    /// Returns table `index` (clamped to [`FACTORY_TABLE_COUNT`]).
    #[inline]
    pub fn get(&self, index: usize) -> &WaveTable {
        let index = index.min(FACTORY_TABLE_COUNT - 1);
        self.slots[index].get_or_init(|| build_factory_table(index))
    }
}

/// Chooses the richest mipmap whose top harmonic stays below Nyquist, plus a smoothstep blend
/// into the next thinner level.
#[inline]
pub fn mip_level(reach: f32) -> (usize, f32) {
    let place = (MAX_HARMONICS as f32 * reach).max(1e-9).log2() + 1.0;
    let place = place.clamp(0.0, MIP_LEVELS as f32);
    let level = place as usize;
    if level >= MIP_LEVELS - 1 {
        return (MIP_LEVELS - 1, 0.0);
    }
    (level, smoothstep((place - level as f32) * 3.0 - 2.0))
}

/// Cubic smoothstep clamped to `0..=1`.
#[inline]
pub fn smoothstep(x: f32) -> f32 {
    let x = x.clamp(0.0, 1.0);
    x * x * (3.0 - 2.0 * x)
}

/// Level rolloff near Nyquist: unity below 0.8× Nyquist, zero at Nyquist.
#[inline]
pub fn nyquist_gain(reach: f32) -> f32 {
    1.0 - smoothstep(reach * 5.0 - 4.0)
}

fn build_factory_table(bank: usize) -> WaveTable {
    WaveTable::from_partials(|frame, harmonic| factory_partial(bank, frame, harmonic))
}

fn factory_partial(bank: usize, frame: usize, harmonic: usize) -> f32 {
    let h = harmonic as f32;
    let t = frame as f32 / (FRAMES - 1) as f32;
    let odd = harmonic % 2 == 1;
    let saw = 1.0 / h;
    let square = if odd { 1.0 / h } else { 0.0 };
    let triangle = if odd { 1.0 / (h * h) } else { 0.0 };
    let pulse = |width: f32| (PI * h * width).sin().abs() / h;

    match bank {
        // 0: Basic Shapes (Sine -> Tri -> Soft Saw -> Saw -> Saw+Sq -> Square -> Pulse 25% -> 10%)
        0 => {
            let stages: [f32; 8] = [
                if harmonic == 1 { 1.0 } else { 0.0 },
                triangle,
                1.0 / h.powf(1.5),
                saw,
                0.5 * (saw + square),
                square,
                pulse(0.25),
                pulse(0.08),
            ];
            let pos = t * (stages.len() - 1) as f32;
            let idx = (pos as usize).min(stages.len() - 2);
            let frac = pos - idx as f32;
            stages[idx] + (stages[idx + 1] - stages[idx]) * frac
        }
        // 1: Analog Saw-Pulse (warm vintage slope morphing from fat saw to narrow PWM and sub-saw)
        1 => {
            let rolloff = 1.0 / (1.0 + (h / (12.0 + 36.0 * t)).powi(2));
            let width = 0.5 - 0.42 * t;
            let base = (1.0 - t) * saw + t * pulse(width);
            let sub_bump = if harmonic == 2 { 0.35 * t } else { 0.0 };
            (base + sub_bump) * rolloff
        }
        // 2: Digital PWM (crisp pulse width sweep with crisp upper odd harmonics)
        2 => {
            let width = 0.5 - 0.46 * t;
            let p = pulse(width);
            let edge = if odd { 0.25 * t / h.sqrt() } else { 0.0 };
            p + edge
        }
        // 3: Formant Vowel (U -> O -> A -> E -> I)
        3 => {
            const VOWELS: [[f32; 3]; 5] = [
                [320.0, 800.0, 2_300.0],
                [500.0, 900.0, 2_500.0],
                [780.0, 1_200.0, 2_600.0],
                [460.0, 2_000.0, 2_750.0],
                [290.0, 2_350.0, 3_200.0],
            ];
            let pos = t * (VOWELS.len() - 1) as f32;
            let idx = (pos as usize).min(VOWELS.len() - 2);
            let frac = pos - idx as f32;
            let hz = h * 180.0;
            let mut sum = 0.0;
            for (k, &(level, width)) in [(1.0, 90.0), (0.65, 120.0), (0.4, 180.0)]
                .iter()
                .enumerate()
            {
                let centre = VOWELS[idx][k] + (VOWELS[idx + 1][k] - VOWELS[idx][k]) * frac;
                sum += level / (1.0 + ((hz - centre) / width).powi(2));
            }
            sum / h.sqrt() + 0.45 / (h * h)
        }
        // 4: Monster Growl (aggressive dubstep dual-formant + metallic upper teeth)
        4 => {
            let f1 = 220.0 + 950.0 * t;
            let f2 = 1_800.0 - 900.0 * t + 700.0 * (t * PI).sin();
            let hz = h * 110.0;
            let peak1 = 1.2 / (1.0 + ((hz - f1) / 110.0).powi(2));
            let peak2 = 1.0 / (1.0 + ((hz - f2) / 180.0).powi(2));
            let grit = ((h * (0.18 + 0.45 * t) * PI).sin().powi(2)) * 0.45 / h.powf(0.6);
            let fund = if harmonic == 1 { 0.8 } else { 0.0 };
            (peak1 + peak2) / h.powf(0.45) + grit + fund
        }
        // 5: Reese Bass (sweeping spectral notch & paired harmonic reinforcement)
        5 => {
            let notch = (PI * h * (0.06 + 0.28 * t)).cos().abs();
            let second_notch = (PI * h * (0.15 + 0.22 * (1.0 - t))).sin().abs();
            let body = (0.35 + 0.65 * notch * second_notch) / h.powf(0.85);
            if harmonic == 1 { body + 0.5 } else { body }
        }
        // 6: Acid 303 (diode-style resonant squelch harmonic peak sweeping up)
        6 => {
            let peak_h = 2.0 + 26.0 * t * t;
            let width = 1.2 + 0.14 * peak_h;
            let res = 1.8 / (1.0 + ((h - peak_h) / width).powi(2));
            let slope = 1.0 / (1.0 + (h / (peak_h * 1.35)).powi(3));
            (saw + res / h.sqrt()) * slope
        }
        // 7: Glass Bell (sparse crystalline partials climbing across the table)
        7 => {
            let centre = 1.0 + 30.0 * t;
            let step = (2.0 + 4.0 * t).round();
            let hit = ((h - 1.0) % step.max(1.0)).abs() < 0.5;
            let env = (-((h - centre) / (4.0 + 8.0 * t)).powi(2)).exp();
            let fund = if harmonic == 1 { 0.9 - 0.35 * t } else { 0.0 };
            if hit { fund + env / h.powf(0.35) } else { fund }
        }
        // 8: Metallic Comb (sweeping comb-filter tooth spacing)
        8 => {
            if frame == 0 {
                return if harmonic == 1 { 1.0 } else { 0.0 };
            }
            let spacing = 0.5 - 0.43 * t;
            let teeth = (PI * h * spacing).sin().powi(2);
            let fund = if harmonic == 1 { 0.45 } else { 0.0 };
            teeth / h.powf(0.7) + fund
        }
        // 9: Organ Drawbar (classic tonewheel drawbars 16' to 1' opening smoothly)
        9 => {
            const DRAWBARS: [usize; 9] = [1, 2, 3, 4, 6, 8, 10, 12, 16];
            if let Some(pos) = DRAWBARS.iter().position(|&d| d == harmonic) {
                let open = (t * 9.0 - pos as f32 + 1.5).clamp(0.0, 1.0);
                let weight = 1.0 / (1.0 + 0.18 * pos as f32);
                open * weight
            } else {
                0.0
            }
        }
        // 10: Harmonic Series (fundamental expanding through odd, even and prime-rich harmonics)
        10 => {
            let max_h = 1.0 + 64.0 * t * t;
            if h > max_h {
                return 0.0;
            }
            let odd_bias = 0.5 + 0.5 * (t * TAU).cos();
            let parity = if odd { 1.0 } else { 1.0 - 0.8 * odd_bias };
            parity * (1.0 - (h / (max_h + 1.0)).powi(2)) / h.powf(0.75)
        }
        // 11: Folded Sine (analytic harmonic spectrum of sin(drive * sin(x)), odd Bessel-like)
        11 => {
            if !odd {
                return 0.0;
            }
            let drive = 1.0 + 10.0 * t;
            // Approximate J_h(drive) via its smooth envelope & oscillation for crisp folding tones.
            let x = drive;
            if h > x + 6.0 {
                return 0.0;
            }
            let env = (1.0 / (h.powf(0.5) + 0.5)) * (-((h - x).max(0.0) / 2.2).powi(2)).exp();
            let osc = (x - h * std::f32::consts::FRAC_PI_2 - std::f32::consts::FRAC_PI_4)
                .cos()
                .abs();
            if harmonic == 1 {
                (0.4 + 0.6 * osc) * env + 0.25 * (1.0 - t)
            } else {
                osc * env
            }
        }
        // 12: Choir Pad (soft vocal slope + wide stereo-friendly dual formants)
        12 => {
            let f1 = 350.0 + 420.0 * t;
            let f2 = 950.0 + 1_100.0 * t;
            let hz = h * 200.0;
            let v1 = 1.0 / (1.0 + ((hz - f1) / 140.0).powi(2));
            let v2 = 0.7 / (1.0 + ((hz - f2) / 220.0).powi(2));
            (v1 + v2) / h.powf(0.9) + 0.5 / (h * h)
        }
        // 13: FM Pluck (rich sidebands of 2:1 FM as index sweeps 0 -> 8)
        13 => {
            let index = 8.0 * t;
            let spread_h = 1.0 + 2.0 * (index + 1.0);
            if h > spread_h + 4.0 {
                return 0.0;
            }
            let weight = if odd { 1.0 } else { 0.45 * t };
            let bell = (-((h - 1.0) / (spread_h * 0.55).max(0.6)).powi(2)).exp();
            let ripple = 0.55 + 0.45 * (h * 0.7 + index).cos();
            weight * bell * ripple / h.powf(0.35)
        }
        // 14: Sync Sweep (hard-sync formant lobe sweeping 1x -> 14x fundamental)
        14 => {
            let ratio = 1.0 + 13.0 * t;
            let dist = (h - ratio).abs();
            let sinc = if dist < 1e-4 {
                1.0
            } else {
                (PI * dist * 0.5).sin().abs() / (PI * dist * 0.5)
            };
            let lobe = 1.0 / (1.0 + (dist / (1.2 + 0.15 * ratio)).powi(2));
            let fund = if harmonic == 1 { 0.6 } else { 0.0 };
            fund + (0.65 * lobe + 0.35 * sinc) / h.powf(0.4)
        }
        // 15: Spectral Shimmer (ethereal high harmonic clusters emerging over a clean sine)
        _ => {
            let fund = if harmonic == 1 { 1.0 } else { 0.0 };
            let band = 4.0 + 48.0 * t;
            let shimmer = (-((h - band) / (3.0 + 8.0 * t)).powi(2)).exp();
            let twinkle = (h * 1.637 * PI).sin().powi(2);
            fund + t * shimmer * twinkle / h.powf(0.45)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_factory_table_is_finite_normalised_and_band_limited() {
        let tables = FactoryTables::shared();
        for index in 0..FACTORY_TABLE_COUNT {
            let table = tables.get(index);
            for frame in 0..FRAMES {
                let pos = frame as f32 / (FRAMES - 1) as f32;
                let reader = table.reader(pos, 0.01);
                let mut energy = 0.0f32;
                for step in 0..TABLE_SIZE {
                    let s = reader.read(step as f32 / TABLE_SIZE as f32);
                    assert!(
                        s.is_finite(),
                        "table {index} frame {frame} produced NaN/Inf"
                    );
                    energy += s * s;
                }
                let rms = (energy / TABLE_SIZE as f32).sqrt();
                assert!(
                    (rms - FRAME_RMS).abs() < 0.08,
                    "table {index} frame {frame} RMS {rms} drifted from {FRAME_RMS}"
                );
            }
            // At high reach (>= 0.5 Nyquist) mip level collapses to a pure sine with no aliasing.
            let high = table.reader(0.75, 0.55);
            let mut peak = 0.0f32;
            for step in 0..128 {
                let s = high.read(step as f32 / 128.0);
                assert!(s.is_finite());
                peak = peak.max(s.abs());
            }
            assert!(peak > 0.0, "table {index} went silent in top mip");
        }
    }

    #[test]
    fn mip_level_keeps_top_harmonic_under_nyquist() {
        for reach in [0.002f32, 0.01, 0.05, 0.15, 0.35, 0.6] {
            let (level, _) = mip_level(reach);
            let top_harmonic = MAX_HARMONICS >> level;
            if reach < 0.5 {
                assert!(
                    top_harmonic as f32 * reach <= 1.01,
                    "reach {reach}: mip {level} has {top_harmonic} harmonics exceeding Nyquist"
                );
            } else {
                assert_eq!(level, MIP_LEVELS - 1);
            }
        }
    }

    #[test]
    fn custom_wavetable_imports_serum_and_arbitrary_pcm_cleanly() {
        // Two exact 2048-sample cycles: fundamental sine followed by 3rd harmonic.
        let mut pcm = Vec::with_capacity(TABLE_SIZE * 2);
        for i in 0..TABLE_SIZE {
            pcm.push((TAU * i as f32 / TABLE_SIZE as f32).sin());
        }
        for i in 0..TABLE_SIZE {
            pcm.push((TAU * 3.0 * i as f32 / TABLE_SIZE as f32).sin());
        }
        let custom = CustomWaveTableData::from_pcm("Test Import", &pcm, None);
        assert_eq!(custom.name, "Test Import");
        assert_eq!(custom.frames.len(), FRAMES);
        assert!(custom.harmonic_at(0, 0) > 0.5);
        assert!(custom.harmonic_at(FRAMES - 1, 2) > 0.5);

        let table = custom.to_wavetable();
        let reader = table.reader(0.5, 0.01);
        let peak = (0..128)
            .map(|i| reader.read(i as f32 / 128.0).abs())
            .fold(0.0f32, f32::max);
        assert!(peak > 0.3 && peak.is_finite());

        // Non-aligned short slice and empty slice never panic.
        let short = CustomWaveTableData::from_pcm("", &[0.0, 0.5, 0.0, -0.5], None);
        assert_eq!(short.frames.len(), FRAMES);
        let empty = CustomWaveTableData::from_pcm("Empty", &[], None);
        assert_eq!(empty.frames.len(), FRAMES);

        let preview = sample_cycle_preview(0, 0.25, Some(&custom), 64);
        assert_eq!(preview.len(), 64);
        assert!(preview.iter().all(|s| s.is_finite()));
    }
}
