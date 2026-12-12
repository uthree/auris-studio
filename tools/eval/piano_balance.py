# /// script
# requires-python = ">=3.10"
# dependencies = ["numpy>=1.26", "scipy>=1.11", "soundfile>=0.12"]
# ///
"""Where the factory piano's per-note band balance departs from the recordings.

For every note, the gain each band would need to match the recording is measured in the
attack (0-150 ms), the body (0.15-1 s) and the tail (1-3 s), as the median over clear
frames of the recording-to-model energy ratio after both are scaled to the same whole-note
level. The gains are then split into a smooth trend over pitch for each dynamic and what
is left for each note, and the leftovers of the same key at two dynamics are compared with
those of neighbouring keys: a part shared by one key across dynamics belongs to that key's
strings and hammer, a part that is not is the take.
"""

import argparse
import json
from pathlib import Path

import numpy as np
import piano_baseline as baseline
import piano_board_ir as board
import piano_character as character
from fit_worker import Renderer
from piano_radiation import locked_take

RATE = board.RATE
SPAN = board.SPAN
PHASES = {"attack": slice(0, 30), "body": slice(30, 64), "tail": slice(64, 84)}
KNEE = 1e-5
DYNAMICS = ("pp", "mf", "ff")


def gains(reference, model):
    """Band-by-phase gain in dB that would bring the model to the recording."""
    reference = reference[:SPAN]
    reference = np.pad(reference, (0, SPAN - len(reference)))
    model = model[:SPAN]
    norm = np.mean(model**2)
    reference = reference * np.sqrt(norm / np.mean(reference**2))
    target = board.band_energies(board.spectrum(reference), 0)
    synth = board.band_energies(board.spectrum(model), 0)
    return target, synth, norm


def floor_of(recording, scale):
    whole = board.spectrum(recording[: board.FFT] * scale)
    hop = RATE // 10
    out = []
    for band in range(len(board.CENTRES)):
        signal = np.fft.irfft(whole * board.MASKS[band], board.FFT)
        signal = signal[: min(len(recording), board.FFT)]
        framed = signal[: len(signal) // hop * hop].reshape(-1, hop)
        out.append(np.percentile(np.mean(framed**2, axis=1), 10))
    return np.array(out)


def measure(items, renderer):
    captures = [c for _, c in items]
    renders = renderer.render(
        "piano", captures, {}, 4.5, 4.5, rate=baseline.RENDER_RATE
    )
    rows = []
    for (root, capture), render in zip(items, renders, strict=True):
        record = locked_take(root, capture)
        reference = record[character.onset(record) :]
        model = baseline.resample(render, baseline.RENDER_RATE, RATE)
        model = model[character.onset(model) :]
        target, synth, norm = gains(reference, model)
        head = reference[:SPAN]
        scale = np.sqrt(norm / np.mean(head**2)) if len(head) else 1.0
        floor = floor_of(record, scale)
        clear = (target > 10 * floor[:, None]) & (target > KNEE * norm)
        clear &= synth > KNEE * norm * 1e-2
        ratio = 10 * np.log10(np.maximum(target, 1e-30) / np.maximum(synth, 1e-30))
        row = {"pitch": capture["pitch"], "dynamic": capture["dynamic"]}
        levels = {
            "": ratio,
            "recording_": 10 * np.log10(np.maximum(target, 1e-30) / norm),
            "model_": 10 * np.log10(np.maximum(synth, 1e-30) / norm),
        }
        for phase, frames in PHASES.items():
            for prefix, level in levels.items():
                values = []
                for band in range(len(board.CENTRES)):
                    ok = clear[band, frames]
                    values.append(
                        float(np.median(level[band, frames][ok]))
                        if ok.sum() >= 3
                        else None
                    )
                row[prefix + phase] = values
        rows.append(row)
    return rows


def matrix(rows, phase):
    return np.array(
        [[np.nan if v is None else v for v in row[phase]] for row in rows], dtype=float
    )


def trend(rows, values, degree=2):
    """Per band and dynamic, a polynomial over pitch; returns the fitted values."""
    fitted = np.full_like(values, np.nan)
    pitches = np.array([r["pitch"] for r in rows], dtype=float)
    dynamics = np.array([r["dynamic"] for r in rows])
    for dynamic in DYNAMICS:
        members = dynamics == dynamic
        for band in range(values.shape[1]):
            ok = members & np.isfinite(values[:, band])
            if ok.sum() <= degree + 2:
                continue
            coeff = np.polyfit(pitches[ok], values[ok, band], degree)
            fitted[members, band] = np.polyval(coeff, pitches[members])
    return fitted


def paired_correlation(rows, residual, *, same_key):
    """Correlation of residual band profiles between mf and ff notes.

    `same_key` pairs each key's mf with its own ff; otherwise with the ff of the
    nearest other key, as the control.
    """
    by = {(r["pitch"], r["dynamic"]): i for i, r in enumerate(rows)}
    ff_keys = sorted(p for p, d in by if d == "ff")
    xs, ys = [], []
    for pitch in sorted(p for p, d in by if d == "mf"):
        if same_key:
            partner = pitch if pitch in ff_keys else None
        else:
            others = [p for p in ff_keys if p != pitch]
            partner = min(others, key=lambda p: abs(p - pitch)) if others else None
        if partner is None:
            continue
        a, b = residual[by[pitch, "mf"]], residual[by[partner, "ff"]]
        ok = np.isfinite(a) & np.isfinite(b)
        xs.extend(a[ok])
        ys.extend(b[ok])
    return float(np.corrcoef(xs, ys)[0, 1]), len(xs)


def summarize(rows):
    out = {}
    dynamics = np.array([r["dynamic"] for r in rows])
    for phase in [p + q for p in ("", "recording_", "model_") for q in PHASES]:
        values = matrix(rows, phase)
        fitted = trend(rows, values)
        residual = values - fitted
        total = np.nanvar(values)
        out[phase] = {
            "mean_by_dynamic_db": {
                d: np.nanmean(values[dynamics == d], axis=0).round(2).tolist()
                for d in DYNAMICS
                if (dynamics == d).any()
            },
            "spread_db": float(np.sqrt(total)),
            "residual_spread_db": float(np.sqrt(np.nanvar(residual))),
            "explained_by_trend": float(1 - np.nanvar(residual) / total),
            "mf_ff_same_key_r": paired_correlation(rows, residual, same_key=True),
            "mf_ff_neighbour_key_r": paired_correlation(rows, residual, same_key=False),
        }
    attack = matrix(rows, "attack") - trend(rows, matrix(rows, "attack"))
    tail = matrix(rows, "tail") - trend(rows, matrix(rows, "tail"))
    ok = np.isfinite(attack) & np.isfinite(tail)
    out["attack_tail_residual_r"] = float(np.corrcoef(attack[ok], tail[ok])[0, 1])
    return out


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("reference", type=Path)
    parser.add_argument("worker", type=Path)
    parser.add_argument("output", type=Path)
    parser.add_argument(
        "--held",
        action="append",
        nargs=2,
        type=Path,
        default=[],
        metavar=("RECORDINGS", "LOCK"),
    )
    parser.add_argument("--low", type=int, default=48)
    parser.add_argument("--high", type=int, default=76)
    args = parser.parse_args()
    items = [
        (args.reference, c)
        for c in character.read_lock()
        if args.low <= c["pitch"] <= args.high
    ] + [
        (root, c)
        for root, lock in args.held
        for c in character.read_lock(lock)
        if args.low <= c["pitch"] <= args.high
    ]
    items.sort(key=lambda item: (item[1]["pitch"], DYNAMICS.index(item[1]["dynamic"])))
    renderer = Renderer(args.worker.resolve())
    try:
        rows = measure(items, renderer)
    finally:
        renderer.close()
    summary = summarize(rows)
    for phase in [p + q for p in ("", "recording_", "model_") for q in PHASES]:
        s = summary[phase]
        print(
            f"{phase:16s} spread {s['spread_db']:.2f} dB, after trend "
            f"{s['residual_spread_db']:.2f} dB (trend explains "
            f"{100 * s['explained_by_trend']:.0f}%), mf-ff same key r="
            f"{s['mf_ff_same_key_r'][0]:.2f}, neighbour r="
            f"{s['mf_ff_neighbour_key_r'][0]:.2f}"
        )
    print(f"attack-tail residual r={summary['attack_tail_residual_r']:.2f}")
    args.output.write_text(
        json.dumps(
            {"bands_hz": board.CENTRES.tolist(), "summary": summary, "notes": rows},
            indent=1,
        )
        + "\n",
        encoding="utf-8",
    )


if __name__ == "__main__":
    main()
