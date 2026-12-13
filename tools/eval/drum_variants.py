# /// script
# requires-python = ">=3.10"
# dependencies = ["numpy==2.5.3", "scipy==1.18.1", "soundfile==0.14.0"]
# ///
"""Compare two drum workers against Salamander overheads or CC0 clap and snare hits.

For --extra, put the six Clap_rr*.wav files from sgossner/VCSL (c1ea7bc,
Idiophones/Struck Idiophones/Claps) and the 25 sd8/SD*.WAV files from
tidalcycles/sounds-tr808-fischer (85fbecf) under the supplied directory.
"""

import argparse
from contextlib import closing
from pathlib import Path

import numpy as np
from fit_worker import Renderer
from physical_pack import rows
from prepare_physical_pack import LAYERS, RATE, SECONDS, drum_onset, read_audio

CAPTURES = {
    35: "kick2",
    37: "snareStick",
    38: "snare",
    44: "hihatFoot",
    52: "china1",
    53: "ride1Bell",
    55: "splash1",
    57: "crash2",
    59: "ride2",
}


def selected(directory, family, train):
    if family in ("Clap_rr", "SD"):
        # Alternate takes or settings in sorted order. TR-808 settings form a
        # 5x5 grid, so adjacent settings on either axis land in opposite splits.
        names = (
            [f"Clap_rr{i}.wav" for i in range(1, 7)]
            if family == "Clap_rr"
            else [
                f"SD{a:02}{b:02}.WAV"
                for a in (0, 10, 25, 50, 75)
                for b in (0, 10, 25, 50, 75)
            ]
        )
        for i, name in enumerate(names):
            if (i % 2 == 0) == train:
                (path,) = directory.rglob(name)
                yield path, 0.8
        return
    for path in sorted(directory.rglob(f"{family}_OH_*.wav")):
        layer, repetition = path.stem.split("_")[-2:]
        if layer in LAYERS and int(repetition) % 2 == int(train):
            yield path, LAYERS[layer]


def captures(directory, pitch, family, train):
    """Align attacks and pad to the common analysis duration."""
    notes, audio = [], []
    frames = int(RATE * SECONDS)
    for path, velocity in selected(directory, family, train):
        samples = read_audio(path)
        start = drum_onset(samples)
        hit = samples[start : start + frames]
        audio.append(np.pad(hit, (0, frames - len(hit))))
        notes.append(
            {
                "id": path.stem,
                "source": path.name,
                "pitch": pitch,
                "velocity": velocity,
            }
        )
    if not notes:
        raise ValueError(f"No matching {family} recordings under {directory}")
    return notes, np.stack(audio)


def report(name, results):
    fields = ["mel", "envelope_db", "t90_error_seconds"]
    means = [
        np.mean([[row[field] for field in fields] for row in group], axis=0)
        for group in results
    ]
    print(
        f"{name:12} {len(results[0]):3}",
        *(f"{a:.4f} -> {b:.4f}" for a, b in zip(*means)),
    )


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("directory", type=Path)
    parser.add_argument("before", type=Path)
    parser.add_argument("after", type=Path)
    parser.add_argument("--train", action="store_true")
    parser.add_argument(
        "--extra", action="store_true", help="Use VCSL and TR-808 recordings"
    )
    args = parser.parse_args()
    families = {39: "Clap_rr", 40: "SD"} if args.extra else CAPTURES
    totals = [[], []]
    print("family         n   mel                envelope (dB)      t90 error (s)")
    with (
        closing(Renderer(args.before.resolve())) as old,
        closing(Renderer(args.after.resolve())) as new,
    ):
        for pitch, family in families.items():
            notes, reference = captures(args.directory, pitch, family, args.train)
            results = [
                rows(
                    notes,
                    reference,
                    worker.render("drums", notes, {}, SECONDS, SECONDS),
                )
                for worker in (old, new)
            ]
            report(family, results)
            for total, group in zip(totals, results):
                total.extend(group)
    report("all hits", totals)


if __name__ == "__main__":
    main()
