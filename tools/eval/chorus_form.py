#!/usr/bin/env python3
# /// script
# requires-python = ">=3.10"
# dependencies = []
# ///
"""Where a song's choruses bring their hook back, and how its verses and choruses move.

    uv run tools/eval/chorus_form.py song.auris [more.auris ...]

The foreground's lines are cut as `melody_profile.py` cuts them (the top note of each onset, a
rest of a beat or more ends a line) and each line is given the section most of its notes start
in. A line's *head* is its first five notes as onsets from the line's start and the intervals
between them, so a head sung again in another key, or to a different tail, is the same head.

Per song:

* `chorus_head_return_share`: of the choruses with three lines or more, the share in which some
  line's head comes back later in the same chorus.
* `chorus_bookend_share`: of the same choruses, the share whose first line's head comes back on
  its third or its last line, the two places a returning hook is usually set.
* `chorus_peak_late_share`: of the same choruses, the share whose highest note is first reached
  in the second half of its lines.
* `verse_minus_chorus_step_share`: the verses' share of steps (one or two semitones) less the
  choruses'.
* `chorus_minus_verse_long_share`: the choruses' share of notes a beat long or longer less the
  verses'.
* `chorus_minus_verse_leap_share`: the choruses' share of leaps (five semitones or more) less
  the verses'.

A value is None when the song has no section the measure needs. These describe a form; they are
not a score of it, and a song may set its hook another way on purpose.
"""

from __future__ import annotations

import json
import sys
from itertools import pairwise
from pathlib import Path

from melody_form import (
    Line,
    Meter,
    cut_lines,
    is_chorus,
    is_verse,
    pick_foreground,
    section_of,
    top_line,
)
from melody_profile import project_notes

HEAD_NOTES = 5
MINIMUM_CHORUS_LINES = 3


def head(line: list[dict]) -> tuple:
    notes = line[:HEAD_NOTES]
    return (
        tuple(n["at"] - notes[0]["at"] for n in notes),
        tuple(b["pitch"] - a["pitch"] for a, b in pairwise(notes)),
    )


def sections_in_order(project: dict, meter: Meter, notes: list[dict]):
    """Each section occurrence's label and its lines, in time order."""
    points = project.get("sections", {}).get("points") or []
    cut = cut_lines(top_line(notes), [], meter)
    groups: list[tuple[str | None, list[list[dict]]]] = []
    for line in cut:
        label = section_of(points, Line(start=line[0]["at"], notes=line))
        if groups and groups[-1][0] == label:
            groups[-1][1].append(line)
        else:
            groups.append((label, [line]))
    return groups


def shares(lines: list[list[dict]], meter: Meter) -> dict | None:
    intervals = [b["pitch"] - a["pitch"] for line in lines for a, b in pairwise(line)]
    notes = [n for line in lines for n in line]
    if not intervals:
        return None
    return {
        "step": sum(1 <= abs(i) <= 2 for i in intervals) / len(intervals),
        "leap": sum(abs(i) >= 5 for i in intervals) / len(intervals),
        "long": sum(n["length"] >= meter.beat_length(n["at"]) for n in notes)
        / len(notes),
    }


def mean(values: list[float]) -> float | None:
    return sum(values) / len(values) if values else None


def measure(project: dict, wanted: str | None = None) -> dict:
    track = pick_foreground(project, wanted)
    empty = dict.fromkeys(
        [
            "chorus_head_return_share",
            "chorus_bookend_share",
            "chorus_peak_late_share",
            "verse_minus_chorus_step_share",
            "chorus_minus_verse_long_share",
            "chorus_minus_verse_leap_share",
        ]
    )
    if track is None:
        return {**empty, "choruses": 0}
    meter = Meter(project)
    groups = sections_in_order(project, meter, project_notes(project, track))
    returns, bookends, late = [], [], []
    for label, lines in groups:
        if not is_chorus(label) or len(lines) < MINIMUM_CHORUS_LINES:
            continue
        heads = [head(line) for line in lines]
        returns.append(any(h in heads[i + 1 :] for i, h in enumerate(heads)))
        bookends.append(heads[0] in (heads[2], heads[-1]))
        top = max(n["pitch"] for line in lines for n in line)
        first = next(
            i for i, line in enumerate(lines) if any(n["pitch"] == top for n in line)
        )
        late.append(first * 2 >= len(lines))
    verse = shares([l for label, ls in groups if is_verse(label) for l in ls], meter)
    chorus = shares([l for label, ls in groups if is_chorus(label) for l in ls], meter)
    both = verse is not None and chorus is not None
    return {
        "choruses": len(returns),
        "chorus_head_return_share": mean(returns),
        "chorus_bookend_share": mean(bookends),
        "chorus_peak_late_share": mean(late),
        "verse_minus_chorus_step_share": verse["step"] - chorus["step"]
        if both
        else None,
        "chorus_minus_verse_long_share": chorus["long"] - verse["long"]
        if both
        else None,
        "chorus_minus_verse_leap_share": chorus["leap"] - verse["leap"]
        if both
        else None,
    }


def main() -> None:
    for path in sys.argv[1:]:
        project = json.loads(Path(path).read_text(encoding="utf-8"))
        print(json.dumps({"song": path, **measure(project)}, ensure_ascii=False))


if __name__ == "__main__":
    main()
