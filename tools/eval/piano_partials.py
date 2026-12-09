# /// script
# requires-python = ">=3.10"
# dependencies = ["numpy>=1.26", "scipy>=1.11", "soundfile>=0.12"]
# ///
"""Whether the factory piano's per-key colouring error follows frequency or the key.

Each partial's level is read from the recording and from the factory render, in the
attack (5-105 ms) and the tail (1-2 s), and their difference is taken after removing each
note's smooth spectral envelope. Two things are then compared:

* the same key at two dynamics (mf and ff): agreement means the error belongs to the key
  or to a frequency, not to the take;
* partials of different keys that fall at nearly the same frequency: agreement there,
  fading as the frequencies part, means a fixed colouring by frequency (soundboard, case,
  room, microphone), which a response with the right fine structure would fix. No
  agreement means the error belongs to each key's strings and hammer.

The same comparisons are made on the recording's and the model's own fine structure.
"""

import argparse
import json
from itertools import combinations, pairwise
from pathlib import Path

import numpy as np
import piano_baseline as baseline
import piano_character as character
from fit_worker import Renderer
from piano_radiation import locked_take
from scipy.ndimage import median_filter

RATE = character.RATE
WINDOWS = {"attack": (0.005, 0.105), "tail": (1.0, 2.0)}
TOP = 8000.0
RANGE_DB = 45.0
SEPARATIONS = ((0, 0.003), (0.003, 0.01), (0.01, 0.03), (0.03, 0.1), (0.1, 0.3))


def partial_levels(audio, pitch, window):
    """dB level of each partial in the window, or NaN where it is lost in the floor."""
    f, power = character.spectrum(audio, *window, pad=8)
    f0, b = character.fit_series(
        *character.spectrum(audio, 0.1, 0.6), character.hz(pitch)
    )
    out = []
    for k, centre in enumerate(character.series(f0, b, TOP), start=1):
        width = max(0.25 * f0, 4.0)
        near = (f > centre - width) & (f < centre + width)
        out.append((k, centre, 10 * np.log10(power[near].max() + 1e-30)))
    levels = np.array([v for _, _, v in out])
    levels[levels < levels.max() - RANGE_DB] = np.nan
    return [
        (k, c, None if np.isnan(v) else float(v)) for (k, c, _), v in zip(out, levels)
    ]


def fine(levels):
    """Each partial's level less the note's smooth envelope over partials."""
    values = np.array([np.nan if v is None else v for _, _, v in levels])
    filled = np.where(np.isfinite(values), values, np.nanmedian(values))
    envelope = median_filter(filled, size=7, mode="nearest")
    return values - envelope


def measure(items, renderer):
    captures = [c for _, c in items]
    renders = renderer.render(
        "piano", captures, {}, 4.5, 4.5, rate=baseline.RENDER_RATE
    )
    notes = []
    for (root, capture), render in zip(items, renders, strict=True):
        record = locked_take(root, capture)
        record = record[character.onset(record) :]
        model = baseline.resample(render, baseline.RENDER_RATE, RATE)
        model = model[character.onset(model) :]
        note = {"pitch": capture["pitch"], "dynamic": capture["dynamic"]}
        for name, window in WINDOWS.items():
            rec = partial_levels(record, capture["pitch"], window)
            syn = partial_levels(model, capture["pitch"], window)
            count = min(len(rec), len(syn))
            rec, syn = rec[:count], syn[:count]
            note[name] = {
                "hz": [c for _, c, _ in rec],
                "recording": fine(rec).tolist(),
                "model": fine(syn).tolist(),
            }
            note[name]["error"] = (
                np.array(note[name]["recording"]) - np.array(note[name]["model"])
            ).tolist()
        notes.append(note)
    return notes


def correlation(xs, ys):
    xs, ys = np.array(xs), np.array(ys)
    ok = np.isfinite(xs) & np.isfinite(ys)
    if ok.sum() < 20:
        return None, int(ok.sum())
    return float(np.corrcoef(xs[ok], ys[ok])[0, 1]), int(ok.sum())


def same_key(notes, window, field):
    by = {(n["pitch"], n["dynamic"]): n for n in notes}
    xs, ys = [], []
    for (pitch, dynamic), note in by.items():
        if dynamic != "mf" or (pitch, "ff") not in by:
            continue
        a, b = note[window][field], by[pitch, "ff"][window][field]
        count = min(len(a), len(b))
        xs.extend(a[:count])
        ys.extend(b[:count])
    return correlation(xs, ys)


def neighbour_by_number(notes, window, field):
    """The same partial number of the nearest other key, same dynamic."""
    xs, ys = [], []
    for dynamic in ("mf", "ff"):
        keyed = sorted(
            (n for n in notes if n["dynamic"] == dynamic), key=lambda n: n["pitch"]
        )
        for a, b in pairwise(keyed):
            count = min(len(a[window][field]), len(b[window][field]))
            xs.extend(a[window][field][:count])
            ys.extend(b[window][field][:count])
    return correlation(xs, ys)


def by_frequency(notes, window, field):
    """Partials of different keys, binned by how far apart their frequencies are."""
    points = [
        (n["pitch"], n["dynamic"], hz, value)
        for n in notes
        for hz, value in zip(n[window]["hz"], n[window][field], strict=True)
        if value is not None and np.isfinite(value)
    ]
    bins = {s: ([], []) for s in SEPARATIONS}
    for (pa, da, fa, va), (pb, db, fb, vb) in combinations(points, 2):
        if pa == pb or da != db:
            continue
        gap = abs(np.log(fa / fb))
        for low, high in SEPARATIONS:
            if low <= gap < high:
                bins[low, high][0].append(va)
                bins[low, high][1].append(vb)
                break
    return {
        f"{low:.3f}-{high:.3f}": correlation(*pair)
        for (low, high), pair in bins.items()
    }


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
        if args.low <= c["pitch"] <= args.high and c["dynamic"] in ("mf", "ff")
    ] + [
        (root, c)
        for root, lock in args.held
        for c in character.read_lock(lock)
        if args.low <= c["pitch"] <= args.high and c["dynamic"] in ("mf", "ff")
    ]
    renderer = Renderer(args.worker.resolve())
    try:
        notes = measure(items, renderer)
    finally:
        renderer.close()
    summary = {}
    for window in WINDOWS:
        for field in ("error", "recording", "model"):
            entry = {
                "same_key_mf_ff": same_key(notes, window, field),
                "neighbour_key_same_number": neighbour_by_number(notes, window, field),
                "other_keys_by_frequency_gap": by_frequency(notes, window, field),
                "spread_db": float(
                    np.nanstd(
                        np.concatenate([n[window][field] for n in notes]).astype(float)
                    )
                ),
            }
            summary[f"{window}_{field}"] = entry
            gaps = " ".join(
                f"{k}:{'-' if v[0] is None else f'{v[0]:.2f}'}"
                for k, v in entry["other_keys_by_frequency_gap"].items()
            )
            print(
                f"{window:6s} {field:9s} spread {entry['spread_db']:.1f} dB | same key "
                f"{entry['same_key_mf_ff'][0]:.2f} | neighbour same n "
                f"{entry['neighbour_key_same_number'][0]:.2f} | other keys by gap {gaps}",
                flush=True,
            )
    args.output.write_text(
        json.dumps({"summary": summary, "notes": notes}) + "\n", encoding="utf-8"
    )


if __name__ == "__main__":
    main()
