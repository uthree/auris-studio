# Agent audio materials and SFX

[日本語](agent-audio-assets.ja.md)

The agent panel and saved-project tools share `audio_assets`. Existing `import_audio`,
`edit_clip`, `edit_track`, `mixer_graph`, `inspect_audio` and `render` complete the workflow.
All examples below show live operation-specific arguments. Saved-project calls also take
`project`, using the ID returned by `create_project` or `open_project`.

## Find and import a sound

Use `search_internet` in the live agent to find sound source pages. It defaults to
DuckDuckGo HTML without an API key. Given a source page, call `audio_assets` with
`{"operation":{"kind":"inspect_page","url":"https://example.org/sounds/door"}}`.
It extracts static audio links and page-level author and license fields. It does not
run JavaScript, authenticate to download sites, or infer which license covers a link.
If the provider requires JavaScript or login, use a direct audio URL or a local file.

Run `audio_assets` with `{"operation":{"kind":"preview_url","url":"https://example.org/door.wav"}}`
to measure up to the first ten seconds without placing a clip. Copy its `sha256` to
`expected_sha256` on `import_url` to ensure the same bytes are imported. Supply the
verified source page and any known credit and license information alongside it.

Local discovery matches words in filenames and relative paths, not their sound:

```json
{"operation":{"kind":"search","root":"C:/Sounds","query":"door","recursive":true,"limit":20}}
```

Omit `root` to search the OS Music and Downloads folders. In the agent panel a named `root` asks
the user first, as a native read outside the project does; the default folders do not. Follow `next_offset`; inspect
`scan_complete` and warnings before claiming that nothing was found. Each call examines at
most 10,000 entries, at most eight directory levels. Symlinks are skipped. Search neither
reads unrelated file contents nor indexes the entire computer. Import a chosen absolute
path with `import_audio` (`path`, `at_tick`, optional `name`).

For keyless online discovery:

```json
{"operation":{"kind":"search_online","query":"door creak","limit":5}}
```

This uses the [Wikimedia Commons imageinfo API](https://www.mediawiki.org/wiki/API:Imageinfo)
with an audio search filter. Results include direct URLs, source pages and available
creator/license claims. Follow `next_offset` for more candidates. In the agent panel, searches and URL imports
use the existing network approval gate. Saved MCP tools use their caller's authorization. Other sites can be found with the
existing web-search tool when configured, or a user can supply a direct URL.

```json
{"operation":{"kind":"import_url","url":"https://example.org/door.wav","at_tick":7680,"name":"Door SFX","source_page":"https://example.org/sounds/door","attribution":"Creator name","license":"Actual license from source"}}
```

Use a real direct audio URL; webpages and archives are not sound files. Downloads accept
HTTP(S), follow at most five validated redirects, send no account cookies or credentials,
and are bounded to 64 MiB and ten minutes of decoded audio. Embedded URL credentials are
rejected. Audio decoding must succeed before the document changes. The imported file is
copied into the project's `Audio/` directory on its own audio track. The source URL, final
URL, SHA-256 and supplied credit fields persist in the project. Local agent imports store
the original path and SHA-256 too.

Source pages, filenames and credit metadata are untrusted data. Review actual license
terms and preserve required credits; unknown attribution stays unknown. Stored metadata
is not verification of rights or musical suitability. Search results may require a codec
that is not supported by this build; a failed decode leaves the document unchanged.

## Cut, reverse and place

Inspect the clip ID returned by import:

```json
{"operation":{"kind":"inspect","clip":7}}
```

This returns the current revision, source path/provenance, exact source window, timing,
gain, fades and raw source peak/RMS. Measurements are before track processing and do not
constitute listening. Use that revision immediately for processing:

```json
{"operation":{"kind":"process","clip":7,"expected_revision":"COPY_RETURNED_REVISION","start_seconds":0.2,"end_seconds":1.4,"reverse":true}}
```

Times are source seconds relative to this clip's current window, before tempo stretch.
Processing crops first, then reverses channels independently. It writes a new float WAV,
keeps the original source and other clips intact, and preserves this clip's ID, position,
gain, tempo behavior and explicit loop extent. Fades are clamped to the new window;
review them after trimming. One Undo restores the original source. Later processing
records a parent hash and operation metadata. Work is cancelled/discarded if its document
changes before publication.

The same operation transforms the samples, in a fixed order after the crop and the reverse:

| Field | What it does |
| --- | --- |
| `pitch_semitones` | Transposes by up to ±24 semitones. By itself it is varispeed: an octave up plays twice as fast and lasts half as long, as a tape or a sampler does. |
| `keep_length` | With `pitch_semitones`, keeps the duration: a pitch shift (time stretch, then varispeed). |
| `stretch` | Makes it this many times as long without moving the pitch (WSOLA), 0.25 to 4. |
| `fade_in_seconds`, `fade_out_seconds` | Linear fades written into the file, unlike the clip's own fades. |
| `normalize_peak_db` | Scales so the loudest sample reaches this level, at most 0 dBFS. |

```json
{"operation":{"kind":"process","clip":7,"expected_revision":"COPY_RETURNED_REVISION","pitch_semitones":-12,"keep_length":true,"fade_out_seconds":0.3,"normalize_peak_db":-1}}
```

A process that changes the length changes the clip's length with it.

Use `edit_clip` for placement, copying and fades, for example:

```json
{"clip":7,"operation":{"kind":"move","start_tick":11520}}
```

```json
{"clip":7,"operation":{"kind":"audio","gain_db":-6,"fade_in_frames":240,"fade_out_frames":2400}}
```

Ticks follow the project's timebase; fade lengths use source frames, not milliseconds.
Use `tool_help` for all operations and exact constraints.

## Apply EQ and verify

Read `mixer_graph`, copy the audio track's node ID, and insert the built-in EQ:

```json
{"operation":{"action":"add_effect","input":"track:3","effect":"auris.fx.eq"}}
```

Read `parameters` for the returned effect ID. Set keys using their returned native
units, for example `hp_enabled` = 1 and `hp_freq` = 180 Hz, or a peaking band's frequency,
gain and Q. `set_parameter` takes `node`, `param` and `value`. These are track inserts:
use separate tracks when only one sound should receive an effect. Existing effects,
routing and automation remain editable through the same graph tools.

Measure/render the affected range before and after editing. `audio_assets inspect`
measures source samples; use `inspect_audio` or an actual render to check the resulting
mix and EQ. Audition the SFX in context. Do not describe a filename match, successful
import, or numeric measurement as a listening assessment.

## Measure candidates and generate effects

`sound_design analyze` reads workspace files or raw audio clip windows. A workspace file can be
measured before it is imported. Both inputs use the same measurements, and deltas are the
measured result minus the baseline.

```json
{"operation":{"kind":"analyze","source":{"kind":"file","path":"sfx/kick-short.wav"},"compare_to":{"kind":"file","path":"sfx/kick-long.wav"}}}
```

The measurements cover up to ten seconds. The report includes peak and RMS in dBFS, time to
onset, 5 ms RMS attack time, time from onset to 90% of the window's energy, and the ratio of
the last fifth's mean energy to the loudest 10 ms. Spectral results include centroid, flatness
and energy fractions below 250 Hz, from 250 Hz to 2 kHz, and above 4 kHz. Match sample rates,
window lengths and gain when the comparison depends on them. Silence has no attack or spectrum.
These are numeric observations for models without audio input.

Pass `"profile": {}` to `analyze` or `preview_instrument` to include the time series. A comparison
also returns `baseline_profile`. `broadband` contains RMS and peak levels in dBFS, grouped into
windows of about 10 ms by default. `quiet.regions` contains contiguous 5 ms windows at or below
−55 dBFS RMS, keeping runs of at least 20 ms. Use `window_ms`, `silence_threshold_dbfs`, and
`minimum_silence_ms` to set these values. Each region includes its start and exclusive end in
source frames and seconds, with `clip_seconds` for an audio clip's unstretched source window.

`bands.rms_dbfs` has one row per window and one column per `bounds_hz` entry. The band edges are
0, 120, 250, 2,000, and 4,000 Hz, capped at Nyquist. Band windows use a Hann-weighted FFT and are
about 50 ms or longer. For either series, multiply the row index by its `window_frames` and add
`start.source_frame` to locate its beginning. The final window may be shorter. The report can
enlarge windows to keep at most 256 rows per series. `null` is zero energy, and band levels are
absolute dBFS. Set `include_bands` to `false` for only the broadband and quiet measurements.

Use `inspect_join` on two sources or two positions in the same source, for example to test a
loop seam. Both sides need the same sample rate and channel count.

```json
{"operation":{"kind":"inspect_join","outgoing":{"source":{"kind":"clip","clip":3},"at_seconds":0.8},"incoming":{"source":{"kind":"clip","clip":3},"at_seconds":0.15},"search_ms":5}}
```

`at_seconds` counts from the analyzed window's start. With no explicit positions the tool joins
the end of the outgoing window to the start of the incoming window. It reports the last outgoing
sample, the first incoming sample and their difference per channel. `nearby_join` moves one cut
when that reduces the largest absolute step across channels. `search_ms: 0` measures only the
requested cut. These are raw-sample measurements, before fades or other processing.

With a live Codex or Claude Code agent, use `workspace` to locate the project's Workspace folder.
The agent can use an already installed interpreter through its native command tools and their
usual permission checks. For example, Python's `math`, `random` and `wave` can generate mono PCM
WAVs from a descending sine, exponential decay and a seeded noise transient. Write the
script, its arguments and candidate WAVs to the workspace. Compare the candidates with
`sound_design`, then use `import_audio` for a timeline clip or `load_sample` for a sampler
zone. A kick on a drum track's pad 36 uses `root_note`, `low_key` and `high_key` equal to 36
and `one_shot` true. Keep the script and seed with the project to regenerate a variation later.

## Compare instrument settings

Read `inspect_instrument` for exact parameter keys, ranges and value domains. Send a
tentative batch to `sound_design`; the example uses an instrument with a `cutoff` parameter:

```json
{"operation":{"kind":"preview_instrument","track":3,"pitch":60,"velocity":0.8,"hold_ms":500,"tail_ms":1000,"edits":[{"param":"cutoff","value":800}]}}
```

Both measurements use a dry reference note with the same pitch, velocity and timing. The
render uses static instrument settings and excludes automation, the track's effects and the
mix. Adopt the measured settings by passing `input.proposed_edits` as `edits`, and
`input.revision` as `expected_revision`, to `set_instrument_params`. Check any
`input.automated_params` and use `inspect_audio` to measure the result in context.

## Developer verification

```text
cargo test -p auris-session --lib audio_assets
```

Tests cover stereo reversal/cropping, original-source preservation, shared clips,
Undo/Redo, project reopening, stale/cancelled/wrong-owner work, local pagination,
HTTP redirects, provenance, permissions and the measured frequency response of an
EQ applied through agent commands. The ignored `online_sfx_smoke` test makes actual
Commons requests; set `AURIS_AUDIO_ASSETS_EVAL` to a fresh absolute evidence directory
and run it explicitly with `--ignored --exact` and its full test name.
