//! Compact minimum-phase HRTF table derived from SADIE II Subject D1 (Neumann KU100).
//!
//! The embedded binary (`sadie2_d1_48k.bin`) stores 157 directions covering the left hemisphere
//! (`azimuth` in `0..=180` degrees, `elevation` in `-90..=90` degrees in 15-degree steps) at
//! 48 kHz as 96-tap minimum-phase FIR pairs plus a separated interaural time difference (ITD).
//! Right-hemisphere directions are obtained by mirroring across the median plane and swapping
//! left and right ears, guaranteeing exact left/right symmetry on the median plane.
//!
//! See `licenses/sadie-ii.txt` and `tools/build_sadie_hrtf.py` for provenance and licensing.

/// Embedded 48 kHz SADIE II Subject D1 table.
const TABLE_BYTES: &[u8] = include_bytes!("sadie2_d1_48k.bin");

const MAGIC: &[u8; 4] = b"AHRF";
const EXPECTED_VERSION: u16 = 1;
const SOURCE_TAPS: usize = 96;
const SOURCE_SAMPLE_RATE: f64 = 48_000.0;
const HEADER_BYTES: usize = 16;

/// Elevation rings in degrees, ordered from south pole to north pole.
const ELEVATIONS_DEG: [f32; 13] = [
    -90.0, -75.0, -60.0, -45.0, -30.0, -15.0, 0.0, 15.0, 30.0, 45.0, 60.0, 75.0, 90.0,
];

/// Number of azimuth entries on the left hemisphere `[0, 180]` for each elevation ring.
const RING_COUNTS: [usize; 13] = [1, 7, 10, 13, 19, 19, 19, 19, 19, 13, 10, 7, 1];

/// Starting entry index of each elevation ring inside the flat table.
const RING_OFFSETS: [usize; 13] = [0, 1, 8, 18, 31, 50, 69, 88, 107, 126, 139, 149, 156];

const TOTAL_ENTRIES: usize = 157;

/// Minimum FIR length after resampling for low sample rates.
const MIN_TAPS: usize = 32;

/// Maximum FIR length after resampling for high sample rates.
pub(crate) const MAX_TAPS: usize = 256;

/// Reference measurement distance of the SADIE II dataset, in metres.
pub(crate) const REFERENCE_DISTANCE_M: f32 = 1.2;

/// Spherical coordinates derived from an audio right-handed Cartesian position.
#[derive(Copy, Clone, Debug, PartialEq)]
pub struct SphericalDirection {
    /// Azimuth in degrees in `[0, 360)`: `0` is front (`+Y`), `90` is left (`-X`),
    /// `180` is back (`-Y`), and `270` is right (`+X`).
    pub azimuth_deg: f32,
    /// Elevation in degrees in `[-90, 90]`: `+90` is directly above (`+Z`).
    pub elevation_deg: f32,
    /// Euclidean distance from the listener in metres.
    pub distance_m: f32,
}

/// Converts a listener-relative audio right-handed position (`+X` right, `+Y` front, `+Z` up)
/// into SOFA spherical coordinates (`0` deg front, `90` deg left, `+90` deg up).
pub fn cartesian_to_spherical(x: f32, y: f32, z: f32) -> SphericalDirection {
    let x = if x.is_finite() { x } else { 0.0 };
    let y = if y.is_finite() {
        y
    } else {
        REFERENCE_DISTANCE_M
    };
    let z = if z.is_finite() { z } else { 0.0 };

    let horiz = x.hypot(y);
    let distance_m = horiz.hypot(z);
    if distance_m < 1.0e-5 {
        return SphericalDirection {
            azimuth_deg: 0.0,
            elevation_deg: 0.0,
            distance_m: 0.0,
        };
    }

    let elevation_deg = z.atan2(horiz).to_degrees().clamp(-90.0, 90.0);
    let mut azimuth_deg = if horiz < 1.0e-6 {
        0.0
    } else {
        (-x).atan2(y).to_degrees()
    };
    if azimuth_deg < 0.0 {
        azimuth_deg += 360.0;
    }
    if azimuth_deg >= 360.0 {
        azimuth_deg = 0.0;
    }

    SphericalDirection {
        azimuth_deg,
        elevation_deg,
        distance_m,
    }
}

/// One resampled HRTF entry on the left hemisphere.
#[derive(Clone, Debug)]
struct Entry {
    /// Interaural time difference in samples at the prepared sample rate (right ear lags left).
    itd_samples: f32,
    /// Left-ear minimum-phase FIR taps.
    left: [f32; MAX_TAPS],
    /// Right-ear minimum-phase FIR taps.
    right: [f32; MAX_TAPS],
}

/// Prepared HRTF lookup table resampled to the host sample rate.
#[derive(Clone, Debug)]
pub(crate) struct HrtfTable {
    taps: usize,
    entries: Vec<Entry>,
}

impl HrtfTable {
    /// Decodes the embedded 48 kHz table and resamples it to `sample_rate`.
    ///
    /// Allocates — call from `prepare` or `new`, never from `process`.
    pub(crate) fn for_sample_rate(sample_rate: f64) -> Self {
        let sr = if sample_rate.is_finite() && sample_rate > 0.0 {
            sample_rate
        } else {
            SOURCE_SAMPLE_RATE
        };

        assert!(
            TABLE_BYTES.len() >= HEADER_BYTES,
            "embedded HRTF table truncated"
        );
        assert_eq!(&TABLE_BYTES[0..4], MAGIC, "invalid HRTF table magic");
        let version = u16::from_le_bytes([TABLE_BYTES[4], TABLE_BYTES[5]]);
        assert_eq!(version, EXPECTED_VERSION, "unsupported HRTF table version");
        let source_taps = u16::from_le_bytes([TABLE_BYTES[6], TABLE_BYTES[7]]) as usize;
        assert_eq!(source_taps, SOURCE_TAPS, "unexpected HRTF tap count");
        let source_sr = u32::from_le_bytes([
            TABLE_BYTES[8],
            TABLE_BYTES[9],
            TABLE_BYTES[10],
            TABLE_BYTES[11],
        ]) as f64;
        let scale = f32::from_le_bytes([
            TABLE_BYTES[12],
            TABLE_BYTES[13],
            TABLE_BYTES[14],
            TABLE_BYTES[15],
        ]);

        let ratio = sr / source_sr;
        let taps = ((source_taps as f64 * ratio).round() as usize).clamp(MIN_TAPS, MAX_TAPS);
        let entry_bytes = 4 + source_taps * 2 * 2;
        assert_eq!(
            TABLE_BYTES.len(),
            HEADER_BYTES + TOTAL_ENTRIES * entry_bytes,
            "embedded HRTF table size mismatch"
        );

        let mut raw_l = [0.0f32; SOURCE_TAPS];
        let mut raw_r = [0.0f32; SOURCE_TAPS];
        let mut entries = Vec::with_capacity(TOTAL_ENTRIES);

        for index in 0..TOTAL_ENTRIES {
            let base = HEADER_BYTES + index * entry_bytes;
            let itd_48k = f32::from_le_bytes([
                TABLE_BYTES[base],
                TABLE_BYTES[base + 1],
                TABLE_BYTES[base + 2],
                TABLE_BYTES[base + 3],
            ]);
            let left_off = base + 4;
            let right_off = left_off + source_taps * 2;
            for k in 0..source_taps {
                let lo = left_off + k * 2;
                let ro = right_off + k * 2;
                raw_l[k] =
                    i16::from_le_bytes([TABLE_BYTES[lo], TABLE_BYTES[lo + 1]]) as f32 * scale;
                raw_r[k] =
                    i16::from_le_bytes([TABLE_BYTES[ro], TABLE_BYTES[ro + 1]]) as f32 * scale;
            }

            let mut left = [0.0f32; MAX_TAPS];
            let mut right = [0.0f32; MAX_TAPS];
            resample_fir(&raw_l, &mut left[..taps], ratio);
            resample_fir(&raw_r, &mut right[..taps], ratio);

            entries.push(Entry {
                itd_samples: (itd_48k as f64 * ratio).max(0.0) as f32,
                left,
                right,
            });
        }

        Self { taps, entries }
    }

    /// Number of active FIR taps at the prepared sample rate.
    #[inline]
    pub(crate) fn taps(&self) -> usize {
        self.taps
    }

    /// Largest ITD across all stored directions, in samples.
    pub(crate) fn max_itd_samples(&self) -> f32 {
        self.entries
            .iter()
            .map(|entry| entry.itd_samples)
            .fold(0.0f32, f32::max)
    }

    /// Bilinearly interpolates the minimum-phase FIR pair and ear delays for `(azimuth_deg, elevation_deg)`.
    ///
    /// Returns `(delay_left_samples, delay_right_samples)` where at least one delay is `0.0`.
    pub(crate) fn sample(
        &self,
        azimuth_deg: f32,
        elevation_deg: f32,
        out_left: &mut [f32; MAX_TAPS],
        out_right: &mut [f32; MAX_TAPS],
    ) -> (f32, f32) {
        let az = azimuth_deg.rem_euclid(360.0);
        let mirror = az > 180.0;
        let az_hemi = if mirror { 360.0 - az } else { az }.clamp(0.0, 180.0);
        let el = elevation_deg.clamp(-90.0, 90.0);

        // Elevation rings are uniformly spaced by 15 degrees from -90 to +90.
        let el_pos = (el + 90.0) / 15.0;
        let r0 = (el_pos.floor() as usize).min(ELEVATIONS_DEG.len() - 1);
        let r1 = (r0 + 1).min(ELEVATIONS_DEG.len() - 1);
        let t_el = (el_pos - r0 as f32).clamp(0.0, 1.0);

        let (i00, i01, t_az0) = ring_indices(r0, az_hemi);
        let (i10, i11, t_az1) = ring_indices(r1, az_hemi);

        let w00 = (1.0 - t_el) * (1.0 - t_az0);
        let w01 = (1.0 - t_el) * t_az0;
        let w10 = t_el * (1.0 - t_az1);
        let w11 = t_el * t_az1;

        let e00 = &self.entries[i00];
        let e01 = &self.entries[i01];
        let e10 = &self.entries[i10];
        let e11 = &self.entries[i11];

        let itd = (w00 * e00.itd_samples
            + w01 * e01.itd_samples
            + w10 * e10.itd_samples
            + w11 * e11.itd_samples)
            .max(0.0);

        let taps = self.taps;
        if mirror {
            for k in 0..taps {
                out_left[k] = w00 * e00.right[k]
                    + w01 * e01.right[k]
                    + w10 * e10.right[k]
                    + w11 * e11.right[k];
                out_right[k] =
                    w00 * e00.left[k] + w01 * e01.left[k] + w10 * e10.left[k] + w11 * e11.left[k];
            }
            (itd, 0.0)
        } else {
            for k in 0..taps {
                out_left[k] =
                    w00 * e00.left[k] + w01 * e01.left[k] + w10 * e10.left[k] + w11 * e11.left[k];
                out_right[k] = w00 * e00.right[k]
                    + w01 * e01.right[k]
                    + w10 * e10.right[k]
                    + w11 * e11.right[k];
            }
            (0.0, itd)
        }
    }
}

/// Locates the two bracketing entry indices and interpolation weight on elevation ring `ring`.
#[inline]
fn ring_indices(ring: usize, az_hemi: f32) -> (usize, usize, f32) {
    let offset = RING_OFFSETS[ring];
    let count = RING_COUNTS[ring];
    if count <= 1 {
        return (offset, offset, 0.0);
    }
    let pos = (az_hemi / 180.0) * (count - 1) as f32;
    let a0 = (pos.floor() as usize).min(count - 1);
    let a1 = (a0 + 1).min(count - 1);
    let t = (pos - a0 as f32).clamp(0.0, 1.0);
    (offset + a0, offset + a1, t)
}

/// Resamples a short FIR filter from 48 kHz to `48 kHz * ratio` using a Hann-windowed sinc kernel.
fn resample_fir(src: &[f32], dst: &mut [f32], ratio: f64) {
    if (ratio - 1.0).abs() < 1.0e-6 && src.len() == dst.len() {
        dst.copy_from_slice(src);
        return;
    }

    const HALF_WIDTH: isize = 8;
    // Low-pass cutoff avoids aliasing when downsampling below 48 kHz.
    let cutoff = ratio.min(1.0);
    let gain = 1.0 / ratio;

    for (n, out) in dst.iter_mut().enumerate() {
        let center = n as f64 / ratio;
        let base = center.floor() as isize;
        let mut acc = 0.0f64;
        for offset in -HALF_WIDTH..=HALF_WIDTH {
            let idx = base + offset;
            if idx < 0 || idx as usize >= src.len() {
                continue;
            }
            let x = center - idx as f64;
            let sinc_arg = std::f64::consts::PI * cutoff * x;
            let sinc = if sinc_arg.abs() < 1.0e-12 {
                1.0
            } else {
                sinc_arg.sin() / sinc_arg
            };
            let win_arg = std::f64::consts::PI * (x / (HALF_WIDTH as f64) + 1.0);
            let window = if x.abs() >= HALF_WIDTH as f64 {
                0.0
            } else {
                0.5 * (1.0 - win_arg.cos())
            };
            acc += f64::from(src[idx as usize]) * cutoff * sinc * window;
        }
        *out = (acc * gain) as f32;
    }
}
