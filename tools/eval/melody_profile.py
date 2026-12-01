# /// script
# requires-python = ">=3.10"
# dependencies = []
# ///
"""Which measurable habits tell a set of songs' melodies from a corpus's, feature by feature.

    uv run tools/eval/melody_profile.py corpus corpus/ --out corpus-profile.json
    uv run tools/eval/melody_profile.py songs runs/ --out songs-profile.json
    uv run tools/eval/melody_profile.py compare corpus-profile.json songs-profile.json

`corpus` reads the sung part of every MIDI file in a folder, as `melody_corpus.py lines` does;
`songs` reads the first singer track (or `--track`) of saved `.auris` projects. Both lay the
part's notes on the timeline, take the top note of each onset and cut lines by one rule — a
rest of a beat or more, and a line over four bars again at its longest rest — so a figure means
the same thing on both sides. Lyric annotations and clip boundaries, which `melody_form.py` also
cuts at, are ignored here because a MIDI file has neither.

Each song gets one value for each feature: where its lines enter the bar, how its onsets sit on
the beat, how long its notes and lines are, how its pitch moves, and how much it repeats itself.
`compare` prints, for every feature, the two groups' medians, the corpus's 5th to 95th
percentile, and the chance that a song drawn from the second group has a higher value than one
drawn from the corpus (0.5 means the groups cannot be told apart by it), with a two-sided
Mann-Whitney test.

A feature that separates the groups is a difference, not a fault. The corpus is one repertoire
in one notation, a tempo changes what a beat holds, and a language changes how many notes a line
needs: read a separation as a place to look, and never as a target.
"""

from __future__ import annotations

import argparse
import json
import math
import statistics
from collections import Counter
from itertools import pairwise
from pathlib import Path

from melody_corpus import corpus_files, is_voice, midi_part
from melody_form import (
    Line,
    Meter,
    active_clips,
    clip_notes,
    contour_type,
    cut_lines,
    entry_kind,
    onset_profile,
    pick_foreground,
    predictability,
    project_paths,
    top_line,
)

MINIMUM_LINES = 8
SCHEMA_VERSION = 1


def share(count: int, total: int) -> float | None:
    return count / total if total else None


def median(values: list[float]) -> float | None:
    return statistics.median(values) if values else None


def entropy(counts: Counter) -> float | None:
    total = sum(counts.values())
    if not total:
        return None
    return -sum(c / total * math.log2(c / total) for c in counts.values())


def bar_rhythms(notes: list[dict], meter: Meter) -> dict[int, tuple]:
    """Each sounding bar's onsets from its own bar line, keyed by the bar's start."""
    bars: dict[int, list[int]] = {}
    for note in notes:
        start = meter.bar_start(note["at"])
        bars.setdefault(start, []).append(note["at"] - start)
    return {start: tuple(sorted(onsets)) for start, onsets in bars.items()}


def recurrence(notes: list[dict], meter: Meter) -> dict:
    """How much of a melody's bars come back, at any distance, whatever the song's sections.

    A bar of two notes or more has been seen before when an earlier bar holds the same onsets
    (its rhythm) or the same onsets and intervals (its melody, in any key). The lag share is the
    largest share of bars, over distances of one to thirty-two bars, that hold the rhythm of the
    bar that far back.
    """
    bars: dict[int, list[dict]] = {}
    for note in notes:
        bars.setdefault(meter.bar_start(note["at"]), []).append(note)
    starts = sorted(bars)
    rhythm = {s: tuple(n["at"] - s for n in bars[s]) for s in starts}
    tune = {
        s: (rhythm[s], tuple(b["pitch"] - a["pitch"] for a, b in pairwise(bars[s])))
        for s in starts
    }
    counted = [s for s in starts if len(bars[s]) >= 2]
    seen_rhythm: set = set()
    seen_tune: set = set()
    again_rhythm = again_tune = 0
    for s in counted:
        again_rhythm += rhythm[s] in seen_rhythm
        again_tune += tune[s] in seen_tune
        seen_rhythm.add(rhythm[s])
        seen_tune.add(tune[s])
    shares = []
    for lag in range(1, 33):
        pairs = [
            rhythm[s] == rhythm[s - lag * meter.bar_length(s)]
            for s in starts
            if s - lag * meter.bar_length(s) in rhythm
        ]
        if len(pairs) >= 8:
            shares.append(sum(pairs) / len(pairs))
    return {
        "bar_rhythm_seen_before_share": share(again_rhythm, len(counted)),
        "bar_melody_seen_before_share": share(again_tune, len(counted)),
        "best_rhythm_lag_share": max(shares) if shares else None,
    }


def features(notes: list[dict], meter: Meter) -> dict | None:
    """One melody's features, or None when it has too few lines to say anything."""
    top = top_line(notes)
    cut = cut_lines(top, [], meter)
    if len(cut) < MINIMUM_LINES:
        return None
    lines = [Line(start=line[0]["at"], notes=line) for line in cut]
    count = len(top)
    entries = [entry_kind(line, meter) for line in lines]
    beats = Counter(round(position, 3) for position, _ in entries)
    profiles = [onset_profile(line, meter) for line in lines]
    positions = Counter()
    for profile in profiles:
        positions.update(profile["positions"])
    spacings = Counter(b["at"] - a["at"] for line in cut for a, b in pairwise(line))
    intervals = [b["pitch"] - a["pitch"] for line in cut for a, b in pairwise(line)]
    after_leap = [
        (first > 0) == (second > 0)
        for line in cut
        for first, second in pairwise(
            b["pitch"] - a["pitch"] for a, b in pairwise(line)
        )
        if abs(first) >= 5 and second != 0
    ]
    beat = [meter.beat_length(note["at"]) for note in top]
    rests = [
        (b[0]["at"] - (a[-1]["at"] + a[-1]["length"])) / meter.beat_length(b[0]["at"])
        for a, b in pairwise(cut)
    ]
    rhythms = Counter(tuple(n["at"] - line[0]["at"] for n in line) for line in cut)
    exact = Counter(
        (tuple(n["at"] - line[0]["at"] for n in line), tuple(n["pitch"] for n in line))
        for line in cut
    )
    bars = bar_rhythms(top, meter)
    starts = sorted(bars)
    bar_counts = Counter(bars.values())
    four_back = [
        bars[start] == bars[start - 4 * meter.bar_length(start)]
        for start in starts
        if start - 4 * meter.bar_length(start) in bars
    ]
    bits = [value for value in predictability(lines) if value is not None]
    contours = Counter(contour_type([n["pitch"] for n in line]) for line in cut)
    pitches = [note["pitch"] for note in top]
    return {
        "lines": len(cut),
        "notes_per_line": median([len(line) for line in cut]),
        "bars_per_line": median(
            [
                (line[-1]["at"] + line[-1]["length"] - line[0]["at"])
                / meter.bar_length(line[0]["at"])
                for line in cut
            ]
        ),
        "rest_between_lines_beats": median(rests),
        "commonest_entry_share": max(beats.values()) / len(cut),
        "downbeat_entry_share": sum(kind == "downbeat" for _, kind in entries)
        / len(cut),
        "pickup_entry_share": sum(kind == "pickup" for _, kind in entries) / len(cut),
        "second_half_entry_share": sum(
            (line[0]["at"] - meter.bar_start(line[0]["at"])) * 2
            >= meter.bar_length(line[0]["at"])
            for line in cut
        )
        / len(cut),
        "commonest_spacing_share": share(
            max(spacings.values(), default=0), sum(spacings.values())
        ),
        "spacing_entropy_bits": entropy(spacings),
        "on_the_beat_share": positions["beat"] / count,
        "off_beat_eighth_share": positions["half"] / count,
        "sixteenth_or_finer_share": (positions["quarter"] + positions["other"]) / count,
        "syncopated_share": sum(p["syncopated"] for p in profiles) / count,
        "anticipated_share": sum(p["anticipations"] for p in profiles) / count,
        "notes_of_a_beat_or_more_share": sum(
            note["length"] >= length for note, length in zip(top, beat)
        )
        / count,
        "line_final_note_beats": median(
            [line[-1]["length"] / meter.beat_length(line[-1]["at"]) for line in cut]
        ),
        "repeated_pitch_share": share(sum(i == 0 for i in intervals), len(intervals)),
        "step_share": share(sum(1 <= abs(i) <= 2 for i in intervals), len(intervals)),
        "leap_share": share(sum(abs(i) >= 5 for i in intervals), len(intervals)),
        "mean_interval_semitones": (
            sum(abs(i) for i in intervals) / len(intervals) if intervals else None
        ),
        "leap_continues_share": share(sum(after_leap), len(after_leap)),
        "range_semitones": max(pitches) - min(pitches),
        "line_range_semitones": median(
            [
                max(n["pitch"] for n in line) - min(n["pitch"] for n in line)
                for line in cut
            ]
        ),
        "contour_entropy_bits": entropy(contours),
        "distinct_line_rhythm_share": len(rhythms) / len(cut),
        "exactly_repeated_line_share": sum(c for c in exact.values() if c > 1)
        / len(cut),
        "commonest_bar_rhythm_share": max(bar_counts.values()) / len(bars),
        "distinct_bar_rhythm_share": len(bar_counts) / len(bars),
        "same_rhythm_four_bars_back_share": share(sum(four_back), len(four_back)),
        "self_information_bits": median(bits),
        **recurrence(top, meter),
    }


def project_notes(project: dict, track: dict) -> list[dict]:
    return [
        {"at": note["at"], "length": note["length"], "pitch": note["pitch"]}
        for clip in active_clips(track)
        for note in clip_notes(clip)
    ]


def corpus_command(args: argparse.Namespace) -> None:
    songs = []
    for path in corpus_files(args.folders):
        if path.suffix.lower() not in (".mid", ".midi"):
            continue
        part = midi_part(path)
        if part is None or not (args.any_part or is_voice(part[0])):
            continue
        measured = features(part[1], Meter({"signatures": {"points": part[2]}}))
        if measured is not None:
            songs.append({"name": path.stem, "features": measured})
    write(args, songs)


def songs_command(args: argparse.Namespace) -> None:
    songs = []
    for path in project_paths(args.songs):
        project = json.loads(path.read_text(encoding="utf-8"))
        track = pick_foreground(project, args.track)
        if track is None:
            continue
        measured = features(project_notes(project, track), Meter(project))
        if measured is not None:
            songs.append({"name": str(path), "features": measured})
    write(args, songs)


def write(args: argparse.Namespace, songs: list[dict]) -> None:
    report = {
        "schema_version": SCHEMA_VERSION,
        "minimum_lines": MINIMUM_LINES,
        "songs": songs,
    }
    args.out.write_text(
        json.dumps(report, ensure_ascii=False, indent=1), encoding="utf-8"
    )
    print(f"{len(songs)} songs with {MINIMUM_LINES} lines or more -> {args.out}")


def percentile(ordered: list[float], percent: float) -> float:
    return ordered[min(len(ordered) - 1, int(len(ordered) * percent / 100))]


def separation(reference: list[float], others: list[float]) -> tuple[float, float]:
    """The chance a value of `others` exceeds one of `reference`, and a two-sided p for it.

    Ties count half. The p is the Mann-Whitney normal approximation with a tie correction.
    """
    pooled = sorted(
        [(value, 0) for value in reference] + [(value, 1) for value in others]
    )
    ranks = [0.0] * len(pooled)
    ties = 0.0
    index = 0
    while index < len(pooled):
        end = index
        while end < len(pooled) and pooled[end][0] == pooled[index][0]:
            end += 1
        for position in range(index, end):
            ranks[position] = (index + end + 1) / 2
        ties += (end - index) ** 3 - (end - index)
        index = end
    n, m = len(reference), len(others)
    rank_sum = sum(rank for rank, (_, group) in zip(ranks, pooled) if group == 1)
    u = rank_sum - m * (m + 1) / 2
    total = n + m
    variance = n * m / 12 * (total + 1 - ties / (total * (total - 1)))
    if variance <= 0:
        return 0.5, 1.0
    z = (u - n * m / 2) / math.sqrt(variance)
    return u / (n * m), math.erfc(abs(z) / math.sqrt(2))


def compare(reference: list[dict], others: list[dict]) -> list[dict]:
    """Every feature's medians and separation, the features that separate most first."""
    rows = []
    for name in reference[0]["features"]:
        a = sorted(
            s["features"][name] for s in reference if s["features"][name] is not None
        )
        b = sorted(
            s["features"][name] for s in others if s["features"][name] is not None
        )
        if len(a) < 2 or len(b) < 2:
            continue
        chance, p = separation(a, b)
        low, high = percentile(a, 5), percentile(a, 95)
        rows.append(
            {
                "feature": name,
                "reference_median": statistics.median(a),
                "reference_5th": low,
                "reference_95th": high,
                "median": statistics.median(b),
                "outside_5th_to_95th_share": sum(v < low or v > high for v in b)
                / len(b),
                "chance_higher": chance,
                "p": p,
            }
        )
    return sorted(rows, key=lambda row: -abs(row["chance_higher"] - 0.5))


def compare_command(args: argparse.Namespace) -> None:
    reference = json.loads(args.reference.read_text(encoding="utf-8"))["songs"]
    others = json.loads(args.songs.read_text(encoding="utf-8"))["songs"]
    rows = compare(reference, others)
    if args.json:
        args.json.write_text(
            json.dumps(rows, ensure_ascii=False, indent=1), encoding="utf-8"
        )
    print(
        f"{len(reference)} reference songs, {len(others)} songs; {len(rows)} features"
    )
    print(
        f"{'feature':<34}{'ref':>8}{'5th':>8}{'95th':>8}{'songs':>8}{'outside':>9}{'P>':>7}{'p':>9}"
    )
    for row in rows:
        print(
            f"{row['feature']:<34}{row['reference_median']:>8.2f}{row['reference_5th']:>8.2f}"
            f"{row['reference_95th']:>8.2f}{row['median']:>8.2f}"
            f"{row['outside_5th_to_95th_share']:>9.0%}{row['chance_higher']:>7.2f}{row['p']:>9.1e}"
        )


def main() -> None:
    parser = argparse.ArgumentParser(description=__doc__.split("\n")[0])
    commands = parser.add_subparsers(dest="command", required=True)
    corpus = commands.add_parser("corpus", help="profile the sung parts of MIDI files")
    corpus.add_argument("folders", nargs="+", type=Path)
    corpus.add_argument("--out", type=Path, required=True)
    corpus.add_argument(
        "--any-part", action="store_true", help="count unnamed first parts too"
    )
    corpus.set_defaults(run=corpus_command)
    songs = commands.add_parser("songs", help="profile saved .auris projects")
    songs.add_argument("songs", nargs="+", type=Path)
    songs.add_argument("--out", type=Path, required=True)
    songs.add_argument("--track", default=None)
    songs.set_defaults(run=songs_command)
    comparing = commands.add_parser(
        "compare", help="compare two profiles feature by feature"
    )
    comparing.add_argument("reference", type=Path)
    comparing.add_argument("songs", type=Path)
    comparing.add_argument("--json", type=Path)
    comparing.set_defaults(run=compare_command)
    args = parser.parse_args()
    args.run(args)


if __name__ == "__main__":
    main()
