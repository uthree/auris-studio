import numpy as np
import piano_board_ir as board


def test_band_masks_sum_to_one_between_the_outer_centres():
    hz = np.fft.rfftfreq(board.FFT, 1 / board.RATE)
    inside = (hz >= board.CENTRES[0]) & (hz <= board.CENTRES[-1])
    np.testing.assert_allclose(board.MASKS[:, inside].sum(axis=0), 1, atol=1e-9)


def test_dense_part_passes_the_direct_parts_energy_and_decays():
    band = 15
    spectrum = board.tail(band, 0.05)
    assert np.isclose(np.sum(abs(spectrum) ** 2), np.sum(board.MASKS[band] ** 2))
    response = np.fft.irfft(spectrum, board.FFT)
    early = np.mean(response[: board.RATE // 20] ** 2)
    late = np.mean(response[board.RATE // 5 : board.RATE // 4] ** 2)
    # Four time constants on: 2 * 4 * 4.34 dB of energy below, give or take the noise.
    assert 25 < 10 * np.log10(early / late) < 45


def test_equaliser_fit_recovers_a_known_band_gain():
    rng = np.random.default_rng(0)
    features = []
    for _ in range(3):
        factory = rng.uniform(0.5, 2.0, size=(len(board.CENTRES), len(board.FRAMES)))
        features.append(
            {
                "target": 4.0 * factory,
                "clear": np.ones_like(factory, dtype=bool),
                "norm": 1e-3,
                "factory": factory,
                "rest": np.zeros_like(factory),
            }
        )
    values, error = board.fit_band(features, 10, [1.0, 1.0, 1.0], kind="eq")
    assert abs(values["eq"] - 4.0) < 1e-3
    assert error < 1e-4
