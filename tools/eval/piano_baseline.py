# /// script
# requires-python = ">=3.10"
# dependencies = ["numpy>=1.26", "scipy>=1.11", "soundfile>=0.12"]
# ///
"""Measure the factory piano against all locked Steinway B character captures.

Prepare the recordings with piano_character.py REFERENCE prepare, then run
piano_baseline.py REFERENCE WORKER OUTPUT. The report retains paired measurements
for each note so later comparisons can use the same keys and reference masks.
"""

import argparse
import json
from math import gcd
from pathlib import Path

import numpy as np
import physical_mel as mel
import piano_character as character
import scipy
import soundfile as sf
from fit_worker import Renderer
from scipy.signal import resample_poly, stft

PHASES = {"attack": (0, 0.15), "body": (0.15, 1), "tail": (1, 3)}
RENDER_RATE = 48_000


def resample(x, source, target):
    common = gcd(source, target)
    return resample_poly(x, target // common, source // common)


def phase_errors(reference, candidate, recording):
    """Compare aligned three-second notes; measure noise on the full recording."""
    samples = 3 * mel.RATE
    context = samples + max(mel.WINDOWS) // 2
    if min(len(reference), len(candidate)) < context:
        raise ValueError("incomplete three-second note or missing STFT context")
    audio = np.stack([reference[:context], candidate[:context]])
    rms = np.sqrt(np.mean(audio[:, :samples] ** 2, axis=1))
    if not np.isfinite(audio).all() or np.any(rms < 1e-8):
        raise ValueError("invalid or silent note")
    ref, syn = audio * (0.1 / rms[:, None])
    gain = 0.1 / rms[0]
    errors = {phase: [] for phase in PHASES}
    coverage = {phase: [] for phase in PHASES}
    for window in mel.WINDOWS:
        raw = mel.mel_power(recording, window)
        floor = np.percentile(raw, 10, axis=-1)[:, None] * gain**2
        ref_power, syn_power = mel.mel_power(np.stack([ref, syn]), window)
        clear = ref_power > np.maximum(10 * floor, 1e-20)
        delta = abs(
            np.log1p(mel.COMPRESSION * ref_power)
            - np.log1p(mel.COMPRESSION * syn_power)
        )
        times = np.arange(delta.shape[-1]) * mel.HOP / mel.RATE
        for phase, (start, stop) in PHASES.items():
            rows = (times >= start) & (times < stop)
            valid = clear[:, rows]
            coverage[phase].append(int(valid.sum()))
            if valid.any():
                errors[phase].append(float(delta[:, rows][valid].mean()))
    return {
        phase: float(np.mean(values)) if len(values) == len(mel.WINDOWS) else None
        for phase, values in errors.items()
    }, coverage


def paired(reference, candidate):
    return {
        key: float(value) if np.isfinite(value) else None
        for key, value in (("reference", reference), ("model", candidate))
    }


def level_margin(recording, onset):
    """Broadband signal-to-floor margin in the character level measurement interval."""
    rate = character.RATE
    hop = rate // 50
    frames = recording[: len(recording) // hop * hop].reshape(-1, hop)
    floor = np.percentile(np.mean(frames**2, axis=1), 10)
    early = recording[onset + rate // 20 : onset + rate // 2]
    return float(10 * np.log10(np.mean(early**2) / max(floor, 1e-20)))


def onset_band_share(audio):
    """Energy share in dB for the two upper octaves, by time after onset."""
    frequencies, times, spectra = stft(
        audio[: int(0.17 * character.RATE)], fs=character.RATE,
        nperseg=512, noverlap=384, padded=False,
    )
    power = abs(spectra) ** 2
    whole = (frequencies >= 125) & (frequencies < 8000)
    shares = {}
    for start, stop in ((0, 30), (30, 80), (80, 150)):
        frames = (times >= start / 1000) & (times < stop / 1000)
        total = power[whole][:, frames].sum()
        for lo, hi in ((2000, 4000), (4000, 8000)):
            band = (frequencies >= lo) & (frequencies < hi)
            fraction = power[band][:, frames].sum() / max(total, 1e-30)
            shares[f"{lo}-{hi}Hz_{start}-{stop}ms"] = float(
                10 * np.log10(max(fraction, 1e-30))
            )
    return shares


def note_result(capture, root, renderer, *, dials=None, attack_bands=False):
    path = root / capture["path"]
    if character.digest(path) != capture["sha256"]:
        raise ValueError(f"reference hash mismatch: {path.name}")
    audio, rate = sf.read(path, always_2d=True)
    recording = resample(audio.mean(axis=1), rate, character.RATE)
    tone = renderer.render(
        "piano", [capture], {}, 4.5, 4.5, rate=RENDER_RATE, dials=dials
    )[0]
    rendered = resample(tone, RENDER_RATE, character.RATE)
    start = character.onset(recording)
    ref = recording[start:]
    syn = rendered[character.onset(rendered) :]
    errors, coverage = phase_errors(
        resample(ref, character.RATE, mel.RATE),
        resample(syn, character.RATE, mel.RATE),
        resample(recording, character.RATE, mel.RATE),
    )
    pitch = capture["pitch"]
    if len(ref) < int(3.2 * character.RATE):
        raise ValueError(f"note too short for decay measurement: {path.name}")
    reference = character.measure(
        character.aligned(recording), pitch, character.noise_floor(recording)
    )
    model = character.measure(character.aligned(rendered), pitch)
    note = {
        "file": path.name,
        "pitch": pitch,
        "dynamic": capture["dynamic"],
        "velocity": capture["velocity"],
        "reference_onset_s": start / character.RATE,
        "level_margin_db": level_margin(recording, start),
        "log_mel_l1": errors,
        "valid_mel_cells_by_window": coverage,
        "level_db": paired(reference["level"][0], model["level"][0]),
    }
    if attack_bands:
        ref_bands, syn_bands = onset_band_share(ref), onset_band_share(syn)
        note["onset_band_share_db"] = {
            band: paired(ref_bands[band], syn_bands[band]) for band in ref_bands
        }
    if 21 <= pitch <= 52 and capture["dynamic"] in ("mf", "ff"):
        note["pulse_db"] = paired(reference["pulse"][0], model["pulse"][0])
    if 48 <= pitch <= 72:
        # Second half of decay: median partial slope integrated over 1..3 s.
        bands = [(0, 250), *character.BANDS[:6]]
        index = len(bands) + bands.index((2000, 4000))
        note["tail_drop_db"] = paired(
            -reference["decay"][index], -model["decay"][index]
        )
    return note


def differences(pairs):
    pairs = list(pairs)
    delta = [
        pair["model"] - pair["reference"]
        for pair in pairs
        if pair["reference"] is not None and pair["model"] is not None
    ]
    return {
        "eligible": len(pairs),
        "paired": len(delta),
        "bias_db": float(np.mean(delta)) if delta else None,
        "mae_db": float(np.mean(np.abs(delta))) if delta else None,
    }


def summarize(notes):
    phases = {}
    for phase in PHASES:
        values = [
            n["log_mel_l1"][phase] for n in notes if n["log_mel_l1"][phase] is not None
        ]
        if not values:
            raise ValueError(f"no valid observations in {phase}")
        phases[phase] = {"l1": float(np.mean(values)), "notes": len(values)}
    takes = {(n["pitch"], n["dynamic"]): n for n in notes}
    dynamics = {}
    for low, high in (("pp", "mf"), ("mf", "ff")):
        intervals = []
        for (pitch, dyn), louder in takes.items():
            quieter = takes.get((pitch, low))
            if dyn == high and quieter is not None:
                step = {
                    key: louder["level_db"][key] - quieter["level_db"][key]
                    for key in ("model", "reference")
                }
                if min(louder["level_margin_db"], quieter["level_margin_db"]) <= 10:
                    step["reference"] = None
                intervals.append(step)
        dynamics[f"{low}_to_{high}"] = differences(intervals)
    return {
        "log_mel_l1": float(np.mean([row["l1"] for row in phases.values()])),
        "phases": phases,
        "pulse_db": differences(n["pulse_db"] for n in notes if "pulse_db" in n),
        "tail_drop_db": differences(
            n["tail_drop_db"] for n in notes if "tail_drop_db" in n
        ),
        "dynamic_steps_db": dynamics,
    }


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    for name in ("reference", "worker", "output"):
        parser.add_argument(name, type=Path)
    parser.add_argument("--lock", type=Path, default=character.LOCK)
    parser.add_argument(
        "--source-revision", help="source revision used to build the worker"
    )
    args = parser.parse_args()
    renderer = Renderer(args.worker.resolve())
    notes = []
    try:
        for capture in character.read_lock(args.lock):
            notes.append(note_result(capture, args.reference, renderer))
            print(capture["path"], flush=True)
    finally:
        renderer.close()
    report = {
        "source_revision": args.source_revision,
        "worker_sha256": character.digest(args.worker),
        "capture_manifest_sha256": character.digest(args.lock),
        "analysis_sha256": {
            p.name: character.digest(p)
            for p in map(Path, (__file__, mel.__file__, character.__file__))
        },
        "versions": {
            "numpy": np.__version__,
            "scipy": scipy.__version__,
            "soundfile": sf.__version__,
        },
        "piano_defaults": renderer.defaults["piano"],
        "render_rate": RENDER_RATE,
        "character_rate": character.RATE,
        "mel": mel.configuration()
        | {
            "duration_s": 3,
            "phases_s": PHASES,
            "noise_margin_db": 10,
            "loss": "L1 over reference-valid cells; equal windows, notes within phase, then phases",
        },
        "summary": summarize(notes),
        "notes": notes,
    }
    del report["mel"]["attack_frames"]
    args.output.write_text(
        json.dumps(report, indent=2, allow_nan=False) + "\n", encoding="utf-8"
    )


if __name__ == "__main__":
    main()
