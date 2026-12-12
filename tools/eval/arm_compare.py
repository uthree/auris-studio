#!/usr/bin/env python3
# /// script
# requires-python = ">=3.11"
# dependencies = []
# ///
"""Whether an arm of a composing trial differs from its control, direction by direction.

    uv run tools/eval/arm_compare.py takes.json second_half_entry_share --control control

`takes.json` is a list of `{"direction", "arm", "measures"}`, one a composed take. The statistic
is the mean over directions of the arm's mean less the control's, so a direction that suits the
measure counts no more than another. It is set against every way of exchanging the two arms'
takes within a direction: takes of different directions are never exchanged, since they differ
whatever the arm does. Several arms are held to their level together by Holm's rule.
"""

from __future__ import annotations

import argparse
import json
import statistics
import sys
from itertools import combinations, product
from pathlib import Path


def by_direction(
    takes: list[dict], arm: str, control: str, measure: str
) -> list[tuple]:
    """Each direction's values as `(control, arm)`, where both have one or more."""
    pairs = []
    for direction in sorted({take["direction"] for take in takes}):
        values = {
            name: [
                take["measures"][measure]
                for take in takes
                if take["direction"] == direction
                and take["arm"] == name
                and take["measures"].get(measure) is not None
            ]
            for name in (control, arm)
        }
        if values[control] and values[arm]:
            pairs.append((values[control], values[arm]))
    return pairs


def difference(pairs: list[tuple]) -> float:
    return statistics.mean(statistics.mean(b) - statistics.mean(a) for a, b in pairs)


def exact_p(pairs: list[tuple]) -> tuple[float, float]:
    """The difference, and the share of exchanges giving one as large or larger."""
    seen = difference(pairs)
    per_direction = []
    for control, arm in pairs:
        pool = control + arm
        options = []
        for chosen in combinations(range(len(pool)), len(arm)):
            picked = [pool[i] for i in chosen]
            rest = [pool[i] for i in range(len(pool)) if i not in chosen]
            options.append(statistics.mean(picked) - statistics.mean(rest))
        per_direction.append(options)
    total = [sum(x) / len(pairs) for x in product(*per_direction)]
    return seen, sum(value >= seen - 1e-12 for value in total) / len(total)


def holm(values: dict[str, float], level: float = 0.05) -> dict[str, bool]:
    """Which of several p-values stand at `level` together."""
    stands, open_ = {}, True
    for rank, (name, p) in enumerate(sorted(values.items(), key=lambda item: item[1])):
        open_ = open_ and p <= level / (len(values) - rank)
        stands[name] = open_
    return stands


def compare(takes: list[dict], measure: str, control: str) -> dict:
    arms = sorted({take["arm"] for take in takes} - {control})
    rows = {}
    for arm in arms:
        pairs = by_direction(takes, arm, control, measure)
        if pairs:
            seen, p = exact_p(pairs)
            rows[arm] = {"difference": seen, "p": p, "directions": len(pairs)}
    for arm, stands in holm({arm: row["p"] for arm, row in rows.items()}).items():
        rows[arm]["stands"] = stands
    return rows


def main() -> None:
    sys.stdout.reconfigure(encoding="utf-8")
    parser = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    parser.add_argument("takes", type=Path)
    parser.add_argument("measure")
    parser.add_argument("--control", default="control")
    args = parser.parse_args()
    takes = json.loads(args.takes.read_text(encoding="utf-8"))
    for arm, row in compare(takes, args.measure, args.control).items():
        print(
            f"{arm:<12} {row['difference']:+.3f}  p {row['p']:.4f}"
            f"  {row['directions']} directions  {'stands' if row['stands'] else 'does not stand'}"
        )


if __name__ == "__main__":
    main()
