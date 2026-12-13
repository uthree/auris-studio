# /// script
# requires-python = ">=3.10"
# dependencies = ["numpy", "pyloudnorm>=0.2", "soundfile"]
# ///
"""Build a self-contained listening test from two piano_performance workers."""

import argparse
import base64
import io
import json
import subprocess
from pathlib import Path

import numpy as np
import pyloudnorm as pyln
import soundfile as sf

RATE = 48_000
SECONDS = 7


def passage(case):
    seq = []

    def note(t, k, v, d):
        seq.extend([(round(t * RATE), 144, k, v), (round((t + d) * RATE), 128, k, 0)])

    def pedal(t, v):
        seq.append((round(t * RATE), 176, 64, v))

    if case == 0:
        pedal(0.08, 127)
        for i, k in enumerate([37, 56, 65, 61, 53, 49, 56, 65, 61, 53]):
            note(0.14 + 0.39 * i, k, [39, 31, 42, 36, 32, 34, 26, 31, 28, 25][i], 0.22)
        pedal(6.2, 0)
    if case == 1:
        for j, (b, m) in enumerate([(42, 78), (44, 80), (37, 77)]):
            t = 0.14 + j * 1.86
            note(t, b, 48, 0.3)
            pedal(t + 0.03, 127)
            for i, k in enumerate([m, m + 4, m + 7, m + 12, m + 7, m + 4]):
                note(t + 0.12 + i * 0.23, k, 48 + 6 * i, 0.21)
            pedal(t + 1.82 if j < 2 else 6.32, 0)
    if case == 2:
        for i, (keys, v) in enumerate(
            [
                ([45, 52, 60, 64, 71], 62),
                ([43, 50, 59, 62, 71], 88),
                ([36, 48, 55, 64, 72], 73),
            ]
        ):
            t = 0.18 + i * 1.92
            for j, k in enumerate(keys):
                note(t + 0.012 * j, k, v + j, 0.35)
            pedal(t + 0.08, [74, 96, 127][i])
            pedal(t + 1.72 if i < 2 else 6.4, 0)
    if case == 3:
        for i, k in enumerate([60, 67, 72, 74, 76, 79, 74, 71, 72, 67, 64, 62, 60]):
            note(
                0.16 + 0.398 * i,
                k,
                [26, 30, 38, 42, 58, 64, 57, 46, 39, 34, 29, 26, 24][i],
                0.5 if i != 12 else 1.2,
            )
    if case == 4:
        pedal(0.1, 127)
        for i, k in enumerate([40, 47, 55, 59, 64, 71, 74, 78, 83]):
            note(0.17 + 0.42 * i, k, 46 + 2 * i, 0.31)
        pedal(6.35, 0)
    return sorted(seq)


def render(worker, sequence):
    raw = subprocess.check_output(
        [str(worker.resolve())],
        input=json.dumps({"frames": SECONDS * RATE, "events": sequence}).encode(),
    )
    x = np.frombuffer(raw, "<f4").reshape(SECONDS * RATE, 2).astype(float)
    x[-2400:] *= np.linspace(1, 0, 2400)[:, None]
    return x


def match(pair):
    """Match integrated loudness, then reserve common peak headroom without limiting."""
    meter = pyln.Meter(RATE)
    adjusted = []
    for x in pair:
        loudness = meter.integrated_loudness(x)
        if not np.isfinite(loudness):
            raise ValueError("silent or invalid render")
        adjusted.append(x * 10 ** ((-21 - loudness) / 20))
    gain = min(1, 0.82 / np.max(np.abs(adjusted)))
    return [gain * x for x in adjusted]


def encode(x):
    data = io.BytesIO()
    sf.write(data, x, RATE, format="WAV", subtype="PCM_16")
    return base64.b64encode(data.getvalue()).decode("ascii")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    for arg in ("before", "after", "output"):
        parser.add_argument(arg, type=Path)
    args = parser.parse_args()
    audio = []
    for case in range(5):
        sequence = passage(case)
        pair = match([render(w, sequence) for w in (args.before, args.after)])
        audio.append([encode(x) for x in pair])
    template = Path(__file__).with_suffix(".html").read_text(encoding="utf-8")
    args.output.write_text(
        template.replace("/*AUDIO*/[]", json.dumps(audio)), encoding="utf-8"
    )


if __name__ == "__main__":
    main()
