# /// script
# requires-python = ">=3.10"
# dependencies = []
# ///
"""Which scorer axes notice which known damage, by a rule fixed before scoring.

    uv run tools/eval/evaluator_qualification.py --manifest manifest.json \
        --scores songeval.json audiobox.json sae.json --json verdict.json

`known_damage.py` makes copies of a song that are worse by construction. This reads the reports
`songeval.py`, `audiobox.py` and `song_aesthetics.py` wrote for a base and its copies, and counts
for every axis and every damage how often the base scored strictly higher. The rule and the
axes come from `references/evaluator-qualification-v1.json`: enough pairs, four wins in five,
and a one-sided exact binomial test against one half.

The manifest is the one the scorers read. Each row names its base in `theme`, its damage in
`condition` (`base` for the base itself) and whether the song is sung in `vocal`. A report is
matched to its scorer by its axes.

A pass says the axis notices that damage at that size on those songs. It does not say the axis
can rank two finished songs, and it is not a measure of how much worse the copy is.
"""

from __future__ import annotations

import argparse
import json
import statistics
from math import comb
from pathlib import Path

CRITERIA = Path(__file__).parent / "references" / "evaluator-qualification-v1.json"
SUBSETS = ("vocal", "instrumental", "all")
MINIMUM_SHARE = 0.8
MAXIMUM_P = 0.05


def tail(successes: int, trials: int) -> float:
    """The chance of `successes` or more in `trials` fair coin flips."""
    return sum(comb(trials, k) for k in range(successes, trials + 1)) / 2**trials


def verdict(wins: int, losses: int, pairs: int, minimum: int) -> str:
    """`pass`, `reversed`, `no` or `few` for one axis under one damage."""
    if pairs < minimum:
        return "few"
    for count, name in ((wins, "pass"), (losses, "reversed")):
        if count / pairs >= MINIMUM_SHARE and tail(count, pairs) <= MAXIMUM_P:
            return name
    return "no"


def scorer_of(report: dict, criteria: dict) -> str:
    """The scorer a report belongs to, recognised by the axes its rows carry."""
    axes = set(next(row["scores"] for row in report["rows"] if row.get("scores")))
    for name, wanted in criteria["scorers"].items():
        if isinstance(wanted, list) and set(wanted) <= axes:
            return name
    raise ValueError(f"no scorer in the criteria has the axes {sorted(axes)}")


def differences(manifest: list[dict], rows: list[dict]) -> dict:
    """Base minus copy for every axis, keyed by damage and then by base."""
    scores = {row["id"]: row["scores"] for row in rows if row.get("status") == "scored"}
    bases = {row["theme"]: row["id"] for row in manifest if row["condition"] == "base"}
    result: dict = {}
    for row in manifest:
        base = scores.get(bases.get(row["theme"]))
        copy = scores.get(row["id"])
        if row["condition"] == "base" or base is None or copy is None:
            continue
        result.setdefault(row["condition"], {})[row["theme"]] = {
            axis: base[axis] - copy[axis] for axis in base if axis in copy
        }
    return result


def judge(criteria: dict, manifest: list[dict], reports: list[dict]) -> dict:
    """Every axis's count and verdict under every damage, for each subset of the bases."""
    vocal = {row["theme"]: bool(row.get("vocal")) for row in manifest}
    members = {
        "vocal": {base for base, sung in vocal.items() if sung},
        "instrumental": {base for base, sung in vocal.items() if not sung},
        "all": set(vocal),
    }
    minimum = criteria["rule"]["minimum_pairs"]
    undirected = criteria["scorers"].get("reported_without_a_direction", {})
    cells = []
    for report in reports:
        scorer = scorer_of(report, criteria)
        by_damage = differences(manifest, report["rows"])
        axes = [*criteria["scorers"][scorer], *undirected.get(scorer, [])]
        for subset in SUBSETS:
            neutral = by_damage.get("transposed_up", {})
            for damage, by_base in sorted(by_damage.items()):
                for axis in axes:
                    values = [
                        by_base[base][axis]
                        for base in sorted(by_base)
                        if base in members[subset]
                    ]
                    scale = [
                        abs(neutral[base][axis])
                        for base in neutral
                        if base in members[subset]
                    ]
                    wins = sum(value > 0 for value in values)
                    losses = sum(value < 0 for value in values)
                    counted = not (
                        axis in undirected.get(scorer, [])
                        or (scorer == "sae" and subset != "vocal")
                    )
                    median = statistics.median(values) if values else None
                    noise = statistics.median(scale) if scale else None
                    cells.append(
                        {
                            "scorer": scorer,
                            "axis": axis,
                            "damage": damage,
                            "subset": subset,
                            "pairs": len(values),
                            "wins": wins,
                            "losses": losses,
                            "p": round(tail(wins, len(values)), 4) if values else None,
                            "median_difference": median,
                            "neutral_median_absolute": noise,
                            "multiple_of_neutral": (
                                round(median / noise, 2) if values and noise else None
                            ),
                            "verdict": (
                                verdict(wins, losses, len(values), minimum)
                                if counted
                                else "not counted"
                            ),
                        }
                    )
    return {
        "schema_version": 1,
        "criteria": criteria["name"],
        "bases": {subset: len(members[subset]) for subset in SUBSETS},
        "cells": cells,
    }


MARKS = {"pass": "+", "reversed": "!", "no": " ", "few": "?", "not counted": "~"}


def table(result: dict, scorer: str, subset: str) -> str:
    """One scorer's wins over pairs for a subset: damages down, axes across."""
    cells = [
        c for c in result["cells"] if c["scorer"] == scorer and c["subset"] == subset
    ]
    axes = list(dict.fromkeys(cell["axis"] for cell in cells))
    damages = list(dict.fromkeys(cell["damage"] for cell in cells))
    lines = [
        f"{scorer}, {subset}",
        "  " + " " * 20 + "".join(f"{axis:>14}" for axis in axes),
    ]
    for damage in damages:
        row = f"  {damage:<20}"
        for axis in axes:
            cell = next(c for c in cells if c["damage"] == damage and c["axis"] == axis)
            text = f"{cell['wins']}/{cell['pairs']}{MARKS[cell['verdict']]}"
            row += f"{text:>14}"
        lines.append(row)
    return "\n".join(lines)


def main() -> None:
    parser = argparse.ArgumentParser(description=__doc__.split("\n")[0])
    parser.add_argument("--manifest", type=Path, required=True)
    parser.add_argument("--scores", type=Path, nargs="+", required=True)
    parser.add_argument("--criteria", type=Path, default=CRITERIA)
    parser.add_argument("--json", type=Path, help="write every cell here")
    args = parser.parse_args()
    criteria = json.loads(args.criteria.read_text(encoding="utf-8"))
    manifest = json.loads(args.manifest.read_text(encoding="utf-8"))
    reports = [json.loads(path.read_text(encoding="utf-8")) for path in args.scores]
    result = judge(criteria, manifest, reports)
    if args.json:
        args.json.write_text(
            json.dumps(result, ensure_ascii=False, indent=1), encoding="utf-8"
        )
    print("wins/pairs; + pass, ! reversed, ? too few pairs, ~ not counted")
    for scorer in dict.fromkeys(cell["scorer"] for cell in result["cells"]):
        for subset in SUBSETS:
            print()
            print(table(result, scorer, subset))


if __name__ == "__main__":
    main()
