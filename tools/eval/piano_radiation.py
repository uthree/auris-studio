# /// script
# requires-python = ">=3.10"
# dependencies = ["numpy>=1.26", "scipy>=1.11", "soundfile>=0.12"]
# ///
"""Compare a separate bridge radiation path and a recorded attack splice on held-out keys."""

import argparse
from dataclasses import dataclass
from fractions import Fraction
from pathlib import Path

import numpy as np
import physical_mel as mel
import piano_baseline as baseline
import piano_character as character
import soundfile as sf
from fit_worker import Renderer
from piano_experiment import PRE_RADIATION_DIALS, TAP, TAPS, write_report
from scipy.signal import butter, fftconvolve, firwin, resample_poly, sosfilt

RATE = character.RATE
WINDOWS = ("0-30ms", "30-80ms", "80-150ms")
UPPER_BANDS = tuple(f"4000-8000Hz_{span}" for span in WINDOWS)
ANCHORS = (50, 60, 70)
ATTACK_START = RATE * 20 // 1000
ATTACK_END = RATE * 40 // 1000
AUDITION_KEYS = (58, 61, 63)
PROBE = [(0.0, 0.0)] + [
    (mix, gain)
    for mix in (0.25, 0.5, 1.0)
    for gain in (0.0, 0.25, 0.5, 0.75, 1.0, 1.25, 1.5, 2.0)
]


def key(capture):
    return capture["pitch"], capture["dynamic"]


def locked_take(root, capture):
    path = root / capture["path"]
    if character.digest(path) != capture["sha256"]:
        raise ValueError(f"reference hash mismatch: {path}")
    audio, rate = sf.read(path, always_2d=True)
    return baseline.resample(audio.mean(axis=1), rate, RATE)


@dataclass
class Note:
    capture: dict
    recording: np.ndarray
    reference: np.ndarray
    factory: np.ndarray
    bridge_high: np.ndarray | None
    board_high: np.ndarray | None


def read_notes(renderer, items, *, radiation):
    captures = [capture for _, capture in items]
    if not captures:
        raise ValueError("no notes to evaluate")
    outputs = {"final": 0}
    if radiation:
        outputs.update(board_input=TAPS["board_input"], board=TAPS["board"])
    renders = {
        name: renderer.render(
            "piano",
            captures,
            {},
            4.5,
            4.5,
            rate=baseline.RENDER_RATE,
            dials=PRE_RADIATION_DIALS | {TAP: tap},
        )
        for name, tap in outputs.items()
    }
    taps = firwin(129, (3700, 8200), pass_zero=False, fs=RATE)
    notes = []
    for index, (root, capture) in enumerate(items):
        record = locked_take(root, capture)
        record_start = character.onset(record)
        stock = baseline.resample(renders["final"][index], baseline.RENDER_RATE, RATE)
        start = character.onset(stock)
        high = (
            [
                fftconvolve(
                    baseline.resample(renders[name][index], baseline.RENDER_RATE, RATE),
                    taps,
                    mode="same",
                )[start:]
                for name in ("board_input", "board")
            ]
            if radiation
            else [None, None]
        )
        notes.append(Note(capture, record, record[record_start:], stock[start:], *high))
    return notes


def reradiate(note, mix, direct):
    # The case and lower soundboard bands stay in the factory path. Blend the
    # centred FIRs with the latency compensated on all paths for offline analysis.
    return note.factory + direct * note.bridge_high - mix * note.board_high


def fit_radiation(notes):
    # Grid-fit only the high-band energy shares. The model is linear and uses
    # the same coefficients for both dynamics at a given bridge position.
    losses = []
    for note in notes:
        reference = baseline.onset_band_share(note.reference)
        losses.append(
            [
                np.average(
                    [abs(reference[b] - model[b]) for b in UPPER_BANDS],
                    weights=(1, 0.5, 0.25),
                )
                for model in (
                    baseline.onset_band_share(reradiate(note, mix, mix * gain))
                    for mix, gain in PROBE
                )
            ]
        )
    pitches = np.array([n.capture["pitch"] for n in notes])
    penalty = 0.12 * np.array(PROBE)[:, 0]
    weights = [
        np.ones(len(notes)),
        *[np.exp(-0.5 * ((pitches - p) / 3) ** 2) for p in ANCHORS],
    ]
    fits = []
    for weight in weights:
        mix, gain = PROBE[
            np.argmin(np.average(losses, axis=0, weights=weight) + penalty)
        ]
        fits.append((mix, mix * gain))
    return fits[0], fits[1:]


def attack_splice(factory, donor, pitch, donor_pitch):
    """Match donor pitch, then match the low harmonics across a 20–40 ms splice."""
    f0, _ = character.fit_series(
        *character.spectrum(factory, 0.1, 0.6), character.hz(pitch)
    )
    donor_f0, _ = character.fit_series(
        *character.spectrum(donor, 0.1, 0.6), character.hz(donor_pitch)
    )
    ratio = Fraction(donor_f0 / f0).limit_denominator(512)
    donor = resample_poly(donor[: RATE // 10], ratio.numerator, ratio.denominator)
    harmonic_band = butter(3, (125, 1600), fs=RATE, btype="bandpass", output="sos")
    lag = round(0.5 * RATE / f0)
    numerator = sosfilt(harmonic_band, factory[:ATTACK_END])
    low_donor = sosfilt(harmonic_band, donor)
    target = numerator[ATTACK_START:ATTACK_END]
    offsets = np.arange(-lag, lag + 1)
    snippets = low_donor[ATTACK_START + offsets[:, None] + np.arange(len(target))]
    norms = np.linalg.norm(snippets, axis=1)
    score = (snippets @ target) / np.maximum(norms, 1e-12)
    best = int(np.argmax(score))
    offset = int(offsets[best])
    gain = np.linalg.norm(target) / max(norms[best], 1e-12)
    shifted = np.pad(donor, (lag, 0))[lag + offset : lag + offset + ATTACK_END]
    fade = 0.5 + 0.5 * np.cos(np.linspace(0, np.pi, ATTACK_END - ATTACK_START))
    weight = np.concatenate((np.ones(ATTACK_START), fade))
    candidate = factory.copy()
    candidate[:ATTACK_END] += weight * (gain * shifted - factory[:ATTACK_END])
    return candidate, {
        "rate_ratio": float(ratio),
        "lag_samples": offset,
        "gain": float(gain),
    }


def level(audio):
    start, stop = int(0.05 * RATE), int(0.5 * RATE)
    return float(10 * np.log10(np.mean(audio[start:stop] ** 2)))


def measure(note, candidates):
    reference_mel = baseline.resample(note.reference, RATE, mel.RATE)
    recording_mel = baseline.resample(note.recording, RATE, mel.RATE)
    reference_bands = baseline.onset_band_share(note.reference)
    row = {
        "file": note.capture["path"],
        "pitch": note.capture["pitch"],
        "dynamic": note.capture["dynamic"],
        "reference_level_db": level(note.reference),
    }
    row["candidates"] = {}
    for name, audio in candidates.items():
        errors, _ = baseline.phase_errors(
            reference_mel, baseline.resample(audio, RATE, mel.RATE), recording_mel
        )
        shares = baseline.onset_band_share(audio)
        row["candidates"][name] = {
            "log_mel": errors,
            "band_bias_db": {
                b: value - reference_bands[b] for b, value in shares.items()
            },
            "level_db": level(audio),
        }
    return row


def summarize(rows):
    mean = {}
    for name in rows[0]["candidates"]:
        values = [row["candidates"][name] for row in rows]
        per_key = {
            (row["pitch"], row["dynamic"]): result["level_db"]
            - row["reference_level_db"]
            for row, result in zip(rows, values, strict=True)
        }
        dynamics = [
            abs(value - per_key[pitch, "mf"])
            for (pitch, dynamic), value in per_key.items()
            if dynamic == "ff" and (pitch, "mf") in per_key
        ]
        mean[name] = {
            "log_mel": {
                phase: float(np.mean([r["log_mel"][phase] for r in values]))
                for phase in baseline.PHASES
            },
            "attack_wins": int(
                sum(
                    r["log_mel"]["attack"]
                    < row["candidates"]["factory"]["log_mel"]["attack"]
                    for r, row in zip(values, rows, strict=True)
                )
            ),
            "band_mae_db": {
                band: float(np.mean([abs(r["band_bias_db"][band]) for r in values]))
                for band in values[0]["band_bias_db"]
            },
            "ff_mf_step_mae_db": float(np.mean(dynamics)),
        }
    return mean


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("mode", choices=("radiation", "splice"))
    parser.add_argument("reference", type=Path)
    parser.add_argument("worker", type=Path)
    parser.add_argument("output", type=Path)
    parser.add_argument(
        "--held",
        action="append",
        nargs=2,
        type=Path,
        required=True,
        metavar=("RECORDINGS", "LOCK"),
    )
    args = parser.parse_args()
    development = [
        (args.reference, c)
        for c in character.read_lock()
        if 48 <= c["pitch"] <= 76 and c["dynamic"] in ("mf", "ff")
    ]
    held = sorted(
        [
            (root, capture)
            for root, lock in args.held
            for capture in character.read_lock(lock)
            if 49 <= capture["pitch"] <= 75 and capture["dynamic"] in ("mf", "ff")
        ],
        key=lambda item: key(item[1]),
    )
    held_pitches = {c["pitch"] for _, c in held}
    if held_pitches.intersection(c["pitch"] for _, c in development):
        parser.error("development and held-out keys overlap")
    if len({key(c) for _, c in held}) != len(held):
        parser.error("duplicate held-out key and dynamic")
    worker = args.worker.resolve()
    radiation = args.mode == "radiation"
    renderer = Renderer(worker)
    try:
        if radiation:
            train = read_notes(renderer, development, radiation=True)
            common, regional = fit_radiation(train)
            print(
                f"Locked coefficients before rendering held-out keys: {common}, {regional}",
                flush=True,
            )
        else:
            donors = {}
            for path, capture in development:
                waveform = locked_take(path, capture)
                donors[key(capture)] = waveform[character.onset(waveform) :]
        validation = read_notes(renderer, held, radiation=radiation)
    finally:
        renderer.close()
    outcomes = []
    auditions = {}
    for note in validation:
        pitch, dynamic = key(note.capture)
        candidates = {"factory": note.factory}
        metadata = {}
        if radiation:
            mix, direct = [
                np.interp(pitch, ANCHORS, coeff)
                for coeff in zip(*regional, strict=True)
            ]
            candidates["common"] = reradiate(note, *common)
            candidates["by_position"] = reradiate(note, mix, direct)
            metadata = {"position_mix": float(mix), "position_direct": float(direct)}
        else:
            source_pitch = min(
                (p for p, d in donors if d == dynamic), key=lambda p: abs(p - pitch)
            )
            splice, metrics = attack_splice(
                note.factory, donors[source_pitch, dynamic], pitch, source_pitch
            )
            candidates["recorded_attack"] = splice
            metadata = {"donor_pitch": source_pitch, **metrics}
        row = measure(note, candidates) | metadata
        outcomes.append(row)
        if pitch in AUDITION_KEYS:
            auditions[f"{pitch}_{dynamic}"] = np.stack(list(candidates.values()))[
                :, :RATE
            ]
    report = {
        "mode": args.mode,
        "development": [c["path"] for _, c in development],
        "summary": summarize(outcomes),
        "held": outcomes,
    }
    if radiation:
        report["fit"] = {"common": common, "anchors": ANCHORS, "position": regional}
    write_report(args.output, worker, **report)
    np.savez(args.output.with_suffix(".npz"), **auditions)


if __name__ == "__main__":
    main()
