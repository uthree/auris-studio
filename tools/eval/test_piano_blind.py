"""Guards for the blinded piano test stimuli."""

import base64
import io

import numpy as np
import pyloudnorm as pyln
import pytest
import soundfile as sf
from piano_blind import RATE, SECONDS, encode, match, passage


@pytest.mark.parametrize("case", range(5))
def test_passages_finish_with_all_keys_and_pedal_up(case):
    events = passage(case)
    assert events == sorted(events)
    down = set()
    pedal = 0
    for frame, status, key, value in events:
        assert 0 <= frame < RATE * SECONDS
        if status == 144:
            assert key not in down
            down.add(key)
        elif status == 128:
            down.remove(key)
        else:
            assert status == 176 and key == 64
            pedal = value
    assert not down and not pedal


def test_matching_preserves_decay_and_stereo_balance():
    t = np.arange(RATE) / RATE
    tone = np.sin(880 * np.pi * t) * np.exp(-3 * t)
    stereo = np.column_stack((tone, -tone * 0.6))
    a, b = match([stereo, stereo * 0.1])
    assert np.allclose(a, b)
    assert pyln.Meter(RATE).integrated_loudness(a) == pytest.approx(-21)
    audio, rate = sf.read(io.BytesIO(base64.b64decode(encode(a))))
    assert rate == RATE and np.max(abs(audio)) <= 0.821
    assert np.allclose(audio, a, atol=1 / 32768)
    with pytest.raises(ValueError):
        match([stereo, stereo * 0])
