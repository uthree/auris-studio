# /// script
# requires-python = ">=3.10"
# dependencies = ["numpy>=1.26", "scipy>=1.11", "soundfile>=0.12"]
# ///
"""Compare a physical_fit_render worker with the ten VSCO-2 CE timpani rolls.

Run with the reference directory and worker path. Missing CC0 rolls are downloaded.
The first four seconds were used for tuning. --later compares seconds 4.5 to 8
of the same takes. Release is measured against the end of each full recording.
"""

import argparse
import itertools
from contextlib import closing
from pathlib import Path
from urllib.request import urlopen

import numpy as np
import soundfile as sf
from fit_worker import Renderer
from scipy.signal import butter, resample_poly, sosfilt, welch
from timpani_profile import BASE, DRUMS, RATE

BANDS = (30, 200, 500, 1200, 3000, 10000)


def db(power):
    return 10 * np.log10(power + 1e-16)


def levels(audio, frames):
    blocks = audio[: len(audio) // frames * frames].reshape(-1, frames)
    return db(np.mean(blocks**2, axis=1))


def profile(audio, start, release=None):
    """Separate the changing contact noise from the sustained head and its decay."""
    high = sosfilt(butter(3, 1800, fs=RATE, btype="highpass", output="sos"), audio)
    if release is None:
        # Last 100 ms block within 10 dB of the initial contact level.
        envelope = levels(high, RATE // 10)
        release = (
            np.flatnonzero(envelope > np.median(envelope[10:40]) - 10)[-1] + 1
        ) / 10
    span = slice(round(start * RATE), round((start + 3.5) * RATE))
    freq, power = welch(audio[span], RATE, nperseg=RATE // 4)
    bands = [
        db(power[(freq >= lo) & (freq < hi)].sum() / power.sum())
        for lo, hi in itertools.pairwise(BANDS)
    ]

    def level(offset):
        i = round((release + offset) * RATE)
        return db(np.mean(audio[i : i + RATE // 4] ** 2))

    tail = [level(t) - level(-0.25) for t in (0.25, 0.75, 1.25)]
    return np.array([np.std(levels(high[span], RATE // 200)), *bands, *tail])


def compare(root, worker, later):
    root.mkdir(parents=True, exist_ok=True)
    errors = []
    start = 4.5 if later else 0.5
    hold = start + 3.5
    for drum, hz in DRUMS.items():
        midi = 69 + 12 * np.log2(hz / 440)
        for layer, velocity in [(3, 0.7), (4 if drum == "Timpani5" else 5, 0.95)]:
            path = root / f"{drum}_Roll_v{layer}_rr1_Sum.wav"
            if not path.exists():
                with urlopen(BASE + "Rolls/" + path.name, timeout=60) as response:
                    path.write_bytes(response.read())
            audio, rate = sf.read(path, always_2d=True)
            audio = resample_poly(audio.mean(axis=1), RATE, rate)
            audio = audio[np.argmax(abs(audio) > 0.03 * abs(audio).max()) :]
            note = {
                "pitch": round(midi),
                "velocity": velocity,
                "tuning_cents": 100 * (midi - round(midi)),
            }
            # Use the same four-second roll for the release in both comparisons.
            model = worker.render(
                "timpani", [note], {"technique": 1.0}, hold + 2, hold, rate=RATE
            )[0]
            result = profile(model, start, hold)
            if later:
                short = worker.render(
                    "timpani", [note], {"technique": 1.0}, 6, 4, rate=RATE
                )[0]
                result[-3:] = profile(short, 0.5, 4)[-3:]
            errors.append(abs(result - profile(audio, start)))
    mean = np.mean(errors, axis=0)
    print(
        f"Mean absolute error (dB): contact fluctuation {mean[0]:.3f}, "
        f"band balance {mean[1:6].mean():.3f}, release {mean[6:].mean():.3f}"
    )


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("root", type=Path)
    parser.add_argument("worker", type=Path)
    parser.add_argument("--later", action="store_true")
    args = parser.parse_args()
    with closing(Renderer(args.worker.resolve())) as renderer:
        compare(args.root, renderer, args.later)
