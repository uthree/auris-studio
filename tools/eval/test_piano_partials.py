import numpy as np
import piano_balance as balance
import piano_partials as partials


def test_fine_structure_keeps_a_single_partial_bump():
    levels = [(k, 100.0 * k, -2.0 * k) for k in range(1, 21)]
    levels[9] = (10, 1000.0, -20.0 + 6.0)
    residual = partials.fine(levels)
    assert abs(residual[9] - 6.0) < 2.5
    assert np.nanmax(abs(np.delete(residual, 9))) < 2.5


def test_trend_removes_a_smooth_curve_over_pitch():
    rows = [{"pitch": p, "dynamic": d} for p in range(48, 77, 2) for d in ("mf", "ff")]
    pitches = np.array([r["pitch"] for r in rows], dtype=float)
    values = np.stack([0.02 * (pitches - 60) ** 2 + band for band in range(3)], axis=1)
    np.testing.assert_allclose(balance.trend(rows, values), values, atol=1e-9)
