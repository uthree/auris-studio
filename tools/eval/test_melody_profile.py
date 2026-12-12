"""Contract tests for the melody profile: the features of a known tune and the separation."""

from __future__ import annotations

import melody_profile as mp
import pytest
from melody_form import Meter

BAR = 3840
METER = Meter({})


def line(
    start: int, pitches: list[int], step: int = 480, length: int = 480
) -> list[dict]:
    return [
        {"at": start + index * step, "length": length, "pitch": pitch}
        for index, pitch in enumerate(pitches)
    ]


def tune(entry: int, lines: int = 8) -> list[dict]:
    """`lines` copies of one four-note line, each entering `entry` ticks into its own bar."""
    notes = []
    for index in range(lines):
        notes += line(index * 2 * BAR + entry, [60, 62, 64, 62])
    return notes


def test_recurrence_counts_bars_seen_before_in_any_key():
    first = line(0, [60, 62, 64, 62])
    moved = line(5 * BAR, [65, 67, 69, 67])
    other = line(2 * BAR, [60, 64, 60, 64])
    found = mp.recurrence(first + other + moved, METER)
    assert found["bar_rhythm_seen_before_share"] == pytest.approx(2 / 3)
    assert found["bar_melody_seen_before_share"] == pytest.approx(1 / 3)
    assert found["best_rhythm_lag_share"] is None


def test_the_best_lag_finds_a_return_a_four_bar_rule_would_miss():
    notes = []
    for bar in range(18):
        steps = [0, 480, 960] if bar % 3 == 0 else [0, 480 + 120 * (bar % 3)]
        notes += [{"at": bar * BAR + at, "length": 240, "pitch": 60} for at in steps]
    found = mp.recurrence(notes, METER)
    assert found["best_rhythm_lag_share"] == 1.0


def test_too_few_lines_is_no_profile():
    assert mp.features(tune(0, lines=7), METER) is None


def test_lines_on_the_downbeat():
    found = mp.features(tune(0), METER)
    assert found["lines"] == 8
    assert found["downbeat_entry_share"] == 1.0
    assert found["second_half_entry_share"] == 0.0
    assert found["commonest_entry_share"] == 1.0
    assert found["notes_per_line"] == 4
    assert found["commonest_spacing_share"] == 1.0
    assert found["spacing_entropy_bits"] == 0.0
    assert found["step_share"] == 1.0 and found["leap_share"] == 0.0
    assert found["distinct_line_rhythm_share"] == pytest.approx(1 / 8)
    assert found["exactly_repeated_line_share"] == 1.0
    assert found["range_semitones"] == 4


def test_lines_entering_late_in_the_bar():
    found = mp.features(tune(BAR - 480), METER)
    assert found["downbeat_entry_share"] == 0.0
    assert found["second_half_entry_share"] == 1.0
    assert found["pickup_entry_share"] == 1.0


def test_off_beat_and_held_notes_are_counted():
    notes = []
    for index in range(8):
        notes += line(index * 2 * BAR + 480, [60, 67], step=960, length=1200)
    found = mp.features(notes, METER)
    assert found["on_the_beat_share"] == 0.0
    assert found["off_beat_eighth_share"] == 1.0
    assert found["syncopated_share"] == 1.0
    assert found["notes_of_a_beat_or_more_share"] == 1.0
    assert found["leap_share"] == 1.0
    assert found["line_final_note_beats"] == pytest.approx(1.25)


def test_a_chord_counts_its_top_note_once():
    notes = tune(0) + [dict(note, pitch=note["pitch"] - 12) for note in tune(0)]
    assert mp.features(notes, METER) == mp.features(tune(0), METER)


def test_separation_is_the_chance_of_a_higher_value():
    assert mp.separation([1, 2, 3], [4, 5, 6])[0] == 1.0
    assert mp.separation([4, 5, 6], [1, 2, 3])[0] == 0.0
    chance, p = mp.separation([1, 2, 3, 4], [1, 2, 3, 4])
    assert chance == 0.5 and p == pytest.approx(1.0)
    assert mp.separation([1, 1, 1], [1, 1, 1]) == (0.5, 1.0)
    low = mp.separation(list(range(40)), list(range(40, 60)))[1]
    assert low < 1e-6


def test_compare_puts_the_feature_that_separates_first():
    reference = [
        {"features": {"same": float(n % 5), "apart": float(n)}} for n in range(20)
    ]
    others = [
        {"features": {"same": float(n % 5), "apart": 100.0 + n}} for n in range(10)
    ]
    rows = mp.compare(reference, others)
    assert [row["feature"] for row in rows] == ["apart", "same"]
    assert rows[0]["chance_higher"] == 1.0
    assert rows[0]["outside_5th_to_95th_share"] == 1.0
    assert rows[1]["chance_higher"] == pytest.approx(0.5)
