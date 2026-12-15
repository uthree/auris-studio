"""Unit tests for the high-time-resolution piano attack evaluator."""

import numpy as np
from piano_attack import RATE, attack_losses, fine_onset, measure_attack


def _synth_tone(rise_ms: float, high_boost: float = 0.0) -> np.ndarray:
    t = np.arange(int(0.4 * RATE)) / RATE
    rise_s = max(rise_ms * 1e-3, 1e-4)
    env = (1.0 - np.exp(-t / rise_s)) * np.exp(-t / 0.25)
    sig = env * (
        np.sin(2.0 * np.pi * 261.63 * t)
        + 0.4 * np.sin(2.0 * np.pi * 523.25 * t)
        + (0.05 + high_boost) * np.sin(2.0 * np.pi * 6_000.0 * t)
    )
    # 10 ms leading silence
    return np.concatenate([np.zeros(int(0.010 * RATE)), sig])


def test_fine_onset_detects_submillisecond_start():
    x = _synth_tone(rise_ms=1.0)
    idx = fine_onset(x)
    assert abs(idx - int(0.010 * RATE)) < int(0.001 * RATE)


def test_measure_attack_distinguishes_rise_time_and_brightness():
    slow = _synth_tone(rise_ms=8.0, high_boost=0.0)
    fast_bright = _synth_tone(rise_ms=1.0, high_boost=0.35)
    m_slow = measure_attack(slow[fine_onset(slow) :])
    m_fast = measure_attack(fast_bright[fine_onset(fast_bright) :])

    assert m_slow["rise_ms"] > m_fast["rise_ms"]
    assert m_fast["centroids"]["0_4ms"] > m_slow["centroids"]["0_4ms"] * 1.5
    self_loss = attack_losses(m_slow, m_slow)
    assert all(v == 0.0 for v in self_loss.values())
    diff_loss = attack_losses(m_slow, m_fast)
    assert diff_loss["env_mae_db"] > 1.0
    assert diff_loss["attack_slice_mae_db"] > 1.0
