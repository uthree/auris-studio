# /// script
# requires-python = ">=3.10"
# dependencies = []
# ///
"""How far a measure wanders between takes of one direction, and what that makes detectable.

    uv run tools/eval/take_variance.py takes.json --json variance.json
    uv run tools/eval/take_variance.py takes.json --effects effects.json

`takes.json` is a list of takes, each `{"group": "<direction>", "measures": {name: value}}`: the
same direction composed several times with nothing changed. For every measure this prints the
mean, the standard deviation within a group pooled over the groups, and the smallest difference
between two conditions of n takes each that a two-sided test at 0.05 would find four times in
five. `--effects` is a `{name: difference}` map of differences worth detecting, for which it
prints the takes a condition needs.

The spread of a handful of takes is itself loosely known. The report carries the 95% interval of
the pooled standard deviation, from the chi-square distribution on its degrees of freedom, and a
detectable difference scales with it.
"""

from __future__ import annotations

import argparse
import json
import math
from pathlib import Path

# Two-sided 0.05 and a power of 0.8: the sum of the two normal quantiles.
REACH = 1.959964 + 0.841621
SIZES = (2, 4, 8, 16)


def pooled(groups: dict[str, list[float]]) -> tuple[float, int] | None:
    """The within-group standard deviation pooled over `groups`, and its degrees of freedom."""
    squares, freedom = 0.0, 0
    for values in groups.values():
        if len(values) < 2:
            continue
        mean = sum(values) / len(values)
        squares += sum((value - mean) ** 2 for value in values)
        freedom += len(values) - 1
    if freedom == 0:
        return None
    return math.sqrt(squares / freedom), freedom


def chi_square_cdf(value: float, freedom: int) -> float:
    """The chi-square distribution function: the regularised lower incomplete gamma, by series."""
    if value <= 0:
        return 0.0
    shape, half = freedom / 2, value / 2
    term = total = 1.0 / shape
    for step in range(1, 2000):
        term *= half / (shape + step)
        total += term
        if term < total * 1e-15:
            break
    return min(
        1.0, total * math.exp(shape * math.log(half) - half - math.lgamma(shape))
    )


def chi_square_quantile(probability: float, freedom: int) -> float:
    """The value a chi-square variable stays under with `probability`, by bisection."""
    low, high = 0.0, max(10.0, 10.0 * freedom)
    for _ in range(200):
        middle = (low + high) / 2
        if chi_square_cdf(middle, freedom) < probability:
            low = middle
        else:
            high = middle
    return (low + high) / 2


def interval(spread: float, freedom: int) -> tuple[float, float]:
    """The 95% interval of a standard deviation estimated on `freedom` degrees of freedom."""
    return (
        spread * math.sqrt(freedom / chi_square_quantile(0.975, freedom)),
        spread * math.sqrt(freedom / chi_square_quantile(0.025, freedom)),
    )


def detectable(spread: float, takes: int) -> float:
    """The difference two conditions of `takes` each must have to be found four times in five."""
    return REACH * spread * math.sqrt(2 / takes)


def takes_needed(spread: float, difference: float) -> int | None:
    """The takes a condition needs before `difference` is detectable; None for no difference."""
    if difference == 0:
        return None
    return max(2, math.ceil(2 * (REACH * spread / abs(difference)) ** 2))


def analyse(takes: list[dict], effects: dict[str, float] | None = None) -> list[dict]:
    """One row a measure: its mean, pooled spread, group means and what is detectable."""
    names = list(dict.fromkeys(name for take in takes for name in take["measures"]))
    rows = []
    for name in names:
        groups: dict[str, list[float]] = {}
        for take in takes:
            value = take["measures"].get(name)
            if value is not None:
                groups.setdefault(take["group"], []).append(float(value))
        values = [value for group in groups.values() for value in group]
        found = pooled(groups)
        if not values or found is None:
            continue
        spread, freedom = found
        low, high = interval(spread, freedom)
        row = {
            "measure": name,
            "takes": len(values),
            "mean": sum(values) / len(values),
            "minimum": min(values),
            "maximum": max(values),
            "group_means": {g: sum(v) / len(v) for g, v in groups.items()},
            "spread": spread,
            "degrees_of_freedom": freedom,
            "spread_95": [low, high],
            "detectable": {str(n): detectable(spread, n) for n in SIZES},
        }
        if effects and name in effects:
            row["effect"] = effects[name]
            row["takes_needed"] = takes_needed(spread, effects[name])
            row["takes_needed_95"] = [
                takes_needed(low, effects[name]),
                takes_needed(high, effects[name]),
            ]
        rows.append(row)
    return rows


def main() -> None:
    parser = argparse.ArgumentParser(description=__doc__.split("\n")[0])
    parser.add_argument("takes", type=Path)
    parser.add_argument(
        "--effects", type=Path, help="differences worth detecting, by measure"
    )
    parser.add_argument("--json", type=Path, help="write every row here")
    args = parser.parse_args()
    takes = json.loads(args.takes.read_text(encoding="utf-8"))
    effects = (
        json.loads(args.effects.read_text(encoding="utf-8")) if args.effects else None
    )
    rows = analyse(takes, effects)
    if args.json:
        args.json.write_text(
            json.dumps(rows, ensure_ascii=False, indent=1), encoding="utf-8"
        )
    head = f"{'measure':<34}{'mean':>9}{'spread':>9}{'95% of it':>17}"
    print(
        head
        + "".join(f"{'n=' + str(n):>9}" for n in SIZES)
        + f"{'effect':>9}{'takes':>7}"
    )
    for row in rows:
        low, high = row["spread_95"]
        line = f"{row['measure']:<34}{row['mean']:>9.3f}{row['spread']:>9.3f}"
        line += f"{f'{low:.3f}-{high:.3f}':>17}"
        line += "".join(f"{row['detectable'][str(n)]:>9.3f}" for n in SIZES)
        if "effect" in row:
            needed = row["takes_needed"]
            line += f"{row['effect']:>9.3f}{needed if needed is not None else '-':>7}"
        print(line)


if __name__ == "__main__":
    main()
