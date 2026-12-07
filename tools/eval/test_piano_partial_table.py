import numpy as np
import piano_partial_table as table


def levels(gain, loss):
    """Partial levels in each window for a note `gain` dB up at the blow and losing `loss`
    dB/s more after it."""
    base = np.full((len(table.WINDOWS), table.PARTIALS), np.nan)
    base[:, :10] = -10.0 * np.arange(10)[None, :] - 20.0 * table.TIMES[:, None]
    return base + gain - loss * (table.TIMES - table.TIMES[0])[:, None]


def test_correction_recovers_a_partial_gain_and_loss_but_not_the_recording_level():
    model = levels(0.0, 0.0)
    gain = np.zeros(table.PARTIALS)
    loss = np.zeros(table.PARTIALS)
    gain[4], loss[4] = -6.0, 5.0
    # The recording is 30 dB hotter as a whole: that is its microphone, not the key.
    recording = levels(gain + 30.0, loss)
    found_gain, found_loss = table.correction(recording, model)
    # Partial 5 carries little energy, so the offset is the recording's 30 dB.
    assert abs(found_gain[4] - -6.0) < 0.2
    assert abs(found_loss[4] - 5.0) < 0.2
    assert np.all(np.abs(np.delete(found_gain[:10], 4)) < 0.2)
    assert np.all(found_gain[10:] == 0.0)


def test_offset_keeps_the_partials_summed_energy():
    model = levels(0.0, 0.0)
    recording = model.copy()
    recording[0, 0] += 6.0
    shift = table.offset(recording, model)
    corrected = model[0, :10] + table.correction(recording, model)[0][:10]
    total = lambda x: 10 * np.log10(np.sum(10 ** (x / 10)))
    assert abs(total(corrected) + shift - total(recording[0, :10])) < 1e-9
