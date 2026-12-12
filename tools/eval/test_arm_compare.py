import sys
from pathlib import Path

import pytest

sys.path.insert(0, str(Path(__file__).parent))
import arm_compare as ac


def takes(**arms):
    """`arm=[[values of direction 0], [values of direction 1], ...]`."""
    return [
        {"direction": f"d{d}", "arm": arm, "measures": {"x": value}}
        for arm, directions in arms.items()
        for d, values in enumerate(directions)
        for value in values
    ]


def test_the_exchanges_stay_within_a_direction():
    # Four directions of two takes: 6 exchanges each, 1296 in all, and only the seen one as large.
    rows = ac.compare(
        takes(
            control=[[0, 1], [10, 11], [20, 21], [30, 31]],
            up=[[3, 4], [13, 14], [23, 24], [33, 34]],
        ),
        "x",
        "control",
    )
    assert rows["up"]["difference"] == 3
    assert rows["up"]["p"] == pytest.approx(1 / 1296)
    assert rows["up"]["stands"]


def test_a_fall_is_not_found_and_a_missing_value_is_left_out():
    data = takes(control=[[3, 4], [13, 14]], down=[[0, 1], [10, None]])
    rows = ac.compare(data, "x", "control")
    assert rows["down"]["difference"] == pytest.approx(-3.25)
    assert rows["down"]["p"] == 1.0
    assert not rows["down"]["stands"]


def test_equal_takes_give_no_difference():
    rows = ac.compare(takes(control=[[1, 1]], same=[[1, 1]]), "x", "control")
    assert rows["same"] == {"difference": 0, "p": 1.0, "directions": 1, "stands": False}


def test_holm_stops_at_the_first_that_falls():
    assert ac.holm({"a": 0.02, "b": 0.04}) == {"a": True, "b": True}
    assert ac.holm({"a": 0.03, "b": 0.04}) == {"a": False, "b": False}
