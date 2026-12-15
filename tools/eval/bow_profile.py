# /// script
# requires-python = ">=3.10"
# dependencies = ["numpy>=1.26", "scipy>=1.11", "soundfile>=0.12"]
# ///
"""Measure how a bowed note's partials sit and move against the Iowa violin's sustained notes.

Where the bow meets the string shapes the spectrum: a string bowed at a fraction beta of its
length from the bridge is barely driven at the partials near whole multiples of 1/beta, so a
bow held at one place carves the same notches into every period, and a bow that a player keeps
moving does not. This reads each note's sustain, from 0.3 s after its onset for up to 1.5 s, in
frames of about 90 ms, and tracks every partial up to 10 kHz (at most 30).

* **envelope**: each partial's mean level in dB against the note's whole level.
* **notches**: how far the envelope departs from its own five-partial running median, as the
  root mean square over partials 2 to 20 — deep, regular notches read high.
* **wander**: how much each partial's level moves from frame to frame once the note's own level
  is taken out, as its standard deviation in dB, the median over partials 2 to 20; and the same
  for the spectral centroid, in per cent of its mean.
* **vibrato**: the standard deviation of the pitch, in cents.

    uv run tools/eval/bow_profile.py measure target/physical-reference <worker> [--json out.json]

`target/physical-reference` is what `fetch_physical_reference.py` downloads: the original
scale captures, of which the note lock `references/iowa-notes.json` gives each note's place.
"""

import argparse
import json
import sys
from pathlib import Path

import numpy as np
import soundfile as sf
from fit_worker import Renderer

LOCK = Path(__file__).parent / "references" / "iowa-notes.json"
START, LENGTH = 0.3, 1.5
FRAME_SECONDS, HOP_SECONDS = 0.09, 0.02
TOP_HZ, MOST = 10_000.0, 30
RANK = range(2, 21)
RATE = 48_000


def hertz(pitch, cents=0.0):
    return 440.0 * 2 ** ((pitch - 69 + cents / 100) / 12)


def onset(audio, rate):
    """The first moment the note is within 20 dB of its loudest 20 ms."""
    hop = int(0.005 * rate)
    power = np.array([np.mean(audio[i:i + 4 * hop] ** 2) for i in range(0, len(audio) - 4 * hop, hop)])
    if len(power) == 0:
        return 0
    return int(np.argmax(power > 0.01 * power.max())) * hop


def frames(audio, rate, f0):
    """Per frame: the pitch in hertz and the level of each partial in dB."""
    size = 1 << int(np.ceil(np.log2(FRAME_SECONDS * rate)))
    hop = int(HOP_SECONDS * rate)
    window = np.hanning(size)
    count = min(MOST, int(TOP_HZ / f0))
    pad = 4 * size
    hz = np.fft.rfftfreq(pad, 1 / rate)
    pitches, levels = [], []
    for start in range(0, len(audio) - size, hop):
        spectrum = np.abs(np.fft.rfft(audio[start:start + size] * window, pad))
        # The pitch, from the strongest of the first eight partials' peaks.
        estimates, weights = [], []
        for n in range(1, min(count, 8) + 1):
            band = (hz > n * f0 * 0.97) & (hz < n * f0 * 1.03)
            index = np.flatnonzero(band)
            peak = index[np.argmax(spectrum[index])]
            estimates.append(hz[peak] / n)
            weights.append(spectrum[peak])
        heard = float(np.average(estimates, weights=np.square(weights)))
        row = []
        for n in range(1, count + 1):
            band = (hz > n * heard - 0.3 * heard) & (hz < n * heard + 0.3 * heard)
            row.append(20 * np.log10(spectrum[band].max() + 1e-12))
        pitches.append(heard)
        levels.append(row)
    return np.array(pitches), np.array(levels)


def profile(audio, rate, f0):
    audio = np.asarray(audio, dtype=np.float64)
    begin = onset(audio, rate) + int(START * rate)
    # The stroke ends where its level first falls 8 dB under its median so far; a recorded
    # scale goes on to the next note, and the lock's stable end is not the stroke's.
    hop = int(0.05 * rate)
    level = np.array([10 * np.log10(np.mean(audio[i:i + hop] ** 2) + 1e-20)
                      for i in range(begin, len(audio) - hop, hop)])
    end = len(level)
    for index in range(4, len(level)):
        if level[index] < np.median(level[:index]) - 8:
            end = index
            break
    stop = begin + max(0, end - 3) * hop
    piece = audio[begin:min(stop, begin + int(LENGTH * rate))]
    if len(piece) < int(0.6 * rate):
        return None
    pitches, levels = frames(piece, rate, f0)
    power = 10 ** (levels / 10)
    whole = 10 * np.log10(power.sum(axis=1))
    relative = levels - whole[:, None]
    envelope = relative.mean(axis=0)
    count = envelope.size
    ranks = [n for n in RANK if n <= count]
    running = np.array([np.median(envelope[max(0, i - 2):i + 3]) for i in range(count)])
    notches = float(np.sqrt(np.mean([(envelope[n - 1] - running[n - 1]) ** 2 for n in ranks])))
    # A partial's own movement, about its mean, with the note's movement taken out.
    moving = relative - relative.mean(axis=0)
    wander = float(np.median([moving[:, n - 1].std() for n in ranks]))
    # How long a partial's movement lasts: the lag at which its autocorrelation, averaged over
    # partials 2 to 20, first falls under a half.
    correlation = np.zeros(moving.shape[0])
    for n in ranks:
        series = moving[:, n - 1]
        full = np.correlate(series, series, "full")[series.size - 1:]
        correlation += full / max(full[0], 1e-12)
    correlation /= len(ranks)
    below = np.flatnonzero(correlation < 0.5)
    memory = float((below[0] if below.size else correlation.size) * HOP_SECONDS)
    numbers = np.arange(1, count + 1)
    centroid = (power * numbers).sum(axis=1) / power.sum(axis=1)
    cents = 1200 * np.log2(pitches / np.median(pitches))
    return {"envelope": envelope.tolist(), "wander_by": [float(moving[:, i].std()) for i in range(count)],
            "notches": notches, "wander": wander, "memory": memory,
            "centroid": float(np.mean(centroid)),
            "centroid_wander": float(100 * centroid.std() / centroid.mean()),
            "vibrato": float(cents.std()), "level_wander": float(whole.std())}


def recorded(root):
    lock = json.loads(LOCK.read_text(encoding="utf-8"))
    rows = []
    for note in lock["notes"]:
        if note["model"] != "violin":
            continue
        path = root / note["source"]
        info = sf.info(str(path))
        start = int(note["offset_seconds"] * info.samplerate)
        stop = int(note["stable_end_seconds"] * info.samplerate)
        audio, rate = sf.read(str(path), start=start, stop=stop, always_2d=True)
        result = profile(audio.mean(axis=1), rate, hertz(note["pitch"], note["tuning_cents"]))
        if result is not None:
            rows.append({"pitch": note["pitch"], "velocity": note["velocity"], **result})
    return rows


def rendered(worker, notes, params, dials=None):
    renderer = Renderer(worker.resolve())
    try:
        seconds = START + LENGTH + 0.4
        requests = [{"pitch": note["pitch"], "velocity": note["velocity"]} for note in notes]
        audio = renderer.render("violin", requests, params, seconds, seconds, rate=RATE, dials=dials)
    finally:
        renderer.close()
    rows = []
    for note, samples in zip(notes, audio, strict=True):
        result = profile(samples, RATE, hertz(note["pitch"]))
        if result is None:
            continue
        rows.append({"pitch": note["pitch"], "velocity": note["velocity"], **result})
    return rows


SCALARS = ("notches", "wander", "memory", "centroid", "centroid_wander", "vibrato", "level_wander")


def summary(rows):
    out = {}
    for velocity in sorted({row["velocity"] for row in rows}):
        group = [row for row in rows if row["velocity"] == velocity]
        out[f"{velocity:.2f}"] = {key: float(np.median([row[key] for row in group])) for key in SCALARS}
    out["all"] = {key: float(np.median([row[key] for row in rows])) for key in SCALARS}
    return out


def envelope_distance(reference, model):
    """Mean absolute difference of the partial envelopes, 1 to 20, note by note, in dB."""
    by = {(row["pitch"], row["velocity"]): row for row in reference}
    errors = []
    for row in model:
        other = by.get((row["pitch"], row["velocity"]))
        if other is None:
            continue
        count = min(20, len(row["envelope"]), len(other["envelope"]))
        errors.append(np.mean(np.abs(np.subtract(row["envelope"][:count], other["envelope"][:count]))))
    return float(np.mean(errors))


def main():
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("command", choices=("measure",))
    parser.add_argument("root", type=Path)
    parser.add_argument("worker", type=Path, nargs="*")
    parser.add_argument("--params", default='{"players": 1, "instrument": 1}',
                        help="the Strings' parameters, as JSON")
    parser.add_argument("--dials", default=None, help="calibration dials, as JSON")
    parser.add_argument("--json", type=Path)
    args = parser.parse_args()
    reference = recorded(args.root)
    report = {"recorded": summary(reference), "builds": {}}
    print("recorded  ", json.dumps(report["recorded"]["all"]))
    notes = [{"pitch": row["pitch"], "velocity": row["velocity"]} for row in reference]
    params = json.loads(args.params)
    dials = {int(k): v for k, v in json.loads(args.dials).items()} if args.dials else None
    for worker in args.worker:
        rows = rendered(worker, notes, params, dials)
        report["builds"][str(worker)] = {"summary": summary(rows),
                                         "envelope_db": envelope_distance(reference, rows),
                                         "notes": rows}
        print(f"{worker.parent.name:10s}", json.dumps(report["builds"][str(worker)]["summary"]["all"]),
              f"envelope {report['builds'][str(worker)]['envelope_db']:.2f} dB")
    report["recorded_notes"] = reference
    if args.json:
        args.json.write_text(json.dumps(report, indent=1) + "\n", encoding="utf-8")


if __name__ == "__main__":
    sys.exit(main())
