# /// script
# requires-python = ">=3.10"
# dependencies = ["numpy>=1.26", "scipy>=1.11", "soundfile>=0.12", "mido>=1.3", "remotezip>=0.12"]
# ///
"""Compare aligned acoustic performances with the physical piano at factory settings."""

import argparse
import hashlib
import itertools
import json
import subprocess
import tempfile
from pathlib import Path

import mido
import numpy as np
import soundfile as sf
from scipy.signal import resample_poly

RATE = 48_000
SECONDS = 45
HOP = 1200
LOCK = Path(__file__).with_name("references") / "piano-performances.json"


def events(path):
    time = 0.0
    for msg in mido.MidiFile(path):
        time += msg.time
        frame = round(time * RATE)
        if frame >= SECONDS * RATE:
            break
        if msg.type in ("note_on", "note_off") or (
            msg.type == "control_change" and msg.control in (64, 66, 67)
        ):
            status, key, value = msg.bytes()
            yield (frame, status & 0xF0, key, value)


def render(worker, sequence):
    frames = SECONDS * RATE
    request = {"frames": frames, "events": sequence}
    raw = subprocess.check_output([str(worker)], input=json.dumps(request).encode())
    return np.frombuffer(raw, "<f4").reshape(frames, 2)


def captures():
    return json.loads(LOCK.read_text(encoding="utf8"))["captures"]


def digest(path):
    h = hashlib.sha256()
    with path.open("rb") as stream:
        for chunk in iter(lambda: stream.read(1024 * 1024), b""):
            h.update(chunk)
    return h.hexdigest()


def prepare(root):
    """Use HTTP byte ranges to fetch just the locked pairs from the MAESTRO archive."""
    from remotezip import RemoteZip

    url = "https://storage.googleapis.com/magentadata/datasets/maestro/v3.0.0/maestro-v3.0.0.zip"
    with RemoteZip(url, initial_buffer_size=1024 * 1024) as archive:
        for take in captures():
            for kind in ("midi", "audio"):
                name = take[kind + "_filename"]
                path = root / name
                expected = take[kind + "_sha256"]
                if path.exists():
                    if digest(path) != expected:
                        raise ValueError(f"reference hash mismatch: {path}")
                    continue
                path.parent.mkdir(parents=True, exist_ok=True)
                with tempfile.TemporaryDirectory(dir=path.parent) as directory:
                    tmp = Path(directory) / "take"
                    tmp.write_bytes(archive.read("maestro-v3.0.0/" + name))
                    if digest(tmp) != expected:
                        raise ValueError(f"reference hash mismatch: {name}")
                    tmp.replace(path)


def masks(sequence, count):
    """Select from MIDI alone, using half-pedal as the diagnostic boundary."""
    held, released = {}, {}
    pedal = cursor = 0
    last = None
    rows = []
    for i in range(count):
        centre = (i + 1) * HOP
        while cursor < len(sequence) and sequence[cursor][0] <= centre:
            frame, status, key, value = sequence[cursor]
            cursor += 1
            if status == 0xB0:
                if key == 64:
                    pedal = value
                    if pedal < 64:
                        released.clear()
            elif status == 0x90 and value:
                held[key] = frame
                released.pop(key, None)
                last = frame
            elif key in held:
                onset = held.pop(key)
                if pedal >= 64 and key <= 89:
                    released[key] = onset
        age = (centre - last) / RATE if last is not None else np.inf
        # Separate block chords from sequential notes caught under one pedal.
        starts = sorted(t for t in released.values() if centre - t <= 2 * RATE)
        chord = len(starts) >= 3 and 0.075 <= age <= 1.5
        block = chord and any(b - a <= 0.080 * RATE for a, b in zip(starts, starts[2:]))
        rows.append(
            (
                age <= 0.075,
                age <= 1.5,
                block,
                chord,
                chord and not held,
                chord and pedal < 96,
                chord and pedal >= 96,
            )
        )
    return dict(
        zip(
            (
                "attack",
                "performance",
                "block_chord",
                "pedal_chord",
                "pedal_only",
                "partial",
                "full",
            ),
            np.array(rows).T,
            strict=True,
        )
    )


def levels(audio):
    """Stereo energy (no cancellation), 50 ms Hann windows on a 25 ms grid."""
    frames = np.lib.stride_tricks.sliding_window_view(audio, HOP * 2, axis=0)[::HOP]
    window = np.hanning(2 * HOP)
    bands = [3, 13, 50, 200, 600]
    result = []
    for start in range(0, len(frames), 64):
        spectrum = np.fft.rfft(frames[start : start + 64] * window)
        power = np.sum(np.abs(spectrum) ** 2, axis=1)
        result.append(
            np.column_stack(
                [power[:, 3:600].sum(axis=1)]
                + [power[:, a:b].sum(axis=1) for a, b in itertools.pairwise(bands)]
            )
        )
    return 10 * np.log10(np.vstack(result) + 1e-16)


def reference(path):
    with sf.SoundFile(path) as f:
        data = f.read(SECONDS * f.samplerate, always_2d=True)
        return resample_poly(data, RATE, f.samplerate, axis=0)


def compare(ref, model, sequence):
    if ref.shape != model.shape or not np.isfinite(model).all():
        raise ValueError("invalid render or recording length")
    groups = masks(sequence, len(ref))
    # Select on the recording alone so every worker sees the same windows.
    # The quietest passages include room noise and are not a target for the strings.
    treble = ref[:, -1] > np.percentile(ref[:, -1], 5) + 10.0
    groups["treble_attack"] = treble & groups["attack"]
    groups["treble_decay"] = treble & groups["performance"] & ~groups["attack"]
    error = model - ref
    error -= np.median(error[groups["attack"], 0])
    result = {}
    for key, mask in groups.items():
        if not mask.any():
            continue
        diff = error[mask]
        result[key] = {
            "frames": int(mask.sum()),
            "level_mae": float(np.mean(abs(diff[:, 0]))),
            "bias": np.mean(diff, axis=0).tolist(),
            "band_mae": float(np.mean(abs(diff[:, 1:]))),
            "treble_mae": float(np.mean(abs(diff[:, -1]))),
        }
    return result


def summarize(rows):
    """Equal weight per performance even when a pedal is held for many windows."""
    groups = sorted({g for row in rows for g in row})
    result = {}
    for group in groups:
        selected = [row[group] for row in rows if group in row]
        result[group] = {
            "takes": len(selected),
            "frames": sum(r["frames"] for r in selected),
            **{
                metric: float(np.mean([r[metric] for r in selected]))
                for metric in ("level_mae", "band_mae", "treble_mae")
            },
        }
    return result


def evaluate(root, worker):
    rows = []
    for capture in captures():
        midi = root / capture["midi_filename"]
        audio = root / capture["audio_filename"]
        if (
            digest(midi) != capture["midi_sha256"]
            or digest(audio) != capture["audio_sha256"]
        ):
            raise ValueError(f"reference hash mismatch: {audio.stem}")
        sequence = list(events(midi))
        scores = compare(
            levels(reference(audio)), levels(render(worker, sequence)), sequence
        )
        rows.append(
            {
                "take": capture["midi_filename"],
                "scores": scores,
                "cohort": capture.get("cohort", "development"),
            }
        )
        print(audio.name, flush=True)
    summary = {}
    for label in sorted({r["cohort"] for r in rows}):
        summary[label] = summarize([r["scores"] for r in rows if r["cohort"] == label])
        print(label, json.dumps(summary[label], indent=2))
    return {
        "worker_sha256": digest(worker),
        "manifest_sha256": digest(LOCK),
        "seconds": SECONDS,
        "rate": RATE,
        "summary": summary,
        "recordings": rows,
    }


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("root", type=Path)
    actions = parser.add_subparsers(dest="mode", required=True)
    actions.add_parser("prepare")
    score = actions.add_parser("score")
    score.add_argument("worker", type=Path)
    score.add_argument("output", type=Path)
    args = parser.parse_args()
    if args.mode == "prepare":
        prepare(args.root)
    else:
        report = evaluate(args.root, args.worker.resolve())
        args.output.write_text(
            json.dumps(report, indent=2, allow_nan=False) + "\n", encoding="utf8"
        )


if __name__ == "__main__":
    main()
