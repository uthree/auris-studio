# /// script
# requires-python = ">=3.10"
# dependencies = ["numpy>=1.26", "scipy>=1.11", "soundfile>=0.12"]
# ///
"""Lay a measured table of partials, key by key, over the physical piano, and judge it on
the same key's other dynamics.

`piano_partials.py` found the factory piano's colouring error to belong to each key (the
same key at mf and ff agree, other keys at the same frequency do not). This builds the
table that finding asks for: each partial's level, recording against render, in three
windows (the blow, 0.3-0.7 s, 1.5-2.5 s), turned into a gain on what the bridge hears of
that partial (the difference at the blow) and a loss on how fast it dies (the line from
there through the later windows). The recording's own gain is taken out as the difference
in the partials' summed energy, so a table moves the colouring and leaves the knock and
the keybed where they stood. A first version took it out as the median partial and read
the gain off the line's intercept; it cost 5 dB of 4-8 kHz share in the first 30 ms, and
the two were changed together, so which one did is not known. The worker
(built with `--features physical-calibration`) takes the table per request.

A table is fitted on a take in a few rounds (render, measure, correct the residual), and
judged on the same key at another dynamic, so nothing it is scored on was fitted on. Only
mf and ff takes make tables; pp takes read too near the floor, and a table that averaged
them in broke the tail of C6. The candidates per take:

factory      the piano as built
gain_other   the gains fitted on the key's other dynamic, no loss
table_other  gains and losses fitted on the key's other dynamic
table_self   gains and losses fitted on this very take: a ceiling, not a candidate

Scored with the log-mel phases of `piano_baseline.phase_errors` and the onset band shares.
On every Iowa key at mf and ff (`piano-steinway-b-all.json`, 172 takes of 86 keys; A0 and
Bb0 have no mf), table_other against factory, attack / body / tail:

all      0.320 / 0.166 / 0.086  ->  0.263 / 0.139 / 0.061   (attack better on 130 of 172)
A0-B2    0.373 / 0.298 / 0.159  ->  0.279 / 0.230 / 0.111   (48 of 50)
C3-E5    0.263 / 0.142 / 0.060  ->  0.169 / 0.127 / 0.053   (54 of 58)
F5-C8    0.331 / 0.085 / 0.052  ->  0.336 / 0.078 / 0.029   (28 of 64)

The 4-8 kHz share in the first 30 ms held (8.76 -> 8.87 dB). Above E5 the attack does not
move even on table_self (0.329): what is wrong there is not the partials. On the 28 notes
the soundboard test held out (`piano_board_ir.py`), attack 0.285 -> 0.178, where an EQ from
the same key's other dynamic reached 0.241 and an EQ fitted on each note itself 0.226. A pp
take judged with the mf and ff tables gets worse at the attack (0.447 -> 0.485 on 22 takes
with the local cohort): the model's own change of colour with touch is not the piano's.

A blind A/B of nine notes from C2 to C6 heard the table as the more like the recording, and
`--write-table` writes what the built-in piano now plays: each key's mean over its mf and ff
tables, as `crates/auris-synth/src/physical/piano_table.rs`. A worker built since carries
that table, and what this tool fits through it is the correction left on top of it; the
table was generated from a worker built before it.
"""

import argparse
import json
import pickle
from pathlib import Path
from types import SimpleNamespace

import numpy as np
import piano_baseline as baseline
import piano_character as character
from fit_worker import Renderer
from piano_radiation import locked_take, measure, summarize

RATE = character.RATE
PARTIALS = 96
TOP = 12_000.0
WINDOWS = ((0.005, 0.105), (0.3, 0.7), (1.5, 2.5))
TIMES = np.array([np.mean(w) for w in WINDOWS])
RANGE_DB = 45.0
GAIN_LIMIT = 24.0
LOSS_LIMIT = (-20.0, 60.0)
ROUNDS = 3
SOURCES = ("mf", "ff")
SECONDS = 4.5


def peak_levels(f, power, centres, f0):
    width = max(0.25 * f0, 4.0)
    out = np.full(len(centres), np.nan)
    for n, centre in enumerate(centres):
        near = (f > centre - width) & (f < centre + width)
        if near.any():
            out[n] = 10 * np.log10(power[near].max() + 1e-30)
    return out


def partials(audio, pitch):
    """Each partial's level (dB) in each of WINDOWS, NaN where it is lost in the window."""
    f0, b = character.fit_series(
        *character.spectrum(audio, 0.1, 0.6), character.hz(pitch)
    )
    centres = character.series(f0, b, TOP)[:PARTIALS]
    levels = np.full((len(WINDOWS), PARTIALS), np.nan)
    for row, window in enumerate(WINDOWS):
        f, power = character.spectrum(audio, *window, pad=8)
        found = peak_levels(f, power, centres, f0)
        found[found < np.nanmax(found) - RANGE_DB] = np.nan
        levels[row, : len(found)] = found
    return levels


def offset(recording, model):
    """The recording's gain against the model's: the difference in the partials' summed
    energy at the blow, so that a table moves the colouring and not the level, and leaves
    the knock and the keybed where they stand against the strings."""
    both = np.isfinite(recording[0]) & np.isfinite(model[0])
    total = lambda levels: 10 * np.log10(np.sum(10 ** (levels[both] / 10)))
    return total(recording[0]) - total(model[0])


def correction(recording, model):
    """What the table should change: dB of gain and dB/s of extra loss for each partial. The
    gain is the difference at the blow; the loss is the line from it through the later
    windows' differences, least squares."""
    apart = recording - model - offset(recording, model)
    gain, loss = np.zeros(PARTIALS), np.zeros(PARTIALS)
    later = TIMES[1:] - TIMES[0]
    for n in range(PARTIALS):
        if not np.isfinite(apart[0, n]):
            continue
        gain[n] = apart[0, n]
        known = np.isfinite(apart[1:, n])
        if known.any():
            drop = apart[1:, n][known] - gain[n]
            loss[n] = -np.sum(later[known] * drop) / np.sum(later[known] ** 2)
    return gain, loss


def clip(gain, loss):
    return np.clip(gain, -GAIN_LIMIT, GAIN_LIMIT), np.clip(loss, *LOSS_LIMIT)


def prepare(audio):
    model = baseline.resample(audio, baseline.RENDER_RATE, RATE)
    return model[character.onset(model) :]


def render(renderer, captures, tables):
    """One render per capture; `tables[i]` is (gain, loss) for capture i or None. Renders in
    batches where each key appears once, since a request holds one table per key."""
    out = [None] * len(captures)
    pending = list(range(len(captures)))
    while pending:
        batch, seen = [], set()
        for i in pending:
            if captures[i]["pitch"] not in seen:
                batch.append(i)
                seen.add(captures[i]["pitch"])
        table = {
            captures[i]["pitch"]: {
                "gain": tables[i][0].tolist(),
                "loss": tables[i][1].tolist(),
            }
            for i in batch
            if tables[i] is not None
        }
        audio = renderer.render(
            "piano",
            [captures[i] for i in batch],
            {},
            SECONDS,
            SECONDS,
            rate=baseline.RENDER_RATE,
            piano_partials=table,
        )
        for i, row in zip(batch, audio, strict=True):
            out[i] = prepare(row)
        pending = [i for i in pending if i not in set(batch)]
    return out


def fit_tables(renderer, captures, recordings, factory):
    """Each take's own table, from rounds of render, measure, correct."""
    targets = [partials(r, c["pitch"]) for r, c in zip(recordings, captures)]
    models = [partials(a, c["pitch"]) for a, c in zip(factory, captures)]
    tables = [clip(*correction(t, m)) for t, m in zip(targets, models)]
    history = [residual(targets, models)]
    print("factory residual (dB per window):", history[0], flush=True)
    audio = factory
    for _ in range(ROUNDS):
        audio = render(renderer, captures, tables)
        models = [partials(a, c["pitch"]) for a, c in zip(audio, captures)]
        history.append(residual(targets, models))
        tables = [
            clip(g + dg, l + dl)
            for (g, l), (dg, dl) in (
                (table, correction(t, m))
                for table, t, m in zip(tables, targets, models)
            )
        ]
        print("fit residual (dB per window):", history[-1], flush=True)
    return tables, audio, history


def residual(targets, models):
    """Mean absolute level difference per window, with each take's offset removed."""
    out = []
    for row in range(len(WINDOWS)):
        values = []
        for t, m in zip(targets, models):
            apart = t - m - offset(t, m)
            values.append(np.nanmean(np.abs(apart[row])))
        out.append(round(float(np.mean(values)), 3))
    return out


def others(captures, tables, index, *, loss):
    """The mean table of the same key's other takes, or None. Only mf and ff takes make
    tables: a pp take is read too close to the recording's floor."""
    pitch, dynamic = captures[index]["pitch"], captures[index]["dynamic"]
    rows = [
        tables[i]
        for i, c in enumerate(captures)
        if c["pitch"] == pitch and c["dynamic"] != dynamic and c["dynamic"] in SOURCES
    ]
    if not rows:
        return None
    gain = np.mean([g for g, _ in rows], axis=0)
    lost = np.mean([l for _, l in rows], axis=0) if loss else np.zeros(PARTIALS)
    return gain, lost


def shipped(captures, tables):
    """Each key's table: the mean over its mf and ff takes."""
    keys = {}
    for capture, table in zip(captures, tables, strict=True):
        if capture["dynamic"] in SOURCES:
            keys.setdefault(capture["pitch"], []).append(table)
    return {
        pitch: (
            np.mean([g for g, _ in rows], axis=0),
            np.mean([l for _, l in rows], axis=0),
        )
        for pitch, rows in keys.items()
    }


def rust_rows(rows):
    out = []
    for row in rows:
        values = [round(float(v), 1) for v in row]
        while values and values[-1] == 0.0:
            values.pop()
        out.append("    &[" + ", ".join(f"{v + 0.0:.1f}" for v in values) + "],")
    return "\n".join(out)


def rust_table(captures, tables):
    """The shipped table as a Rust module, one row per key from A0."""
    keys = shipped(captures, tables)
    missing = [p for p in range(21, 109) if p not in keys]
    if missing:
        raise ValueError(f"no table for keys {missing}")
    gains = [keys[p][0] for p in range(21, 109)]
    losses = [keys[p][1] for p in range(21, 109)]
    return f"""//! The piano's partials, key by key, as the Iowa Steinway B plays them.
//!
//! Generated by `tools/eval/piano_partial_table.py --write-table` from every mf and ff take
//! of `tools/eval/references/piano-steinway-b-all.json`; do not edit by hand. Each row is a
//! key from A0 and holds its partials from the fundamental; a partial past the end of a row
//! is left as the laws in `struck.rs` set it.

/// Decibels on what the bridge hears of each partial.
#[rustfmt::skip]
pub(super) const GAIN_DB: [&[f32]; 88] = [
{rust_rows(gains)}
];

/// Decibels per second of loss added to each partial.
#[rustfmt::skip]
pub(super) const LOSS_DB: [&[f32]; 88] = [
{rust_rows(losses)}
];
"""


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("worker", type=Path)
    parser.add_argument("output", type=Path)
    parser.add_argument(
        "--takes",
        action="append",
        nargs=2,
        type=Path,
        required=True,
        metavar=("RECORDINGS", "LOCK"),
    )
    parser.add_argument("--low", type=int, default=21)
    parser.add_argument("--high", type=int, default=108)
    parser.add_argument("--reuse", action="store_true", help="reuse the last renders")
    parser.add_argument(
        "--write-table",
        type=Path,
        metavar="RUST",
        help="write the shipped table (each key's mean over its takes) as Rust",
    )
    args = parser.parse_args()
    items = sorted(
        {
            (c["pitch"], c["dynamic"]): (root, c)
            for root, lock in args.takes
            for c in character.read_lock(lock)
            if args.low <= c["pitch"] <= args.high
        }.values(),
        key=lambda item: (item[1]["pitch"], item[1]["dynamic"]),
    )
    # Every take makes a table; only keys with another dynamic to judge on are scored.
    counts = {}
    for _, c in items:
        counts[c["pitch"]] = counts.get(c["pitch"], 0) + 1
    captures = [c for _, c in items]
    recordings = [locked_take(root, c) for root, c in items]
    references = [r[character.onset(r) :] for r in recordings]
    cache = args.output.with_suffix(".renders.pickle")
    if args.reuse and cache.exists():
        state = pickle.loads(cache.read_bytes())
    else:
        renderer = Renderer(args.worker.resolve())
        try:
            factory = render(renderer, captures, [None] * len(captures))
            tables, fitted, history = fit_tables(
                renderer, captures, references, factory
            )
            gain_other = [
                others(captures, tables, i, loss=False) for i in range(len(captures))
            ]
            table_other = [
                others(captures, tables, i, loss=True) for i in range(len(captures))
            ]
            state = {
                "factory": factory,
                "table_self": fitted,
                "gain_other": render(renderer, captures, gain_other),
                "table_other": render(renderer, captures, table_other),
                "tables": tables,
                "history": history,
            }
        finally:
            renderer.close()
        cache.write_bytes(pickle.dumps(state))
    rows = []
    for i, capture in enumerate(captures):
        if counts[capture["pitch"]] < 2:
            continue
        note = SimpleNamespace(
            capture=capture, recording=recordings[i], reference=references[i]
        )
        candidates = {
            name: state[name][i]
            for name in ("factory", "gain_other", "table_other", "table_self")
        }
        row = measure(note, candidates)
        # A high note can sink into the recording's floor before the tail: such a take
        # cannot be scored on every phase, and is left out rather than scored on fewer.
        if all(
            value is not None
            for result in row["candidates"].values()
            for value in result["log_mel"].values()
        ):
            rows.append(row)
    report = {
        "takes": len(rows),
        "keys": len({row["pitch"] for row in rows}),
        "fit_history": state["history"],
        "all": summarize(rows),
        "rows": rows,
    }
    regions = {"bass": (21, 47), "middle": (48, 76), "treble": (77, 108)}
    for name, (low, high) in regions.items():
        subset = [r for r in rows if low <= r["pitch"] <= high]
        if subset:
            report[name] = summarize(subset)
    report["tables"] = {
        f"{c['pitch']}_{c['dynamic']}": {
            "gain": state["tables"][i][0].round(2).tolist(),
            "loss": state["tables"][i][1].round(2).tolist(),
        }
        for i, c in enumerate(captures)
    }
    args.output.write_text(json.dumps(report, indent=1), encoding="utf-8")
    if args.write_table:
        args.write_table.write_text(
            rust_table(captures, state["tables"]), encoding="utf-8"
        )
    for scope in ("all", *regions):
        if scope not in report:
            continue
        print(f"[{scope}]")
        for name, values in report[scope].items():
            bands = values["band_mae_db"]
            print(
                f"  {name:12s} attack {values['log_mel']['attack']:.5f} "
                f"body {values['log_mel']['body']:.5f} "
                f"tail {values['log_mel']['tail']:.5f} "
                f"wins {values['attack_wins']:3d}/{len([r for r in rows if scope == 'all' or regions[scope][0] <= r['pitch'] <= regions[scope][1]])} "
                f"4-8k@0-30 {bands['4000-8000Hz_0-30ms']:.2f} dB"
            )


if __name__ == "__main__":
    main()
