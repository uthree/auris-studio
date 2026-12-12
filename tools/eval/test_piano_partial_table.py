import numpy as np
import piano_partial_table as table


def levels(gain, loss):
    """Partial levels in each window for a note `gain` dB up and losing `loss` dB/s more from
    the moment it is struck, as the model's loss does."""
    base = np.full((len(table.WINDOWS), table.PARTIALS), np.nan)
    base[:, :10] = -10.0 * np.arange(10)[None, :] - 20.0 * table.TIMES[:, None]
    return base + gain - loss * table.TIMES[:, None]


def test_correction_recovers_a_partial_gain_and_loss_but_not_the_recording_level():
    model = levels(0.0, 0.0)
    gain = np.zeros(table.PARTIALS)
    loss = np.zeros(table.PARTIALS)
    gain[4], loss[4] = -6.0, 5.0
    # The recording is 30 dB hotter as a whole: that is its microphone, not the key.
    recording = levels(gain + 30.0, loss)
    found_gain, found_loss, found_bridge, found_after = table.correction(
        recording, model, 60
    )
    # Partial 5 carries little energy, so the offset is the recording's 30 dB.
    assert abs(found_gain[4] - -6.0) < 0.2
    assert abs(found_loss[4] - 5.0) < 0.2
    assert np.all(np.abs(np.delete(found_gain[:10], 4)) < 0.2)
    assert np.all(found_gain[10:] == 0.0)
    assert np.all(np.abs(found_bridge) < 0.2)
    assert np.all(np.abs(found_after) < 0.2)


def test_correction_reads_an_aftersound_apart_from_the_gain_and_the_loss():
    model = levels(0.0, 0.0)
    recording = model.copy()
    # Partial 3 holds 5 dB more from half a second on, at the same slope: its aftersound.
    recording[1:, 2] += 5.0
    gain, loss, bridge, after = table.correction(recording, model, 60)
    assert abs(after[2] - 5.0) < 0.3
    assert abs(bridge[2]) < 0.3
    assert abs(gain[2]) < 0.3
    assert abs(loss[2]) < 0.3


def test_correction_asks_a_gentler_bridge_in_the_treble_instead():
    model = levels(0.0, 0.0)
    recording = model.copy()
    recording[1:, 2] += 4.0
    *_, bridge, after = table.correction(recording, model, table.BRIDGE_FROM)
    assert abs(bridge[2] - -4.0 * table.BRIDGE_STEP) < 0.3
    assert after[2] == 0.0


def test_correction_falls_back_to_a_line_where_the_last_window_is_lost():
    model = levels(0.0, 0.0)
    recording = levels(0.0, 4.0)
    recording[3, 1] = np.nan
    _, loss, bridge, after = table.correction(recording, model, 60)
    assert abs(loss[1] - 4.0) < 0.3
    assert bridge[1] == 0.0
    assert after[1] == 0.0


def test_offset_keeps_the_partials_summed_energy():
    model = levels(0.0, 0.0)
    recording = model.copy()
    recording[0, 0] += 6.0
    shift = table.offset(recording, model)
    corrected = model[0, :10] + table.correction(recording, model, 60)[0][:10]
    total = lambda x: 10 * np.log10(np.sum(10 ** (x / 10)))
    assert abs(total(corrected) + shift - total(recording[0, :10])) < 1e-9


class LoudRenderer:
    """A worker whose note is louder by 1.4 times the mean of its key's gains and by a
    fixed lift from the key's aftersound column, as a gain that overshoots does."""

    def render(self, model, notes, params, seconds, hold, piano_partials=None, **_):
        length = round(seconds * table.baseline.RENDER_RATE)
        rows = []
        for note in notes:
            row = (piano_partials or {}).get(note["pitch"])
            db = 0.0
            if row is not None:
                db = 1.4 * np.mean(row["gain"]) + np.mean(row["after"])
            rows.append(np.full(length, 10 ** (db / 20)))
        return rows


def test_level_gives_back_the_level_a_table_gives_a_key():
    zeros = np.zeros(table.PARTIALS)
    keys = {
        35: (zeros.copy(), zeros.copy(), zeros.copy(), zeros + 6.0),
        36: (zeros + 2.0, zeros.copy(), zeros.copy(), zeros.copy()),
    }
    levelled = table.level(LoudRenderer(), keys)
    shifts = table.level_shifts(LoudRenderer(), levelled)
    assert all(abs(shift) < 0.5 for shift in shifts.values())
    # Only the gains move: the colouring between partials and the other columns stand.
    for pitch in keys:
        assert np.ptp(levelled[pitch][0]) == 0.0
        for column in range(1, 4):
            assert np.array_equal(levelled[pitch][column], keys[pitch][column])


def test_shipped_keeps_only_the_gains_where_the_decay_is_dropped():
    ones = np.ones(table.PARTIALS)
    low, high = table.DECAY_DROPPED
    captures = [
        {"pitch": pitch, "dynamic": dynamic}
        for pitch in (low - 1, low, high)
        for dynamic in ("mf", "ff")
    ]
    tables = [
        (ones, 2 * ones, 3 * ones, 4 * ones),
        (ones, 4 * ones, 5 * ones, 6 * ones),
    ]
    keys = table.shipped(captures, tables * 3)
    assert [float(column[0]) for column in keys[low - 1]] == [1.0, 3.0, 4.0, 5.0]
    for pitch in (low, high):
        gain, *decay = keys[pitch]
        assert np.all(gain == 1.0)
        assert all(np.all(column == 0.0) for column in decay)


def tone(pitch, rates, seconds=3.6):
    """A note of eight partials, partial n falling `rates[n]` dB/s, from silence."""
    t = np.arange(round(seconds * table.RATE)) / table.RATE
    f0 = table.character.hz(pitch)
    out = np.zeros_like(t)
    for n, rate in enumerate(rates):
        out += 10 ** (-n / 20 - rate * t / 20) * np.sin(2 * np.pi * (n + 1) * f0 * t)
    return out


def test_fall_error_reads_how_much_further_a_render_falls():
    reference = tone(60, [4.0] * 8)
    # The take as recorded: a second of the room's noise before the blow, enough for the
    # quietest tenth of its frames to be noise.
    noise = 1e-6 * np.random.default_rng(0).standard_normal(table.RATE)
    recording = np.concatenate([noise, reference])
    same = table.fall_error(recording, reference, reference, 60)
    faster = table.fall_error(recording, reference, tone(60, [8.0] * 8), 60)
    assert same < 0.5
    # 4 dB/s more over 0.9, 1.9 and 2.9 s past the first reading: their rms.
    expected = 4.0 * np.sqrt(np.mean(np.square([0.9, 1.9, 2.9])))
    assert abs(faster - expected) < 1.0
