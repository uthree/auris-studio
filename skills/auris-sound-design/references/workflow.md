# Auris workflow for sound effects

The concrete interfaces the `auris-sound-design` skill uses. Fetch exact fields with `tool_help` when the installed build differs; argument errors are feedback, not permission to retry unrelated calls. Live desktop calls (`auris-mcp --live`, default) omit `project` and take an optional `window` target when multiple tabs are open; saved-project calls (headless fallback) take `project`.

## Live desktop window and Workspace

- **Start in the live GUI** whenever `live_launch` is available: call `live_windows` first, then `live_launch` (`{ "new_project": true }` or `{ "project": "<path>" }`) or `live_project` (`new` / `open`). Use `live_project` `save_as` early when you need a saved `.auris` project folder with a `Workspace/` directory for scripts and candidate WAVs, and `live_transport` (`seek` / `play`) or `listen` to audition layers as you build.
- **Headless fallback**: `create_project` takes a new absolute `output` path; `MySfx.auris` becomes `MySfx/MySfx.auris`. One project per sound or per set of related sounds keeps their sources, scripts and renders together.
- The Workspace is the `Workspace/` folder beside the `.auris` file. Tools read and write there without a permission prompt, and a relative path given to `render`, `sound_design` or `workspace` resolves inside it (forward slashes, no `..`). `workspace` lists what is there.
- Keep in the Workspace: the generating scripts, their arguments and seeds, the candidate WAVs and the measurements. Write delivery files to the path the user asked for, as an absolute path.

## Scripts

- Write each script in the Workspace and run it with the interpreter already installed. The interpreter on PATH may lack numpy: use `uv run --with numpy script.py` when `uv` is available, and otherwise the standard library (`math`, `random`, `wave`, `struct`, `array`) is enough for every model in the technique page.
- Write mono or stereo 16- or 24-bit PCM WAV at the requested sample rate. Take the seed and the output path as arguments, so a variation is a new seed and a rebuild is the same command.
- Normalise in the script or at render time, never by clipping. Pure-Python loops are fast enough for effects of a few seconds; for a ten-second stereo loop keep the per-sample work small or use numpy.

## Recordings

```json
{"operation":{"kind":"search_online","query":"door creak","limit":5}}
{"operation":{"kind":"preview_url","url":"https://upload.wikimedia.org/.../door.ogg"}}
{"operation":{"kind":"import_url","url":"https://upload.wikimedia.org/.../door.ogg","at_tick":0,"source_page":"...","attribution":"...","license":"..."}}
```

These are `audio_assets` operations. `search_online` searches Wikimedia Commons and returns direct URLs with creator and licence claims; `search` looks in local folders by filename. Pass the measured `sha256` from `preview_url` as `expected_sha256` on `import_url`. Carry the credit and licence into the delivery report. Cut, reverse, pitch, stretch, fade and normalise an imported clip with `audio_assets` `process` (it needs the clip's current `expected_revision` from `inspect`); the original source is kept.

## Auris instruments and the retro voice

- `search_instruments` finds a sound by name words or by targets on its axes (brightness, attack, sustain, noise); `set_instrument` puts the returned `sound_id` on a track; `inspect_instrument` and `set_instrument_params` read and change its parameters; `sound_design` `preview_instrument` renders a dry note with tentative edits to compare settings before adopting them.
- Physical mallets, bells and plates suit struck metal and glass; FM and pads suit UI and magic layers. Write the notes with `add_clip` and `edit_notes`.
- `design_sfx` is for retro briefs only: on a track whose instrument is Sound Effects (`auris.synth.sfx`), `{"track":1,"design":{"kind":"generate","category":"pickup","seed":7}}` writes a patch for `pickup`, `laser`, `explosion`, `powerup`, `hit`, `jump` or `blip`, and `{"kind":"mutate","seed":8,"amount":0.1}` nudges it. A generated effect plays from middle C.

## Layers and effects

Put each layer on its own track: `import_audio` (absolute `path`, `at_tick`) places a script's WAV or a candidate on a new audio track. `mixer_graph` reads the graph and adds inserts (`{"operation":{"action":"add_effect","input":"track:3","effect":"auris.fx.eq"}}`), and `set_parameter` sets them in their native units. Useful inserts: `auris.fx.eq` (low cut, low-end lift), `auris.fx.transient` (a stronger first impact), `auris.fx.reverb` and `auris.fx.plate` (space), `auris.fx.limiter` (a ceiling). Use `edit_clip` to move a layer by ticks so the onsets align.

## Measuring

```json
{"operation":{"kind":"analyze","source":{"kind":"file","path":"candidates/glass_a.wav"},"compare_to":{"kind":"file","path":"candidates/glass_b.wav"},"profile":{}}}
{"operation":{"kind":"inspect_join","outgoing":{"source":{"kind":"file","path":"rain_loop.wav"}},"incoming":{"source":{"kind":"file","path":"rain_loop.wav"}}}}
```

`sound_design` `analyze` reports peak and RMS, time to onset, attack time, time to 90% of the energy, the tail's energy ratio, spectral centroid, flatness and band fractions, and with `profile` the broadband and per-band levels over time and the quiet regions. It covers up to ten seconds. `inspect_join` with no positions joins the end of the outgoing window to the start of the incoming one: the loop seam. `inspect_audio` measures a rendered range of the project in context.

## Rendering and delivery

```json
{"destination":{"kind":"mix","path":"C:/Game/Audio/door_open.wav"},"bit_depth":24}
{"destination":{"kind":"sections","folder":"C:/Game/Audio/steps"},"format":"wav","trim_silence":true,"mono":true,"normalize_peak_db":-1}
```

These are `render` calls. A mix renders the whole project or a `range`; `sections` writes one file per labelled section of the structure lane, which suits a set of variations laid out one per section. `trim_silence` cuts silence under -60 dBFS from both ends, `mono` folds to one channel, `normalize_peak_db` sets each file's sample peak, and `normalize_lufs` an integrated loudness (0.4 s of sound or more). Existing files are refused. A script's WAV that needs no mixing can be delivered by the script itself; check it the same way.

`verify_render` takes the file `path` and limits (`ceiling_db` defaults to -1, optional `target_lufs`, `ending_rms_max_db`) and returns PASS or FAIL; a FAIL is an unfinished delivery. For lead and trail silence, duration and channel count, read `sound_design` `analyze` on the delivered file.

## Headless CLI

```text
auris info <project.auris>
auris render <project.auris> -o <file.wav>
```

`auris help` lists the installed flags. The CLI renders saved projects; the sound itself is built with MCP and scripts.
