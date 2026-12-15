"""Check loudness matching, de-identification and invalid comparisons."""

import math
import shutil
import struct
import wave

import pytest
from blind_listening import common_level, prepare


def tone(path, amplitude, count=24000):
    with wave.open(str(path), "wb") as stream:
        stream.setparams((1, 2, 24000, 0, "NONE", ""))
        stream.writeframes(
            b"".join(
                struct.pack("<h", int(amplitude * math.sin(i * math.pi / 24)))
                for i in range(count)
            )
        )
    return path


def test_peak_limit_is_shared():
    levels = [(-18, -3), (-30, -1)]
    assert common_level(levels, -21) == -30.5
    assert common_level(levels, -32) == -32


def test_rejects_mismatched_durations(tmp_path):
    inputs = [tone(tmp_path / "one.wav", 800), tone(tmp_path / "two.wav", 800, 24001)]
    with pytest.raises(ValueError, match="length"):
        prepare(inputs, tmp_path / "out")


@pytest.mark.skipif(not shutil.which("ffmpeg"), reason="requires ffmpeg")
def test_blind_files_and_key(tmp_path):
    inputs = [tone(tmp_path / "old.wav", 900), tone(tmp_path / "new.wav", 18000)]
    folder = tmp_path / "audio"
    key = prepare(inputs, folder)
    assert len(key) == 2
    assert {v["source"] for v in key.values()} == set(map(str, inputs))
    assert {p.name for p in folder.iterdir()} == {f"{label}.wav" for label in key}
    for label, row in key.items():
        assert len(label) == 1
        assert row["lufs"] == pytest.approx(-21, abs=0.2)
        assert row["dbtp"] <= -1
    with pytest.raises(FileExistsError):
        prepare(inputs, folder)
    with pytest.raises(ValueError, match="silent"):
        prepare([inputs[0], tone(tmp_path / "empty.wav", 0)], tmp_path / "other")
