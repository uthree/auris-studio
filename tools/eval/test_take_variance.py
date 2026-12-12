"""Contract tests for the take-to-take spread: the pooling and what it makes detectable."""

from __future__ import annotations

import math

import pytest
import take_variance as tv


def take(group: str, **measures: float) -> dict:
    return {"group": group, "measures": measures}


def test_the_spread_is_pooled_within_groups_not_across_them():
    groups = {"a": [1.0, 3.0], "b": [101.0, 103.0]}
    spread, freedom = tv.pooled(groups)
    assert spread == pytest.approx(math.sqrt(2.0))
    assert freedom == 2


def test_a_group_of_one_take_adds_nothing():
    assert tv.pooled({"a": [1.0], "b": [2.0]}) is None
    spread, freedom = tv.pooled({"a": [1.0], "b": [2.0, 4.0]})
    assert (spread, freedom) == (pytest.approx(math.sqrt(2.0)), 1)


def test_the_chi_square_quantiles_are_close_to_the_tables():
    assert tv.chi_square_quantile(0.975, 6) == pytest.approx(14.449, abs=0.002)
    assert tv.chi_square_quantile(0.025, 6) == pytest.approx(1.237, abs=0.002)
    assert tv.chi_square_quantile(0.025, 1) == pytest.approx(0.000982, abs=0.00002)
    assert tv.chi_square_quantile(0.975, 30) == pytest.approx(46.979, abs=0.01)


def test_the_interval_of_a_spread_on_six_degrees_of_freedom():
    low, high = tv.interval(1.0, 6)
    assert low == pytest.approx(0.644, abs=0.002)
    assert high == pytest.approx(2.202, abs=0.005)


def test_what_is_detectable_shrinks_with_the_root_of_the_takes():
    assert tv.detectable(1.0, 8) == pytest.approx(2.8016 * 0.5, rel=1e-3)
    assert tv.detectable(1.0, 2) == pytest.approx(2 * tv.detectable(1.0, 8))


def test_the_takes_needed_round_up_and_never_go_below_two():
    assert tv.takes_needed(1.0, 1.0) == 16
    assert tv.takes_needed(1.0, -1.0) == 16
    assert tv.takes_needed(0.1, 5.0) == 2
    assert tv.takes_needed(1.0, 0.0) is None
    assert tv.detectable(1.0, tv.takes_needed(1.0, 0.7)) <= 0.7


def test_analyse_reports_each_measure_with_its_effect():
    takes = [
        take("a", pitch=1.0, rhythm=0.2),
        take("a", pitch=3.0, rhythm=0.2),
        take("b", pitch=5.0, rhythm=0.4),
        take("b", pitch=7.0, rhythm=None),
    ]
    rows = {row["measure"]: row for row in tv.analyse(takes, {"pitch": 2.0})}
    assert rows["pitch"]["spread"] == pytest.approx(math.sqrt(2.0))
    assert rows["pitch"]["group_means"] == {"a": 2.0, "b": 6.0}
    assert rows["pitch"]["takes_needed"] == tv.takes_needed(math.sqrt(2.0), 2.0)
    assert rows["pitch"]["takes_needed_95"][0] < rows["pitch"]["takes_needed_95"][1]
    assert rows["rhythm"]["takes"] == 3 and rows["rhythm"]["spread"] == 0.0
    assert "effect" not in rows["rhythm"]


def test_a_measure_no_group_repeats_is_left_out():
    assert tv.analyse([take("a", x=1.0), take("b", x=2.0)]) == []
