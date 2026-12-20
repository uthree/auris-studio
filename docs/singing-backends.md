# Singing backends

[日本語](singing-backends.ja.md)

`auris-singer` renders a common `SingerFrames` timeline and, when needed, its parallel
`SingerScore` through a `SingingBackend`. The session loads a `VoiceModel` facade and does not
depend on a concrete model layout. This keeps model
discovery, caching, speaker selection, previewing, take rendering, and WAV output identical across
backends.

## Setup guide

The project chooser's **Setup Guide → Singing Voices** provides download and
preparation links for VOICEVOX Engine, DiffSinger voicebanks and LeapSinger models,
alongside the corresponding setup windows. Download and extract the files first,
then register the connection or voice in Auris. VOICEVOX updates come from the Engine
releases; stop the old Engine before starting a replacement. DiffSinger and LeapSinger
updates come from each model's publisher. Keep matching acoustic models, dictionaries
and vocoders together, follow the voice's usage terms, and test the replacement before
using it in a project. The LeapSinger preparation commands below produce the manifest
that its setup window opens.

## DiffSinger voicebanks

Choose the voicebank's `dsconfig.yaml`. The backend reads the OpenUtau deployment fields
`phonemes`, `acoustic`, and `vocoder`, runs the acoustic ONNX model, then sends its mel output and
the track's F0 curve through the ONNX vocoder. A voicebank placed as a child folder of any configured
Voices directory appears on the library shelf automatically.

The vocoder must be bundled in the voicebank as `dsvocoder/vocoder.yaml` plus the ONNX file named
by its `model` field, or be in a folder relative to the voicebank named by `vocoder`. Acoustic and
vocoder sample rate, hop size, and mel-bin count must match. Base-10 and natural-log mel outputs are
converted when necessary.

Phoneme dictionaries can be line-based text or JSON token-to-ID maps. JSON IDs are preserved,
including the reserved padding ID and sparse tables. Multiple spellings can share one
embedding ID. Auris keeps the spelling for language and vowel lookup in each model.
Japanese IPA is mapped to the voicebank's
Japanese tokens, including `ja/` language prefixes. With `use_lang_id`, the `languages` JSON file
supplies each token's language ID. `speakers` names little-endian float32 `.emb` files of
`hidden_size` values; their order becomes Auris' speaker selection order.

Voicebanks using energy, breathiness, voicing or tension embeddings run their linguistic encoder
and variance predictor before the acoustic model. These are named by `linguistic` and `variance`
in `dsvariance/dsconfig.yaml`, or in the main configuration when no separate variance configuration
exists. The predictor has its own phoneme dictionary and speaker embeddings. Both phoneme-duration
and word-duration linguistic encoders are supported, on the acoustic model's frame grid.
Word grouping uses `dsdict.yaml` vowel types when supplied, and Japanese vowel aliases otherwise.
The duration predictor uses the score's groups directly. It skips the pronunciation
dictionary, as do encoders that take phoneme durations only. Auxiliary
paths such as `../shared/model.onnx` are resolved relative to their configuration; background
loading requires their canonical targets to remain inside the selected voicebank folder.

For score renders, an optional `dsdur/dsconfig.yaml` supplies a linguistic encoder and
a duration predictor (`dur`). Auris fits the predicted phoneme lengths to the score,
placing pickup consonants before the vowel beat when space permits. Across a rest, pickup consonants retain their host length
within the available pause. Between sung notes, Auris reserves that length when the
preceding syllable has room for it. Notes with explicit
phoneme lengths retain their timing. For Japanese lyrics, a gap following a written
trailing sokuon reserves the closure, just like a separate sokuon note.
The duration predictor keeps the next single consonant within its host
allocation and limits /t/, /k/ and /p/ to about 40 ms at full strength by default.
An optional `sokuon_ms` section in the main bank config sets targets in
milliseconds (1–200) for a single consonant after this closure. For example:

```yaml
sokuon_ms:
  "*": {sh: 88}
  alto: {sh: 96, k: 50, p: 48}
```

A matching speaker name replaces the entire wildcard profile. Omitted
consonants use the default timing. Supported keys are `t`, `k`, `p` and
`sh` (ɕ). The target is capped by the closure duration and half the
syllable time left after reserving the next pickup, on the model frame grid.
These values are examples for auditioning a bank.
Set `predict_dur: false` in the main bank config
to keep the host timings.

Auris also detects an optional `dspitch/dsconfig.yaml`. Its `linguistic` and
`pitch` ONNX graphs use the acoustic frame grid. The predictor receives separate note and
phoneme durations, MIDI keys and, when supported, rest flags and full expressiveness.
Auris applies the track's tuning and pitch edits to the predicted contour before variance,
acoustic and vocoder inference. The take retains that contour for inspection.

Set `pitch_strength: 0.5` in the **main** `dsconfig.yaml` to halve the predicted
deviation from each written pitch in semitones. The range is 0 to 1 (default 1).
Zero or `predict_pitch: false` uses the host pitch, as do banks without a pitch model.
Two more optional settings in the same file accept 0 to 1 and default to 1.

- `sustain_strength` scales pitch deviations further inside held notes, including
  vibrato and pitch drift. It preserves attacks, releases and notes up to 300 ms.
  For a wide vibrato, try 0.45 with `pitch_strength: 1` to keep the transitions.
- `duration_strength` blends phoneme boundaries between host and predictor timing.
  Try 0.5 for less anticipation. Zero skips duration prediction. Explicit timing
  stays fixed at all strengths.

Reload the bank after changing these settings. Direct frame renders keep both supplied
pitch and timing. Pitch is extended through silence in
log-frequency space, and the frame dynamics scale the synthesized waveform. Optional key-shift
and speed embeddings receive neutral values. Modern scalar `steps`/`depth` and legacy one-element
`speedup`/`depth` inputs are accepted; depth respects the voicebank's `max_depth`. DiffSinger graphs
use ONNX Runtime's basic optimization because extended optimization has crashed while loading
trained diffusion graphs. Automatic acceleration retries on CPU if GPU
inference refuses a graph.

DiffSinger's exported graphs generate random noise internally and do not accept Auris' render
seed. A saved audio take preserves the rendered performance.

The settings' **Set Up DiffSinger…** button opens the supported deployment fields, validates that
the phoneme table, acoustic model, and vocoder configuration exist, and writes `dsconfig.yaml`
into the chosen voicebank folder. The resulting voice appears on the shelf with a **DiffSinger**
badge. Saving the form preserves existing speaker, language, variance and other deployment fields.

### Real-model verification

The opt-in test runs a trained acoustic model, its variance predictor when required, and its
vocoder, checking the exact waveform length, finite samples and a nonzero RMS/peak:

```powershell
$env:AURIS_DIFFSINGER_TEST_CONFIG = 'C:/Voices/OpenCpop/dsconfig.yaml'
$env:AURIS_DIFFSINGER_TEST_WAV = 'C:/renders/diffsinger.wav'
cargo test -p auris-singer --test diffsinger_real -- --ignored --nocapture
```

The output folder must already exist. The optional WAV setting also writes a parallel
`.frames.json`, which can be rendered through the session and CLI:

```powershell
cargo run -p auris-cli -- sing-frames C:/renders/diffsinger.frames.json --voice C:/Voices/OpenCpop/dsconfig.yaml --acceleration cpu -o C:/renders/diffsinger-cli.wav
```

`AURIS_DIFFSINGER_TEST_ACCELERATION=auto` exercises the desktop's default processor selection;
the test defaults to CPU. CI uses tiny arithmetic ONNX contracts for dictionaries, new and old
controls, both linguistic encoders, variance curves, speakers, languages, dynamics and
cancellation. Regenerate them with
`uv run crates/auris-singer/tests/fixtures/diffsinger/generate.py`.

The real-model probe uses three pitched `a` vowels, so it verifies synthesis rather than lyric
pronunciation quality. On Windows, the public
[OpenCpop deployment](https://huggingface.co/spaces/SJTU/diffsinger-webui/tree/main/models/OpenCpop)
produced 87,040 finite samples at 44,100 Hz (1.974 seconds), through its trained linguistic,
variance and acoustic graphs and NSF-HiFiGAN vocoder. In the automatic-acceleration run,
autocorrelation estimates of the three notes were 261.65, 329.78 and 392.11 Hz, within 0.9 cents
of their written pitches; RMS was 0.01249. The acoustic configuration was used unchanged.
Deployment conventions follow the
[DiffSinger acoustic exporter](https://github.com/openvpi/DiffSinger/blob/main/deployment/exporters/acoustic_exporter.py),
[variance exporter](https://github.com/openvpi/DiffSinger/blob/main/deployment/exporters/variance_exporter.py)
and [OpenUtau renderer](https://github.com/stakira/OpenUtau/blob/master/OpenUtau.Core/DiffSinger/DiffSingerRenderer.cs).

## LeapSinger voices

Choose a `NAME.leapsinger.json` entry. Auris runs the exported LeapSinger acoustic model and
NHVSing vocoder directly through ONNX Runtime; rendering needs neither Python nor a running
server. A voice folder containing the entry appears in the configured Voices library with a
**LeapSinger** badge.

### Prepare the models

Obtain a checkpoint from the [LeapSinger model release](https://github.com/wavtechyukky/LeapSinger/releases/tag/v0.1.0)
and export it using the upstream repository. The procedure below was verified against upstream
commit `6c99e2b4194def02888ada33c20198a16bca2eb5` and its bundled NHVSing V3.2.1 models.
It exposes all three checkpoint speakers:

```sh
git clone https://github.com/wavtechyukky/LeapSinger
cd LeapSinger
git checkout 6c99e2b4194def02888ada33c20198a16bca2eb5
uv venv --python 3.11
uv pip install -e ".[export]" --torch-backend=auto
uv run python -m export.cli \
  --ckpt models/3singer_ritsu3style_uv_gan2d.pth \
  --out auris-voice --model-name acoustic \
  --variant full --speaker embed --num-steps 1
uv run python /path/to/auris-studio/tools/leapsinger/prepare.py \
  --upstream . --checkpoint models/3singer_ritsu3style_uv_gan2d.pth \
  --output auris-voice --name "LeapSinger singers" \
  --speaker-names "御丹宮くるみ" "夏目悠李" "波音リツ"
```

`models/` above is where the downloaded checkpoint was extracted. This produces
`auris-voice/acoustic.onnx`. The packaging helper copies `checkpoints/nhv_v3_2_1.onnx`,
the acoustic release's text credits and terms, and the checkpoint's exact phoneme dictionary
into `auris-voice/`. It writes `singer.leapsinger.json` with the projected speaker vectors.
Native DFT is enabled by the latest upstream exporter by default; keep it enabled for portable
ONNX Runtime inference. The dictionary contains one phoneme per line; blank
lines and text after `#` are ignored, and the first phoneme must be `pau`. Its order defines the
model's token IDs, so use the vocabulary from that checkpoint's `config["phonemes"]`, or the
dictionary distributed with that model. A newer repository dictionary may have a different
number or order of tokens.

For a baked single speaker, export with `--speaker bake --spk-id 0 --spk-name singer` and pass
`--acoustic acoustic.singer.onnx --baked` to the helper. A minimal baked entry looks like this:

```json
{
  "format_version": 1,
  "name": "LeapSinger singer",
  "acoustic": "acoustic.singer.onnx",
  "vocoder": "nhv_v3_2_1.onnx",
  "phonemes": "ja.phonemes",
  "variant": "full",
  "sample_rate": 44100,
  "hop_size": 256,
  "num_mel_bins": 128
}
```

File paths are relative to this entry. `variant`, `sample_rate`, `hop_size`, and `num_mel_bins`
default to the values shown. In **Settings → Singing → Set Up LeapSinger…**,
open the generated entry or choose its folder. Edit the name and acoustic, vocoder and dictionary
paths; choose the full or DiffSinger layout and its matching hop. The full layout fixes the hop
to 256. Existing speaker names and projected embeddings are preserved when saving.
**Test Synthesis** loads both models on a worker and checks a short vowel on CPU.
**Register Voice** validates the ONNX input/output contracts, saves the entry atomically, adds
its folder to the voice library and refreshes cached metadata. Conflicting edits require opening
the entry again. Files must resolve inside the voice folder so automatic rendering remains portable.
The shelf uses the manifest's voice name, allowing several banks to keep the same entry filename.
The same entry can be selected with **Track → Choose Voice…**, the CLI or model tools.

The code is MIT-licensed; the distributed acoustic checkpoints and NHVSing weights have their
own terms. Keep the release's credits and accompanying terms with the voice and follow their
restrictions on output and redistribution. See the
[LeapSinger license notice](https://github.com/wavtechyukky/LeapSinger/blob/6c99e2b4194def02888ada33c20198a16bca2eb5/LICENSE)
and [NHVSing weight terms](https://github.com/wavtechyukky/NHVSing#weight-licensing).

### Export variants and speakers

The `full` variant uses the native hop-256 grid and carries an explicit voiced/unvoiced curve.
For the UV-free checkpoint `3speaker_gan2d.pth`, export with `--variant diffsinger --hop 256`
and set `"variant": "diffsinger"` in the entry. A hop-512 export uses `--hop 512`,
`"hop_size": 512`, and `nhv_v3_2_1x.onnx`. Pass `--variant diffsinger --hop 512` to the
packaging helper too. Both acoustic and vocoder must use the same grid.

A baked-speaker export, or a single-speaker export using `--speaker none`, appears as one speaker
named by `name`. To expose several speakers from a graph exported with `--speaker embed`, add a
`speakers` array. Each object has a `name` and an `embedding` array of floating-point values.
Generate each array with upstream `export.spk_embed.speaker_vector(model, speaker_id).tolist()`
after `infer.load_acoustic` loads the checkpoint. These are the projected vectors of size
`model.hidden`, rather than the checkpoint's raw speaker-bank rows. The graph requires every
entry to carry a complete vector; array order defines the speaker IDs in Auris. See the
[upstream speaker helper](https://github.com/wavtechyukky/LeapSinger/blob/6c99e2b4194def02888ada33c20198a16bca2eb5/export/spk_embed.py).

### Real-model verification

The opt-in test renders three pitched `a` vowels for every speaker, asserting exact sample count,
finite and audible audio, periodicity and pitch within 30 cents. Optional output writes each
speaker's WAV and a shared `.frames.json` timeline:

```powershell
$env:AURIS_LEAPSINGER_TEST_MODEL = 'C:/Voices/LeapSinger/singer.leapsinger.json'
$env:AURIS_LEAPSINGER_TEST_WAV = 'C:/renders/leapsinger.wav'
cargo test -p auris-singer --test leapsinger_real -- --ignored --nocapture
```

The output folder must exist. `AURIS_LEAPSINGER_TEST_ACCELERATION=auto` exercises the desktop's
default processor selection; the test defaults to CPU. The frames can also pass through the
session and CLI:

```powershell
cargo run -p auris-cli -- sing-frames C:/renders/leapsinger.frames.json --voice C:/Voices/LeapSinger/singer.leapsinger.json --acceleration cpu -o C:/renders/leapsinger-cli.wav
```

On Windows, the v0.1.0 full/embed model with NHVSing V3.2.1 generated 62,208 samples per speaker
at 44,100 Hz, on both CPU and automatic acceleration. Automatic selection also completed on CPU
on this machine. The measured pitches were within one cent
of 261.63, 329.63 and 392.00 Hz. The UV-free DiffSinger/baked export with hop 512 and V3.2.1x
also passed, generating 62,976 samples. These vowel probes verify the inference pipeline and
speaker inputs; they do not measure lyric pronunciation quality. Ordinary CI uses the small
arithmetic ONNX graphs in `auris-singer/tests/fixtures/leapsinger` for tensor-contract coverage.

### Rendering and saved takes

LeapSinger consumes Auris' manual IPA corrections and phoneme timing pins. The backend maps
Japanese IPA to the model's tokens, interpolates pitch gaps in log-frequency space, derives
voiced flags from the phoneme classes, and applies the track's energy curve to the vocoder output.
Long scores are rendered in bounded chunks and placed on the original frame timeline.

The upstream acoustic and vocoder graphs generate noise internally and do not accept a render
seed. Re-rendering the same score can therefore change the waveform. The rendered take remains
an audio file in the project, preserving the performance that was saved. The tensor layouts and
noise behavior follow the upstream
[export wrappers](https://github.com/wavtechyukky/LeapSinger/blob/6c99e2b4194def02888ada33c20198a16bca2eb5/export/wrappers.py)
and [excitation graph](https://github.com/wavtechyukky/LeapSinger/blob/6c99e2b4194def02888ada33c20198a16bca2eb5/export/excitation_onnx.py).

## Measured range

A voice model sings wherever it is told to, and does not say where it stops following. Auris
therefore measures each speaker once: `Session::measure_voice_range` sings a chromatic run from
C2 to C6 on あ, い and ら, reads every note back with YIN, and keeps two spans in
`voice_ranges.json` in the configuration folder.

* **Usable** — the longest run of notes whose pitch, on at least two of the three vowels, lies
  within a quarter tone of the written note. The pitch is the median of every frame, voiced or
  breathy, so a voice that frays without changing pitch keeps its notes here. Octave errors count
  as misses.
* **Comfortable** — the part of the usable span that stays clean on every vowel, judged against
  the speaker's own median roughness rather than one fixed limit, so a whispering style is not
  marked rough everywhere.

The music linter warns about sung notes outside the usable span, and generated vocal melodies keep
to the comfortable one. The agent's `list_voices` shows both, and `measure_voice_range` measures a
voice it has not seen. From the command line:

```powershell
cargo run -p auris-cli -- voice-range "C:/Voices/VOICEVOX singer.voicevox.json"
```

With VOICEVOX Engine 0.26.2, every style whose pitch comes from the shared singing query model
measured usable E3–G5: below it the model's pitch runs sharp by up to three octaves, above it an
octave flat. The comfortable span is where the styles differ — E3 for the male voices measured and
roughly B3–C4 for most female ones, whose low notes turn breathy. A full measurement of seventeen
styles took about four minutes. A measurement is looked up by the voice file's path and speaker
name, so measure again after editing the file; a new version of the probe discards the old
measurements.

The [voice map](voice-map.md) shows a speaker's measured range beside how it sounds, and the
agent's `search_voices` checks a melody span against it.

## Adding a curve predictor

`auris_singer::CurveGenerator` is the common interface for a backend that predicts pitch,
energy, or both. `SOURCES: CurveSources` declares each independently as `Host` or `Backend`.
Expose those sources through `VoiceCapabilities::curves`; format defaults live in
`BackendKind::capabilities`, and `SingingBackend::capabilities` can override them for a loaded
model, including a native Auris model with an optional predictor.
Such predictors can also override `CurveGenerator::curve_sources` per instance; report the
same value in the loaded model's capabilities so frame sampling and prediction agree.

Implement `generate_curves` to return a `CurvePrediction<Context>` with the base performance,
before applying the user's edits. Each predicted array includes its declared leading and
trailing context frames on the input frame clock. Leave host-owned arrays as `None`. `Context`
keeps whatever the decoder needs: phoneme timing, an HTTP query, or model tensors. The shared
code does not interpret it.

During synthesis, call `prepare_curves` with the score, parallel frames, speaker and seed.
It validates lengths and numeric values, applies relative pitch edits and energy multipliers
to predictions, and copies host-owned acoustic curves unchanged. Decode the returned
`PreparedCurves` together with its context, then trim the declared context from the waveform.
Keep progress and cancellation at the backend's existing inference boundaries.

The session samples frames with `render_frames_with_sources` using the loaded model's
capabilities. For backend-owned pitch it omits the automatic glide; for backend-owned energy
it omits the generic phoneme levels and attack/release. This avoids applying articulation
twice while retaining bends, ornaments, velocity and expression. Cold metadata reads use the
format defaults; a full render loads the model before sampling its inputs.

## VOICEVOX Engine

Start a [VOICEVOX Engine](https://github.com/VOICEVOX/voicevox_engine), then place a file named
`NAME.voicevox.json` in a configured Voices
directory (or choose it from the voice picker). The file is connection metadata, not a voicebank:

```json
{
  "format_version": 1,
  "name": "VOICEVOX singer",
  "url": "http://127.0.0.1:50021",
  "sample_rate": 24000,
  "frame_rate": 93.75,
  "styles": [
    {
      "name": "Singer / normal",
      "query_style_id": 6000,
      "decode_style_id": 3001
    }
  ]
}
```

`url`, `sample_rate`, and `frame_rate` default to the standard local Engine values shown above.
Find the two style IDs in `GET /singers`: `query_style_id` must name a `sing` or
`singing_teacher` style, while `decode_style_id` must name a `frame_decode` style. Multiple entries
become speaker choices in Auris Studio.

The backend sends the lyric-bearing score to `POST /sing_frame_audio_query`, preserves the
Engine's pitch contour, unvoiced frames and phoneme volume balance, and sends the query to
`POST /frame_synthesis`. The Engine must be running when rendering. Raw `SingerFrames` files do
not contain lyrics and therefore cannot be rendered through this backend; full singer tracks and
note previews can.

Written bends and ornaments shift the predicted pitch relative to each note's key; velocity
and expression scale the decoded audio. The Engine's predicted volume is sent unchanged: the
decoder reads it as articulation rather than level, and a quieter volume makes it sing a
different consonant (see [VOICEVOX pronunciation checks](voicevox-pronunciation.md)). The gain
is interpolated between frame centres, so a change of velocity between notes does not click.
Auris does not add its generic glide or note
attack/release envelope to this backend. Controls extend into rests so the Engine can sound
anticipatory consonants without being muted by the host's note boundaries. Existing audio
takes stay as recorded; render the singer track again to hear this behavior.
Consonants that anticipate their vowel inside the previous note also use the incoming note's
velocity, expression and pitch edits. A quiet or bent preceding note does not change them.

A standalone prolonged-sound mark (`ー`) is expanded to the preceding vowel only in the
outgoing score: `こ・ー・ひ・ー` is sent as `こ・オ・ひ・イ`. Notes, rests, pitches,
durations and the saved lyrics remain unchanged. A mark without a preceding vowel is reported
with its note number. HTTP failures include the Engine's explanation, such as the lyric it
refused, instead of only a status code.

Half-width kana, decomposed voiced marks, and surrounding whitespace are normalized in the
outgoing lyrics too (` ｶﾞ ` becomes `ガ`). Multi-mora lyrics are divided across the note's
existing frame duration for the Engine. Extended single moras such as `スィ`, `クォ` and `キェ`
remain single moras, retaining their consonant instead of being split into extra syllables.

VOICEVOX Engine 0.25.2 can truncate a consonant to half the preceding rest, making a two-frame
gap leave only about 11 ms for the consonant. Auris predicts consonant lengths with internal
rests connected to the preceding note. Gaps too short for the predicted consonant stay
connected; longer pauses are restored without predicting consonant lengths again. Pitch and
volume are recalculated for the restored phoneme timeline. The saved notes, vowel onsets and
total duration stay fixed. Existing takes need to be rendered again to hear this correction.
If a consonant fills a short preceding note completely, Auris reserves one frame for that
note's vowel. A one-frame note directly before a consonant cannot fit both sounds on this
grid and is reported with its note number; lengthen that note. Boundary rests receive padding
automatically. Zero-length events, invalid MIDI keys, and rests with lyrics are also reported
before transmission.

The connection's output sample rate must divide into whole samples per Engine frame. Use
24000 or 48000 Hz for the standard 93.75 fps Engine; 44100 Hz cannot represent this grid exactly
and is rejected when loading the connection. This is the voice connection's rate, independent
of the project's audio output rate.

The **Settings → Singing → Set Up VOICEVOX…** button opens a connection editor for the Engine URL
and default singing style. The same screen can start the local Engine, check `/version` and
`/singers`, and save a `*.voicevox.json` entry into Auris Studio's managed Voices folder (the
Engine executable itself is chosen in **Settings → Singing → VOICEVOX Engine**). Each singing style
the Engine offers then appears on the shelf as a voice of its own, with a **VOICEVOX** badge and
the style's face; choosing one saves that style into the entry. Only an Engine on this machine
(loopback) is asked for its singers automatically; a connection to another machine lists the styles
it has saved.

### Starting and stopping the Engine

Auris can run the Engine for you, so VOICEVOX does not have to be opened first. **Settings →
Singing → VOICEVOX Engine** shows whether an Engine answers at
`http://127.0.0.1:50021`, which executable Auris would start, and **Start**, **Stop** and
**Restart**. The executable is found where VOICEVOX installs it — an Engine installed from a
`.vvpp` package under the VOICEVOX editor's settings folder first, then the editor's bundled
`vv-engine` — or chosen by hand.

With **Start when a VOICEVOX voice sings** on (the default), a render through a loopback
connection that finds no Engine answering starts one, at that connection's port, and waits up
to two minutes for it to load its models. Auris stops the Engine it started when it quits.
An Engine started by the VOICEVOX editor or by hand is used as it is: it is shown as running,
and Stop and Restart are not offered for it. A connection to another machine never starts
anything.
