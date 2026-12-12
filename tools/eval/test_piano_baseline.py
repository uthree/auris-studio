"""Contracts for the three-second Steinway B baseline."""

import numpy as np
import piano_baseline as baseline


def test_log_mel_retains_tail_errors_and_is_gain_invariant():
    rate = baseline.mel.RATE
    t = np.arange(rate * 3 + max(baseline.mel.WINDOWS)) / rate
    ref = np.cos(2 * np.pi * 440 * t) * np.exp(-t)
    recording = np.r_[np.zeros(rate), ref, np.zeros(rate)]
    equal, mask = baseline.phase_errors(ref, -ref * 0.01, recording)
    assert max(equal.values()) < 1e-12
    wrong_tail = ref * np.where(t >= 1, np.cos(2 * np.pi * 200 * t), 1)
    errors, same_mask = baseline.phase_errors(ref, wrong_tail, recording)
    assert mask == same_mask
    assert errors["tail"] > errors["attack"]


def test_constant_noise_has_no_measurable_frames_in_the_tail():
    rate = baseline.mel.RATE
    t = np.arange(rate * 4) / rate
    hum = np.cos(2 * np.pi * 1500 * t)
    reference = hum.copy()
    reference[: rate // 2] *= 100
    errors, coverage = baseline.phase_errors(reference, hum, np.tile(hum, 3))
    assert errors["attack"] > 0
    assert errors["tail"] is None
    assert coverage["tail"] == [0, 0]


def test_dynamic_steps_are_matched_by_key_and_missing_decays_are_counted():
    notes = []
    for pitch, dynamic, reference, model in [
        (60, "pp", 10, 5),
        (60, "mf", 20, 20),
        (61, "mf", 30, 80),
        (61, "ff", 45, 92),
    ]:
        notes.append(
            {
                "pitch": pitch,
                "dynamic": dynamic,
                "log_mel_l1": dict.fromkeys(baseline.PHASES, 1.0),
                "level_db": baseline.paired(reference, model),
                "level_margin_db": 20,
                "tail_drop_db": baseline.paired(2, np.nan),
            }
        )
    summary = baseline.summarize(notes)
    assert summary["dynamic_steps_db"]["pp_to_mf"]["bias_db"] == 5
    assert summary["dynamic_steps_db"]["mf_to_ff"]["bias_db"] == -3
    notes[0]["level_margin_db"] = 5
    assert baseline.summarize(notes)["dynamic_steps_db"]["pp_to_mf"]["paired"] == 0
    assert summary["tail_drop_db"] == {
        "eligible": 4,
        "paired": 0,
        "bias_db": None,
        "mae_db": None,
    }
