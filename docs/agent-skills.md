# Agent skills

[日本語](agent-skills.ja.md)

## Auris composition skill

`auris-composition` teaches a coding agent when and how to use Auris Studio for original songs with lyrics and game/video music: editable scores, vocal synthesis, loopable cues, themes, transitions, previews, renders, stems, and measurable delivery checks. By default it prefers the live desktop MCP bridge ([`auris-mcp --live`](live-mcp.md)) — launching Auris Studio via `live_launch` so the user can watch edits, audition tracks, and undo/redo in real time — and falls back to saved-project MCP or the headless CLI when no desktop session is available. Its [vocal workflow](../skills/auris-composition/references/vocals.md) covers lyric/melody development, voice selection, CLI/MCP synthesis, and full-song coverage checks. It is distributed separately from the Auris desktop binary and does not install or update that binary.

The skill follows the same FreeHand + Auris craft approach as the built-in desktop agent: author melodies directly, shape instruments, performance, and mixer routing fluidly, audition with `listen` when the host model supports audio, and verify deliverables with `render` / `verify_render`. Existing authored melodies and lyrics remain protected. The skill's references cover operating Auris; deeper musical techniques live in [composition techniques](composition-techniques.md), which the installed build's `search_documentation` returns on demand.

Install it globally for Codex with the `skills` CLI:

```sh
npx skills add uthree/auris-studio --skill auris-composition -a codex -g -y
```

To keep it in one project, omit `-g` and run the command from that project's directory:

```sh
npx skills add uthree/auris-studio --skill auris-composition -a codex -y
```

List installed skills and update this skill with:

```sh
npx skills list -g
npx skills update auris-composition -g -y
```

The exact `skills` CLI version may expose an interactive prompt; remove `-y` when choosing a different target or scope. The skill source is the `skills/auris-composition/` directory in this repository. It can also be invoked explicitly as `$auris-composition` after installation.

## Auris sound design skill

`auris-sound-design` teaches a coding agent to make sound effects and ambiences for games and
video with Auris Studio: impacts, whooshes, footsteps, UI sounds, magic, weapons, explosions,
ambience loops and, when the brief asks for it, retro 8-bit effects. It works by reasoning from
the physics of the event rather than by taste: the style chooses the source (a licensed
recording, a physical model written as a script in the project's Workspace, Auris instruments,
or the retro Sound Effects voice), the event's materials, sizes and speeds give the numbers, and
`sound_design` measurements check those numbers on the result before delivery. The techniques
are the [sound design techniques](sound-design-techniques.md), which `search_documentation`
returns; the skill's [workflow reference](../skills/auris-sound-design/references/workflow.md)
covers the tool calls.

```sh
npx skills add uthree/auris-studio --skill auris-sound-design -a codex -g -y
```

Installing, listing and updating work as for `auris-composition`. Over MCP it needs the `manual`
and `mix` tool groups.

## Auris runtime prerequisite

Install Auris Studio separately from the [release page](https://github.com/uthree/auris-studio/releases), or build it from source. The skill only provides agent guidance; it does not provide `auris`, `auris-mcp`, a SoundFont library, or a desktop application. Confirm that `auris --help` works before choosing the headless CLI. If Auris is not on PATH, use `/Applications/Auris Studio.app/Contents/MacOS/auris` or `~/Applications/Auris Studio.app/Contents/MacOS/auris` on macOS, and `%LOCALAPPDATA%\Programs\Auris Studio\auris.exe` on Windows; the matching `auris-mcp` path is beside it. For MCP, run `auris mcp setup` once to register `auris-live` (`auris-mcp --live`) across installed desktop/CLI agents (Codex, Claude Desktop, Antigravity, OpenCode, and T3 Code), or verify that `auris-mcp --live` is configured in the host's MCP settings. The skill does not auto-install a missing runtime; use the release page when no binary is found.

## MCP composition group

`auris-mcp` exposes common read-only discovery and help tools by default. If the server is configured with a restricted `AURIS_MCP_TOOL_GROUPS`, enable the `composition` group for generated compositions and the `manual` group for note-level editing. Add `mix` when the agent must change routing or normalize a delivery:

```text
AURIS_MCP_TOOL_GROUPS=composition,manual,mix
```

For songs with synthesized vocals, also enable `vocals` (for example, `composition,manual,mix,vocals`). An installed singing voice or a configured, running VOICEVOX Engine is required for the selected backend. The skill does not install voice models or start a missing service automatically.

On Windows, set the variable in the MCP server process configuration rather than only in an unrelated terminal. On macOS/Linux, export it in the environment used to launch `auris-mcp`. Restart the server after changing it. A value of `all` enables every group; use the narrow groups above when the agent only needs music creation and delivery. The server reports a disabled group in its tool result, so the agent should correct configuration rather than inventing an unavailable tool.
