# Auris workflow reference

Concrete tool sequences for `auris-composition`. Call `discover_tools` / `tool_help` when exact field names differ on the installed build; argument errors are feedback, not permission to retry unrelated calls.

## Live desktop MCP sequence (`auris-mcp --live`, default)

Prefer this sequence on desktop hosts so the user sees every edit live in Auris Studio and can undo/redo or audition directly in the window:

1. **Ensure a live window and target tab**:
   - `live_windows` to inspect open tabs (`window_id`, `title`, `project_path`, `dirty`, `active`).
   - If Auris Studio is not running: `live_launch` (`{ "new_project": true }` for a fresh song, or `{ "project": "<path>" }` for an existing `.auris` file).
   - If Auris Studio is already running and you need a new tab or another file: `live_project` (`{ "action": "new" }` or `{ "action": "open", "path": "<path>" }`).
   - When multiple tabs are open, pass `window: "<window_id>"` on subsequent tool calls.
2. **Inspect before editing**: `live_context` (selection, playhead, transport, undo state) and `inspect_project` (stable numeric track/clip IDs, harmony, sections).
3. **Build the score and arrangement**:
   - `edit_timeline` / `edit_harmony` for tempo, meter, key, sections, and chord progression.
   - `setup_tracks` or `add_track` + `search_instruments` + `set_instrument` (+ `set_instrument_params` when needed).
   - `add_clip` → `read_notes` → `edit_notes` (pass `expected_revision` from `read_notes`) to write expressive parts directly; `generate_phrase` or `accompaniment` only as editable drafts for backing/pulses.
   - `set_performance` for natural phrasing/articulation.
4. **Mix, audition, and verify**:
   - `mixer_graph` for track levels, panning, insert effects (`auris.fx.guitar_amp`, `auris.fx.eq`, `auris.fx.compressor`, etc.), and shared reverb/delay return buses.
   - `mix_balance`, `lint_project` (`audio: true`), and `normalize_mix`.
   - `listen` (with optional `compare_to`) when your model accepts audio input; `live_transport` (`seek` / `play` / `stop`) to let the user audition directly in the window.
5. **Save and export**:
   - `live_project` (`{ "action": "save" }` or `{ "action": "save_as", "path": "<path>" }`) so the `.auris` project folder on disk matches the live session.
   - `render` + `verify_render` when WAV mix, loops, or stems are requested.

Every mutating live tool executes as one normal Undo step (`Ctrl+Z` / `Cmd+Z`) and leaves the document dirty until saved.

## Saved-project MCP sequence (headless fallback)

Use this only when live desktop tools are unavailable, there is no display (SSH/CI), or headless operation was requested. Saved-project calls take a `project` argument:

1. `create_project` or `open_project`.
2. `inspect_project` to obtain stable track and clip IDs.
3. `add_clip` / `read_notes` / `edit_notes` to author parts (or `generate_phrase` / `accompany` for drafts).
4. `inspect_project`, `mix_balance`, `lint_project`, and `inspect_audio` to verify.
5. `render` and `verify_render` for delivery files.

`accompany` carries its own input contract and does not take a clip revision field. `setup_tracks` uses its request ID/fingerprint contract. Read the affected project or clip again after writing.

When scripting MCP, inspect every tool result's `isError` and returned content; a successful subprocess exit alone does not establish tool success. For a `report_id`, follow `report_path` and `next_offset` with `read_report` in the same server process. Respect batch/page limits and finish reading all relevant notes before writing.

On Windows, use UTF-8 for script input/output and JSON containing Japanese titles or lyrics (for Python, `-X utf8` or explicit UTF-8 streams).

## Headless CLI (scripted render fallback)

```text
auris progressions
auris info <project.auris>
auris render <project.auris> -o <mix.wav>
auris render <project.auris> --stems <directory>
auris render <project.auris> -o <loop.wav> --loop
```

The CLI's exact flags are authoritative for the installed version. Mix and stem exports are separate modes: `--stems` writes stems to that directory and does not write `-o`. `--loop` renders the loop region already stored in the project. A Save As path may become a nested `<name>/<name>.auris` project folder; use the path returned by the command or `auris info`.

## Vocals and loops

For lyrics, singer selection, and the required `sing` step before vocal rendering, follow [vocals.md](vocals.md). Instrumental rendering alone does not synthesize a finished vocal take.

For a loop, make the musical boundary explicit in the score and render an unambiguous first/last bar. Verify that the end does not contain an uncontrolled tail before claiming seamless looping.
