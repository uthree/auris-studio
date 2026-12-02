#!/usr/bin/env python3
# /// script
# requires-python = ">=3.10"
# dependencies = []
# ///
"""Rhythm cells paired across bars, a chorus's anchor pitch, and where octave leaps land.

    uv run tools/eval/section_cells.py song.auris [more.auris ...]

Read on the foreground's top line (the top note of each onset), with each bar given the section
it starts in and counted from that section's first bar.

* `paired_bar_rhythm_share`: of the bars in first or second place of a four-bar group inside a
  section, holding two notes or more, the share whose onsets from the bar line come back exactly
  two bars later in the same section, as bar 1 returns in bar 3 and bar 2 in bar 4.
* `chorus_anchor_share`: of the choruses four bars long or more, the share in which one pitch
  sounds on a strong beat (beat 1 or the bar's middle) in three quarters or more of its two-bar
  windows.
* `chorus_run_share`: the share of a chorus's intervals that lie in a run of three steps or more
  (one or two semitones) in one direction.
* `octave_leaps`: leaps of an octave or more between neighbouring notes of a line, either way.
* `octave_leap_to_one_or_five_share`: of the rising ones, the share landing on the key's tonic or
  its fifth.
* `octave_leap_falls_after_share`: of the rising ones followed by another note in the line, the
  share followed by a fall.

`paired_bar_rhythm_share` has a counterpart on any melody without sections (`lag_two_share`,
the same comparison for every bar), which is what a corpus can be read with.
"""

from __future__ import annotations

import json
import sys
from itertools import pairwise
from pathlib import Path

from melody_form import (
    Meter,
    cut_lines,
    is_chorus,
    parse_key,
    pick_foreground,
    top_line,
    value_at,
)
from melody_profile import project_notes

MINIMUM_CHORUS_BARS = 4
ANCHOR_SHARE = 0.75


def bars_of(notes: list[dict], meter: Meter) -> dict[int, list[dict]]:
    bars: dict[int, list[dict]] = {}
    for note in notes:
        bars.setdefault(meter.bar_start(note["at"]), []).append(note)
    return bars


def rhythm(bar: int, notes: list[dict]) -> tuple:
    return tuple(n["at"] - bar for n in notes)


def lag_two_share(notes: list[dict], meter: Meter) -> float | None:
    """Every bar's rhythm against the bar two before it, wherever it falls."""
    bars = bars_of(top_line(notes), meter)
    pairs = []
    for start, held in bars.items():
        before = start - 2 * meter.bar_length(start)
        if len(held) >= 2 and before in bars:
            pairs.append(rhythm(start, held) == rhythm(before, bars[before]))
    return sum(pairs) / len(pairs) if pairs else None


def section_bars(project: dict, meter: Meter, bars: dict[int, list[dict]]):
    """Each sounding bar's section label, the section's start, and the bar's index in it."""
    points = sorted(
        project.get("sections", {}).get("points") or [], key=lambda p: p["tick"]
    )
    placed = {}
    for start in bars:
        current = None
        for point in points:
            if point["tick"] <= start:
                current = point
        if current is None:
            continue
        index = round((start - current["tick"]) / meter.bar_length(start))
        placed[start] = (current["label"], current["tick"], index)
    return placed


def measure(project: dict, wanted: str | None = None) -> dict:
    out = dict.fromkeys(
        [
            "paired_bar_rhythm_share",
            "lag_two_share",
            "chorus_anchor_share",
            "chorus_run_share",
            "octave_leap_to_one_or_five_share",
            "octave_leap_falls_after_share",
        ]
    )
    out["octave_leaps"] = 0
    track = pick_foreground(project, wanted)
    if track is None:
        return out
    meter = Meter(project)
    notes = project_notes(project, track)
    top = top_line(notes)
    bars = bars_of(top, meter)
    placed = section_bars(project, meter, bars)
    out["lag_two_share"] = lag_two_share(notes, meter)

    pairs = []
    for start, held in bars.items():
        if start not in placed or len(held) < 2:
            continue
        label, origin, index = placed[start]
        if index % 4 > 1:
            continue
        later = start + 2 * meter.bar_length(start)
        if later in placed and placed[later][1] == origin and later in bars:
            pairs.append(rhythm(start, held) == rhythm(later, bars[later]))
    out["paired_bar_rhythm_share"] = sum(pairs) / len(pairs) if pairs else None

    choruses: dict[int, list[int]] = {}
    for start, (label, origin, _) in placed.items():
        if is_chorus(label):
            choruses.setdefault(origin, []).append(start)
    anchors, run_intervals, all_intervals = [], 0, 0
    for origin, starts in choruses.items():
        starts.sort()
        if len(starts) < MINIMUM_CHORUS_BARS:
            continue
        windows: dict[int, set[int]] = {}
        for start in starts:
            index = placed[start][2]
            half = meter.bar_length(start) // 2
            strong = {n["pitch"] for n in bars[start] if (n["at"] - start) % half == 0}
            windows.setdefault(index // 2, set()).update(strong)
        counts: dict[int, int] = {}
        for pitches in windows.values():
            for pitch in pitches:
                counts[pitch] = counts.get(pitch, 0) + 1
        best = max(counts.values(), default=0)
        anchors.append(best >= ANCHOR_SHARE * len(windows))
        chorus_notes = sorted(
            (n for s in starts for n in bars[s]), key=lambda n: n["at"]
        )
        steps = [b["pitch"] - a["pitch"] for a, b in pairwise(chorus_notes)]
        all_intervals += len(steps)
        run = 0
        direction = 0
        for i, step in enumerate(steps + [0]):
            moving = 1 if 1 <= step <= 2 else -1 if -2 <= step <= -1 else 0
            if moving and moving == direction:
                run += 1
            else:
                if run >= 3:
                    run_intervals += run
                run, direction = (1, moving) if moving else (0, 0)
    out["chorus_anchor_share"] = sum(anchors) / len(anchors) if anchors else None
    out["chorus_run_share"] = run_intervals / all_intervals if all_intervals else None

    keys = project.get("harmony", {}).get("keys", {}).get("points") or []
    rising, landed, fell, followed = 0, 0, 0, 0
    for line in cut_lines(top, [], meter):
        for i, (a, b) in enumerate(pairwise(line)):
            leap = b["pitch"] - a["pitch"]
            if abs(leap) < 12:
                continue
            out["octave_leaps"] += 1
            if leap < 0:
                continue
            rising += 1
            key = parse_key(value_at(keys, "key", b["at"]))
            if key and (b["pitch"] - key[0]) % 12 in (0, 7):
                landed += 1
            if i + 2 < len(line):
                followed += 1
                fell += line[i + 2]["pitch"] < b["pitch"]
    out["octave_leap_to_one_or_five_share"] = landed / rising if rising else None
    out["octave_leap_falls_after_share"] = fell / followed if followed else None
    return out


def main() -> None:
    for path in sys.argv[1:]:
        project = json.loads(Path(path).read_text(encoding="utf-8"))
        print(json.dumps({"song": path, **measure(project)}, ensure_ascii=False))


if __name__ == "__main__":
    main()
