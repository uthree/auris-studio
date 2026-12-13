# Agent audio delivery

[日本語](agent-audio-delivery.ja.md)

The saved-project MCP tools and the live rig agent use the same session command for
whole-mix normalization. A sound search result identifies a sound, but its fader value does
not predict the sound's output level. After `set_instrument` or `setup_tracks`, measure the
mix again before adjusting or exporting it.
Choose the named instrument within each physical family, such as Physical Whistles /
Concert Flute. Search, audition and track setup use the same patch. `setup_tracks`
echoes the requested sound IDs so the agent can verify its choices.

Audio lint measures the complete mix at the project sample rate, including the release
tail. The summary reports the rate, sample peak, true peak and integrated loudness.
Track diagnostics use 24 kHz. The agent can page through the same revision without
rendering again. Verify the delivered file separately after any export processing.

## Set a measurable goal

Choose an integrated loudness target and a true-peak ceiling for each delivery. For example,
the agent comparison experiments used -23 LUFS and -1 dBTP. Those are experiment settings,
not defaults for every song. Use `analyze` to measure the current saved project. On the live
rig path, `inspect_audio` measures a short excerpt; `normalize_mix` measures the entire
arrangement. Every live backend can export that unsaved snapshot.

`normalize_mix` moves source faders together. If a source fader is automated, it
instead adjusts a dedicated Gain & Pan insert before the final master limiter, or at
the end of the chain without one. Repeated calls reuse this insert while it stays
active in that position and free of automation. The master fader, notes and automation
lanes stay intact. True-peak and gain limits may
prevent the requested LUFS; the tool reports the measured result rather than claiming the
target was met.

## Check the encoded file

`render` decodes each file it wrote and reports its measured loudness, sample peak, estimated
true peak, full-scale sample count, final half-second RMS, and SHA-256. Its earlier render
peak is measured before encoding; the encoded inspection is the result to use for delivery.
Run `verify_render` with the absolute output path and the chosen target to get a delivery
PASS or FAIL. For a fade ending, supply `ending_rms_max_db`, such as -60 dBFS. Omit that
limit for an intentional loop or hard cut. A full-scale sample count above zero indicates
possible integer saturation; inspect and adjust before delivering the file. `verify_render`
never changes the file.

## Export the unsaved document

The built-in Claude, Codex and native API agents share `render`, `preview`,
`export_midi` and `verify_render` with saved-project MCP. Saved calls add only
`project`; live calls need no save or project path. For a WAV mix:

```json
{"destination":{"kind":"mix","path":"/absolute/new-mix.wav"},"bit_depth":24}
```

Use destination `{"kind":"stems","folder":"/absolute/new-stems"}` for stems.
The mix path's extension names the format (`.wav`, `.flac`, `.mp3`, `.ogg`); `format` names it
for a folder, and `bit_depth` applies to WAV and FLAC only.
An optional `range` is `{"start_bar":1,"bars":4}`; omit it for the whole arrangement.
`include_tail` defaults to false. `preview` requires a range of at most 120 seconds
and creates a protected 24 kHz WAV under the document's preview folder.
`export_midi` takes an absolute `output` path for the current instrumental score.
`export_timeline` writes when sections, bars and lyrics fall, in seconds and frames; see
[the song timeline](song-timeline.md).

Encoding, rendering and encoded-file measurement run off the UI thread. Private
stages are published only after document ownership, revision, cancellation and
asset guards are checked. Existing output files are refused. A stale or stopped
operation drops its stages and leaves existing files untouched. Export does not
save or change the score. Results identify published files and exact byte hashes;
a multi-stem publication failure reports any files already published.

### Game audio

Lay sound effects or cues out one per section on the structure lane and render them with
destination `{"kind":"sections","folder":"sfx/v1"}`: one file per section, named by its label
and numbered when a label repeats. Each section runs to the next one without the tail that
would run into it, and the last keeps its tail. Each file can then be shaped:

| Field | What it does |
| --- | --- |
| `trim_silence` | Cuts silence under -60 dBFS from both ends, keeping 1 ms before the sound. |
| `mono` | Folds to one channel, the mean of the channels. |
| `normalize_peak_db` | Scales each file so its sample peak reaches this level, -40..0 dBFS. |
| `normalize_lufs` | Scales each file to this integrated loudness, -40..-6 LUFS, holding the true peak under -1 dBTP. A file needs 0.4 s of sound to have one; use the peak for short effects. |

```json
{"destination":{"kind":"sections","folder":"sfx/v1"},"format":"ogg","trim_silence":true,"mono":true,"normalize_peak_db":-1}
```

Trimming and normalisation apply to a mix or to sections, never to stems, which must stay
aligned and balanced. Without normalisation the files share one attenuation, so their levels
stay where the mix put them; with it each file is held to `ceiling_db` on its own. Every
result names its `section` and reports what `shaping` did. The ceiling is checked on the
decoded file, so a lossy file whose codec overshoots is encoded again a little quieter.

Music that loops in a game takes `"intro_loop":true` on a mix: the file is the lead-in before
the cycle region, then exactly one cycle rendered warm, so the reverb and the releases ringing
over the loop's end are already sounding at its start. The loop points are written in, as Ogg
`LOOPSTART` and `LOOPLENGTH` or a WAV `smpl` chunk, and the result reports `loop_start_frames`.
It needs looping on and a cycle region holding all the music, and a `.wav` or `.ogg` mix; it
refuses stems, sections, `trim_silence` (which would move the loop), `range`, `include_tail`
and `analysis`. Normalisation and `mono` still apply.

```json
{"destination":{"kind":"mix","path":"bgm/field.ogg"},"intro_loop":true,"normalize_lufs":-16}
```

`verify_render` takes `path`, optional `target_lufs`, `ceiling_db` (default -1),
`tolerance_lu` (default 1) and `ending_rms_max_db`. It measures the encoded file
without rendering the project again. Its PASS/FAIL verdict is separate from listening.

## Inspection and audition

`inspect_audio` returns the same measurements and PNG through saved MCP and the live
host. `preview` uses a 24 kHz protected PCM16 WAV; its reported attenuation applies
only to the audition. The mix and exported delivery settings remain unchanged.
`listen` delivers rendered bars to a model that takes audio input; a returned
`audition_id` in `compare_to` delivers before and after at a common protective gain.
See [letting the agent hear the song](agent-listening.md).
