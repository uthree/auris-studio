# /// script
# requires-python = ">=3.10"
# dependencies = ["numpy>=1.26", "scipy>=1.11", "soundfile>=0.12"]
# ///
"""Measure high-time-resolution attack onset behaviour of the physical piano vs Iowa Steinway B.

Human timbre perception is most sensitive in the first 30 ms of a note. While `piano_register.py`
evaluates 50–400 ms spectral balance and multi-second decay, this tool inspects the 0–40 ms attack
at 0.5–1 ms resolution:

- `rise_ms`: 20 dB-to-3 dB rise time of the broadband 2 ms RMS envelope (ms)
- `peak_ms`: time from sub-millisecond onset to the initial envelope peak (ms)
- `env_mae`: 0–30 ms 1 ms-hop band-envelope trajectory MAE across 5 frequency bands (dB rel body)
- `slice_mae`: time-sliced band balance MAE over 0–4, 4–12, 12–30, 30–80, and 80–250 ms (dB)
- `centroid_err`: relative spectral centroid error in the 0–4 ms and 12–30 ms attack slices (%)

Usage:
    uv run tools/eval/piano_attack.py <reference-dir> evaluate <before-worker> <after-worker> <out.json>
"""

import argparse
import json
import struct
import subprocess
from math import gcd
from pathlib import Path

import numpy as np
import soundfile as sf
from scipy.signal import butter, resample_poly, sosfiltfilt

REPO = Path(__file__).resolve().parents[2]
LOCK = REPO / "tools/eval/references/piano-register-captures.json"
RATE = 48_000
SECONDS = 1.2

BANDS = (
    ("low_60_400", 60.0, 400.0),
    ("mid_400_1500", 400.0, 1_500.0),
    ("himid_1500_4000", 1_500.0, 4_000.0),
    ("brill_4000_8000", 4_000.0, 8_000.0),
    ("air_8000_16000", 8_000.0, 16_000.0),
)

SLICES = (
    ("0_4ms", 0.000, 0.004),
    ("4_12ms", 0.004, 0.012),
    ("12_30ms", 0.012, 0.030),
    ("30_80ms", 0.030, 0.080),
    ("80_250ms", 0.080, 0.250),
)


class Worker:
    """A running `physical_fit_render`: JSON lines in, length-prefixed float32 PCM out."""

    def __init__(self, executable: Path):
        self.process = subprocess.Popen(
            [str(executable)], stdin=subprocess.PIPE, stdout=subprocess.PIPE
        )

    def render(self, pitch: int, velocity: float, seconds: float = SECONDS) -> np.ndarray:
        req = {
            "model": "piano",
            "notes": [{"pitch": pitch, "velocity": velocity, "tuning_cents": 0.0}],
            "seconds": seconds,
            "hold": seconds,
            "params": {},
            "sample_rate": RATE,
        }
        assert self.process.stdin is not None and self.process.stdout is not None
        self.process.stdin.write((json.dumps(req) + "\n").encode())
        self.process.stdin.flush()
        header = self.process.stdout.read(4)
        if len(header) != 4:
            raise RuntimeError("worker closed before its PCM header")
        (count,) = struct.unpack("<I", header)
        data = self.process.stdout.read(count * 4)
        return np.frombuffer(data, dtype="<f4").astype(np.float64)

    def close(self) -> None:
        if self.process.stdin is not None:
            self.process.stdin.close()
        self.process.wait()


def fine_onset(x: np.ndarray, rate: int = RATE) -> int:
    """Sub-millisecond onset: first sample rising above -30 dB relative to the initial peak."""
    win = max(1, int(0.0005 * rate))
    energy = np.sqrt(np.convolve(x**2, np.ones(win) / win, mode="same"))
    peak_idx = int(np.argmax(energy))
    peak = energy[peak_idx]
    if peak <= 1e-12:
        return 0
    above = np.where(energy > peak * 10 ** (-10.0 / 20.0))[0]
    first_hi = int(above[0]) if len(above) else peak_idx
    thresh = peak * 10 ** (-30.0 / 20.0)
    idx = first_hi
    while idx > 0 and energy[idx] > thresh:
        idx -= 1
    return idx


def load_recording(path: Path, rate: int = RATE) -> np.ndarray:
    audio, sr = sf.read(path, always_2d=True)
    mono = audio.mean(axis=1)
    if sr != rate:
        divisor = gcd(sr, rate)
        mono = resample_poly(mono, rate // divisor, sr // divisor)
    return mono


def measure_attack(x: np.ndarray, rate: int = RATE) -> dict:
    """Compute high-resolution transient features on an onset-aligned waveform."""
    body_seg = x[int(0.05 * rate) : int(0.25 * rate)]
    body_rms = float(np.sqrt(np.mean(body_seg**2))) + 1e-12
    xn = x / body_rms

    # 2 ms Hann RMS envelope at 0.5 ms hop over 0–40 ms
    win = int(0.002 * rate)
    hop = int(0.0005 * rate)
    hann = np.hanning(win)
    hann /= np.sqrt(np.sum(hann**2))
    env = []
    for start in range(0, int(0.040 * rate), hop):
        seg = xn[start : start + win]
        if len(seg) < win:
            seg = np.pad(seg, (0, win - len(seg)))
        env.append(float(np.sqrt(np.sum((seg * hann) ** 2))) + 1e-12)
    env_db = 20.0 * np.log10(np.array(env))
    pk_db = float(np.max(env_db))
    pk_ms = float(int(np.argmax(env_db)) * 0.5)
    t_m20 = next((i * 0.5 for i, v in enumerate(env_db) if v >= pk_db - 20.0), 0.0)
    t_m3 = next((i * 0.5 for i, v in enumerate(env_db) if v >= pk_db - 3.0), pk_ms)
    rise_ms = float(max(0.0, t_m3 - t_m20))

    # Time-sliced band energies (dB rel body) and spectral centroid
    slices = {}
    centroids = {}
    for sname, t0, t1 in SLICES:
        seg = xn[int(t0 * rate) : int(t1 * rate)]
        if len(seg) < 16:
            seg = np.pad(seg, (0, 16 - len(seg)))
        nfft = max(2048, 1 << int(np.ceil(np.log2(len(seg) * 4))))
        sw = np.hanning(len(seg))
        spec = np.abs(np.fft.rfft(seg * sw, nfft)) ** 2 / (np.sum(sw**2) * rate + 1e-30)
        freqs = np.fft.rfftfreq(nfft, 1.0 / rate)
        slices[sname] = {
            bname: float(
                10.0 * np.log10(np.sum(spec[(freqs >= lo) & (freqs < hi)]) + 1e-20)
            )
            for bname, lo, hi in BANDS
        }
        mask = (freqs >= 60.0) & (freqs < 16_000.0)
        mag = np.sqrt(spec[mask])
        centroids[sname] = float(np.sum(freqs[mask] * mag) / (np.sum(mag) + 1e-20))

    # 1 ms hop bandpass envelope trajectories over 0–30 ms
    traj = {}
    seg60 = xn[: int(0.060 * rate)]
    if len(seg60) < int(0.060 * rate):
        seg60 = np.pad(seg60, (0, int(0.060 * rate) - len(seg60)))
    nyq = rate / 2.0
    for bname, lo, hi in BANDS:
        sos = butter(3, [lo / nyq, hi / nyq], btype="band", output="sos")
        band = sosfiltfilt(sos, seg60)
        ms_db = []
        frame = int(0.002 * rate)
        for ms in range(30):
            s = int(ms * 0.001 * rate)
            e = float(np.sqrt(np.mean(band[s : s + frame] ** 2))) + 1e-12
            ms_db.append(20.0 * np.log10(e))
        traj[bname] = ms_db

    return {
        "rise_ms": rise_ms,
        "peak_ms": pk_ms,
        "slices": slices,
        "centroids": centroids,
        "traj": traj,
    }


def attack_losses(rec: dict, mod: dict) -> dict[str, float]:
    """Summary distances between rendered and recorded 0–30 ms attack measurements."""
    env_diffs = [
        float(np.mean(np.abs(np.array(mod["traj"][b]) - np.array(rec["traj"][b]))))
        for b, _, _ in BANDS
    ]
    slice_diffs = [
        abs(mod["slices"][s][b] - rec["slices"][s][b])
        for s, _, _ in SLICES[:3]
        for b, _, _ in BANDS
    ]
    cent_0_4 = abs(mod["centroids"]["0_4ms"] - rec["centroids"]["0_4ms"]) / max(
        rec["centroids"]["0_4ms"], 1.0
    )
    cent_12_30 = abs(mod["centroids"]["12_30ms"] - rec["centroids"]["12_30ms"]) / max(
        rec["centroids"]["12_30ms"], 1.0
    )
    return {
        "rise_err_ms": abs(mod["rise_ms"] - rec["rise_ms"]),
        "peak_err_ms": abs(mod["peak_ms"] - rec["peak_ms"]),
        "env_mae_db": float(np.mean(env_diffs)),
        "attack_slice_mae_db": float(np.mean(slice_diffs)),
        "centroid_err_pct": float(50.0 * (cent_0_4 + cent_12_30)),
    }


def evaluate(reference: Path, before: Path, after: Path, output: Path) -> None:
    captures = [
        c for c in json.loads(LOCK.read_text(encoding="utf-8"))["captures"] if c["fit"]
    ]
    recorded = {}
    for cap in captures:
        path = reference / cap["path"]
        if not path.exists():
            continue
        label = f"{cap['dynamic']}.{path.name.split('.')[2]}"
        raw = load_recording(path)
        recorded[label] = (cap, measure_attack(raw[fine_onset(raw) :]))

    report: dict = {"notes": {}, "summary": {}}
    for side, exe in (("before", before), ("after", after)):
        worker = Worker(exe)
        for label, (cap, rec_m) in recorded.items():
            y = worker.render(cap["pitch"], cap["velocity"])
            mod_m = measure_attack(y[fine_onset(y) :])
            report["notes"].setdefault(label, {})[side] = attack_losses(rec_m, mod_m)
        worker.close()

    keys = ("rise_err_ms", "peak_err_ms", "env_mae_db", "attack_slice_mae_db", "centroid_err_pct")
    for key in keys:
        b_mean = float(np.mean([v["before"][key] for v in report["notes"].values()]))
        a_mean = float(np.mean([v["after"][key] for v in report["notes"].values()]))
        report["summary"][key] = {"before": b_mean, "after": a_mean}
        unit = "ms" if key.endswith("_ms") else ("%" if key.endswith("_pct") else "dB")
        print(f"{key:22s} {b_mean:6.2f} {unit} -> {a_mean:6.2f} {unit}")

    output.parent.mkdir(parents=True, exist_ok=True)
    output.write_text(json.dumps(report, indent=2) + "\n", encoding="utf-8")


def main() -> None:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("reference", type=Path, help="Directory with Iowa Steinway captures")
    sub = parser.add_subparsers(dest="command", required=True)
    ev = sub.add_parser("evaluate", help="Compare before and after workers on 0–40 ms attacks")
    ev.add_argument("before", type=Path)
    ev.add_argument("after", type=Path)
    ev.add_argument("output", type=Path)
    args = parser.parse_args()
    if args.command == "evaluate":
        evaluate(args.reference, args.before, args.after, args.output)


if __name__ == "__main__":
    main()
