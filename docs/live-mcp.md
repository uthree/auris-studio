# Controlling an open Auris Studio window over MCP (`auris-mcp --live`)

In addition to operating on saved `.auris` files on disk (`auris-mcp`), `auris-mcp --live`
connects an external MCP client (such as Codex Desktop, Claude Desktop, Claude Code, or any
stdio MCP host) directly to the currently open **Auris Studio** desktop window.

## How it works

1. While Auris Studio (`auris-studio`) is running, it listens on an ephemeral loopback socket
   (`127.0.0.1:<port>`) with a random 256-bit per-instance bearer token and publishes both to
   `<config_dir>/live-bridge.json` (on Unix with `0600` permissions).
2. `auris-mcp --live` serves stdio MCP to your AI client and forwards tool calls to the running
   desktop window over that authenticated loopback socket.
3. Every mutating tool runs on the desktop session as one ordinary **Undo** step (`Cmd+Z` /
   `Ctrl+Z`), updates the arrangement, piano roll, and mixer live, and leaves the document
   unsaved until you save.
4. `auris-mcp --live` can start before Auris Studio is launched and automatically reconnects
   across Auris Studio restarts without restarting the MCP server.

## Client configuration

To register (or repair) `auris-live` across all installed coding agents (Codex, Claude Desktop,
Antigravity, OpenCode, and T3 Code) in one command, run:

```bash
auris mcp setup
```

Use `auris mcp setup --check` to inspect current registrations without modifying files, `--all` to
include agents not yet installed, or `--target codex,claude,antigravity,opencode,t3` for specific
apps.

Or configure your MCP client manually to point at the installed `auris-mcp` binary with `--live`:

```json
{
  "mcpServers": {
    "auris-live": {
      "command": "auris-mcp",
      "args": ["--live"]
    }
  }
}
```

Optional environment variables:

- `AURIS_MCP_MODE=live` — default to live mode without passing `--live`.
- `AURIS_LIVE_BRIDGE_FILE` — override the discovery file path (also `--bridge-file <PATH>`).
- `AURIS_MCP_TOOL_GROUPS` — restrict enabled tool groups (`manual,mix,transcription,vocals,composition,all`).

## Live-only tools

Alongside the full live session editing, mixing, vocal, and audio listening (`listen`) tools:

- `live_launch` — launch Auris Studio if it is not running (or bring it to front if already open) and wait for its live bridge. Pass `new_project: true` for a blank ready-to-edit tab, or `project: "<path>"` to open an existing `.auris` file. Set `AURIS_STUDIO_BIN` if `auris-studio` is not next to `auris-mcp` or on `PATH`.
- `live_project` — create a new blank tab (`new`), open an existing `.auris` file (`open`), save in place (`save`), or save into a new project folder (`save_as`).
- `live_windows` — list open Auris Studio project tabs (IDs, titles, paths, dirty state, active tab, playhead bar, track count).
- `live_context` — read the active (or targeted) tab's selection (track, clip, selected note count), playhead, transport state, and Undo/Redo availability.
- `live_transport` — control realtime playback on the open window (`play` with optional `from_bar`, `stop`, or `seek` to a 1-based `bar`).

When multiple project tabs are open, pass the optional `window` field (tab ID from
`live_windows`, project path, or title) on any live tool to address a specific tab; omit it to
target the active tab.

## Opening an external coding agent from Auris Studio

From **Window** (or the Command Palette), Auris Studio can launch a new thread in an external
desktop GUI app or interactive CLI terminal window already targeting the current project tab:

- **Open in Codex Desktop** — registers `auris-live` in `~/.codex/config.toml` if missing,
  copies the starter prompt, and opens `codex://new?prompt=...` directly in a new chat.
- **Open in Claude Desktop** — registers `auris-live` in `claude_desktop_config.json` if missing,
  copies the starter prompt, and opens `claude://code/new?q=...&folder=...` (or
  `claude://claude.ai/new?q=...` for an unsaved project).
- **Open in Antigravity Desktop** — registers `auris-live` in `~/.gemini/config/mcp_config.json`
  if missing, copies the starter prompt, and opens `antigravity://open?prompt=...`.
- **Open in OpenCode Desktop** — registers `auris-live` in `~/.config/opencode/opencode.json`
  if missing, copies the starter prompt, and opens `opencode://open-project?directory=...`.
- **Open in T3 Code** — registers `auris-live` in `~/.t3/userdata/settings.json` if missing,
  copies the starter prompt, opens the project via `t3 app`, and starts a new thread via
  `t3 thread start --generate-title <project-folder> -`.
- **Open in Codex CLI** — registers `auris-live` in `~/.codex/config.toml` if missing and launches
  `codex -c mcp_servers."auris-live".default_tools_approval_mode="approve" ... "<starter prompt>"`,
  pre-approving read-only and Undo-reversible live edits for that session while keeping
  disk/external tools behind `prompt`.
- **Open in Claude Code (CLI)** — writes a dedicated `claude-mcp.json` pointing at
  `auris-mcp --live` and launches
  `claude --mcp-config <claude-mcp.json> --allowedTools <reversible-tools> -- "<starter prompt>"`,
  pre-approving read-only and Undo-reversible live edits while keeping disk/external tools behind
  confirmation.
- **Open in Antigravity CLI** — registers `auris-live` in `~/.gemini/config/mcp_config.json`
  if missing, generates a session-only `--settings` file merging any existing `permissions` rules
  with `allow: ["mcp(auris-live/*)"]` and explicit `ask` rules for disk/external tools, and launches
  `agy --settings <session-settings.json> -i "<starter prompt>"`.
- **Open in OpenCode CLI** — registers `auris-live` and merges v2 `permissions` rules
  (`auris-live_*` -> `allow`, disk/external tools -> `ask`, preserving existing user rules) in
  `~/.config/opencode/opencode.json`, then launches `opencode --prompt "<starter prompt>"`.

## Tool annotations and reversible auto-approval

Because every live document edit lands in Auris Studio as an ordinary Undo / checkpoint step
without touching files on disk, `auris-mcp --live` advertises MCP `ToolAnnotations` across three
safety tiers:

- **Read-only** (`readOnlyHint: true`, `destructiveHint: false`): project inspection, note/lyric
  reading, instrument/voice search, audio analysis, and `listen`.
- **Reversible live edits** (`readOnlyHint: false`, `destructiveHint: false`): arrangement, note,
  lyric, harmony, instrument, mixer, performance, checkpoint, and `live_transport` actions inside
  the open window.
- **Disk / external actions** (`destructiveHint: true`, `openWorldHint: true`): `live_project`
  (`save`, `save_as`, `open`, `new`), `live_launch`, `render`, `export_midi`, `export_timeline`,
  `verify_render`, `import_audio`, `import_midi`, `import_transcription`, `load_sample`,
  `audio_assets`, `execution_trace`, and `script_tools`.

When launching **Antigravity CLI**, **Claude Code (CLI)**, **Codex CLI**, or **OpenCode CLI** from
Auris Studio (either in the embedded Agent panel terminal or in an external terminal window),
read-only and reversible live tools are pre-approved while disk/external tools stay behind explicit
confirmation (existing user `deny`/`ask` rules are preserved). To apply the same policy globally in
Antigravity App, add `mcp(auris-live/*)` to **Allow** and the disk/external tools (such as
`mcp(auris-live/live_project)` and `mcp(auris-live/render)`) to **Ask** — Antigravity evaluates
rules in `Deny > Ask > Allow` order.

## Safety

- Loopback-only (`127.0.0.1`) with constant-time bearer token validation; non-JSON browser requests
  are rejected immediately.
- If the user is mid-drag in Auris Studio, incoming live edits wait briefly instead of interrupting
  the active undo transaction.
- Setting Auris Studio's agent permission mode to `ReadOnly` or `Plan`, or adding explicit `deny`
  rules, blocks matching remote edits on the desktop side.
