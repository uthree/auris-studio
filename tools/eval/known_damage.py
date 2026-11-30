# /// script
# requires-python = ">=3.10"
# dependencies = ["numpy", "scipy", "soundfile"]
# ///
"""Copies of a song that are worse in a known way, for testing what a scorer can notice.

    uv run tools/eval/known_damage.py bases <workshop threads> --out bases.json
    uv run tools/eval/known_damage.py score Song/song.auris --melody 3 --out work/
    uv run tools/eval/known_damage.py audio base.wav --bpm 120 --out renders/ --stem song

A scorer's number is only worth reading for a change it can be shown to notice. `score` writes a
saved project again with one thing wrong in each copy: the tune a semitone off its harmony, some
of its notes out of key, its rhythm flattened to quarter notes, its phrases' pitches dealt in
another order, the bass a tritone up, the drums off the grid, the performance stages removed.
`audio` does the same to a render where the damage is to the form and no score edit is as clean:
bars or eight-bar blocks in another order, four bars looped for the whole length, and two plain
audio faults that every scorer ought to hear. Both also write a copy that is not worse — the
project a semitone up with its written keys, the render under another name — so a scorer's
taste for something that is not a fault shows as well.

`bases` lists finished workshop candidates to damage: one per thread, with the tracks the
composer named as foreground. `tools/eval/references/evaluator-qualification-v1.json` names
every damage and the rule a scorer is held to; `evaluator_qualification.py` applies it.

Every copy has its clips' recipes removed, the base among them, so a build that writes a
generated clip differently cannot make two copies differ by more than the damage.
"""

from __future__ import annotations

import argparse
import copy
import json
import random
import shutil
import statistics
from pathlib import Path

TICKS_PER_QUARTER = 960
PHRASE_GAP = TICKS_PER_QUARTER
DRUM_SHIFT = 160
MAJOR = {0, 2, 4, 5, 7, 9, 11}
MINOR = {0, 2, 3, 5, 7, 8, 10}
PITCH_CLASSES = {"C": 0, "D": 2, "E": 4, "F": 5, "G": 7, "A": 9, "B": 11}
MAJOR_KEYS = ("C", "Db", "D", "Eb", "E", "F", "F#", "G", "Ab", "A", "Bb", "B")
MINOR_KEYS = ("C", "C#", "D", "Eb", "E", "F", "F#", "G", "G#", "A", "Bb", "B")
BASS_WORDS = ("bass", "ベース")
SCORE_DAMAGES = (
    "melody_semitone_up",
    "wrong_notes_10",
    "wrong_notes_40",
    "quarter_grid",
    "scrambled_pitch",
    "bass_tritone",
    "drums_shifted",
    "no_performance",
    "transposed_up",
)
AUDIO_DAMAGES = (
    "bars_shuffled",
    "phrases_shuffled",
    "four_bar_loop",
    "clipped",
    "lowpassed",
    "identity",
)


def clips_of(track: dict) -> list[dict]:
    return track.get("kind", {}).get("clips") or []


def kind_of(track: dict) -> str | None:
    return track.get("kind", {}).get("type")


def has_notes(track: dict) -> bool:
    return any(clip.get("notes") for clip in clips_of(track))


def is_bass(track: dict) -> bool:
    words = f"{track.get('name', '')} {track['kind'].get('instrument_id', '')}".lower()
    return kind_of(track) == "instrument" and any(word in words for word in BASS_WORDS)


def melody_tracks(project: dict, foreground: list[int]) -> list[int]:
    """The tracks that carry the tune: the singers if anyone sings, else the named foreground."""
    singers = [
        track["id"]
        for track in project["tracks"]
        if kind_of(track) == "singer" and has_notes(track)
    ]
    if singers:
        return singers
    return [
        track["id"]
        for track in project["tracks"]
        if track["id"] in foreground
        and kind_of(track) == "instrument"
        and has_notes(track)
    ]


def frozen(project: dict) -> dict:
    """`project` with no clip left for a build to write again."""
    result = copy.deepcopy(project)
    for track in result["tracks"]:
        for clip in clips_of(track):
            clip.pop("recipe", None)
    return result


def parsed_key(name: str | None) -> tuple[int, str] | None:
    """The tonic pitch class and mode of a key name such as `F# minor`."""
    parts = (name or "").split()
    if len(parts) != 2 or parts[0][:1].upper() not in PITCH_CLASSES:
        return None
    tonic = PITCH_CLASSES[parts[0][0].upper()]
    tonic += sum(
        {"#": 1, "♯": 1, "b": -1, "♭": -1}.get(mark, 0) for mark in parts[0][1:]
    )
    return tonic % 12, "minor" if parts[1].lower() == "minor" else "major"


def scale_at(project: dict, tick: int) -> set[int] | None:
    """The pitch classes of the key in force at `tick`, or None where no key is written."""
    name = None
    points = project.get("harmony", {}).get("keys", {}).get("points") or []
    for point in sorted(points, key=lambda point: point["tick"]):
        if point["tick"] <= tick:
            name = point.get("key")
    key = parsed_key(name)
    if key is None:
        return None
    return {(key[0] + step) % 12 for step in (MINOR if key[1] == "minor" else MAJOR)}


def shift_keys(project: dict, semitones: int) -> None:
    """Moves every written key with the notes, so roman-numeral chords still name them."""
    for point in project.get("harmony", {}).get("keys", {}).get("points") or []:
        key = parsed_key(point.get("key"))
        if key is not None:
            names = MINOR_KEYS if key[1] == "minor" else MAJOR_KEYS
            point["key"] = f"{names[(key[0] + semitones) % 12]} {key[1]}"


def selected(project: dict, ids: list[int]) -> list[dict]:
    return [track for track in project["tracks"] if track["id"] in ids]


def shift_pitches(tracks: list[dict], semitones: int) -> int:
    count = 0
    for track in tracks:
        for clip in clips_of(track):
            for note in clip.get("notes") or []:
                note["pitch"] = min(127, max(0, note["pitch"] + semitones))
                count += 1
    return count


def wrong_notes(project: dict, tracks: list[dict], share: float, seed: int) -> int:
    """Moves `share` of the notes a semitone, to a pitch outside the key where one is written."""
    count = 0
    for track in tracks:
        for clip in clips_of(track):
            notes = clip.get("notes") or []
            rng = random.Random(f"{seed}:wrong:{share}:{track['id']}:{clip['id']}")
            for index in rng.sample(range(len(notes)), round(len(notes) * share)):
                note = notes[index]
                scale = scale_at(project, clip["start"] + note["start"])
                steps = [1, -1] if rng.random() < 0.5 else [-1, 1]
                outside = [
                    step
                    for step in steps
                    if scale is not None and (note["pitch"] + step) % 12 not in scale
                ]
                note["pitch"] = min(127, max(0, note["pitch"] + (outside or steps)[0]))
                count += 1
    return count


def quarter_grid(tracks: list[dict]) -> int:
    """One note a beat: onsets snapped down to the song's quarter notes, held to the next."""
    count = 0
    for track in tracks:
        for clip in clips_of(track):
            by_slot: dict[int, list[dict]] = {}
            first_onset: dict[int, int] = {}
            for note in sorted(clip.get("notes") or [], key=lambda note: note["start"]):
                at = clip["start"] + note["start"]
                slot = max(
                    0, at // TICKS_PER_QUARTER * TICKS_PER_QUARTER - clip["start"]
                )
                if first_onset.setdefault(slot, note["start"]) == note["start"]:
                    by_slot.setdefault(slot, []).append(note)
            slots = sorted(by_slot)
            kept = []
            for index, slot in enumerate(slots):
                following = slots[index + 1] if index + 1 < len(slots) else None
                for note in by_slot[slot]:
                    whole = -(-note["length"] // TICKS_PER_QUARTER) * TICKS_PER_QUARTER
                    room = following - slot if following is not None else whole
                    kept.append(dict(note, start=slot, length=max(1, min(room, whole))))
            before = {
                (note["start"], note["length"]) for note in clip.get("notes") or []
            }
            count += sum((note["start"], note["length"]) not in before for note in kept)
            count += len(clip.get("notes") or []) - len(kept)
            clip["notes"] = kept
    return count


def phrases(notes: list[dict]) -> list[list[dict]]:
    """Notes in order, cut where a beat or more of silence separates them."""
    result: list[list[dict]] = []
    for note in sorted(notes, key=lambda note: (note["start"], note["pitch"])):
        previous = result[-1][-1] if result else None
        if (
            previous
            and note["start"] - (previous["start"] + previous["length"]) < PHRASE_GAP
        ):
            result[-1].append(note)
        else:
            result.append([note])
    return result


def scrambled_pitch(tracks: list[dict], seed: int) -> int:
    """Deals each phrase's pitches again under the rhythm it had."""
    count = 0
    for track in tracks:
        for clip in clips_of(track):
            rng = random.Random(f"{seed}:scramble:{track['id']}:{clip['id']}")
            for phrase in phrases(clip.get("notes") or []):
                before = [note["pitch"] for note in phrase]
                after = before[:]
                rng.shuffle(after)
                if after == before and len(set(before)) > 1:
                    after = before[1:] + before[:1]
                for note, pitch in zip(phrase, after):
                    count += note["pitch"] != pitch
                    note["pitch"] = pitch
    return count


def no_performance(project: dict) -> int:
    """Removes every performance stage and levels each track's velocities, singers apart."""
    count = 0
    for track in project["tracks"]:
        if kind_of(track) not in ("instrument", "drum"):
            continue
        velocities = [
            note["velocity"]
            for clip in clips_of(track)
            for note in clip.get("notes") or []
        ]
        level = statistics.median(velocities) if velocities else None
        for clip in clips_of(track):
            count += len(clip.pop("transforms", None) or [])
            for note in clip.get("notes") or []:
                count += note["velocity"] != level
                note["velocity"] = level
    return count


def damaged(
    project: dict, name: str, melody: list[int], seed: int
) -> tuple[dict, int] | str:
    """`project` with the damage called `name`, and how much changed; or why it cannot apply."""
    result = copy.deepcopy(project)
    tune = selected(result, melody)
    pitched = [t for t in result["tracks"] if kind_of(t) in ("instrument", "singer")]
    basses = [
        t for t in pitched if is_bass(t) and t["id"] not in melody and has_notes(t)
    ]
    drums = [t for t in result["tracks"] if kind_of(t) == "drum" and has_notes(t)]
    if name == "transposed_up":
        shift_keys(result, 1)
        return result, shift_pitches(pitched, 1)
    if name == "no_performance":
        return result, no_performance(result)
    if name == "bass_tritone":
        return (result, shift_pitches(basses, 6)) if basses else "no bass track"
    if name == "drums_shifted":
        for track in drums:
            for clip in clips_of(track):
                clip["start"] += DRUM_SHIFT
        return (
            (result, sum(len(clips_of(t)) for t in drums)) if drums else "no drum track"
        )
    if not tune:
        return "no melody track"
    if name == "melody_semitone_up":
        return result, shift_pitches(tune, 1)
    if name == "wrong_notes_10":
        return result, wrong_notes(result, tune, 0.1, seed)
    if name == "wrong_notes_40":
        return result, wrong_notes(result, tune, 0.4, seed)
    if name == "quarter_grid":
        return result, quarter_grid(tune)
    if name == "scrambled_pitch":
        return result, scrambled_pitch(tune, seed)
    raise ValueError(f"unknown damage {name!r}")


def sung_notes(project: dict) -> list:
    return [
        clip.get("notes")
        for track in project["tracks"]
        if kind_of(track) == "singer"
        for clip in clips_of(track)
    ]


def write_copy(source: Path, project: dict, folder: Path) -> Path:
    """Writes `project` into `folder` beside a copy of the source project's `Audio/`."""
    folder.mkdir(parents=True, exist_ok=True)
    audio = source.parent / "Audio"
    if audio.is_dir() and not (folder / "Audio").exists():
        shutil.copytree(audio, folder / "Audio")
    path = folder / source.name
    path.write_text(json.dumps(project, ensure_ascii=False), encoding="utf-8")
    return path


def score_command(args: argparse.Namespace) -> None:
    source = args.project.resolve()
    project = frozen(json.loads(source.read_text(encoding="utf-8")))
    melody = melody_tracks(project, args.melody)
    names = args.only or ["base", *SCORE_DAMAGES]
    report = []
    for name in names:
        if name == "base":
            path = write_copy(source, project, args.out / name)
            sing = bool(sung_notes(project))
            report.append(
                {"name": name, "project": str(path), "changed": 0, "sing": sing}
            )
            continue
        outcome = damaged(project, name, melody, args.seed)
        if isinstance(outcome, str) or outcome[1] == 0:
            reason = outcome if isinstance(outcome, str) else "nothing to change"
            report.append({"name": name, "skipped": reason})
            continue
        path = write_copy(source, outcome[0], args.out / name)
        sing = sung_notes(outcome[0]) != sung_notes(project)
        report.append(
            {"name": name, "project": str(path), "changed": outcome[1], "sing": sing}
        )
    print(
        json.dumps({"melody": melody, "copies": report}, ensure_ascii=False, indent=1)
    )


def bar_seconds(bpm: float, numerator: int, denominator: int) -> float:
    return 60.0 / bpm * 4.0 * numerator / denominator


def reordered(audio, starts: list[int], length: int, order: list[int], fade: int):
    """Blocks of `length` frames at `starts`, laid end to end in `order` with crossfades.

    Each block is taken `fade` frames wide of its edges and ramped over them, so blocks laid in
    their own order add up to the audio they were cut from.
    """
    import numpy as np

    out = np.zeros((len(order) * length + 2 * fade, audio.shape[1]), dtype=np.float64)
    padded = np.pad(audio, ((fade, fade), (0, 0)))
    window = np.ones(length + 2 * fade)
    ramp = np.linspace(0.0, 1.0, 2 * fade, endpoint=False) if fade else np.zeros(0)
    window[: 2 * fade] = ramp
    window[len(window) - 2 * fade :] = 1.0 - ramp
    for position, block in enumerate(order):
        piece = padded[starts[block] : starts[block] + length + 2 * fade]
        at = position * length
        out[at : at + len(piece)] += piece * window[: len(piece), None]
    return out[fade : fade + len(order) * length]


def audio_damages(audio, rate: int, bar: float, seed: int) -> dict:
    """Every audio damage of `audio` (frames by channels), by name; None where it cannot apply."""
    import numpy as np
    from scipy import signal

    frames = round(bar * rate)
    bars = len(audio) // frames
    fade = round(0.005 * rate)
    tail = audio[bars * frames :]
    result: dict = {"identity": audio.copy()}
    for name, block in (("bars_shuffled", 1), ("phrases_shuffled", 8)):
        count = bars // block
        if count < 3:
            result[name] = None
            continue
        rng = random.Random(f"{seed}:{name}")
        order = list(range(count))
        while order == sorted(order):
            rng.shuffle(order)
        starts = [index * block * frames for index in range(count)]
        body = reordered(audio, starts, block * frames, order, fade)
        rest = audio[count * block * frames : bars * frames]
        result[name] = np.concatenate([body, rest, tail])
    if bars >= 8:
        first = bars // 3
        starts = [first * frames]
        body = reordered(audio, starts, 4 * frames, [0] * -(-bars // 4), fade)
        result["four_bar_loop"] = np.concatenate([body[: bars * frames], tail])
    else:
        result["four_bar_loop"] = None
    peak = float(np.max(np.abs(audio))) or 1.0
    result["clipped"] = np.clip(audio / peak * 10 ** (18 / 20), -1.0, 1.0) * peak
    lowpass = signal.butter(8, 3000.0, "lowpass", fs=rate, output="sos")
    result["lowpassed"] = signal.sosfiltfilt(lowpass, audio, axis=0)
    return result


def audio_command(args: argparse.Namespace) -> None:
    import soundfile

    audio, rate = soundfile.read(args.wav, always_2d=True, dtype="float64")
    bar = bar_seconds(args.bpm, args.numerator, args.denominator)
    args.out.mkdir(parents=True, exist_ok=True)
    report = []
    for name, samples in audio_damages(audio, rate, bar, args.seed).items():
        if samples is None:
            report.append({"name": name, "skipped": "too few bars"})
            continue
        path = args.out / f"{args.stem}__{name}.wav"
        soundfile.write(path, samples, rate, subtype="FLOAT")
        report.append({"name": name, "wav": str(path)})
    print(
        json.dumps({"bar_seconds": bar, "copies": report}, ensure_ascii=False, indent=1)
    )


def constant(points: list[dict], key: str):
    """The one value a point map holds, or None when it changes."""
    values = [point[key] for point in points]
    return values[0] if values and all(value == values[0] for value in values) else None


def candidate(folder: Path, min_bars: int) -> dict | None:
    """A finished workshop candidate as a base, or None when it cannot be one."""
    song, record = folder / "song" / "song.auris", folder / "production.json"
    if not song.is_file() or not record.is_file():
        return None
    project = json.loads(song.read_text(encoding="utf-8"))
    roles = json.loads(record.read_text(encoding="utf-8")).get("roles") or {}
    melody = melody_tracks(project, roles.get("foreground") or [])
    bpm = constant(project.get("tempo_map", {}).get("points") or [], "bpm")
    signature = constant(project.get("signatures", {}).get("points") or [], "signature")
    signature = signature or {"numerator": 4, "denominator": 4}
    end = max(
        (
            clip["start"] + max(clip.get("length", 0), clip.get("loop_end") or 0)
            for track in project["tracks"]
            for clip in clips_of(track)
        ),
        default=0,
    )
    bar = TICKS_PER_QUARTER * 4 * signature["numerator"] // signature["denominator"]
    if not melody or bpm is None or end // bar < min_bars:
        return None
    return {
        "song": str(song),
        "melody": melody,
        "vocal": any(kind_of(track) == "singer" for track in selected(project, melody)),
        "bpm": bpm,
        "numerator": signature["numerator"],
        "denominator": signature["denominator"],
        "bars": end // bar,
        "style": project.get("style"),
    }


def bases_command(args: argparse.Namespace) -> None:
    threads = sorted(path for path in args.threads.iterdir() if path.is_dir())
    random.Random(args.seed).shuffle(threads)
    bases = []
    for thread in threads:
        numbered = sorted(
            (path for path in thread.iterdir() if path.name.isdigit()),
            key=lambda path: int(path.name),
            reverse=True,
        )
        found = next(
            (
                (path, base)
                for path in numbered
                if (base := candidate(path, args.min_bars)) is not None
            ),
            None,
        )
        if found is None:
            continue
        conversation = thread / "conversation.json"
        request = None
        if conversation.is_file():
            messages = json.loads(conversation.read_text(encoding="utf-8")).get(
                "messages"
            )
            request = next((m["text"] for m in messages or [] if m.get("user")), None)
        bases.append(
            {"id": f"{thread.name}-{found[0].name}", "request": request, **found[1]}
        )
    args.out.write_text(
        json.dumps(bases, ensure_ascii=False, indent=1), encoding="utf-8"
    )
    vocal = sum(base["vocal"] for base in bases)
    print(f"{len(bases)} bases: {vocal} vocal, {len(bases) - vocal} instrumental")


def main() -> None:
    parser = argparse.ArgumentParser(description=__doc__.split("\n")[0])
    commands = parser.add_subparsers(dest="command", required=True)
    bases = commands.add_parser("bases", help="list workshop candidates to damage")
    bases.add_argument("threads", type=Path)
    bases.add_argument("--out", type=Path, required=True)
    bases.add_argument("--min-bars", type=int, default=32)
    bases.add_argument("--seed", type=int, default=0)
    bases.set_defaults(run=bases_command)
    score = commands.add_parser("score", help="write damaged copies of a saved project")
    score.add_argument("project", type=Path)
    score.add_argument("--melody", type=int, nargs="*", default=[])
    score.add_argument("--out", type=Path, required=True)
    score.add_argument("--only", nargs="+", choices=["base", *SCORE_DAMAGES])
    score.add_argument("--seed", type=int, default=0)
    score.set_defaults(run=score_command)
    audio = commands.add_parser("audio", help="write damaged copies of a render")
    audio.add_argument("wav", type=Path)
    audio.add_argument("--bpm", type=float, required=True)
    audio.add_argument("--numerator", type=int, default=4)
    audio.add_argument("--denominator", type=int, default=4)
    audio.add_argument("--out", type=Path, required=True)
    audio.add_argument("--stem", required=True)
    audio.add_argument("--seed", type=int, default=0)
    audio.set_defaults(run=audio_command)
    args = parser.parse_args()
    args.run(args)


if __name__ == "__main__":
    main()
