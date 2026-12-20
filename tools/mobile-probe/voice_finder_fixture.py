"""Loopback-only synthetic VOICEVOX fixture for Android Find Voices QA.

Run with Python 3 and reverse tcp:18963 on the test emulator. Register
http://127.0.0.1:18963 using the VOICEVOX connection form. The two singers
produce different harmonics and track the requested pitch. No models needed.
"""

import argparse
import io
import json
import math
import struct
import wave
from http.server import BaseHTTPRequestHandler, HTTPServer
from urllib.parse import parse_qs, urlsplit


def query(notes):
    f0 = []
    phones = []
    for note in notes:
        key = note.get("key")
        length = note["frame_length"]
        pitch = 440 * 2 ** ((key - 69) / 12) if key else 0
        f0.extend([pitch] * length)
        phones.append(dict(phoneme="a" if key else "pau", frame_length=length))
    return dict(f0=f0, volume=[1.0] * len(f0), phonemes=phones)


def synthesize(f0, speaker):
    audio = io.BytesIO()
    with wave.open(audio, "wb") as stream:
        stream.setparams((1, 2, 24000, 0, "NONE", ""))
        phase = 0.0
        harmonic = 2 if speaker == "3001" else 5
        pcm = bytearray()
        for hz in f0:
            step = math.tau * hz / 24000
            for _ in range(256):
                phase += step
                tone = math.sin(phase) + 0.45 * math.sin(harmonic * phase)
                pcm.extend(struct.pack("<h", int(9000 * tone) if hz else 0))
        stream.writeframes(pcm)
    return audio.getvalue()


class Engine(BaseHTTPRequestHandler):
    def reply(self, value):
        wav = isinstance(value, bytes)
        data = value if wav else json.dumps(value).encode()
        self.send_response(200)
        self.send_header("Content-Type", "audio/wav" if wav else "application/json")
        self.send_header("Content-Length", str(len(data)))
        self.end_headers()
        self.wfile.write(data)

    def do_GET(self):
        if self.path == "/version":
            return self.reply("0.25.2")
        if self.path == "/singers":
            return self.reply([dict(name="Fixture", speaker_uuid="fixture", styles=[
                dict(id=6000, name="Query", type="singing_teacher"),
                dict(id=3001, name="Orange", type="sing"),
                dict(id=3003, name="Mint", type="sing"),
            ])])
        self.send_error(404)

    def do_POST(self):
        url = urlsplit(self.path)
        size = int(self.headers.get("Content-Length", "0"))
        if not 0 < size <= 2000000:
            return self.send_error(413)
        data = json.loads(self.rfile.read(size))
        if url.path == "/sing_frame_audio_query":
            if sum(n["frame_length"] for n in data["notes"]) > 10000:
                return self.send_error(413)
            return self.reply(query(data["notes"]))
        if url.path in ("/sing_frame_volume", "/sing_frame_f0"):
            return self.reply(data["frame_audio_query"][url.path.split("_")[-1]])
        if url.path == "/frame_synthesis":
            if len(data["f0"]) > 10000:
                return self.send_error(413)
            return self.reply(synthesize(data["f0"], parse_qs(url.query)["speaker"][0]))
        self.send_error(404)


def check():
    """Check pitch, silence, duration and distinct speaker colours without a device."""
    data = query([dict(key=None, frame_length=1), dict(key=69, frame_length=5)])
    assert data["f0"] == [0] + [440] * 5
    sounds = []
    for speaker in ("3001", "3003"):
        with wave.open(io.BytesIO(synthesize(data["f0"], speaker))) as audio:
            assert audio.getframerate() == 24000
            assert audio.getnframes() == 6 * 256
            assert audio.readframes(256) == bytes(512)
            samples = audio.readframes(5 * 256)
            assert any(samples)
            sounds.append(samples)
    assert sounds[0] != sounds[1]


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--check", action="store_true", help="test the fixture and exit")
    if parser.parse_args().check:
        check()
        raise SystemExit(0)
    with HTTPServer(("127.0.0.1", 18963), Engine) as engine:
        engine.serve_forever()
