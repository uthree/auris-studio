"""Checks for aligned MAESTRO performance comparisons."""

import mido
import numpy as np
import pytest
from piano_performance import HOP, RATE, compare, events, levels, masks, summarize


def test_tempo_and_continuous_pedal_are_preserved(tmp_path):
    midi = mido.MidiFile(ticks_per_beat=480)
    track = midi.add_track()
    track.append(mido.Message("note_on", note=60, velocity=84, channel=3))
    track.append(mido.MetaMessage("set_tempo", tempo=250000, time=480))
    track.append(mido.Message("control_change", control=64, value=71, time=480))
    track.append(mido.Message("note_on", note=60, velocity=0))
    path = tmp_path / "test.mid"
    midi.save(path)
    assert list(events(path)) == [
        (0, 144, 60, 84),
        (36000, 176, 64, 71),
        (36000, 144, 60, 0),
    ]


def test_pedal_chords_require_distinct_released_keys_and_reset_on_lift():
    seq = [(0, 176, 64, 74)]
    for key in (60, 64, 67):
        seq.append((0, 144, key, 80))
    for key in (60, 64, 67):
        seq.append((2 * HOP, 128, key, 0))
    seq.extend([(6 * HOP, 176, 64, 115), (8 * HOP, 176, 64, 0)])
    groups = masks(seq, 12)
    assert np.flatnonzero(groups["block_chord"]).tolist() == [2, 3, 4, 5, 6]
    assert groups["pedal_only"].sum() == 5
    assert groups["partial"].sum() == 3
    assert groups["full"].sum() == 2
    seq.insert(7, (3 * HOP, 144, 60, 70))
    assert not masks(seq, 12)["pedal_chord"].any()


def test_pedalled_arpeggio_is_not_a_block_chord():
    seq = [(0, 176, 64, 127)]
    for i, key in enumerate([60, 64, 67]):
        seq.extend([(i * 5 * HOP, 144, key, 80), ((i * 5 + 1) * HOP, 128, key, 0)])
    groups = masks(seq, 120)
    assert groups["pedal_chord"].any()
    assert not groups["block_chord"].any()
    assert not groups["pedal_chord"][-1]


def test_gain_matching_keeps_decay_error_and_opposite_channels():
    x = np.random.default_rng(0).normal(size=RATE)
    stereo = np.column_stack([x, -x])
    ref = levels(stereo)
    seq = [(0, 144, 60, 80)]
    assert compare(ref, levels(stereo * 0.25), seq)["performance"]["band_mae"] < 1e-8
    stereo[RATE // 2 :] *= 0.5
    row = compare(ref, levels(stereo), seq)
    assert row["performance"]["level_mae"] == pytest.approx(3, abs=0.1)
    assert summarize([row, row])["performance"]["takes"] == 2


def test_treble_uses_recording_to_exclude_quiet_windows():
    ref = np.zeros((40, 5))
    ref[:8, -1] = 12
    model = ref + 3
    model[:3, -1] -= 2
    model[3:8, -1] += 5
    model[8:, -1] += 30
    scores = compare(ref, model, [(0, 144, 72, 60)])
    assert scores["treble_attack"]["frames"] == 3
    assert scores["treble_attack"]["treble_mae"] == 2
    assert scores["treble_decay"]["frames"] == 5
    assert scores["treble_decay"]["treble_mae"] == 5
