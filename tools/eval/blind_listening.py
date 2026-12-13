# /// script
# requires-python = ">=3.10"
# dependencies = []
# ///
"""Prepare anonymous WAVs of equal duration for independent listening. Requires ffmpeg."""

import argparse
import json
import math
import random
import re
import string
import subprocess
import tempfile
import wave
from pathlib import Path


def measure(path):
    """Read the final integrated loudness and true peak, including the whole ending."""
    result = subprocess.run(
        [
            "ffmpeg",
            "-nostdin",
            "-hide_banner",
            "-nostats",
            "-i",
            path,
            "-af",
            "ebur128=peak=true",
            "-f",
            "null",
            "-",
        ],
        check=True,
        capture_output=True,
        text=True,
        errors="replace",
    )
    summary = result.stderr.rsplit("Summary:", 1)[-1]
    level = re.search(r"I:\s+(-?[\d.]+) LUFS", summary)
    peak = re.search(r"Peak:\s+(-?[\d.]+) dBFS", summary)
    if not level or not peak or float(level[1]) <= -70:
        raise ValueError(f"silent or unmeasurable audio in {path}")
    return float(level[1]), float(peak[1])


def common_level(readings, target):
    """Leave headroom in every take, even if only one has a high crest factor."""
    if not math.isfinite(target):
        raise ValueError("non-finite loudness target")
    return min(target, *(level - peak - 1.5 for level, peak in readings))


def prepare(inputs, output, target=-21.0):
    """Use gain alone. Return the private key separately from the listening files."""
    if not 2 <= len(inputs) <= 26:
        raise ValueError("supply 2 to 26 WAVs")
    formats = set()
    for path in inputs:
        with wave.open(str(path), "rb") as audio:
            formats.add(
                (audio.getframerate(), audio.getnchannels(), audio.getnframes())
            )
    if len(formats) != 1:
        raise ValueError("match sample rate, channels and length before listening")
    readings = [measure(path) for path in inputs]
    goal = common_level(readings, target)
    labels = random.SystemRandom().sample(string.ascii_uppercase, len(inputs))
    key = {}
    with tempfile.TemporaryDirectory(dir=output.parent) as tmp:
        folder = Path(tmp) / "audio"
        folder.mkdir()
        for label, path, (level, _) in sorted(
            zip(labels, inputs, readings, strict=True)
        ):
            dest = folder / f"{label}.wav"
            gain = goal - level
            subprocess.run(
                [
                    "ffmpeg",
                    "-nostdin",
                    "-loglevel",
                    "error",
                    "-i",
                    path,
                    "-map_metadata",
                    "-1",
                    "-af",
                    f"volume={gain}dB",
                    "-c:a",
                    "pcm_s16le",
                    dest,
                ],
                check=True,
            )
            actual, peak = measure(dest)
            if abs(actual - goal) > 0.2 or peak > -1.0:
                raise ValueError(
                    f"check loudness or peak of {path} after gain matching"
                )
            key[label] = {
                "source": str(path),
                "gain_db": round(gain, 2),
                "lufs": actual,
                "dbtp": peak,
            }
        if output.exists():
            raise FileExistsError(output)
        folder.rename(output)
    return key


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("output", type=Path, help="new directory for anonymous clips")
    parser.add_argument("inputs", nargs="+", type=Path)
    parser.add_argument("--target", type=float, default=-21.0, help="maximum LUFS")
    args = parser.parse_args()
    print(json.dumps(prepare(args.inputs, args.output, args.target), indent=2))
