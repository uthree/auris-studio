# /// script
# requires-python = ">=3.10"
# dependencies = ["numpy>=1.26", "scipy>=1.11", "soundfile>=0.12"]
# ///
"""Held-out attack and half-pedal probes for the physical piano."""

import argparse
from dataclasses import dataclass
from pathlib import Path

import numpy as np
import physical_mel as mel
import piano_baseline as baseline
import piano_character as character
import piano_radiation as radiation
import soundfile as sf
from fit_worker import Renderer
from piano_experiment import KEYBED_DELAY, write_report
from scipy.signal import stft

RATE = character.RATE
SPEED, SPEED_LAW, DEEP_FELT = 50, 51, 136
KEYBED_GAIN, DAMPER_GAP = 138, 139
PEDAL_KEYS = {"C1": 24, "A1": 33, "G2": 43, "G3": 55, "D4": 62, "A4": 69}
PEDAL_TRAIN = ("C1", "G3", "A4")
PEDAL_SOURCE = "https://research.spa.aalto.fi/publications/papers/jasael-part-pedaling/"
PEDAL_LOCK = character.REPO / "tools/eval/references/piano-half-pedal-captures.json"
PIANO_DELAY = round(baseline.RENDER_RATE * 0.002)


@dataclass
class Note:
    capture: dict
    recording: np.ndarray
    reference: np.ndarray


def notes_at(root, captures):
    notes = []
    for capture in captures:
        recording = radiation.locked_take(root, capture)
        notes.append(Note(capture, recording, recording[character.onset(recording) :]))
    return notes


def read_splits(reference, locks):
    def middle(capture):
        return 48 <= capture["pitch"] <= 76 and capture["dynamic"] in ("mf", "ff")

    development = notes_at(reference, [c for c in character.read_lock() if middle(c)])
    held = [
        note
        for directory, lock in locks
        for note in notes_at(
            directory, [c for c in character.read_lock(lock) if middle(c)]
        )
    ]
    if not held or {n.capture["pitch"] for n in held} & {
        n.capture["pitch"] for n in development
    }:
        raise ValueError("held-out keys must exist and be separate from development")
    if len({radiation.key(n.capture) for n in held}) != len(held):
        raise ValueError("duplicate held-out note")
    return development, sorted(held, key=lambda note: radiation.key(note.capture))


def render_notes(worker, notes, dials, length, *, hold=None, sustain=None, params=None):
    pcm = worker.render(
        "piano",
        [n.capture for n in notes],
        params or {},
        length,
        length if hold is None else hold,
        rate=baseline.RENDER_RATE,
        dials={KEYBED_DELAY: -1, **dials},
        sustain=sustain,
    )
    return [baseline.resample(x[PIANO_DELAY:], baseline.RENDER_RATE, RATE) for x in pcm]


def from_onsets(batch, onsets):
    return [x[onset:] for x, onset in zip(batch, onsets, strict=True)]


def compact(audio):
    """Attack features for fitting only, normalised by later level to preserve the onset."""
    start, stop = int(0.15 * RATE), int(0.4 * RATE)
    rms = np.sqrt(np.mean(audio[start:stop] ** 2))
    signal = baseline.resample(audio[: int(0.21 * RATE)] * (0.1 / rms), RATE, mel.RATE)
    return [
        np.log1p(mel.COMPRESSION * mel.mel_power(signal, window))[:, :15]
        for window in mel.WINDOWS
    ]


def group_step(notes, values):
    by_key = {
        radiation.key(n.capture): value for n, value in zip(notes, values, strict=True)
    }
    return np.array([v - by_key[p, "mf"] for (p, d), v in by_key.items() if d == "ff"])


def select_attack(worker, notes, candidates, *, use_dynamics):
    references = [n.reference for n in notes]
    expected = [compact(x) for x in references]
    reference_step = group_step(notes, [radiation.level(x) for x in references])
    band = "2000-4000Hz_0-30ms"
    wanted = group_step(notes, [baseline.onset_band_share(x)[band] for x in references])
    scores = {}
    factory = render_notes(worker, notes, {}, 0.6)
    onsets = [character.onset(x) for x in factory]
    for name, dials in candidates.items():
        rendered = render_notes(worker, notes, dials, 0.6) if dials else factory
        tones = from_onsets(rendered, onsets)
        loss = np.mean(
            [
                np.mean(
                    [np.mean(abs(p - q)) for p, q in zip(a, compact(x), strict=True)]
                )
                for a, x in zip(expected, tones, strict=True)
            ]
        )
        step = group_step(notes, [radiation.level(x) for x in tones])
        bright = group_step(notes, [baseline.onset_band_share(x)[band] for x in tones])
        dynamics = float(np.mean(abs(step - reference_step)))
        colour = float(np.mean(abs(bright - wanted)))
        score = loss + (0.004 * dynamics + 0.002 * colour if use_dynamics else 0)
        scores[name] = {
            "score": float(score),
            "fit_log_mel": float(loss),
            "level_step_mae_db": dynamics,
            "colour_step_mae_db": colour,
            "dials": dials,
        }
    return scores


def partial_share(audio, pitch, window):
    """Soft spectral attribution using partial frequencies estimated after the attack."""
    f0, b = character.fit_series(
        *character.spectrum(audio, 0.11, 0.75), character.hz(pitch)
    )
    freqs, time, spectrum = stft(
        audio[: int(0.12 * RATE)], fs=RATE, nperseg=window, noverlap=window - 128
    )
    power = abs(spectrum[:, time < 0.03]) ** 2
    total = power[(freqs >= 125) & (freqs < 8000)].sum()
    band = (freqs >= 2000) & (freqs < 4000)
    offsets = abs(freqs[band, None] - character.series(f0, b))
    mask = np.exp(-0.5 * (offsets.min(axis=1) / (RATE / window)) ** 2)
    return [
        float(10 * np.log10((np.sum(power[band] * w[:, None]) + 1e-30) / total))
        for w in (mask, 1.0 - mask)
    ]


def split_gap(notes, factory, window):
    pairs = [
        np.array(partial_share(x, n.capture["pitch"], window))
        - partial_share(n.reference, n.capture["pitch"], window)
        for n, x in zip(notes, factory, strict=True)
    ]
    steps = group_step(notes, pairs)
    return {"partial": float(steps[:, 0].mean()), "residual": float(steps[:, 1].mean())}


def speed_curve(span):
    # Keep the mf anchor constant while testing how fast speed grows either side of it.
    return {SPEED_LAW: span, SPEED: 8.97 * 10 ** ((32 - span) * (0.65 - 1) / 20)}


def test_attacks(mode, worker, development, held, args):
    factory = render_notes(worker, held, {}, 4.5)
    onsets = [character.onset(x) for x in factory]
    factory = from_onsets(factory, onsets)
    if mode == "touch":
        split = {w: split_gap(held, factory, w) for w in (1024, 1536)}
        print("Partial / residual step bias", split, flush=True)
        candidates = {
            "factory": {},
            **{f"span_{span}": speed_curve(span) for span in (24, 28, 36, 40, 44, 48)},
        }
        first = select_attack(worker, development, candidates, use_dynamics=True)
        name = min(
            (name for name in candidates if name != "factory"),
            key=lambda n: first[n]["score"],
        )
        # A weaker velocity candidate cannot displace the control before testing the felt.
        velocity = min(first, key=lambda n: first[n]["score"])
        felt = {
            f"knee_{slope}": candidates[velocity] | {DEEP_FELT: slope}
            for slope in (-0.7, 0.6, 1.2, 1.8)
        }
        second = select_attack(worker, development, felt, use_dynamics=True)
        knee = min(second, key=lambda n: second[n]["score"])
        fit = first | second
        tested = {"velocity": candidates[name], "deep_felt": felt[knee]}
        metadata = {
            "split": split,
            "selected_velocity": name,
            "felt_velocity": velocity,
            "selected_felt": knee,
        }
    else:
        candidates = {"factory": {}, "muted": {KEYBED_DELAY: 0, KEYBED_GAIN: 0}} | {
            f"pulse_{delay}ms_x{gain}": {KEYBED_DELAY: delay, KEYBED_GAIN: gain}
            for delay in (0, 2.5, 5.0)
            for gain in (0.5, 1.0, 2.0)
        }
        fit = select_attack(worker, development, candidates, use_dynamics=False)
        best = min(
            (n for n in candidates if n.startswith("pulse")),
            key=lambda n: fit[n]["score"],
        )
        tested = {"muted": candidates["muted"], "keybed": candidates[best]}
        metadata = {"selected_pulse": best}
    print("Locked dials", tested, flush=True)
    signals = {"factory": factory} | {
        name: from_onsets(render_notes(worker, held, dials, 4.5), onsets)
        for name, dials in tested.items()
    }
    rows = [
        radiation.measure(note, {name: batch[i] for name, batch in signals.items()})
        for i, note in enumerate(held)
    ]
    summary = radiation.summarize(rows)
    band = "2000-4000Hz_0-30ms"
    expected = group_step(
        held, [baseline.onset_band_share(n.reference)[band] for n in held]
    )
    for name, batch in signals.items():
        found = group_step(held, [baseline.onset_band_share(x)[band] for x in batch])
        summary[name]["colour_step_bias_db"] = float((found - expected).mean())
    write_report(
        args.output, args.worker, **metadata, summary=summary, fit=fit, held=rows
    )


def pedal_takes(root, capture):
    """The companion files contain three separate notes divided by digital silence."""
    file = root / capture["path"]
    if character.digest(file) != capture["sha256"]:
        raise ValueError(f"reference hash mismatch: {file}")
    channels, rate = sf.read(file, always_2d=True)
    audio = channels.mean(axis=1)
    above = np.flatnonzero(abs(audio) > 4 / 32768)
    boundaries = np.flatnonzero(np.diff(above) > 0.055 * rate) + 1
    spans = [
        (s[0], s[-1] + 1)
        for s in np.split(above, boundaries)
        if len(s) and s[-1] - s[0] > 0.12 * rate
    ]
    if len(spans) != 3:
        raise ValueError(f"expected three recorded pedal conditions: {file.name}")
    aligned = []
    for start, stop in spans:
        x = baseline.resample(audio[start:stop], rate, RATE)
        onset = character.onset(x[: RATE // 2])
        aligned.append(x[onset:])
    return aligned


def approximate_release(unpedalled):
    """Read the steep drop following release from the unpedalled condition only."""
    hop = RATE // 100
    power = np.mean(unpedalled[: 2 * RATE].reshape(-1, hop) ** 2, axis=1)
    levels = 10 * np.log10(np.maximum(power, 1e-12))
    contrast = np.convolve(levels, np.ones(8) / 8, mode="valid")
    drop = contrast[:-8] - contrast[8:]
    at = 60 + int(np.argmax(drop[60:134])) + 8
    return at * hop / RATE


def release_mel(audio, hold):
    window = audio[int(0.12 * RATE) : int(0.44 * RATE)]
    gain = 0.1 / np.sqrt(np.mean(window**2))
    signal = baseline.resample(
        audio[: int((hold + 1.22) * RATE)] * gain, RATE, mel.RATE
    )
    start = round((hold + 0.05) * mel.RATE / mel.HOP)
    stop = round((hold + 1.15) * mel.RATE / mel.HOP)
    return [
        np.log1p(mel.COMPRESSION * mel.mel_power(signal, n))[:, start:stop]
        for n in mel.WINDOWS
    ]


def pedal_metrics(reference, expected_full, model_full, model_partial):
    errors, differences = [], []
    for part, full, model_f, model_p in zip(
        reference, expected_full, model_full, model_partial, strict=True
    ):
        # Ignore channels with virtually no energy in either real condition.
        mask = np.maximum(part, full) > 0.003
        errors.append(abs(part - model_p)[mask].mean())
        differences.append(abs((part - full) - (model_p - model_f))[mask].mean())
    return {
        "release_log_mel": float(np.mean(errors)),
        "relative_to_full_log_mel": float(np.mean(differences)),
    }


def test_pedal(worker, args):
    specs = {capture["name"]: capture for capture in character.read_lock(PEDAL_LOCK)}
    validation = [name for name in PEDAL_KEYS if name not in PEDAL_TRAIN]

    def prepare(names):
        samples = {}
        for name in names:
            none, partial, full = pedal_takes(args.reference, specs[name])
            hold = approximate_release(none)
            note = Note({"pitch": PEDAL_KEYS[name], "velocity": 0.65}, full, full)
            real_p = release_mel(partial, hold)
            real_f = release_mel(full, hold)
            model_f = render_notes(
                worker,
                [note],
                {},
                3.2,
                hold=hold,
                sustain=1.0,
                params={"sympathetic": 0.0},
            )[0]
            samples[name] = (note, hold, real_p, real_f, release_mel(model_f, hold))
        return samples

    def measure(samples, sustain, gap):
        rows = {}
        for name, (note, hold, real_p, real_f, model_f) in samples.items():
            tone = render_notes(
                worker,
                [note],
                {DAMPER_GAP: gap},
                3.2,
                hold=hold,
                sustain=sustain,
                params={"sympathetic": 0.0},
            )[0]
            metrics = pedal_metrics(real_p, real_f, model_f, release_mel(tone, hold))
            rows[name] = {"hold_s": hold, **metrics}
        return rows

    def average(rows):
        return {
            name: float(np.mean([r[name] for r in rows.values()]))
            for name in ("release_log_mel", "relative_to_full_log_mel")
        }

    train = prepare(PEDAL_TRAIN)
    score = {}
    for sustain in (0.35, 0.45, 0.5, 0.55, 0.65, 0.75):
        for gap in (0.0, 0.03, 0.08, 0.18, 0.35):
            score[sustain, gap] = average(measure(train, sustain, gap))
    setting = {
        name: min(
            (coord for coord in score if (coord[1] == 0) == uniform),
            key=lambda coord: score[coord]["relative_to_full_log_mel"],
        )
        for name, uniform in (("constant", True), ("contact", False))
    }
    print("Locked sustain and gap", setting, flush=True)
    held = prepare(validation)
    results = {name: measure(held, *pair) for name, pair in setting.items()}
    write_report(
        args.output,
        args.worker,
        source=PEDAL_SOURCE,
        development=PEDAL_TRAIN,
        fit=[{"sustain": p, "gap": g, **scores} for (p, g), scores in score.items()],
        selected=setting,
        held=results,
        summary={name: average(rows) for name, rows in results.items()},
    )


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("mode", choices=("touch", "keybed", "pedal"))
    parser.add_argument("reference", type=Path)
    parser.add_argument("worker", type=Path)
    parser.add_argument("output", type=Path)
    parser.add_argument("--held", nargs=2, action="append", type=Path, default=[])
    args = parser.parse_args()
    args.worker = args.worker.resolve()
    if args.mode != "pedal" and not args.held:
        parser.error(
            "the attack probes require at least one --held RECORDINGS LOCK pair"
        )
    worker = Renderer(args.worker)
    try:
        if args.mode == "pedal":
            test_pedal(worker, args)
        else:
            dev, held = read_splits(args.reference, args.held)
            test_attacks(args.mode, worker, dev, held, args)
    finally:
        worker.close()


if __name__ == "__main__":
    main()
