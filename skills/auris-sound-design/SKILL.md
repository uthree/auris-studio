---
name: auris-sound-design
description: Design, build, measure and deliver sound effects and ambiences for games and video with Auris Studio — launching the live desktop window over `auris-mcp --live` by default so the user can watch layers and audition in real time, with headless CLI/MCP fallback. Covers impacts, whooshes, footsteps, doors, glass, UI sounds, magic, sci-fi weapons, explosions, ambience loops, and retro 8-bit effects. For music, themes and cues use auris-composition instead.
---

# Auris Sound Design

Use this skill when a request needs a sound effect, a set of variations, or an ambience: a game event, a UI action, a hit, a whoosh, a footstep, a spell, a weapon, a loop under a scene, a sound for a cut in a video. Music, jingles with melody and harmony, and musical cues belong to `auris-composition`.

The working method is reasoning, not taste. Name the physical event, derive its pitches, decays and timing from physics, build it, and check those numbers on the result. Then make it usable: layers, exaggeration, space, variations and a clean delivery. The style of the project decides the source first; a retro 8-bit voice is only for a retro brief.

## Choose the Auris door (live GUI first)

- **Default: live desktop window (`auris-mcp --live`)**. Whenever live MCP tools (`live_launch`, `live_windows`, `live_project`) are available on a desktop host, launch or target the **Auris Studio GUI window** so the user can see each sound layer on its track, inspect the mixer, audition via `live_transport` or spacebar, and undo any step with `Ctrl+Z` / `Cmd+Z`:
  1. Check `live_windows` for an open tab. For a new sound-effect project, call `live_launch` (`{ "new_project": true }`) or `live_project` (`{ "action": "new" }`), then `live_project` (`{ "action": "save_as", "path": "<path>" }`) when you need a persistent `Workspace/` folder for scripts and candidate WAVs.
  2. For an existing `.auris` file, target its open tab or open it with `live_launch` (`{ "project": "<path>" }`) / `live_project` (`{ "action": "open", "path": "<path>" }`).
  3. Pass `window` when multiple tabs are open, and save changes with `live_project` (`save` / `save_as`) before finishing.
- **Fallback: headless (`auris-mcp` saved-project mode or `auris` CLI)**. Use headless mode only when live tools are unavailable, there is no desktop display (SSH/CI), or headless/batch execution was explicitly requested. Enable `AURIS_MCP_TOOL_GROUPS=manual,mix` (or `all`). Look for executables on `PATH`, then `/Applications/Auris Studio.app/Contents/MacOS/` or `~/Applications/Auris Studio.app/Contents/MacOS/` on macOS, and `%LOCALAPPDATA%\Programs\Auris Studio\` on Windows. Do not install, download or replace binaries during a creative task.
- Read [workflow.md](references/workflow.md) for the tool calls: live window setup, projects, the Workspace, scripts, recordings, measuring, listening, rendering and delivery.

The techniques live in the installed build's documentation, not in this skill: `search_documentation` with a technique's name below returns how to do it. Look up the ones a step names before doing that step.

## 1. Brief and source

1. Write the sound brief: the event, the project's style (realistic, cinematic, cartoon, sci-fi, fantasy, retro 8-bit), where it plays, length, mono or stereo, number of variations, loop or one-shot, file format, sample rate, and the peak or loudness target. Choose conservative defaults for what the request leaves open and record them; ask only for a decision that changes the result.
2. Choose the source by style before any synthesis. Retro, chiptune and pixel-art briefs use `design_sfx`. Realistic everyday sounds start from a licensed recording and fall back to a physical model. Cinematic sounds layer recordings or models with synthesized weight. Sci-fi, magic and UI sounds are synthesized from physical models and Auris instruments.
3. Analyse the event: excitation, resonators, radiation and space, with sizes, speeds, materials and counts for each part.

Techniques: Sound brief; Choosing the source; Event analysis.

## 2. Build

1. For each layer, choose the model that fits its excitation and derive its numbers: material decay and mode ratios for impacts, restitution for bounces, slip rate for creaks, the Strouhal band for whooshes, Poisson rates for particles, bubble sizes for liquids, the blast pulse for explosions.
2. Write the sound as a script in the project's Workspace, every number with its reason in a comment and every random choice behind a seed. Use Auris instruments (physical mallets and bells, FM, noise drums, pads) where they already make the layer; use recordings through `audio_assets` with their source, credit and licence kept.
3. Make two or three candidates that differ in one deliberate way.

Techniques: Modal impacts; Bounces and drops; Friction; Aeolian whoosh; Particle collisions; Bubbles and liquid; Blasts; Electrical and invented sounds; Candidates and seeds.

## 3. Shape and check

1. Assemble the layers on separate tracks with aligned onsets and separate registers; strengthen the first impact and the low end; add the scene's space, or deliver dry when the engine adds its own.
2. Measure every candidate with `sound_design analyze` against what the design promised (onset, attack, length, band decay over time, loop level) and choose by the brief, stating the reason.
3. Make the variations the brief needs from further seeds; build loops circular and check the join with `inspect_join`.
4. Run the style check: no Sound Effects track, bit crusher, or square/pulse oscillator in a brief that is not retro; licences known for every recording.

Techniques: Layers; Exaggeration; Space around the sound; Variations; Seamless loops; Measure what was derived; Style check.

## 4. Deliver

1. Render the requested files (WAV unless asked otherwise) to the requested paths: no silence at the head, a tail that has decayed, sample peak at or below -1 dBFS, the asked sample rate and channel count, levels matched across a set. Verify the files with `verify_render` or `sound_design analyze`.
2. Report: each file and what it is, the method and the derivation in a few lines (models, key numbers, seeds), the sources and licences of any recordings, the measurements, the defaults chosen, and what was not checked. Keep the project, the scripts and their seeds so a take can be rebuilt.

Techniques: Delivery format.

## Boundaries

- When your client supports audio blocks, call `listen` (and `compare_to`) to audit candidates by ear alongside `sound_design analyze`; if your client cannot receive audio, do not call `listen` and never claim to have heard a sound. Measurements show that the design was carried out, not that it is subjectively right; deliver the audio for the user's listening.
- Do not use a recording whose licence is unknown, and do not strip credits.
- Do not replace a user's existing sounds or project content; add new tracks, clips or files beside them.
- Do not fabricate a tool call, a file, a measurement or a source. If Auris or a needed tool group is unavailable, say what is missing and offer the script-only fallback.
