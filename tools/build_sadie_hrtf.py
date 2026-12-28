"""Generate the compact minimum-phase HRTF table from SADIE II Subject D1 (KU100).

Source dataset:
  SADIE II Database (University of York, AudioLab), Subject D1 (Neumann KU100),
  48 kHz 24-bit 256-tap FIR SOFA (`D1_48K_24bit_256tap_FIR_SOFA.sofa`).
  License: Apache License, Version 2.0 (see `licenses/sadie-ii.txt`).
  DOI: https://doi.org/10.5281/zenodo.10886409

Usage:
  uv run --python 3.13 --with h5py --with numpy python tools/build_sadie_hrtf.py \
      path/to/D1_48K_24bit_256tap_FIR_SOFA.sofa \
      crates/auris-dsp/src/spatial/sadie2_d1_48k.bin
"""

from __future__ import annotations

import argparse
import struct
from pathlib import Path

import h5py
import numpy as np

MAGIC = b"AHRF"
VERSION = 1
TAPS = 96
SAMPLE_RATE = 48_000
N_FFT = 512

# Elevation rings in degrees and the number of azimuth steps on the left
# hemisphere [0, 180] (inclusive of both endpoints, except at the poles).
RINGS: list[tuple[int, int]] = [
    (-90, 1),
    (-75, 7),
    (-60, 10),
    (-45, 13),
    (-30, 19),
    (-15, 19),
    (0, 19),
    (15, 19),
    (30, 19),
    (45, 13),
    (60, 10),
    (75, 7),
    (90, 1),
]


def min_phase_from_magnitude(mag: np.ndarray, n_fft: int = N_FFT) -> np.ndarray:
    """Reconstruct a causal minimum-phase impulse response from a magnitude spectrum."""
    log_mag = np.log(np.maximum(mag, 1.0e-8))
    cepstrum = np.fft.irfft(log_mag, n=n_fft)
    window = np.zeros(n_fft, dtype=np.float64)
    window[0] = 1.0
    window[1 : n_fft // 2] = 2.0
    window[n_fft // 2] = 1.0
    min_spectrum = np.exp(np.fft.rfft(cepstrum * window, n=n_fft))
    return np.fft.irfft(min_spectrum, n=n_fft)


def estimate_itd_samples(left: np.ndarray, right: np.ndarray, fs: float) -> float:
    """Estimate interaural time difference (right minus left, in samples) below 3 kHz."""
    n_fft = 1024
    spec_l = np.fft.rfft(left, n=n_fft)
    spec_r = np.fft.rfft(right, n=n_fft)
    freqs = np.fft.rfftfreq(n_fft, 1.0 / fs)
    mask = freqs <= 3000.0
    xcorr = np.fft.irfft(spec_r * np.conj(spec_l) * mask, n=n_fft)

    max_lag = 60
    lags = np.arange(-max_lag, max_lag + 1)
    vals = np.array([xcorr[lag % n_fft] for lag in lags], dtype=np.float64)
    peak = int(np.argmax(vals))
    lag = float(lags[peak])
    if 0 < peak < len(vals) - 1:
        y0, y1, y2 = vals[peak - 1], vals[peak], vals[peak + 1]
        denom = y0 - 2.0 * y1 + y2
        if abs(denom) > 1.0e-12:
            lag += 0.5 * (y0 - y2) / denom
    return lag


def build_table(sofa_path: Path, out_path: Path) -> None:
    """Extract, symmetrize, convert to minimum phase, and pack the HRIR table."""
    with h5py.File(sofa_path, "r") as handle:
        fs = float(handle["Data.SamplingRate"][0])
        if abs(fs - SAMPLE_RATE) > 0.5:
            raise ValueError(f"Expected {SAMPLE_RATE} Hz SOFA, got {fs} Hz")
        positions = np.asarray(handle["SourcePosition"][:], dtype=np.float64)
        irs = np.asarray(handle["Data.IR"][:], dtype=np.float64)

    # Half-cosine taper over the last 8 taps so truncation never clicks.
    taper = np.ones(TAPS, dtype=np.float64)
    fade_len = 8
    taper[-fade_len:] = 0.5 * (
        1.0 + np.cos(np.pi * np.arange(1, fade_len + 1) / (fade_len + 1))
    )

    entries: list[tuple[float, np.ndarray, np.ndarray]] = []
    front_energy: float | None = None

    for el_deg, count in RINGS:
        azimuths = [0.0] if count == 1 else list(np.linspace(0.0, 180.0, count))
        for az_deg in azimuths:
            az_mirror = (360.0 - az_deg) % 360.0
            idx1 = int(
                np.argmin(
                    ((positions[:, 0] - az_deg + 180.0) % 360.0 - 180.0) ** 2
                    + (positions[:, 1] - el_deg) ** 2
                )
            )
            idx2 = int(
                np.argmin(
                    ((positions[:, 0] - az_mirror + 180.0) % 360.0 - 180.0) ** 2
                    + (positions[:, 1] - el_deg) ** 2
                )
            )

            # Symmetrize the KU100 pair so front (az = 0) and back (az = 180)
            # are perfectly balanced between left and right ears.
            mag_l1 = np.abs(np.fft.rfft(irs[idx1, 0], n=N_FFT))
            mag_r1 = np.abs(np.fft.rfft(irs[idx1, 1], n=N_FFT))
            mag_l2 = np.abs(np.fft.rfft(irs[idx2, 0], n=N_FFT))
            mag_r2 = np.abs(np.fft.rfft(irs[idx2, 1], n=N_FFT))

            mag_l = 0.5 * (mag_l1 + mag_r2)
            mag_r = 0.5 * (mag_r1 + mag_l2)

            mp_l = min_phase_from_magnitude(mag_l, N_FFT)[:TAPS] * taper
            mp_r = min_phase_from_magnitude(mag_r, N_FFT)[:TAPS] * taper

            itd1 = estimate_itd_samples(irs[idx1, 0], irs[idx1, 1], fs)
            itd2 = estimate_itd_samples(irs[idx2, 0], irs[idx2, 1], fs)
            itd = max(0.0, 0.5 * (itd1 - itd2))
            if az_deg in (0.0, 180.0) or abs(el_deg) == 90:
                itd = 0.0

            if el_deg == 0 and az_deg == 0.0:
                front_energy = float(np.sqrt(0.5 * (np.sum(mp_l**2) + np.sum(mp_r**2))))

            entries.append((itd, mp_l, mp_r))

    if front_energy is None or front_energy <= 0.0:
        raise RuntimeError("Front reference direction (0, 0) was not found")

    # Normalize so the frontal direction (az=0, el=0) has unit broadband RMS gain.
    norm_entries = [
        (itd, mp_l / front_energy, mp_r / front_energy) for itd, mp_l, mp_r in entries
    ]
    peak = max(
        float(max(np.max(np.abs(mp_l)), np.max(np.abs(mp_r))))
        for _, mp_l, mp_r in norm_entries
    )
    scale = peak / 32767.0

    out_path.parent.mkdir(parents=True, exist_ok=True)
    with out_path.open("wb") as out:
        out.write(struct.pack("<4sHHIf", MAGIC, VERSION, TAPS, SAMPLE_RATE, scale))
        for itd, mp_l, mp_r in norm_entries:
            q_l = np.clip(np.round(mp_l / scale), -32767, 32767).astype("<i2")
            q_r = np.clip(np.round(mp_r / scale), -32767, 32767).astype("<i2")
            out.write(struct.pack("<f", itd))
            out.write(q_l.tobytes())
            out.write(q_r.tobytes())

    print(
        f"Wrote {out_path} ({out_path.stat().st_size:,} bytes, "
        f"{len(norm_entries)} entries, peak={peak:.4f}, scale={scale:.6e})"
    )


def main() -> None:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("sofa", type=Path, help="Input SADIE II 48 kHz SOFA file")
    parser.add_argument("output", type=Path, help="Output compact binary table path")
    args = parser.parse_args()
    build_table(args.sofa, args.output)


if __name__ == "__main__":
    main()
