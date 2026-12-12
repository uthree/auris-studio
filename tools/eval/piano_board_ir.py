# /// script
# requires-python = ">=3.10"
# dependencies = ["numpy>=1.26", "scipy>=1.11", "soundfile>=0.12"]
# ///
"""Swap the piano's synthetic soundboard for a dense fitted response, offline.

The worker exposes the signal entering the soundboard (tap 3) and what the soundboard
returns (tap 4). A candidate keeps everything after the board (case and keybed), removes
the board and the position radiation, and runs the board input through a response built
per band from a direct part and a dense decaying part (band-limited noise with an
exponential envelope). Band gains and decays are fitted to the recordings' band energy
envelopes on development keys and judged on held-out keys with the usual log-mel phases.

Controls separate density from equalisation: the factory output with fitted band gains,
the board input with fitted direct band gains only, and the factory board kept with a
fitted dense part added. `--oracle` also fits each held-out note on itself, which bounds
what any response of that shape could do for that note.

Run on 820977cb (2026-12-08), 28 held-out mid-range notes: no fitted response beat the
factory board on the attack, and even the oracle dense response lost to an oracle
equaliser of the factory output. The attack error is not in the board's density.

With `--oracle` the equaliser is also fitted on the same key's other dynamic and judged on
this one, which is a table that could ship: it took the attack from 0.285 to 0.241, three
quarters of the way to the oracle, with 23 of 28 notes better (piano_partials.py has why).
"""

import argparse
import pickle
from dataclasses import dataclass
from pathlib import Path

import numpy as np
import piano_baseline as baseline
import piano_character as character
import soundfile as sf
from fit_worker import Renderer
from piano_experiment import POSITION_RADIATION, TAP, write_report
from piano_radiation import locked_take, measure, summarize
from scipy.optimize import least_squares

RATE = character.RATE
SPAN = 3 * RATE
FFT = 1 << 18
EDGES = np.geomspace(40, 15000, 25)
CENTRES = np.sqrt(EDGES[:-1] * EDGES[1:])
TAUS = (0.006, 0.015, 0.035, 0.08, 0.18, 0.4, 0.9)
IR_SECONDS = 2.0
ANCHORS = (50, 60, 70)
AUDITION_KEYS = (50, 58, 61, 63, 68)
KNEE = 1e5


def frames():
    """Frame edges in samples, with equal weight for attack, body and tail."""
    pieces = [
        (np.arange(0, 0.15, 0.005), 0.005),
        (np.arange(0.15, 1.0, 0.025), 0.025),
        (np.arange(1.0, 3.0, 0.1), 0.1),
    ]
    edges, weights = [], []
    for starts, width in pieces:
        for start in starts:
            edges.append((int(start * RATE), int((start + width) * RATE)))
            weights.append(1 / len(starts))
    return edges, np.array(weights)


FRAMES, FRAME_WEIGHTS = frames()


def masks():
    """Hat functions on log frequency that sum to one across the whole band."""
    hz = np.fft.rfftfreq(FFT, 1 / RATE)
    position = np.interp(
        np.log(np.maximum(hz, 1e-3)), np.log(CENTRES), np.arange(len(CENTRES))
    )
    out = np.zeros((len(CENTRES), len(hz)))
    for band in range(len(CENTRES)):
        out[band] = np.clip(1 - abs(position - band), 0, 1)
    return out


MASKS = masks()


def tail(band, tau):
    """Spectrum of the dense part for one band, scaled to pass the direct part's energy."""
    length = int(IR_SECONDS * RATE)
    noise = np.random.default_rng(1000 + band).standard_normal(FFT)
    shaped = np.fft.irfft(np.fft.rfft(noise) * MASKS[band], FFT)[:length]
    shaped *= np.exp(-np.arange(length) / (tau * RATE))
    spectrum = np.fft.rfft(shaped, FFT)
    return spectrum * np.sqrt(np.sum(MASKS[band] ** 2) / np.sum(abs(spectrum) ** 2))


def energies(signal):
    """Band-by-frame energy of a three-second note."""
    return np.array([[np.mean(signal[a:b] ** 2) for a, b in FRAMES]])


def band_energies(spectrum, start):
    rows = []
    for band in range(len(CENTRES)):
        band_signal = np.fft.irfft(spectrum * MASKS[band], FFT)[start : start + SPAN]
        rows.append(energies(band_signal)[0])
    return np.array(rows)


@dataclass
class Note:
    capture: dict
    recording: np.ndarray
    reference: np.ndarray
    factory: np.ndarray
    without_radiation: np.ndarray
    board_input: np.ndarray
    board: np.ndarray
    start: int


def read_notes(renderer, items):
    captures = [capture for _, capture in items]
    variants = {
        "factory": None,
        "without_radiation": {POSITION_RADIATION: 0},
        "board_input": {TAP: 3},
        "board": {TAP: 4},
    }
    renders = {
        name: renderer.render(
            "piano", captures, {}, 4.5, 4.5, rate=baseline.RENDER_RATE, dials=dials
        )
        for name, dials in variants.items()
    }
    notes = []
    for index, (root, capture) in enumerate(items):
        record = locked_take(root, capture)
        signals = {
            name: baseline.resample(renders[name][index], baseline.RENDER_RATE, RATE)
            for name in variants
        }
        start = character.onset(signals["factory"])
        notes.append(
            Note(
                capture,
                record,
                record[character.onset(record) :],
                start=start,
                **signals,
            )
        )
    return notes


def spectrum(signal):
    return np.fft.rfft(signal, FFT)


def note_features(note, tails):
    """Everything the fit needs, as band-by-frame energies."""
    reference = note.reference[:SPAN]
    reference = np.pad(reference, (0, SPAN - len(reference)))
    factory = note.factory[note.start : note.start + SPAN]
    # Fit the shape, not the level: scale the recording to the factory's whole-note level.
    scale = np.sqrt(np.mean(factory**2) / np.mean(reference**2))
    target = band_energies(spectrum(reference * scale), 0)
    # The recording's own noise, from 100 ms frames over as much of it as fits.
    whole = spectrum(note.recording[:FFT] * scale)
    hop = RATE // 10
    floor = []
    for band in range(len(CENTRES)):
        signal = np.fft.irfft(whole * MASKS[band], FFT)[: min(len(note.recording), FFT)]
        framed = signal[: len(signal) // hop * hop].reshape(-1, hop)
        floor.append(np.percentile(np.mean(framed**2, axis=1), 10))
    floor = np.array(floor)
    rest = note.without_radiation - note.board
    x = spectrum(note.board_input)
    return {
        "norm": float(np.mean(factory**2)),
        "target": target,
        "clear": target > 10 * floor[:, None],
        "factory": band_energies(spectrum(note.factory), note.start),
        "rest": band_energies(spectrum(rest), note.start),
        "direct": band_energies(x, note.start),
        "tails": np.array(
            [
                [
                    energies(
                        np.fft.irfft(x * tails[b][t], FFT)[
                            note.start : note.start + SPAN
                        ]
                    )[0]
                    for t in range(len(TAUS))
                ]
                for b in range(len(CENTRES))
            ]
        ),
    }


def compress(energy, norm):
    # Like the log-mel judge: a log above a knee 50 dB under the note's level, flat below.
    return np.log1p(KNEE * energy / norm)


def fit_band(features, band, weights, *, kind):
    """Gains (and the decay) for one band, in compressed log energy over every note."""
    target = np.concatenate([f["target"][band] for f in features])
    clear = np.concatenate([f["clear"][band] for f in features])
    norm = np.concatenate([np.full(len(FRAMES), f["norm"]) for f in features])
    frame_w = np.concatenate([FRAME_WEIGHTS * w for w in weights])
    rest = np.concatenate([f["rest"][band] for f in features])
    rows = clear & (frame_w > 0)
    goal = compress(target[rows], norm[rows])
    root = np.sqrt(frame_w[rows])

    def solve(columns, offset):
        if not rows.any():
            return np.zeros(len(columns)), 0.0

        def model(logs):
            return offset[rows] + sum(
                10**g * c[rows] for g, c in zip(logs, columns, strict=True)
            )

        def residual(logs):
            return root * (compress(model(logs), norm[rows]) - goal)

        start = [
            np.log10(np.median(target[rows] / np.maximum(c[rows], 1e-30)) + 1e-12)
            for c in columns
        ]
        start = np.clip(start, -9, 3)
        result = least_squares(
            residual, start, bounds=(-10, 4), loss="soft_l1", f_scale=0.3
        )
        error = float(
            np.sum(abs(residual(result.x)) * root) / max(np.sum(root**2), 1e-12)
        )
        return 10**result.x, error

    if kind == "eq":
        factory = np.concatenate([f["factory"][band] for f in features])
        gains, error = solve([factory], np.zeros_like(target))
        return {"eq": float(gains[0])}, error
    direct = np.concatenate([f["direct"][band] for f in features])
    if kind == "direct":
        gains, error = solve([direct], rest)
        return {"direct": float(gains[0])}, error
    factory = np.concatenate([f["factory"][band] for f in features])
    best = None
    for t, tau in enumerate(TAUS):
        dense = np.concatenate([f["tails"][band][t] for f in features])
        if kind == "add":
            gains, error = solve([dense], factory)
            if best is None or error < best[1]:
                best = ({"dense": float(gains[0]), "tau": tau}, error)
            continue
        gains, error = solve([direct, dense], rest)
        if best is None or error < best[1]:
            best = (
                {"direct": float(gains[0]), "dense": float(gains[1]), "tau": tau},
                error,
            )
    return best


def fit(features, pitches, kind):
    """One fit over every development note, and one around each anchor key."""
    fits = []
    for anchor in (None, *ANCHORS):
        weights = (
            np.ones(len(pitches))
            if anchor is None
            else np.exp(-0.5 * ((np.array(pitches) - anchor) / 5) ** 2)
        )
        bands = [fit_band(features, b, weights, kind=kind) for b in range(len(CENTRES))]
        fits.append({"bands": [b[0] for b in bands], "error": [b[1] for b in bands]})
    return fits[0], fits[1:]


def at_pitch(regional, pitch):
    """Interpolate fitted values between anchors, in the log domain."""
    out = []
    for band in range(len(CENTRES)):
        values = {}
        for name in regional[0]["bands"][band]:
            series = [max(r["bands"][band][name], 1e-6) for r in regional]
            values[name] = float(np.exp(np.interp(pitch, ANCHORS, np.log(series))))
        out.append(values)
    return out


def response(bands):
    """Transfer function of the fitted board."""
    h = np.zeros(FFT // 2 + 1, dtype=complex)
    for band, values in enumerate(bands):
        h += np.sqrt(values.get("direct", 0.0)) * MASKS[band]
        if values.get("dense", 0.0) > 0:
            h += np.sqrt(values["dense"]) * tail(band, values["tau"])
    return h


def candidates(note, fits):
    rest = note.without_radiation - note.board
    x = spectrum(note.board_input)
    out = {"factory": note.factory}
    for name, bands in fits.items():
        if name.startswith("add"):
            audio = note.factory + np.fft.irfft(x * response(bands), FFT)[: len(rest)]
        elif name.startswith("eq"):
            gain = sum(np.sqrt(v["eq"]) * MASKS[b] for b, v in enumerate(bands))
            audio = np.fft.irfft(spectrum(note.factory) * gain, FFT)
        else:
            audio = rest + np.fft.irfft(x * response(bands), FFT)[: len(rest)]
        out[name] = audio[: len(note.factory)]
    return {name: audio[note.start :] for name, audio in out.items()}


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
        required=True,
        metavar=("RECORDINGS", "LOCK"),
    )
    parser.add_argument("--low", type=int, default=48)
    parser.add_argument("--high", type=int, default=76)
    parser.add_argument(
        "--oracle",
        action="store_true",
        help="also fit each held-out note on itself, as a ceiling",
    )
    parser.add_argument("--reuse", action="store_true", help="reuse the last renders")
    args = parser.parse_args()
    development = [
        (args.reference, c)
        for c in character.read_lock()
        if args.low <= c["pitch"] <= args.high and c["dynamic"] in ("mf", "ff")
    ]
    held = sorted(
        [
            (root, capture)
            for root, lock in args.held
            for capture in character.read_lock(lock)
            if args.low + 1 <= capture["pitch"] <= args.high - 1
            and capture["dynamic"] in ("mf", "ff")
        ],
        key=lambda item: (item[1]["pitch"], item[1]["dynamic"]),
    )
    if {c["pitch"] for _, c in held} & {c["pitch"] for _, c in development}:
        parser.error("development and held-out keys overlap")
    worker = args.worker.resolve()
    cache = args.output.with_suffix(".renders.pickle")
    if args.reuse and cache.exists():
        train, validation = pickle.loads(cache.read_bytes())
    else:
        renderer = Renderer(worker)
        try:
            train = read_notes(renderer, development)
            validation = read_notes(renderer, held)
        finally:
            renderer.close()
        cache.write_bytes(pickle.dumps((train, validation)))
    tails = [[tail(b, tau) for tau in TAUS] for b in range(len(CENTRES))]
    features = [note_features(n, tails) for n in train]
    pitches = [n.capture["pitch"] for n in train]
    fitted = {
        kind: fit(features, pitches, kind) for kind in ("eq", "direct", "dense", "add")
    }
    print(
        "fit errors (log10 energy, common):",
        {k: float(np.mean(v[0]["error"])) for k, v in fitted.items()},
        flush=True,
    )
    rows, auditions = [], {}
    twins = {}
    if args.oracle:
        for note in validation:
            twins.setdefault(note.capture["pitch"], {})[note.capture["dynamic"]] = note
    for note in validation:
        pitch = note.capture["pitch"]
        pair = twins.get(pitch, {})
        twins_for = {"mf": pair.get("ff"), "ff": pair.get("mf")}
        twins_now = twins_for.get(note.capture["dynamic"])
        fits = {}
        for kind, (common, regional) in fitted.items():
            fits[f"{kind}_common"] = common["bands"]
            fits[f"{kind}_position"] = at_pitch(regional, pitch)
        if args.oracle:
            # A ceiling, not a candidate: each response fitted on the very note it is judged on.
            own = [note_features(note, tails)]
            for kind in ("eq", "dense", "add"):
                fits[f"{kind}_oracle"] = [
                    fit_band(own, b, [1.0], kind=kind)[0] for b in range(len(CENTRES))
                ]
        partner = twins_now
        if partner is not None:
            # A table that could ship: this key's own other dynamic, never this take.
            other = [note_features(partner, tails)]
            fits["eq_same_key"] = [
                fit_band(other, b, [1.0], kind="eq")[0] for b in range(len(CENTRES))
            ]
        audio = candidates(note, fits)
        rows.append(measure(note, audio))
        if pitch in AUDITION_KEYS:
            auditions[f"{pitch}_{note.capture['dynamic']}"] = audio
    summary = summarize(rows)
    for name, values in summary.items():
        bands = values["band_mae_db"]
        print(
            f"{name:18s} attack {values['log_mel']['attack']:.5f} "
            f"body {values['log_mel']['body']:.5f} tail {values['log_mel']['tail']:.5f} "
            f"wins {values['attack_wins']:2d} "
            f"4-8k/0-30 {bands['4000-8000Hz_0-30ms']:.2f} "
            f"2-4k/0-30 {bands['2000-4000Hz_0-30ms']:.2f}",
            flush=True,
        )
    write_report(
        args.output,
        worker,
        development=[c["path"] for _, c in development],
        bands_hz=CENTRES.tolist(),
        taus=TAUS,
        fits={
            k: {"common": v[0], "anchors": ANCHORS, "position": v[1]}
            for k, v in fitted.items()
        },
        summary=summary,
        held=rows,
    )
    folder = args.output.with_suffix("")
    folder.mkdir(exist_ok=True)
    for label, audio in auditions.items():
        for name, signal in audio.items():
            clip = signal[: 3 * RATE]
            sf.write(
                folder / f"{label}_{name}.wav", 0.3 * clip / np.max(abs(clip)), RATE
            )


if __name__ == "__main__":
    main()
