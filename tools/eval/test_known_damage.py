"""Contract tests for the known-damage copies: each changes what it says and nothing else."""

from __future__ import annotations

import copy

import known_damage as kd
import numpy as np
import pytest


def note(start: int, pitch: int, length: int = 480, velocity: float = 0.6) -> dict:
    return {"pitch": pitch, "velocity": velocity, "start": start, "length": length}


def track(id: int, name: str, kind: str, notes: list[dict], **clip) -> dict:
    clips = [{"id": id * 10, "start": 0, "length": 15360, "notes": notes, **clip}]
    return {
        "id": id,
        "name": name,
        "kind": {"type": kind, "instrument_id": "x", "clips": clips},
    }


@pytest.fixture
def project() -> dict:
    tune = [
        note(0, 60),
        note(480, 62),
        note(1200, 64, 240),
        note(1440, 65),
        note(3840, 67),
    ]
    return {
        "harmony": {"keys": {"points": [{"tick": 0, "key": "C major"}]}},
        "tracks": [
            track(1, "Lead", "instrument", tune, recipe={"preset": "lead"}),
            track(2, "Upright Bass", "instrument", [note(0, 36), note(1920, 43)]),
            track(
                3,
                "Kit",
                "drum",
                [note(0, 36, velocity=0.9), note(960, 38, velocity=0.5)],
                transforms=[{"kind": "humanize", "amount": 0.2, "seed": 1}],
            ),
        ],
    }


def pitches(project: dict, id: int) -> list[int]:
    return [
        n["pitch"] for n in kd.selected(project, [id])[0]["kind"]["clips"][0]["notes"]
    ]


def test_frozen_removes_every_recipe_and_leaves_the_source(project):
    result = kd.frozen(project)
    assert "recipe" not in result["tracks"][0]["kind"]["clips"][0]
    assert "recipe" in project["tracks"][0]["kind"]["clips"][0]


def test_melody_is_the_singer_when_anyone_sings(project):
    assert kd.melody_tracks(project, [1, 2]) == [1, 2]
    project["tracks"].append(track(4, "Voice", "singer", [note(0, 64)]))
    assert kd.melody_tracks(project, [1]) == [4]


@pytest.mark.parametrize(
    ("name", "moved", "still"),
    [("melody_semitone_up", 1, 2), ("bass_tritone", 2, 1), ("wrong_notes_40", 1, 2)],
)
def test_a_pitch_damage_moves_one_part_only(project, name, moved, still):
    result, changed = kd.damaged(project, name, [1], 0)
    assert changed > 0
    assert pitches(result, moved) != pitches(project, moved)
    assert pitches(result, still) == pitches(project, still)
    assert pitches(result, 3) == pitches(project, 3)


def test_wrong_notes_leave_the_key(project):
    result, changed = kd.damaged(project, "wrong_notes_40", [1], 0)
    moved = [
        after
        for before, after in zip(pitches(project, 1), pitches(result, 1))
        if before != after
    ]
    assert len(moved) == changed == 2
    assert all(pitch % 12 not in kd.MAJOR for pitch in moved)


def test_quarter_grid_keeps_one_note_a_beat(project):
    result, _ = kd.damaged(project, "quarter_grid", [1], 0)
    notes = result["tracks"][0]["kind"]["clips"][0]["notes"]
    assert [n["start"] for n in notes] == [0, 960, 3840]
    assert [n["pitch"] for n in notes] == [60, 64, 67]
    assert notes[0]["length"] == 960 and notes[1]["length"] == 960


def test_scrambled_pitch_keeps_rhythm_and_each_phrase_its_pitches(project):
    result, changed = kd.damaged(project, "scrambled_pitch", [1], 0)
    before = project["tracks"][0]["kind"]["clips"][0]["notes"]
    after = result["tracks"][0]["kind"]["clips"][0]["notes"]
    assert changed > 0
    assert [(n["start"], n["length"]) for n in after] == [
        (n["start"], n["length"]) for n in before
    ]
    assert sorted(pitches(result, 1)[:4]) == [60, 62, 64, 65]
    assert pitches(result, 1)[4] == 67


def test_drums_shifted_moves_the_clip_not_its_notes(project):
    result, _ = kd.damaged(project, "drums_shifted", [1], 0)
    clip = result["tracks"][2]["kind"]["clips"][0]
    assert clip["start"] == kd.DRUM_SHIFT
    assert clip["notes"] == project["tracks"][2]["kind"]["clips"][0]["notes"]


def test_no_performance_levels_velocities_and_drops_stages(project):
    result, _ = kd.damaged(project, "no_performance", [1], 0)
    clip = result["tracks"][2]["kind"]["clips"][0]
    assert "transforms" not in clip
    assert {n["velocity"] for n in clip["notes"]} == {0.7}


def test_transposed_up_moves_every_pitched_part_and_no_drum(project):
    result, _ = kd.damaged(project, "transposed_up", [1], 0)
    assert pitches(result, 1) == [p + 1 for p in pitches(project, 1)]
    assert pitches(result, 2) == [p + 1 for p in pitches(project, 2)]
    assert pitches(result, 3) == pitches(project, 3)
    assert result["harmony"]["keys"]["points"][0]["key"] == "Db major"
    assert project["harmony"]["keys"]["points"][0]["key"] == "C major"


def test_written_keys_move_with_the_notes():
    project = {
        "harmony": {"keys": {"points": [{"key": "B minor"}, {"key": "F# major"}]}}
    }
    kd.shift_keys(project, 1)
    assert [p["key"] for p in project["harmony"]["keys"]["points"]] == [
        "C minor",
        "G major",
    ]


def test_a_damage_with_nothing_to_act_on_says_why(project):
    bare = copy.deepcopy(project)
    bare["tracks"] = bare["tracks"][:1]
    assert kd.damaged(bare, "bass_tritone", [1], 0) == "no bass track"
    assert kd.damaged(bare, "drums_shifted", [1], 0) == "no drum track"
    assert kd.damaged(bare, "quarter_grid", [], 0) == "no melody track"


def test_blocks_in_their_own_order_rebuild_the_audio():
    rng = np.random.default_rng(0)
    audio = rng.standard_normal((4000, 2))
    starts = [0, 1000, 2000, 3000]
    same = kd.reordered(audio, starts, 1000, [0, 1, 2, 3], 20)
    assert np.allclose(same[40:3960], audio[40:3960])
    other = kd.reordered(audio, starts, 1000, [2, 0, 3, 1], 20)
    assert np.allclose(other[40:960], audio[2040:2960])


def test_audio_damages_keep_the_length_and_differ_from_the_base():
    rate = 8000
    time = np.arange(rate * 34) / rate
    audio = np.stack([np.sin(2 * np.pi * (200 + 20 * time) * time)] * 2, axis=1) * 0.5
    result = kd.audio_damages(audio, rate, 1.0, 0)
    assert set(result) == set(kd.AUDIO_DAMAGES)
    assert np.array_equal(result["identity"], audio)
    for name in kd.AUDIO_DAMAGES[:-1]:
        assert result[name].shape == audio.shape, name
        assert not np.allclose(result[name], audio), name
    assert np.max(np.abs(result["clipped"])) <= 0.5 + 1e-9


def test_a_short_render_skips_the_form_damages():
    audio = np.zeros((8000 * 5, 2)) + 0.1
    result = kd.audio_damages(audio, 8000, 1.0, 0)
    assert result["bars_shuffled"] is not None
    assert result["phrases_shuffled"] is None and result["four_bar_loop"] is None
