# /// script
# requires-python = ">=3.10"
# dependencies = ["numpy>=1.26", "scipy>=1.11", "soundfile>=0.12"]
# ///
"""Probe the factory piano with the physical-calibration offline worker."""

import argparse
import json
import subprocess
from pathlib import Path

import numpy as np
import piano_baseline as baseline
import piano_character as character
from fit_worker import Renderer

FRICTION = 70
STRETCH = 77
FRICTION_CUT = 128
TAP = 129
LOSS_TRACE = 130
UNISON_BAND_SPREAD = 131
BASS_PHASE_DEPTH = 132
COUPLED_HAMMER = 133
BLOW_TRACE = 134
POSITION_RADIATION = 135
KEYBED_DELAY = 137
PRE_RADIATION_DIALS = {POSITION_RADIATION: 0, KEYBED_DELAY: -1}
TAPS = {"string_output": 1, "bridge": 2, "board_input": 3, "board": 4}


def write_report(path, worker, **data):
    report = {"worker_sha256": character.digest(worker), **data}
    path.write_text(
        json.dumps(report, indent=2, allow_nan=False) + "\n", encoding="utf-8"
    )


def modal_losses(worker, captures, dials):
    request = {
        "model": "piano",
        "notes": [
            {key: note[key] for key in ("pitch", "velocity")} for note in captures
        ],
        "seconds": 0.15,
        "hold": 0.15,
        "params": {},
        "sample_rate": baseline.RENDER_RATE,
        "dials": dials | {LOSS_TRACE: 1},
    }
    process = subprocess.run(
        [str(worker)],
        input=(json.dumps(request) + "\n").encode(),
        stdout=subprocess.DEVNULL,
        stderr=subprocess.PIPE,
        check=True,
    )
    fields = (
        "pitch",
        "partial",
        "hz",
        "mode",
        "own_db_per_s",
        "bridge_db_per_s",
        "mix",
    )
    rows = {}
    for line in process.stderr.decode().splitlines():
        if line.startswith("loss,"):
            values = list(map(float, line.split(",")[1:]))
            rows[tuple(values[:4])] = dict(zip(fields, values, strict=True))
    if not rows:
        raise ValueError("renderer returned no loss trace")
    return list(rows.values())


def blow_trace(worker, capture, dials):
    request = {
        "model": "piano",
        "notes": [{key: capture[key] for key in ("pitch", "velocity")}],
        "seconds": 0.05,
        "hold": 0.05,
        "params": {},
        "sample_rate": baseline.RENDER_RATE,
        "dials": dials | {BLOW_TRACE: 1},
    }
    process = subprocess.run(
        [str(worker)],
        input=json.dumps(request) + "\n",
        stdout=subprocess.DEVNULL,
        stderr=subprocess.PIPE,
        text=True,
        check=True,
    )
    trace = np.array([
        list(map(float, line.split(",")[1:]))
        for line in process.stderr.splitlines()
        if line.startswith("blow,")
    ])
    if (
        trace.ndim != 2 or trace.shape[1] != 5 or not np.isfinite(trace).all()
        or not (trace[:, 0] == capture["pitch"]).all()
        or not (trace[:, 1] == np.arange(len(trace))).all()
        or not (trace[:, 2] >= 0).all() or not (trace[:, 2] > 0).any()
    ):
        raise ValueError("invalid contact trace")
    return trace[:, 1:]


def coupled(root, worker, output, renderer, captures):
    wanted = {(pitch, dynamic) for pitch in (57, 60, 62) for dynamic in ("mf", "ff")}
    fit = [note for note in captures if (note["pitch"], note["dynamic"]) in wanted]
    if len(fit) != len(wanted) or {(n["pitch"], n["dynamic"]) for n in fit} != wanted:
        raise ValueError("A3, C4 and D4 are required at mf and ff")
    trials = {}
    for name, dials in {
        "factory": {}, "coupled": {COUPLED_HAMMER: 1}, "felt_history": {COUPLED_HAMMER: 2},
    }.items():
        dials = PRE_RADIATION_DIALS | dials
        print(name, flush=True)
        notes = []
        for capture in fit:
            note = baseline.note_result(capture, root, renderer, dials=dials, attack_bands=True)
            trace = blow_trace(worker, capture, dials)
            force = trace[:, 1]
            note["mechanics"] = {
                "peak_force_n": float(force.max()),
                "impulse_ns": float(force.sum() / baseline.RENDER_RATE),
                "contact_ms_above_1_pct_of_peak": float(
                    np.count_nonzero(force > 0.01 * force.max()) * 1000 / baseline.RENDER_RATE
                ),
                "peak_abs_strike_displacement_mm": float(1000 * abs(trace[:, 2]).max()),
                "peak_abs_bridge_drive": float(abs(trace[:, 3]).max()),
                "trace": trace.tolist(),
            }
            notes.append(note)
        summary = {
            phase: float(np.mean([n["log_mel_l1"][phase] for n in notes]))
            for phase in baseline.PHASES
        }
        summary["onset_band_share_mae_db"] = {
            band: float(np.mean([
                abs(pair[band]["reference"] - pair[band]["model"])
                for pair in (n["onset_band_share_db"] for n in notes)
            ]))
            for band in notes[0]["onset_band_share_db"]
        }
        trials[name] = {"dials": dials, "summary": summary, "notes": notes}
    write_report(
        output, worker, rate=baseline.RENDER_RATE,
        trace_columns=["sample", "force_n", "strike_displacement_m", "bridge_drive"],
        trials=trials,
    )


def middle(root, worker, output, renderer, captures, *, unison):
    fit = [
        note
        for note in captures
        if note["pitch"] in (60, 62) and note["dynamic"] == "mf"
    ]
    if len(fit) != 2:
        raise ValueError("C4 and D4 mf captures are required")
    trials = {}
    if unison:
        settings = {
            f"spread_{factor:g}_cut_{cut:g}": {
                UNISON_BAND_SPREAD: factor,
                FRICTION_CUT: cut,
            }
            for factor in (0.15, 0.35, 0.6, 1.5)
            for cut in (0, 1)
        }
    else:
        settings = {
            "factory": {},
            "band_25": {FRICTION_CUT: 0.25},
            "band_50": {FRICTION_CUT: 0.5},
            "band_75": {FRICTION_CUT: 0.75},
            "band_100": {FRICTION_CUT: 1.0},
            "friction_50": {FRICTION: 0.5},
        }
    for name, dials in settings.items():
        dials = PRE_RADIATION_DIALS | dials
        print(name, flush=True)
        trials[name] = {
            "dials": dials,
            "notes": [
                baseline.note_result(note, root, renderer, dials=dials) for note in fit
            ],
            "modes": modal_losses(worker, fit, dials),
        }
    write_report(output, worker, trials=trials)


def cohort(root, worker, output, renderer, captures, cut, spread):
    notes = []
    for note in captures:
        pitch = note["pitch"]
        width = np.clip(min(pitch - 42, 78 - pitch) / 6, 0, 1)
        weight = float(width**2 * (3 - 2 * width))
        dials = PRE_RADIATION_DIALS | {
            FRICTION_CUT: cut * weight,
            UNISON_BAND_SPREAD: 1 + (spread - 1) * weight,
            BASS_PHASE_DEPTH: 0,
        }
        notes.append(baseline.note_result(note, root, renderer, dials=dials))
    write_report(
        output,
        worker,
        band_cut=cut,
        unison_spread=spread,
        summary=baseline.summarize(notes),
        notes=notes,
    )


def low(worker, output, renderer, captures, control):
    reference = {
        (n["pitch"], n["dynamic"]): n["pulse_db"]
        for n in control["notes"]
        if "pulse_db" in n
    }
    notes = []
    for note in captures:
        pitch = note["pitch"]
        key = pitch, note["dynamic"]
        if key not in reference or reference[key]["reference"] is None:
            continue
        tone = renderer.render(
            "piano",
            [note],
            {},
            4.5,
            4.5,
            rate=baseline.RENDER_RATE,
            dials=PRE_RADIATION_DIALS | {BASS_PHASE_DEPTH: 0},
        )[0]
        final = baseline.resample(tone, baseline.RENDER_RATE, character.RATE)
        start = character.onset(final)
        final = final[start:]
        f0, _ = character.fit_series(
            *character.spectrum(final, 0.1, 1.6), character.hz(pitch)
        )
        band = character.PULSE_BANDS[0]
        pulse = {
            "reference": reference[key]["reference"],
            "final": character.band_pulse(final, f0, band),
        }
        if abs(pulse["final"] - reference[key]["model"]) > 1e-6:
            raise ValueError(f"control output differs from baseline for {key}")
        for stage, dials in (
            *((stage, {TAP: tap}) for stage, tap in TAPS.items()),
            ("string_output_without_longitudinal", {TAP: 1, STRETCH: 0}),
        ):
            tone = renderer.render(
                "piano",
                [note],
                {},
                4.5,
                4.5,
                rate=baseline.RENDER_RATE,
                dials=PRE_RADIATION_DIALS | dials | {BASS_PHASE_DEPTH: 0},
            )[0]
            signal = baseline.resample(tone, baseline.RENDER_RATE, character.RATE)
            pulse[stage] = character.band_pulse(signal[start:], f0, band)
        print(key, flush=True)
        notes.append(
            {
                "pitch": pitch,
                "dynamic": note["dynamic"],
                "onset_s": start / character.RATE,
                "pulse_frequency_hz": f0,
                "pulse_db": pulse,
            }
        )
    stages = tuple(TAPS) + ("final", "string_output_without_longitudinal")
    summary = {
        stage: baseline.differences(
            {"reference": n["pulse_db"]["reference"], "model": n["pulse_db"][stage]}
            for n in notes
        )
        for stage in stages
    }
    write_report(output, worker, summary=summary, notes=notes)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("mode", choices=("middle", "unison", "cohort", "low", "coupled"))
    for name in ("reference", "worker", "output"):
        parser.add_argument(name, type=Path)
    parser.add_argument("--cut", type=float)
    parser.add_argument("--spread", type=float, default=1.0)
    parser.add_argument("--control", type=Path)
    args = parser.parse_args()
    if args.mode == "cohort" and (args.cut is None or not 0 <= args.cut <= 1):
        parser.error("cohort requires --cut in [0, 1]")
    if not 0 <= args.spread <= 2:
        parser.error("--spread must be in [0, 2]")
    if args.mode == "low" and args.control is None:
        parser.error("low requires --control with the baseline results")
    worker = args.worker.resolve()
    captures = character.read_lock()
    renderer = Renderer(worker)
    try:
        if args.mode in ("middle", "unison"):
            middle(
                args.reference,
                worker,
                args.output,
                renderer,
                captures,
                unison=args.mode == "unison",
            )
        elif args.mode == "cohort":
            cohort(
                args.reference,
                worker,
                args.output,
                renderer,
                captures,
                args.cut,
                args.spread,
            )
        elif args.mode == "coupled":
            coupled(args.reference, worker, args.output, renderer, captures)
        else:
            control = json.loads(args.control.read_text(encoding="utf-8"))
            low(worker, args.output, renderer, captures, control)
    finally:
        renderer.close()


if __name__ == "__main__":
    main()
