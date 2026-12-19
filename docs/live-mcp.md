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

Point your MCP client at the installed `auris-mcp` binary with `--live`:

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

- `live_windows` — list open Auris Studio project tabs (IDs, titles, paths, dirty state, active tab, playhead bar, track count).
- `live_context` — read the active (or targeted) tab's selection (track, clip, selected note count), playhead, transport state, and Undo/Redo availability.
- `live_transport` — control realtime playback on the open window (`play` with optional `from_bar`, `stop`, or `seek` to a 1-based `bar`).

When multiple project tabs are open, pass the optional `window` field (tab ID from
`live_windows`, project path, or title) on any live tool to address a specific tab; omit it to
target the active tab.

## Safety

- Loopback-only (`127.0.0.1`) with constant-time bearer token validation; non-JSON browser requests
  are rejected immediately.
- If the user is mid-drag in Auris Studio, incoming live edits wait briefly instead of interrupting
  the active undo transaction.
- Setting Auris Studio's agent permission mode to `ReadOnly` or `Plan`, or adding explicit `deny`
  rules, blocks matching remote edits on the desktop side.
