---
name: auris-composition
description: Compose, arrange, synthesize vocals, mix, render, and verify music in Auris Studio — launching the live desktop window over `auris-mcp --live` by default so the user can watch, audition, and collaborate in real time, with headless CLI/MCP fallback. Use for original songs with lyrics, instrumental tracks, game/video BGM, themes, cues, and stems; do not activate for unrelated audio editing or music discussion.
---

# Auris Composition

Use this skill for original songs with lyrics and synthesized singing, or when a game or video request needs original music, a musical cue, a looping background track, a transition, or delivery stems. Invoke Auris whenever the request benefits from an editable score and repeatable renders, even if the user did not name Auris.

## Choose the Auris door (live GUI first)

- **Default: live desktop window (`auris-mcp --live`)**. Whenever live MCP tools (`live_launch`, `live_windows`, `live_project`) are available on a desktop host, open and work directly in the **Auris Studio GUI window** so the user can see tracks, piano roll edits, and mixer changes live, audition them immediately, and undo any step with `Ctrl+Z` / `Cmd+Z`:
  1. Call `live_windows` to see if Auris Studio is already running with an open tab.
  2. For a **new piece**, call `live_launch` with `new_project: true` (or `live_project` `{ action: "new" }` if Auris Studio is already open).
  3. For an **existing `.auris` file**, target its open tab if listed, otherwise call `live_launch` with `project: "<path>"` (or `live_project` `{ action: "open", path }`).
  4. When multiple tabs are open, pass `window` (tab ID, path, or title) on every live call so edits land on the right tab.
  5. Save at meaningful milestones and before finishing via `live_project` (`save` or `save_as`).
- **Fallback: headless (`auris-mcp` saved-project mode or `auris` CLI)**. Use headless mode only when live tools are unavailable, there is no desktop display (SSH/CI), or the user explicitly asks for headless/batch processing. Look for binaries on `PATH`, then `/Applications/Auris Studio.app/Contents/MacOS/` or `~/Applications/Auris Studio.app/Contents/MacOS/` on macOS, and `%LOCALAPPDATA%\Programs\Auris Studio\` on Windows. Do not auto-install, download, or replace binaries during a creative task; if missing, point the user to the Auris release page.

Read [workflow.md](references/workflow.md) for concrete tool sequences, [vocals.md](references/vocals.md) for songs with lyrics/singing, [arrangement.md](references/arrangement.md) for deeper arrangement checks, and [delivery.md](references/delivery.md) for game loops, video timing, stems, and loudness targets. Use `tool_help` instead of guessing schemas, and call `search_documentation` on demand for Auris-specific features or musical techniques.

## How to work (FreeHand + Auris craft)

Work fluidly as a musician rather than following rigid phase gates — move freely between melody, harmony, instrumentation, performance, and mix as the music asks for it. Keep the user's visible window legible from early on:

1. **Agree on a concise musical plan**: role (song, loop BGM, cue, transition), mood/arc, tempo, meter, key/mode, bar length (converting requested seconds to an integer bar count at the chosen tempo, with explicit loop points if looping), instrumentation, and deliverables. Ask only when a missing choice materially changes the result; otherwise pick musical defaults and state them.
2. **Put the skeleton on screen early**: inspect any existing project first (`live_context`, `inspect_project`). Set tempo, meter, named sections, and chord progression (`edit_timeline`, `edit_harmony`), and create named tracks with `setup_tracks` (or add a dedicated track/clip on an existing song without overwriting user material).
3. **Author expressive music directly**:
   - Use stable numeric track and clip IDs from `inspect_project` (a track ID cannot address a clip). Always call `read_notes` before `edit_notes` and pass `expected_revision` back. Musical coordinates are 1-based song bar, 1-based fractional beat (`1`, `1.5`, `2.25`), `length_beats`, and normalized `velocity` (`0..1`).
   - Write melodies, hooks, counterlines, basslines, and distinctive fills yourself with `edit_notes` rather than leaning on procedural generators. If you draft simple chord backing, arpeggios, or basic drum pulses with `generate_phrase`, read the notes back and tailor them to the song.
   - Give sections clear musical contrast (register, density, entrances/exits, transitions, and chorus lift when the genre calls for it).
4. **Auris instruments & performance**:
   - Use `search_instruments` to pick real `sound_id` values suited to each role and genre.
   - `auris.physical.electric_guitar` is a dry pickup signal — insert `auris.fx.guitar_amp` on its track for rock/pop electric guitar tones, and set `finger_noise: 0` via `set_instrument_params` unless string-scrape texture is wanted.
   - Match drum kits to the genre (`auris.synth.drumkit`, `auris.synth.chip_drums`, or SoundFont drumkits).
   - Apply `set_performance` presets (`lead_guitar`, `strummed_guitar`, `bass`, `drums`, `piano`, `strings`, etc.) so typed notes breathe naturally instead of sounding uniformly quantized. Keep swing consistent across parts when the song swings.
5. **Vocals (when lyrics/singing are requested)**:
   - Read [vocals.md](references/vocals.md) before authoring sung lines. Check installed voices with `list_voices` and assign one with `set_singer_voice`.
   - For Japanese lyrics, run `analyze_lyrics` so moras and readings match note counts (`っ` is a rest; long vowels share or tie notes), assign with `write_lyrics`, synthesize with `sing`, and verify `take_state: "current"` and full section coverage via `inspect_singer`.
6. **Mix, listen, and refine**:
   - Use `mixer_graph` for track gains, stereo panning, insert EQ/compression/amp, and shared reverb/delay return buses (never stack heavy 100% wet inline reverb on every track).
   - Check levels and common issues with `mix_balance` and `lint_project` (`audio: true`), and finish loudness with `normalize_mix`.
   - **Listen by ear when your client supports audio blocks**: call `listen` on key sections (and `compare_to` for before/after) and refine what actually sounds off. If your client cannot receive audio, do not call `listen` and never claim to have heard the render.
   - In live GUI mode, you can call `live_transport` (`seek` / `play`) at milestones so the user can audition the open window directly on their speakers.
7. **Save and deliver**:
   - Save the open live project (`live_project` `save` / `save_as`) so the `.auris` folder on disk matches the window.
   - When audio files, loops, stems, or video timelines are requested, run `render` and check every deliverable with `verify_render` (and `inspect_audio` where useful). Report the saved project path, rendered files, key musical settings, seed, and actual measurements concisely.

## Boundaries

- Do not silently replace a user's authored melody, lyrics, harmony, or project structure. Use a new clip/track for alternatives unless destructive replacement was explicitly requested.
- Do not install, discover, or invoke external music evaluators as part of composing.
- Do not claim that a cue loops seamlessly, meets loudness targets, or was heard unless the corresponding check or listening step actually occurred.
- Keep randomness reproducible with explicit seeds, and never fabricate a tool call, instrument, voice, file, or measurement.
- If Auris or a requested voice/backend is unavailable, state what is missing honestly instead of silently switching providers.
