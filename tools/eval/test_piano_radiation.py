import numpy as np
import piano_radiation as radiation


def test_bridge_radiation_blend_is_optional_and_linear():
    factory = np.array([0.25, 0.5, 0.75])
    bridge = np.array([0.4, 1.2, 1.8])
    board = np.array([0.0, 0.2, 0.6])
    note = radiation.Note({}, factory, factory, factory, bridge, board)
    np.testing.assert_array_equal(radiation.reradiate(note, 0, 0), factory)
    np.testing.assert_allclose(
        radiation.reradiate(note, 1, 0.5), factory + 0.5 * bridge - board
    )


def test_attack_splice_changes_the_onset_and_preserves_the_tail():
    t = np.arange(radiation.RATE) / radiation.RATE
    factory = np.sin(2 * np.pi * 261.63 * t) * np.exp(-2 * t)
    donor = np.sin(2 * np.pi * 246.94 * t) * np.exp(-3 * t)
    donor += 0.3 * np.sin(2 * np.pi * 5 * 246.94 * t) * np.exp(-15 * t)
    candidate, metadata = radiation.attack_splice(factory, donor, 60, 59)
    assert candidate.shape == factory.shape
    assert np.isfinite(candidate).all()
    assert 0.93 < metadata["rate_ratio"] < 0.96
    assert (
        np.max(
            abs(candidate[: radiation.ATTACK_START] - factory[: radiation.ATTACK_START])
        )
        > 0.1
    )
    np.testing.assert_array_equal(
        candidate[radiation.ATTACK_END - 1 :], factory[radiation.ATTACK_END - 1 :]
    )
