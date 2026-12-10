# /// script
# requires-python = ">=3.10"
# dependencies = ["numpy>=1.26", "scipy>=1.11", "soundfile>=0.12"]
# ///
"""Lay a measured table of partials, key by key, over the physical piano, and judge it on
the same key's other dynamics.

`piano_partials.py` found the factory piano's colouring error to belong to each key (the
same key at mf and ff agree, other keys at the same frequency do not). This builds the
table that finding asks for. Each partial's level, recording against render, is read in
four windows: the blow, 0.3-0.7 s, and two points on a line fitted through 0.2 s slices
from 0.8 to 3.4 s (a short window in the treble reads where the unison's beat stands, not
how the partial dies). The recording's own gain is taken out as the difference in the
partials' summed energy, so a table moves the colouring and leaves the knock and the
keybed where they stood. From the residual each partial gets four columns: a loss (the
slope between the two late points), a gain on what the bridge hears (what is left at the
blow), and the prompt sound's fall against the aftersound. Below F5 that fall goes to the
aftersound, raising the motions the bridge drains slowly; from F5 up it goes to the
bridge's drain, since a treble partial has no slow motion to raise and the aftersound
column there moved the wrong way as often as the right one. The worker (built with
`--features physical-calibration`) takes the table per request; it renders with the
shipped table's dial at zero, so what it fits is the whole table, not a residual.

A table is fitted on a take in a few rounds (render, measure, correct the residual), and
judged on the same key at another dynamic, so nothing it is scored on was fitted on. Only
mf and ff takes make tables; pp takes read too near the floor, and a table that averaged
them in broke the tail of C6. The candidates per take:

factory      the piano with no table
table_other  the table fitted on the key's other dynamic
table_self   the table fitted on this very take: a ceiling, not a candidate

Scored with the log-mel phases of `piano_baseline.phase_errors`, the onset band shares and
`piano_character`'s stages (how much more the first partials fall in their first second,
and in the two after, than the recording's). On every Iowa key at mf and ff
(`piano-steinway-b-all.json`, 172 takes of 86 keys; A0 and Bb0 have no mf), table_other
against factory, attack / body / tail, then stages first / later in dB rms:

all      0.320 / 0.166 / 0.086, 4.45 / 9.42  ->  0.278 / 0.167 / 0.107, 5.34 / 7.38
A0-B2    0.373 / 0.298 / 0.159, 2.84 / 3.91  ->  0.333 / 0.293 / 0.208, 4.71 / 2.54
C3-E5    0.263 / 0.142 / 0.060, 5.03 / 11.61 ->  0.171 / 0.157 / 0.094, 5.76 / 8.16
F5-C8    0.331 / 0.085 / 0.052, 5.58 / 14.65 ->  0.333 / 0.079 / 0.040, 5.52 / 16.35

The table before this one had a gain and a straight loss per partial and no aftersound;
it reached 0.263 / 0.139 / 0.061 and stages 4.47 / 10.88. The two disagree: the later
stage is nearer the recording with the aftersound, the log-mel body and tail further. A
blind A/B of nine notes from C2 to C6 against the recording heard the aftersound table as
the more like the piano, so that is the one shipped. Above E5 the attack does not move
even on table_self: what is wrong there is not the partials. A pp take judged with the mf
and ff tables gets worse at the attack: the model's own change of colour with touch is not
the piano's.

`--write-table` writes what the built-in piano plays: each key's mean over its mf and ff
tables, as `crates/auris-synth/src/physical/piano_table.rs`, with each row's gains moved
so the table leaves the key's level where the piano without a table has it (`level`).
Written as fitted, the aftersound table put B1 6.4 dB and E5 7.7 dB above their
neighbours. On F4 to E5 (`DECAY_DROPPED`) the written table keeps only the gains: there the
decay columns left the partials' fall further from the recording than no table does, even on
the take they were fitted on (`fall_error`, rms over partials 1-8 at 1, 2 and 3 s, mean over
the twelve keys: 7.2 dB mf and 8.9 dB ff without them, 9.9 and 10.5 with them).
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
# The blow, the prompt sound's fall, a second on, and three seconds on: the last two hold the
# aftersound, and the fit reads its level and slope from them. Those two are not read in
# their own windows but off a line through LATE, read in SLICE-long pieces: a treble unison
# beats about once a second, and a window a second long reads the beat's phase, not the
# aftersound.
WINDOWS = ((0.005, 0.105), (0.3, 0.7), (0.8, 1.4), (2.4, 3.4))
TIMES = np.array([np.mean(w) for w in WINDOWS])
LATE = (0.8, 3.4)
SLICE = 0.2
RANGE_DB = 45.0
CLEAR_DB = 10.0
GAIN_LIMIT = 24.0
LOSS_LIMIT = (-20.0, 60.0)
BRIDGE_LIMIT = 12.0
AFTER_LIMIT = 24.0
# The lowest key whose prompt sound the fit shapes with the bridge's drain rather than with
# the aftersound. Below it the laws' bridge drains a unison's shared motion fast enough for a
# prompt sound and an aftersound to stand apart, and raising one against the other does what
# it says. Above it they drain it at 7 to 20 dB/s, there is no prompt sound to stand
# against, and an aftersound raised or lowered moved a partial either way; there the
# bridge's drain is what makes one, and an aftersound fitted on top of it fought the drain
# and broke the tail (0.169 log-mel on five middle keys, against 0.037 without a table).
BRIDGE_FROM = 77
# Decibels of bridge drain per decibel of level a second on. Less than one: a bridge that
# has taken the prompt sound away by then moves that level little, and a full step swung the
# fit from one limit to the other between neighbouring partials.
BRIDGE_STEP = 0.5
# The keys (F4 to E5) whose shipped table keeps its gains and leaves out the loss, bridge and
# aftersound. There the fit does not reach even the take it is fitted on: by `fall_error`,
# B4's mf partials fall 16.4 dB rms off the recording with its own table and 8.5 dB with
# none, and the aftersound sits at its limit on both dynamics. Fitting them with the bridge's
# drain from F4 instead (BRIDGE_FROM 65) left B4 at 11.7 dB, still worse than none. A blind
# A/B of A#4 to C#5 at mf and ff against the recording heard the table without these columns
# as the more like the piano.
DECAY_DROPPED = (65, 76)
# The calibration dial that scales the piano's built-in table; the fit starts without it.
TABLE_DIAL = 140
ROUNDS = 3
SOURCES = ("mf", "ff")
SECONDS = 4.5
# Where `level` holds each key's level: the evenness check's window, at its velocities.
LEVEL_WINDOW = (0.02, 0.35)
LEVEL_VELOCITIES = (0.35, 0.65, 0.8, 0.95)
LEVEL_ROUNDS = 6
# A gain does not move every key's level by just itself: given back whole, three rounds
# left the largest key at 9.5, -3.5 and -2.0 dB; at 0.7 of it, six rounds leave 1.0 dB.
LEVEL_STEP = 0.7
# How `fall_error` reads a note: its first FALL_PARTIALS partials, each at FALL_TIMES
# against itself at FALL_FROM, over FALL_SPAN of power around each moment. A recording's
# partial counts where it stands FALL_CLEAR (in power) above the recording's noise; a
# render's is read no lower than FALL_FLOOR_DB, where the recording would have lost it.
FALL_PARTIALS = 8
FALL_FROM = 0.1
FALL_TIMES = (1.0, 2.0, 3.0)
FALL_SPAN = 0.2
FALL_CLEAR = 30.0
FALL_FLOOR_DB = -45.0


def peak_levels(f, power, centres, f0, gated):
    """Each partial's peak. Where `gated`, NaN where it stands less than CLEAR_DB above the
    median of the spectrum around it: there the window holds the recording's noise, which a
    table fitted to it would keep the partial ringing for."""
    width = max(0.25 * f0, 4.0)
    out = np.full(len(centres), np.nan)
    for n, centre in enumerate(centres):
        near = (f > centre - width) & (f < centre + width)
        around = (f > centre - 0.5 * f0) & (f < centre + 0.5 * f0)
        if near.any():
            peak = power[near].max()
            if not gated or peak > np.median(power[around]) * 10 ** (CLEAR_DB / 10):
                out[n] = 10 * np.log10(peak + 1e-30)
    return out


def partials(audio, pitch, *, gated):
    """Each partial's level (dB) in each of WINDOWS. A recording (`gated`) has NaN where the
    partial is lost in the window; a render has no noise, and a partial it lets die is read
    as low as it went, so that the fit sees it should have lived."""
    f0, b = character.fit_series(
        *character.spectrum(audio, 0.1, 0.6), character.hz(pitch)
    )
    centres = character.series(f0, b, TOP)[:PARTIALS]

    def read(window):
        f, power = character.spectrum(audio, *window, pad=8)
        found = np.full(PARTIALS, np.nan)
        found[: len(centres)] = peak_levels(f, power, centres, f0, gated)
        if gated:
            found[found < np.nanmax(found) - RANGE_DB] = np.nan
        return found

    levels = np.full((len(WINDOWS), PARTIALS), np.nan)
    for row in (0, 1):
        levels[row] = read(WINDOWS[row])
    starts = np.arange(LATE[0], LATE[1] - SLICE + 1e-9, SLICE)
    slices = np.array([read((a, a + SLICE)) for a in starts])
    middles = starts + SLICE / 2
    for n in range(PARTIALS):
        known = np.isfinite(slices[:, n])
        if known.sum() >= len(starts) // 2 and known[0] and known[len(starts) // 2]:
            line = np.polyfit(middles[known], slices[known, n], 1)
            levels[2:, n] = np.polyval(line, TIMES[2:])
    return levels


def offset(recording, model):
    """The recording's gain against the model's: the difference in the partials' summed
    energy at the blow, so that a table moves the colouring and not the level, and leaves
    the knock and the keybed where they stand against the strings."""
    both = np.isfinite(recording[0]) & np.isfinite(model[0])
    total = lambda levels: 10 * np.log10(np.sum(10 ** (levels[both] / 10)))
    return total(recording[0]) - total(model[0])


def correction(recording, model, pitch):
    """What the table should change for each partial: dB of gain, dB/s of extra loss, dB of
    bridge drain and dB of aftersound. Where both aftersound windows are read, the loss is
    the slope between them and the gain what is left at the blow. What is then left a second
    on is the prompt sound's fall against the aftersound: below BRIDGE_FROM it goes to the
    aftersound, decibel for decibel; from it up, to the bridge's drain, a partial the
    recording holds louder there getting a gentler bridge, BRIDGE_STEP decibels for each.
    Where the last window is lost, the loss is the line from the blow through what is read,
    and the bridge and the aftersound stand."""
    apart = recording - model - offset(recording, model)
    gain, loss = np.zeros(PARTIALS), np.zeros(PARTIALS)
    bridge, after = np.zeros(PARTIALS), np.zeros(PARTIALS)
    t_blow, _, t_on, t_late = TIMES
    later = TIMES[1:] - t_blow
    for n in range(PARTIALS):
        blow, _, on, late = apart[:, n]
        if not np.isfinite(blow):
            continue
        if np.isfinite(on) and np.isfinite(late):
            loss[n] = (on - late) / (t_late - t_on)
            gain[n] = blow + loss[n] * t_blow
            held = on - gain[n] + loss[n] * t_on
            if pitch < BRIDGE_FROM:
                after[n] = held
            else:
                bridge[n] = -BRIDGE_STEP * held
            continue
        gain[n] = blow
        known = np.isfinite(apart[1:, n])
        if known.any():
            drop = apart[1:, n][known] - gain[n]
            loss[n] = -np.sum(later[known] * drop) / np.sum(later[known] ** 2)
    return gain, loss, bridge, after


def clip(gain, loss, bridge, after):
    return (
        np.clip(gain, -GAIN_LIMIT, GAIN_LIMIT),
        np.clip(loss, *LOSS_LIMIT),
        np.clip(bridge, -BRIDGE_LIMIT, BRIDGE_LIMIT),
        np.clip(after, -AFTER_LIMIT, AFTER_LIMIT),
    )


def prepare(audio):
    model = baseline.resample(audio, baseline.RENDER_RATE, RATE)
    return model[character.onset(model) :]


def render(renderer, captures, tables):
    """One render per capture, without the piano's built-in table; `tables[i]` is (gain,
    loss, bridge, after) for capture i or None. Renders in batches where each key appears once,
    since a request holds one table per key."""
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
                "bridge": tables[i][2].tolist(),
                "after": tables[i][3].tolist(),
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
            dials={TABLE_DIAL: 0.0},
            piano_partials=table,
        )
        for i, row in zip(batch, audio, strict=True):
            out[i] = prepare(row)
        pending = [i for i in pending if i not in set(batch)]
    return out


def fit_tables(renderer, captures, recordings, factory):
    """Each take's own table, from rounds of render, measure, correct."""
    targets = [
        partials(r, c["pitch"], gated=True) for r, c in zip(recordings, captures)
    ]
    models = [partials(a, c["pitch"], gated=False) for a, c in zip(factory, captures)]
    pitches = [c["pitch"] for c in captures]
    tables = [clip(*correction(t, m, p)) for t, m, p in zip(targets, models, pitches)]
    history = [residual(targets, models)]
    print("factory residual (dB per window):", history[0], flush=True)
    audio = factory
    for _ in range(ROUNDS):
        audio = render(renderer, captures, tables)
        models = [partials(a, c["pitch"], gated=False) for a, c in zip(audio, captures)]
        history.append(residual(targets, models))
        tables = [
            clip(
                *(
                    old + new
                    for old, new in zip(table, correction(t, m, p), strict=True)
                )
            )
            for table, t, m, p in zip(tables, targets, models, pitches)
        ]
        print("fit residual (dB per window):", history[-1], flush=True)
    return tables, audio, history


def stage_errors(reference, pitch, candidates):
    """`piano_character`'s stages for each candidate, minus the recording's: how much more
    the first partials fall in their first second and in the two after."""
    recorded = character.measure(reference, pitch)["stages"]
    return {
        name: [
            m - r
            for m, r in zip(
                character.measure(audio, pitch)["stages"], recorded, strict=True
            )
        ]
        for name, audio in candidates.items()
    }


def stage_summary(rows):
    """The rms over `rows` of each stage's error, per candidate, where both were read."""
    out = {}
    for name in rows[0]["stages"]:
        columns = np.array([row["stages"][name] for row in rows], dtype=float).T
        out[name] = [
            float(np.sqrt(np.nanmean(np.square(column)))) for column in columns
        ]
    return out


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


def others(captures, tables, index):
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
    return tuple(np.mean(column, axis=0) for column in zip(*rows, strict=True))


def at(envelope, times, t, floor):
    """`envelope`'s mean power over FALL_SPAN around `t`, in dB; NaN at or under `floor`."""
    rows = (times >= t - FALL_SPAN / 2) & (times < t + FALL_SPAN / 2)
    held = envelope[rows].mean() if rows.any() else 0.0
    return 10 * np.log10(held + 1e-30) if held > floor else np.nan


def falls(audio, pitch, noise=None):
    """How far each of the first FALL_PARTIALS partials has fallen at FALL_TIMES from where
    it stood at FALL_FROM, in dB (rows are partials). Where `noise` (a recording's, bin by
    bin) is given, NaN where the partial is not FALL_CLEAR above it."""
    f0, b = character.fit_series(
        *character.spectrum(audio, 0.1, 1.6), character.hz(pitch)
    )
    power = character.stft(audio)
    freqs = np.fft.rfftfreq(character.FFT, 1 / RATE)
    times = (np.arange(power.shape[0]) * character.HOP + character.FFT / 2) / RATE
    out = np.full((FALL_PARTIALS, len(FALL_TIMES)), np.nan)
    for n, centre in enumerate(character.series(f0, b)[:FALL_PARTIALS]):
        bins = np.abs(freqs - centre) <= max(1.5 * RATE / character.FFT, 0.004 * centre)
        envelope = power[:, bins].max(axis=1)
        floor = 0.0 if noise is None else FALL_CLEAR * noise[bins].max()

        start, *later = (
            at(envelope, times, t, floor) for t in (FALL_FROM, *FALL_TIMES)
        )
        out[n] = [level - start for level in later]
    return out


def fall_error(recording, reference, audio, pitch):
    """The rms over the first partials and FALL_TIMES of how much further `audio`'s
    partials have fallen than the recording's: the measure that found the fit failing on
    DECAY_DROPPED. `recording` is the whole take, read for its noise; `reference` the take
    from its blow."""
    recorded = falls(reference, pitch, character.noise_floor(recording))
    rendered = np.maximum(falls(audio, pitch), FALL_FLOOR_DB)
    known = np.isfinite(recorded)
    return float(np.sqrt(np.mean(np.square((rendered - recorded)[known]))))


def shipped(captures, tables):
    """Each key's table: the mean over its mf and ff takes. On the keys in DECAY_DROPPED
    only the gains are kept, and the loss, bridge and aftersound columns are left out."""
    keys = {}
    for capture, table in zip(captures, tables, strict=True):
        if capture["dynamic"] in SOURCES:
            keys.setdefault(capture["pitch"], []).append(table)
    out = {}
    for pitch, rows in keys.items():
        gain, *decay = (np.mean(column, axis=0) for column in zip(*rows, strict=True))
        if DECAY_DROPPED[0] <= pitch <= DECAY_DROPPED[1]:
            decay = [np.zeros_like(column) for column in decay]
        out[pitch] = (gain, *decay)
    return out


def level_shifts(renderer, keys):
    """How many dB each key's table raises its note, read as the evenness check reads it
    (`LEVEL_WINDOW` after the strike, at `LEVEL_VELOCITIES`): the decibel the gains should
    give back. The fit holds each partial's level at the blow against the recording, but
    nothing holds the key's level just after it, where the aftersound has already risen;
    and the recording's own level is taken out before fitting, so a key's net level in a
    table is no measurement of the piano's."""
    pitches = sorted(keys)
    notes = [{"pitch": p, "velocity": v} for v in LEVEL_VELOCITIES for p in pitches]
    rows = {
        p: {
            "gain": keys[p][0].tolist(),
            "loss": keys[p][1].tolist(),
            "bridge": keys[p][2].tolist(),
            "after": keys[p][3].tolist(),
        }
        for p in pitches
    }
    start, end = (round(t * baseline.RENDER_RATE) for t in LEVEL_WINDOW)

    def levels(table):
        out = []
        for v in LEVEL_VELOCITIES:
            batch = [n for n in notes if n["velocity"] == v]
            audio = renderer.render(
                "piano",
                batch,
                {},
                LEVEL_WINDOW[1],
                LEVEL_WINDOW[1],
                rate=baseline.RENDER_RATE,
                dials={TABLE_DIAL: 0.0},
                piano_partials=table,
            )
            out.append(
                [10 * np.log10(np.mean(np.square(row[start:end]))) for row in audio]
            )
        return np.mean(out, axis=0)

    return dict(zip(pitches, levels(rows) - levels(None), strict=True))


def level(renderer, keys):
    """The keys' tables with each one's gains moved so the table leaves its level where
    the piano without a table has it, in LEVEL_ROUNDS rounds of LEVEL_STEP of the shift."""
    keys = {p: tuple(np.array(column) for column in table) for p, table in keys.items()}
    for _ in range(LEVEL_ROUNDS):
        shifts = level_shifts(renderer, keys)
        print(
            "table level, largest key shift:",
            round(max(shifts.values(), key=abs), 2),
            "dB",
            flush=True,
        )
        for pitch, shift in shifts.items():
            keys[pitch][0][:] -= LEVEL_STEP * shift
    shifts = level_shifts(renderer, keys)
    print(
        "table level, left:", round(max(shifts.values(), key=abs), 2), "dB", flush=True
    )
    return keys


def rust_rows(rows):
    out = []
    for row in rows:
        values = [round(float(v), 1) for v in row]
        while values and values[-1] == 0.0:
            values.pop()
        out.append("    &[" + ", ".join(f"{v + 0.0:.1f}" for v in values) + "],")
    return "\n".join(out)


def rust_table(keys):
    """The shipped table as a Rust module, one row per key from A0."""
    missing = [p for p in range(21, 109) if p not in keys]
    if missing:
        raise ValueError(f"no table for keys {missing}")
    gains, losses, bridges, afters = (
        [keys[p][column] for p in range(21, 109)] for column in range(4)
    )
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

/// Decibels on what the bridge drains from each partial's shared motion.
#[rustfmt::skip]
pub(super) const BRIDGE_DB: [&[f32]; 88] = [
{rust_rows(bridges)}
];

/// Decibels on each partial's aftersound against its prompt sound.
#[rustfmt::skip]
pub(super) const AFTER_DB: [&[f32]; 88] = [
{rust_rows(afters)}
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
            table_other = [others(captures, tables, i) for i in range(len(captures))]
            state = {
                "factory": factory,
                "table_self": fitted,
                "table_other": render(renderer, captures, table_other),
                "tables": tables,
                "history": history,
            }
        finally:
            renderer.close()
        cache.write_bytes(pickle.dumps(state))
    rows = []
    errors = [None] * len(captures)
    for i, capture in enumerate(captures):
        if counts[capture["pitch"]] < 2:
            continue
        error = tuple(
            fall_error(recordings[i], references[i], state[name][i], capture["pitch"])
            for name in ("factory", "table_other")
        )
        # The top keys sink into the recording's noise before a second is out.
        errors[i] = error if all(np.isfinite(error)) else None
        note = SimpleNamespace(
            capture=capture, recording=recordings[i], reference=references[i]
        )
        candidates = {
            name: state[name][i] for name in ("factory", "table_other", "table_self")
        }
        row = measure(note, candidates)
        row["stages"] = stage_errors(references[i], capture["pitch"], candidates)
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
        "stages": stage_summary(rows),
        "rows": rows,
    }
    regions = {"bass": (21, 47), "middle": (48, 76), "treble": (77, 108)}
    for name, (low, high) in regions.items():
        subset = [r for r in rows if low <= r["pitch"] <= high]
        if subset:
            report[name] = summarize(subset)
            report[f"{name}_stages"] = stage_summary(subset)
    report["tables"] = {
        f"{c['pitch']}_{c['dynamic']}": {
            "gain": state["tables"][i][0].round(2).tolist(),
            "loss": state["tables"][i][1].round(2).tolist(),
            "bridge": state["tables"][i][2].round(2).tolist(),
            "after": state["tables"][i][3].round(2).tolist(),
        }
        for i, c in enumerate(captures)
    }
    report["falls"] = {
        f"{c['pitch']}_{c['dynamic']}": [round(e, 2) for e in errors[i]]
        for i, c in enumerate(captures)
        if errors[i] is not None
    }
    args.output.write_text(json.dumps(report, indent=1), encoding="utf-8")
    judged = [e for e in errors if e is not None]
    print(
        "fall error rms, factory / table_other:",
        *(round(float(np.sqrt(np.mean(np.square(c)))), 2) for c in zip(*judged)),
        flush=True,
    )
    if args.write_table:
        renderer = Renderer(args.worker.resolve())
        try:
            keys = level(renderer, shipped(captures, state["tables"]))
        finally:
            renderer.close()
        args.write_table.write_text(rust_table(keys), encoding="utf-8")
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
        stages = report["stages" if scope == "all" else f"{scope}_stages"]
        for name, (first, later) in stages.items():
            print(
                f"  {name:12s} stages rms: first second {first:5.2f} dB, two after {later:5.2f} dB"
            )


if __name__ == "__main__":
    main()
