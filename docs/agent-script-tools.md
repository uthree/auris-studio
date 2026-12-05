# Shared scripts for Auris agents

`script_tools` keeps reusable Python and Node.js scripts in the current user's Auris config
directory under `script-tools/`. All projects opened by that user see the same library. To use it
from a script or an MCP client, use the saved-project `auris-mcp` server. The desktop agent can
call the same library through its live tools and work on the open document, including unsaved edits.

## Find, register, and run

Search with `{"operation":{"kind":"list","query":"timbre"}}` before creating a tool. Use
`inspect` with `name` and `version` to read its manifest and exact source. `tool_help` can show the
arguments for each operation. Register a new version with its source, manifest and allowed tool names.
Registration stores the source and returns its SHA-256. Give changed code a new version.

```json
{
  "operation": {
    "kind": "register",
    "manifest": {
      "name": "preview-note",
      "version": "1",
      "description": "Measure a reference note and its band energy over time",
      "runtime": "python",
      "tools": ["sound_design"],
      "inputs": {
        "track": {"kind": "integer", "description": "Instrument track ID", "required": true},
        "pitch": {"kind": "integer", "description": "MIDI note number", "required": true}
      }
    },
    "source": "def main(auris, args):\n    return auris.call('sound_design', {'operation': {'kind': 'preview_instrument', 'track': args['track'], 'pitch': args['pitch'], 'profile': {}}})"
  }
}
```

Use `{"operation":{"kind":"run","name":"preview-note","version":"1","inputs":{"track":3,"pitch":60}}}`
to run the example. Add a top-level `project` path or handle on the saved-project server. The host
binds all nested calls to that project. A script starts in the project's `Workspace/` folder. Auris
records the name, version and SHA-256 under `Workspace/ScriptTools/` when an interpreter starts.
Those records move with the project and identify the version used. The shared source stays in the
user's library.

For JavaScript, set `runtime` to `javascript` and export a default function. It can also be async.

```javascript
export default function (auris, { track, pitch }) {
    return auris.call("sound_design", {
        operation: { kind: "preview_instrument", track, pitch, profile: {} },
    });
}
```

`auris.call(name, arguments)` is synchronous and returns a decoded JSON value, or a string for a
text response. Return a JSON-serializable result. The host stops the script when a nested call
fails. It accepts up to 64 nested calls and checks for cancellation or a 120-second deadline between
calls and while the interpreter is running. A completed nested edit keeps its own Undo step or
saved checkpoint if a later call fails. Use existing batch tools for edits that need to be atomic.

## Runtime and permissions

Install Python 3 or Node.js and put it on `PATH`, or set `AURIS_SCRIPT_PYTHON` or `AURIS_SCRIPT_NODE`
to the interpreter's absolute path before launching Auris. Scripts run as local code with the
user's operating-system permissions. Only register or run source you trust. The manifest restricts
calls to Auris. It does not restrict Python or Node.js file access or other operating-system calls.
The desktop applies its command permission rules before launching the exact script version and
its usual permission checks to each nested Auris tool call. Saved-project MCP clients are responsible
for authorizing their own local script execution.
