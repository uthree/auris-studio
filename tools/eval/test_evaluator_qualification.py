"""Contract tests for the qualification rule: counts, the binomial tail and what is not counted."""

from __future__ import annotations

import json

import evaluator_qualification as eq
import pytest


@pytest.fixture
def criteria() -> dict:
    return json.loads(eq.CRITERIA.read_text(encoding="utf-8"))


def rows(bases: int, vocal: bool, copy_score: float, damage: str) -> tuple[list, list]:
    """A manifest and Audiobox rows where every copy of `damage` scores `copy_score`."""
    manifest, scored = [], []
    for index in range(bases):
        base = f"{'v' if vocal else 'i'}{index}"
        for condition, value in (
            ("base", 6.0),
            (damage, copy_score),
            ("transposed_up", 5.9),
        ):
            id = f"{base}__{condition}"
            manifest.append(
                {"id": id, "theme": base, "condition": condition, "vocal": vocal}
            )
            scores = {"CE": value, "CU": value, "PC": 3.0, "PQ": value}
            scored.append({"id": id, "scores": scores, "status": "scored"})
    return manifest, scored


def cell(result: dict, **wanted) -> dict:
    return next(c for c in result["cells"] if all(c[k] == v for k, v in wanted.items()))


def test_the_tail_is_exact():
    assert eq.tail(7, 8) == pytest.approx(9 / 256)
    assert eq.tail(0, 5) == 1.0
    assert eq.tail(13, 16) == pytest.approx(697 / 65536)


@pytest.mark.parametrize(
    ("wins", "losses", "pairs", "expected"),
    [
        (7, 1, 8, "pass"),
        (6, 2, 8, "no"),
        (1, 7, 8, "reversed"),
        (6, 0, 6, "few"),
        (13, 3, 16, "pass"),
        (12, 4, 16, "no"),
    ],
)
def test_the_rule(wins, losses, pairs, expected):
    assert eq.verdict(wins, losses, pairs, 7) == expected


def test_a_damage_every_base_beats_passes(criteria):
    manifest, scored = rows(8, True, 5.0, "clipped")
    result = eq.judge(criteria, manifest, [{"rows": scored}])
    found = cell(result, axis="CE", damage="clipped", subset="vocal")
    assert (found["wins"], found["pairs"], found["verdict"]) == (8, 8, "pass")
    assert found["median_difference"] == pytest.approx(1.0)
    assert found["multiple_of_neutral"] == pytest.approx(10.0)
    assert (
        cell(result, axis="CE", damage="clipped", subset="instrumental")["verdict"]
        == "few"
    )


def test_an_axis_without_a_direction_is_never_counted(criteria):
    manifest, scored = rows(8, True, 5.0, "clipped")
    result = eq.judge(criteria, manifest, [{"rows": scored}])
    assert (
        cell(result, axis="PC", damage="clipped", subset="all")["verdict"]
        == "not counted"
    )


def test_a_copy_that_scores_higher_is_reversed(criteria):
    manifest, scored = rows(8, False, 7.0, "quarter_grid")
    result = eq.judge(criteria, manifest, [{"rows": scored}])
    assert (
        cell(result, axis="PQ", damage="quarter_grid", subset="all")["verdict"]
        == "reversed"
    )


def test_sae_counts_only_sung_songs(criteria):
    manifest = [
        {
            "id": f"{base}__{condition}",
            "theme": base,
            "condition": condition,
            "vocal": sung,
        }
        for base, sung in [(f"v{n}", True) for n in range(8)]
        + [(f"i{n}", False) for n in range(8)]
        for condition in ("base", "clipped")
    ]
    axes = ["Overall", "Singing", "Melody", "Arrange", "AudioQ"]
    scored = [
        {
            "id": row["id"],
            "status": "scored",
            "scores": dict.fromkeys(axes, 70.0 if row["condition"] == "base" else 60.0),
        }
        for row in manifest
    ]
    result = eq.judge(criteria, manifest, [{"rows": scored}])
    assert (
        cell(result, axis="Arrange", damage="clipped", subset="vocal")["verdict"]
        == "pass"
    )
    assert (
        cell(result, axis="Arrange", damage="clipped", subset="all")["verdict"]
        == "not counted"
    )


def test_an_unscored_copy_is_a_missing_pair(criteria):
    manifest, scored = rows(8, True, 5.0, "clipped")
    scored[1]["status"] = "failed"
    result = eq.judge(criteria, manifest, [{"rows": scored}])
    assert cell(result, axis="CE", damage="clipped", subset="vocal")["pairs"] == 7


def test_the_table_marks_each_verdict(criteria):
    manifest, scored = rows(8, True, 5.0, "clipped")
    result = eq.judge(criteria, manifest, [{"rows": scored}])
    text = eq.table(result, "audiobox", "vocal")
    assert "8/8+" in text and "0/8~" in text
