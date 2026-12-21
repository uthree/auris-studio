//! Loopback bridge contract between a running Auris Studio desktop window and external MCP
//! clients (such as `auris-mcp --live`).
//!
//! The desktop application binds an ephemeral loopback port (`127.0.0.1:0`), generates a random
//! session token and publishes both in a per-user discovery file (`live-bridge.json`). External
//! clients read that file on every call so Auris Studio can be launched, closed or restarted
//! without restarting the MCP server.

use std::io::{BufRead, BufReader, Write};
use std::net::{SocketAddr, TcpStream};
use std::path::{Path, PathBuf};
use std::time::Duration;

use serde::{Deserialize, Serialize};
use serde_json::Value;

/// Wire protocol version for the live desktop bridge.
pub const PROTOCOL_VERSION: u32 = 1;

/// Environment variable overriding the default `live-bridge.json` discovery file path.
pub const BRIDGE_FILE_ENV: &str = "AURIS_LIVE_BRIDGE_FILE";

/// Discovery file name inside [`auris_session::config_dir`].
pub const BRIDGE_FILE_NAME: &str = "live-bridge.json";

/// Maximum accepted wire message size in bytes (128 MiB, large enough for multi-clip `listen` WAVs).
pub const MAX_WIRE_BYTES: usize = 128 * 1024 * 1024;

/// Default connect timeout for talking to the local desktop bridge.
pub const CONNECT_TIMEOUT: Duration = Duration::from_secs(3);

/// Default read timeout for a single live tool request (allows offline synthesis, renders and mix passes).
pub const REQUEST_TIMEOUT: Duration = Duration::from_secs(900);

/// Interval at which `auris-mcp --live` refreshes its presence with the desktop bridge.
pub const PRESENCE_HEARTBEAT_INTERVAL: Duration = Duration::from_secs(4);

/// How long the desktop bridge keeps a live MCP client marked connected without a heartbeat.
pub const PRESENCE_TTL: Duration = Duration::from_secs(12);

/// Short socket timeout used for lightweight presence notifications (`Heartbeat` / `Disconnect`).
pub const PRESENCE_TIMEOUT: Duration = Duration::from_secs(1);

/// Concise FreeHand + Auris craft instructions for external MCP clients driving a live desktop window.
pub const LIVE_MCP_INSTRUCTIONS: &str = "Control the currently open Auris Studio desktop window live over MCP. Respond in the user's language.
If Auris Studio is not running yet, call live_launch to launch it and wait for its live bridge (pass new_project: true to open a blank project ready to edit, or project: <path> to open an existing .auris file). Use live_project to create a new tab (new), open an existing .auris file (open), save in place (save), or save to a new project folder (save_as).
Every mutating tool edits the open document immediately in the window as one ordinary Undo step and leaves it unsaved until saved. You can watch and coordinate with the user's editor: call live_windows to see open project tabs, live_context to see the current selection, playhead and transport state, and live_transport to play, stop or seek on the user's speakers.
When multiple project tabs are open, pass the optional window field (tab id, path or title) to target a specific tab; omit it to act on the active tab.

Use inspect_project for stable numeric track and clip IDs; copy clip IDs into read_notes and edit_notes (a track ID cannot address a clip). Pass expected_revision from read_notes into edit_notes. Musical positions are 1-based song bar, 1-based fractional beat (1, 1.5, 2.25) and length_beats; velocity is normalized 0..1. Call tool_help after any argument error or before an unfamiliar tool; use search_documentation on demand for Auris specifics.

Auris craft notes:
- Instruments: search_instruments picks exact sound_id values. Built-in auris.physical.electric_guitar is a dry pickup signal — insert auris.fx.guitar_amp on it for electric rock/pop tones and set finger_noise: 0 (with set_instrument_params) unless string-scrape texture is wanted. For drums, match the kit to the genre (auris.synth.drumkit, auris.synth.chip_drums, or soundfont drumkits). Use built-in set_performance presets (such as piano_ballad, acoustic_strum, lead_guitar, rock_rhythm_guitar, finger_bass, pop_drums, string_legato, synth_pad; call tool_help set_performance for all 19), pitch-register tilt (interpretation register), and edit_dynamics (pp..ff/sfz/fp/hairpins) for natural expression instead of uniform quantized hits.
- Vocals: install/select a singing voice with list_voices and set_singer_voice; for Japanese lyrics, run analyze_lyrics first so moras/readings fit note counts (っ is a rest; long vowels share or tie notes), write_lyrics, then sing to synthesize audio. The song-wide lyrics lane (edit_lyrics and write_lyrics text) is used for video export captions, so always write the original lyric expression (kanji/mixed script/original spelling, never hiragana-only readings) in text and pass kana pronunciation in reading separately (do not rely on edit_lyrics from_vocals for final Japanese display lyrics since sung notes only hold kana).
- Mixing: use mixer_graph for track gains/panning (set_strip), insert effects (add_effect with exact available_effects IDs from mixer_graph read such as auris.fx.eq, auris.fx.compressor, auris.fx.guitar_amp, auris.fx.reverb, auris.fx.plate, auris.fx.delay; add_effect returns parameter keys, ranges, choices and descriptions), shared return buses (add_track kind bus + add_output sends; never put heavy 100% wet reverb inline on every track), and ducking (set_sidechain). Check levels with mix_balance and lint_project(audio: true), then finish with normalize_mix.
- Listening: when your client supports audio blocks, call listen to hear key sections and refine by ear before finishing; you can also call live_transport play so the user can audition the live window directly.";

/// Tools from [`crate::live_agent::definitions`] that belong strictly to the in-window side panel
/// and are therefore omitted from external stdio MCP live sessions.
const PANEL_ONLY_TOOLS: &[&str] = &[
    "production_record",
    "export_audio_attachment",
    "offer_choices",
    "suggest_issue_report",
    "report_status",
    "run_script",
    "list_instruments",
];

/// Connection record published by a running Auris Studio desktop instance.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct BridgeEndpoint {
    /// Wire protocol version (must match [`PROTOCOL_VERSION`]).
    pub version: u32,
    /// Process ID of the running Auris Studio application.
    pub pid: u32,
    /// Ephemeral loopback TCP port on `127.0.0.1`.
    pub port: u16,
    /// Random per-instance authentication token.
    pub token: String,
    /// Auris Studio application version string.
    pub app_version: String,
}

impl BridgeEndpoint {
    /// Default discovery file path, honoring [`BRIDGE_FILE_ENV`] when set and non-empty.
    pub fn default_path() -> PathBuf {
        if let Some(overridden) = std::env::var_os(BRIDGE_FILE_ENV)
            && !overridden.is_empty()
        {
            return PathBuf::from(overridden);
        }
        auris_session::config_dir().join(BRIDGE_FILE_NAME)
    }

    /// Loopback socket address for this endpoint.
    pub fn addr(&self) -> SocketAddr {
        SocketAddr::from(([127, 0, 0, 1], self.port))
    }

    /// Atomically writes the endpoint discovery file with restrictive permissions on Unix.
    pub fn write_to(&self, path: &Path) -> std::io::Result<()> {
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        let bytes = serde_json::to_vec_pretty(self)
            .map_err(|error| std::io::Error::new(std::io::ErrorKind::InvalidData, error))?;
        let tmp = path.with_extension(format!("json.tmp.{}", std::process::id()));
        let write_result = (|| -> std::io::Result<()> {
            let mut file = std::fs::File::create(&tmp)?;
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                file.set_permissions(std::fs::Permissions::from_mode(0o600))?;
            }
            file.write_all(&bytes)?;
            file.sync_all()?;
            drop(file);
            replace_file(&tmp, path)
        })();
        if write_result.is_err() {
            let _ = std::fs::remove_file(&tmp);
        }
        write_result
    }

    /// Reads and validates an endpoint discovery file.
    pub fn read_from(path: &Path) -> Result<Self, String> {
        let text = std::fs::read_to_string(path).map_err(|error| {
            if error.kind() == std::io::ErrorKind::NotFound {
                "Auris Studio is not running (no active live bridge). Launch Auris Studio with a project open and retry.".to_string()
            } else {
                format!("Could not read Auris live bridge discovery file {}: {error}", path.display())
            }
        })?;
        let endpoint: Self = serde_json::from_str(&text)
            .map_err(|error| format!("Invalid Auris live bridge discovery file: {error}"))?;
        if endpoint.version != PROTOCOL_VERSION {
            return Err(format!(
                "Auris live bridge protocol mismatch: desktop uses v{}, client expects v{}",
                endpoint.version, PROTOCOL_VERSION
            ));
        }
        if endpoint.port == 0 || endpoint.token.is_empty() {
            return Err("Invalid Auris live bridge endpoint (missing port or token)".into());
        }
        Ok(endpoint)
    }

    /// Removes the discovery file only if it still points to this exact process and token.
    pub fn remove_if_owned(&self, path: &Path) {
        if let Ok(current) = Self::read_from(path)
            && current.pid == self.pid
            && constant_time_eq(current.token.as_bytes(), self.token.as_bytes())
        {
            let _ = std::fs::remove_file(path);
        }
    }
}

/// Summary of one open project tab in Auris Studio.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct LiveWindowInfo {
    /// Stable identifier for this open tab within the running Auris Studio instance.
    pub window_id: String,
    /// Human-readable tab/project title.
    pub title: String,
    /// Saved `.auris` project path on disk, if the document has been saved or opened from disk.
    pub project_path: Option<String>,
    /// Whether the document has unsaved edits.
    pub dirty: bool,
    /// Whether this tab is the active/frontmost project tab.
    pub active: bool,
    /// Whether the tab is currently displaying the start-screen project chooser rather than an
    /// active arrangement.
    pub choosing_project: bool,
    /// Whether the tab is still loading a project file asynchronously from disk.
    #[serde(default)]
    pub opening: bool,
    /// Whether the transport is currently playing.
    pub playing: bool,
    /// Current playhead position in 1-based song bars.
    pub playhead_bar: f64,
    /// Current playhead position in ticks.
    pub playhead_tick: i64,
    /// Tempo at the playhead in BPM.
    pub tempo_bpm: f64,
    /// Current document revision number.
    pub revision: u64,
    /// Number of tracks in the project.
    pub track_count: usize,
}

/// Detailed live editor context for a single open project tab.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct LiveEditorContext {
    /// Basic window/tab summary.
    pub window: LiveWindowInfo,
    /// Currently selected track ID, if any.
    pub selected_track: Option<u64>,
    /// Currently selected track name, if any.
    pub selected_track_name: Option<String>,
    /// Primary selected clip ID, if any.
    pub selected_clip: Option<u64>,
    /// Primary selected clip name, if any.
    pub selected_clip_name: Option<String>,
    /// All currently selected clip IDs.
    pub selected_clips: Vec<u64>,
    /// Number of notes currently selected in the piano roll / drum editor.
    pub selected_notes_count: usize,
    /// Whether the user is currently mid-drag in the editor.
    pub user_dragging: bool,
    /// Whether Undo is currently available.
    pub can_undo: bool,
    /// Whether Redo is currently available.
    pub can_redo: bool,
}

/// Realtime transport action sent to the live desktop window.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(tag = "action", rename_all = "snake_case", deny_unknown_fields)]
pub enum TransportAction {
    /// Start playback in the live Auris Studio window, optionally seeking to a 1-based bar first.
    Play {
        /// Optional 1-based song bar to start playback from (e.g. `1` or `9.5`).
        #[serde(default)]
        from_bar: Option<f64>,
    },
    /// Stop playback in the live Auris Studio window.
    Stop,
    /// Move the playhead to a 1-based song bar and reveal it in the window.
    Seek {
        /// 1-based song bar (must be >= 1.0).
        bar: f64,
    },
}

/// Arguments for the `live_windows` MCP tool.
#[derive(Clone, Debug, Default, Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct LiveWindowsArgs {}

/// Arguments for the `live_context` MCP tool.
#[derive(Clone, Debug, Default, Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct LiveContextArgs {
    /// Optional target window/tab ID, project path, or title. Omit to inspect the active tab.
    #[serde(default)]
    pub window: Option<String>,
}

/// Arguments for the `live_transport` MCP tool.
#[derive(Clone, Debug, Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct LiveTransportArgs {
    /// Optional target window/tab ID, project path, or title. Omit to control the active tab.
    #[serde(default)]
    pub window: Option<String>,
    /// Transport action: `play`, `stop`, or `seek`.
    #[schemars(extend("enum" = ["play", "stop", "seek"]))]
    pub action: String,
    /// 1-based song bar (required for `seek`; optional start bar for `play`).
    #[serde(default)]
    pub bar: Option<f64>,
    /// Optional 1-based song bar to start playback from when `action` is `play`.
    #[serde(default)]
    pub from_bar: Option<f64>,
}

impl LiveTransportArgs {
    /// Validates and converts the flat MCP arguments into a canonical [`TransportAction`].
    pub fn into_action(self) -> Result<(Option<String>, TransportAction), String> {
        let action = match self.action.as_str() {
            "play" => TransportAction::Play {
                from_bar: self.from_bar.or(self.bar),
            },
            "stop" => {
                if self.bar.is_some() || self.from_bar.is_some() {
                    return Err(
                        "Invalid arguments for live_transport: stop does not take bar or from_bar"
                            .into(),
                    );
                }
                TransportAction::Stop
            }
            "seek" => {
                let Some(bar) = self.bar.or(self.from_bar) else {
                    return Err("Invalid arguments for live_transport: seek requires bar".into());
                };
                TransportAction::Seek { bar }
            }
            other => {
                return Err(format!(
                    "Invalid arguments for live_transport: action '{other}' must be play, stop, or seek"
                ));
            }
        };
        Ok((self.window, action))
    }
}

/// Project lifecycle action executed on the live desktop window.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "action", rename_all = "snake_case")]
pub enum ProjectAction {
    /// Open a new empty project tab ready to edit (dismissing any start-screen chooser).
    New,
    /// Open an existing `.auris` project file in a tab (or focus it if already open).
    Open {
        /// Path to an existing `.auris` project file (or project folder).
        path: String,
    },
    /// Save the target tab in place (requires an existing project path).
    Save,
    /// Save the target tab into a new project folder (`MySong.auris` -> `MySong/MySong.auris`).
    SaveAs {
        /// Destination `.auris` path; Auris Studio creates a folder for the project and its Audio/.
        path: String,
    },
}

/// Environment variable overriding the `auris-studio` executable path used by `live_launch`.
pub const STUDIO_BIN_ENV: &str = "AURIS_STUDIO_BIN";

/// Arguments for the `live_launch` MCP tool.
#[derive(Clone, Debug, Default, Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct LiveLaunchArgs {
    /// Optional `.auris` project path to open after launching (or in a tab if already running).
    #[serde(default)]
    pub project: Option<String>,
    /// When true and no `project` path is supplied, open a fresh empty project tab ready to edit.
    #[serde(default)]
    pub new_project: bool,
    /// Maximum seconds to wait for Auris Studio's live bridge to come up (2..60, default 15).
    #[serde(default)]
    #[schemars(range(min = 2, max = 60))]
    pub timeout_seconds: Option<u64>,
}

/// Arguments for the `live_project` MCP tool.
#[derive(Clone, Debug, Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct LiveProjectArgs {
    /// Optional target window/tab ID, project path, or title. Omit to use the active tab.
    #[serde(default)]
    pub window: Option<String>,
    /// Project lifecycle action: `new`, `open`, `save`, or `save_as`.
    #[schemars(extend("enum" = ["new", "open", "save", "save_as"]))]
    pub action: String,
    /// Required for `open` (existing `.auris` path) and `save_as` (destination `.auris` path).
    #[serde(default)]
    pub path: Option<String>,
}

impl LiveProjectArgs {
    /// Validates and converts the flat MCP arguments into a canonical [`ProjectAction`].
    pub fn into_action(self) -> Result<(Option<String>, ProjectAction), String> {
        let action = match self.action.as_str() {
            "new" => {
                if self.path.is_some() {
                    return Err(
                        "Invalid arguments for live_project: action 'new' does not take path; use 'save_as' after creating or 'open' for an existing project"
                            .into(),
                    );
                }
                ProjectAction::New
            }
            "open" => {
                let Some(path) = self
                    .path
                    .map(|s| s.trim().to_string())
                    .filter(|s| !s.is_empty())
                else {
                    return Err(
                        "Invalid arguments for live_project: action 'open' requires a non-empty path"
                            .into(),
                    );
                };
                ProjectAction::Open { path }
            }
            "save" => {
                if self.path.is_some() {
                    return Err(
                        "Invalid arguments for live_project: action 'save' does not take path; use 'save_as' to save to a new path"
                            .into(),
                    );
                }
                ProjectAction::Save
            }
            "save_as" => {
                let Some(path) = self
                    .path
                    .map(|s| s.trim().to_string())
                    .filter(|s| !s.is_empty())
                else {
                    return Err(
                        "Invalid arguments for live_project: action 'save_as' requires a non-empty path"
                            .into(),
                    );
                };
                ProjectAction::SaveAs { path }
            }
            other => {
                return Err(format!(
                    "Invalid arguments for live_project: action '{other}' must be new, open, save, or save_as"
                ));
            }
        };
        Ok((self.window, action))
    }
}

/// Outcome of [`BridgeClient::launch_desktop`].
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct LiveLaunchResult {
    /// `true` if Auris Studio was already running and reachable before this call.
    pub already_running: bool,
    /// Executable path spawned when launching a new instance (`None` when already running).
    pub launched_binary: Option<String>,
    /// Open project tabs after launch/activation.
    pub windows: Vec<LiveWindowInfo>,
}

/// Logical request sent from an external MCP proxy to the desktop bridge.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "op", rename_all = "snake_case")]
pub enum BridgeRequest {
    /// Health check.
    Ping,
    /// Lightweight presence heartbeat sent periodically by a connected `auris-mcp --live` server.
    Heartbeat {
        /// Stable unique identifier for this `auris-mcp --live` process instance.
        client_id: String,
        /// Optional MCP `clientInfo` name reported by the connected external agent.
        #[serde(default)]
        client_name: Option<String>,
        /// Optional OS process ID of the `auris-mcp --live` bridge process.
        #[serde(default)]
        pid: Option<u32>,
        /// Optional pinned window target (e.g. `workshop-c1` for isolated workshop subagents).
        #[serde(default)]
        pinned_target: Option<String>,
    },
    /// Graceful disconnect notification sent when an `auris-mcp --live` server exits.
    Disconnect {
        /// Identifier previously sent in [`Self::Heartbeat`].
        client_id: String,
    },
    /// List all open project tabs/windows.
    ListWindows,
    /// Focus/activate a specific (or active) project tab window.
    FocusWindow {
        /// Optional tab ID, project path or title. `None` activates the active tab.
        #[serde(default)]
        target: Option<String>,
    },
    /// Create, open, save, or save-as a project in the live desktop window.
    Project {
        /// Optional tab ID, project path or title. `None` uses the active tab.
        #[serde(default)]
        target: Option<String>,
        /// Project lifecycle action to perform.
        action: ProjectAction,
    },
    /// Read detailed live editor context (selection, playhead, undo state) for one tab.
    GetContext {
        /// Optional tab ID, project path or title. `None` picks the active tab.
        #[serde(default)]
        target: Option<String>,
    },
    /// Control realtime transport playback or playhead position on an open tab.
    Transport {
        /// Optional tab ID, project path or title. `None` picks the active tab.
        #[serde(default)]
        target: Option<String>,
        /// Transport command to execute.
        action: TransportAction,
    },
    /// Execute a canonical [`auris_session::live_agent::Command`] JSON payload on an open tab.
    ExecuteCommand {
        /// Optional tab ID, project path or title. `None` picks the active tab.
        #[serde(default)]
        target: Option<String>,
        /// Canonical command JSON with an `"action"` tag.
        command: Value,
    },
}

/// Authenticated envelope written as one JSON line over the loopback TCP socket.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct WireRequest {
    /// Per-instance bearer token from [`BridgeEndpoint`].
    pub token: String,
    /// Request body.
    pub request: BridgeRequest,
}

/// Result payload of a canonical live command executed by the desktop window.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum BridgeCommandOutput {
    /// Plain text / JSON tool answer.
    Text {
        /// Answer text.
        text: String,
    },
    /// Audio inspection report JSON (presented as text + PNG in MCP).
    Inspection {
        /// Serialized `AudioInspectionReport`.
        report: Value,
    },
    /// Audio audition JSON (presented as text + WAV audio blocks in MCP).
    Audition {
        /// Serialized `Audition`.
        audition: Value,
    },
}

/// Successful response payload returned by the desktop bridge.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum BridgePayload {
    /// Response to [`BridgeRequest::Ping`].
    Pong {
        /// Desktop application version.
        app_version: String,
        /// Number of open project tabs.
        window_count: usize,
    },
    /// Acknowledgement for lightweight presence notifications (`Heartbeat` / `Disconnect`).
    Ack,
    /// Response to [`BridgeRequest::ListWindows`].
    Windows {
        /// Open project tabs in window/tab order.
        windows: Vec<LiveWindowInfo>,
    },
    /// Response to [`BridgeRequest::GetContext`] and [`BridgeRequest::Transport`].
    Context {
        /// Current editor context for the target tab.
        context: LiveEditorContext,
    },
    /// Response to [`BridgeRequest::ExecuteCommand`].
    Command {
        /// Command output.
        output: BridgeCommandOutput,
        /// Updated revision after the command ran.
        revision: u64,
        /// Window ID that executed the command.
        window_id: String,
    },
}

/// Machine-readable error category returned by the desktop bridge.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BridgeErrorCode {
    /// Missing or invalid bearer token.
    Unauthorized,
    /// No open Auris Studio project window matched.
    NoOpenProject,
    /// The target string matched more than one open tab.
    AmbiguousTarget,
    /// The user is mid-drag or another live bridge job is currently running.
    Busy,
    /// Policy denied the operation (for example ReadOnly/Plan mode or explicit deny rule).
    Denied,
    /// Malformed request or unsupported command.
    InvalidRequest,
    /// Command execution failed.
    Failed,
}

/// Wire response written back as one JSON line by the desktop bridge.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "status", rename_all = "snake_case")]
pub enum BridgeResponse {
    /// Request succeeded.
    Ok {
        /// Response payload.
        payload: Box<BridgePayload>,
    },
    /// Request failed.
    Err {
        /// Error category.
        code: BridgeErrorCode,
        /// Human/model-readable explanation.
        message: String,
    },
}

impl BridgeResponse {
    /// Convenience constructor for a successful response.
    pub fn ok(payload: BridgePayload) -> Self {
        Self::Ok {
            payload: Box::new(payload),
        }
    }

    /// Convenience constructor for an error response.
    pub fn err(code: BridgeErrorCode, message: impl Into<String>) -> Self {
        Self::Err {
            code,
            message: message.into(),
        }
    }
}

/// Synchronous loopback client used by `auris-mcp --live` (inside `spawn_blocking`).
#[derive(Clone, Debug, Default)]
pub struct BridgeClient {
    endpoint_file: Option<PathBuf>,
}

impl BridgeClient {
    /// Creates a client using the default discovery path ([`BridgeEndpoint::default_path`]).
    pub fn new() -> Self {
        Self {
            endpoint_file: None,
        }
    }

    /// Creates a client reading an explicit discovery file path.
    pub fn with_endpoint_file(path: PathBuf) -> Self {
        Self {
            endpoint_file: Some(path),
        }
    }

    /// Resolves the discovery file path currently used by this client.
    pub fn endpoint_path(&self) -> PathBuf {
        self.endpoint_file
            .clone()
            .unwrap_or_else(BridgeEndpoint::default_path)
    }

    /// Sends one authenticated request to the currently running Auris Studio desktop instance.
    pub fn call(&self, request: BridgeRequest) -> Result<BridgePayload, String> {
        self.call_with_timeouts(request, CONNECT_TIMEOUT, REQUEST_TIMEOUT)
    }

    /// Sends a lightweight presence notification (`Heartbeat` or `Disconnect`) with short timeouts
    /// so it never stalls when Auris Studio is closed or busy.
    pub fn send_presence(&self, request: BridgeRequest) -> Result<(), String> {
        self.call_with_timeouts(request, PRESENCE_TIMEOUT, PRESENCE_TIMEOUT)
            .map(|_| ())
    }

    fn call_with_timeouts(
        &self,
        request: BridgeRequest,
        connect_timeout: Duration,
        read_timeout: Duration,
    ) -> Result<BridgePayload, String> {
        let path = self.endpoint_path();
        let endpoint = BridgeEndpoint::read_from(&path)?;
        let mut stream = TcpStream::connect_timeout(&endpoint.addr(), connect_timeout).map_err(
            |error| {
                format!(
                    "Could not connect to Auris Studio live bridge on 127.0.0.1:{} (pid {}): {error}. Make sure Auris Studio is running.",
                    endpoint.port, endpoint.pid
                )
            },
        )?;
        let _ = stream.set_nodelay(true);
        let _ = stream.set_read_timeout(Some(read_timeout));
        let _ = stream.set_write_timeout(Some(connect_timeout));
        let wire = WireRequest {
            token: endpoint.token,
            request,
        };
        write_json_line(&mut stream, &wire)
            .map_err(|error| format!("Failed to send request to Auris Studio: {error}"))?;
        let response: BridgeResponse = read_json_line(&mut stream)
            .map_err(|error| format!("Failed to read response from Auris Studio: {error}"))?;
        match response {
            BridgeResponse::Ok { payload } => Ok(*payload),
            BridgeResponse::Err { message, .. } => Err(message),
        }
    }

    /// Ensures Auris Studio is running and reachable over the live bridge.
    ///
    /// If an instance is already running, focuses it (and optionally opens `project` or creates a
    /// new empty tab). Otherwise locates and launches `auris-studio` detached with stdio silenced
    /// so it never interferes with an stdio MCP channel, then waits up to `timeout` for the bridge
    /// to answer `Ping`.
    pub fn launch_desktop(
        &self,
        project: Option<&Path>,
        new_project: bool,
        timeout: Duration,
    ) -> Result<LiveLaunchResult, String> {
        let already_running = self.call(BridgeRequest::Ping).is_ok();
        let mut launched_binary = None;
        if !already_running {
            let binary = find_studio_binary()?;
            let mut cmd = std::process::Command::new(&binary);
            cmd.env_remove("ELECTRON_RUN_AS_NODE")
                .stdin(std::process::Stdio::null())
                .stdout(std::process::Stdio::null())
                .stderr(std::process::Stdio::null());
            #[cfg(windows)]
            {
                use std::os::windows::process::CommandExt;
                const CREATE_NEW_PROCESS_GROUP: u32 = 0x0000_0200;
                cmd.creation_flags(CREATE_NEW_PROCESS_GROUP);
            }
            if let Some(file) = &self.endpoint_file {
                cmd.env(BRIDGE_FILE_ENV, file);
            }
            if let Some(path) = project {
                cmd.arg(path);
            }
            let mut child = cmd.spawn().map_err(|error| {
                format!(
                    "Failed to launch Auris Studio ({}): {error}",
                    binary.display()
                )
            })?;
            launched_binary = Some(binary.to_string_lossy().into_owned());

            let deadline = std::time::Instant::now() + timeout;
            loop {
                if self.call(BridgeRequest::Ping).is_ok() {
                    break;
                }
                if let Ok(Some(status)) = child.try_wait() {
                    return Err(format!(
                        "Auris Studio ({}) exited before its live bridge became ready (status: {status})",
                        binary.display()
                    ));
                }
                if std::time::Instant::now() >= deadline {
                    return Err(format!(
                        "Timed out after {}s waiting for Auris Studio's live bridge at {}",
                        timeout.as_secs(),
                        self.endpoint_path().display()
                    ));
                }
                std::thread::sleep(Duration::from_millis(150));
            }
            // Wait for any initial window creation and asynchronous CLI project load to settle so
            // the caller can call `inspect_project` immediately without racing startup.
            while std::time::Instant::now() < deadline {
                if let Ok(BridgePayload::Windows { windows }) =
                    self.call(BridgeRequest::ListWindows)
                {
                    let ready = !windows.is_empty()
                        && !windows.iter().any(|w| w.opening)
                        && (project.is_none() || windows.iter().any(|w| w.project_path.is_some()));
                    if ready {
                        break;
                    }
                }
                std::thread::sleep(Duration::from_millis(100));
            }
        } else {
            let _ = self.call(BridgeRequest::FocusWindow { target: None });
            if let Some(path) = project {
                let _ = self.call(BridgeRequest::Project {
                    target: None,
                    action: ProjectAction::Open {
                        path: path.to_string_lossy().into_owned(),
                    },
                })?;
            }
        }

        if project.is_none() && new_project {
            let _ = self.call(BridgeRequest::Project {
                target: None,
                action: ProjectAction::New,
            })?;
        }

        let BridgePayload::Windows { windows } = self.call(BridgeRequest::ListWindows)? else {
            return Err("Unexpected response from Auris live bridge".into());
        };
        Ok(LiveLaunchResult {
            already_running,
            launched_binary,
            windows,
        })
    }
}

/// Resolves the `auris-studio` desktop binary to spawn for `live_launch`.
///
/// Search order: `AURIS_STUDIO_BIN` env var, sibling binary beside the running executable
/// (`auris-mcp` and `auris-studio` live in the same directory in Cargo builds and installs),
/// standard macOS application bundles, and finally `auris-studio` on `PATH`.
pub fn find_studio_binary() -> Result<PathBuf, String> {
    if let Some(explicit) = std::env::var_os(STUDIO_BIN_ENV)
        && !explicit.is_empty()
    {
        let path = PathBuf::from(explicit);
        if path.is_file() {
            return Ok(path);
        }
        return Err(format!(
            "{STUDIO_BIN_ENV} points to '{}', which does not exist",
            path.display()
        ));
    }

    let bin_name = if cfg!(windows) {
        "auris-studio.exe"
    } else {
        "auris-studio"
    };

    if let Ok(exe) = std::env::current_exe()
        && let Some(dir) = exe.parent()
    {
        let sibling = dir.join(bin_name);
        if sibling.is_file() {
            return Ok(sibling);
        }
    }

    if cfg!(target_os = "macos") {
        let mut bundles = vec![PathBuf::from(
            "/Applications/Auris Studio.app/Contents/MacOS/auris-studio",
        )];
        if let Some(home) = std::env::var_os("HOME") {
            bundles.push(
                PathBuf::from(home)
                    .join("Applications/Auris Studio.app/Contents/MacOS/auris-studio"),
            );
        }
        for candidate in bundles {
            if candidate.is_file() {
                return Ok(candidate);
            }
        }
    }

    if let Some(paths) = std::env::var_os("PATH") {
        for dir in std::env::split_paths(&paths) {
            let candidate = dir.join(bin_name);
            if candidate.is_file() {
                return Ok(candidate);
            }
        }
    }

    Err(format!(
        "Could not locate {bin_name}. Install Auris Studio or set {STUDIO_BIN_ENV} to its executable path."
    ))
}

/// Writes a single newline-terminated JSON message, enforcing [`MAX_WIRE_BYTES`].
pub fn write_json_line<W: Write, T: Serialize>(writer: &mut W, value: &T) -> std::io::Result<()> {
    let mut bytes = serde_json::to_vec(value)
        .map_err(|error| std::io::Error::new(std::io::ErrorKind::InvalidData, error))?;
    if bytes.len() + 1 > MAX_WIRE_BYTES {
        return Err(std::io::Error::new(
            std::io::ErrorKind::InvalidData,
            "wire message exceeds maximum size",
        ));
    }
    bytes.push(b'\n');
    writer.write_all(&bytes)?;
    writer.flush()
}

/// Reads a single newline-terminated JSON message with a strict [`MAX_WIRE_BYTES`] cap.
pub fn read_json_line<R: std::io::Read, T: for<'de> Deserialize<'de>>(
    reader: &mut R,
) -> std::io::Result<T> {
    let mut limited = BufReader::new(std::io::Read::take(reader, MAX_WIRE_BYTES as u64 + 1));
    let mut line = Vec::new();
    let n = limited.read_until(b'\n', &mut line)?;
    if n == 0 {
        return Err(std::io::Error::new(
            std::io::ErrorKind::UnexpectedEof,
            "connection closed before a complete line arrived",
        ));
    }
    if line.len() > MAX_WIRE_BYTES {
        return Err(std::io::Error::new(
            std::io::ErrorKind::InvalidData,
            "wire message exceeded maximum size",
        ));
    }
    serde_json::from_slice(&line)
        .map_err(|error| std::io::Error::new(std::io::ErrorKind::InvalidData, error))
}

/// Constant-time byte slice comparison for bearer token verification.
pub fn constant_time_eq(a: &[u8], b: &[u8]) -> bool {
    if a.len() != b.len() {
        return false;
    }
    let mut diff = 0u8;
    for (&x, &y) in a.iter().zip(b.iter()) {
        diff |= x ^ y;
    }
    diff == 0
}

/// Builds the model-facing tool catalog exposed by `auris-mcp --live`.
///
/// Includes the desktop-only live tools (`live_launch`, `live_project`, `live_windows`,
/// `live_context`, `live_transport`) plus the live session commands and reference tools from
/// [`crate::live_agent::definitions`], excluding side-panel-only tools. Every live session
/// command gains an optional `window` target parameter so multi-tab sessions can be addressed
/// explicitly when needed.
pub fn live_mcp_definitions() -> Vec<crate::live_agent::Definition> {
    let mut tools = vec![
        crate::live_agent::Definition {
            name: "live_launch".into(),
            description: "Launch Auris Studio desktop if it is not running (or bring it to front if already open) and wait for its live bridge. Pass new_project: true to open a blank project tab ready for editing, or project: <path> to open an existing .auris file.".into(),
            parameters: crate::parameter_schema::<LiveLaunchArgs>(),
        },
        crate::live_agent::Definition {
            name: "live_project".into(),
            description: "Create, open, or save a project in the running Auris Studio window: action 'new' opens a blank tab, 'open' opens an existing .auris file at path, 'save' saves the current project in place, and 'save_as' saves into a new project folder at path (MySong.auris writes MySong/MySong.auris).".into(),
            parameters: crate::parameter_schema::<LiveProjectArgs>(),
        },
        crate::live_agent::Definition {
            name: "live_windows".into(),
            description: "List all currently open Auris Studio project windows/tabs with their IDs, titles, file paths, dirty flags, active state, playhead bar and track counts.".into(),
            parameters: crate::parameter_schema::<LiveWindowsArgs>(),
        },
        crate::live_agent::Definition {
            name: "live_context".into(),
            description: "Read the live editor context of the active (or targeted) Auris Studio window: selected track, selected clips, selected note count, playhead position, transport playing state and Undo/Redo availability.".into(),
            parameters: crate::parameter_schema::<LiveContextArgs>(),
        },
        crate::live_agent::Definition {
            name: "live_transport".into(),
            description: "Control realtime playback on the open Auris Studio window: play (optionally from a 1-based bar), stop, or seek the playhead to a 1-based bar.".into(),
            parameters: crate::parameter_schema::<LiveTransportArgs>(),
        },
    ];
    let reference_names: std::collections::HashSet<String> = crate::runtime::live_references()
        .into_iter()
        .map(|def| def.name)
        .collect();
    for mut def in crate::live_agent::definitions() {
        if PANEL_ONLY_TOOLS.contains(&def.name.as_str()) {
            continue;
        }
        if !reference_names.contains(&def.name) {
            inject_window_parameter(&mut def.parameters);
        }
        tools.push(def);
    }
    tools
}

/// Whether `name` is one of the live-bridge-only desktop tools (`live_launch`, `live_project`,
/// `live_windows`, `live_context`, `live_transport`).
pub fn is_live_desktop_tool(name: &str) -> bool {
    matches!(
        name,
        "live_launch" | "live_project" | "live_windows" | "live_context" | "live_transport"
    )
}

/// Whether `name` is withheld from external live MCP sessions.
pub fn is_panel_only_tool(name: &str) -> bool {
    PANEL_ONLY_TOOLS.contains(&name)
}

fn inject_window_parameter(schema: &mut Value) {
    let Some(properties) = schema
        .as_object_mut()
        .and_then(|obj| obj.get_mut("properties"))
        .and_then(Value::as_object_mut)
    else {
        return;
    };
    properties.entry("window".to_string()).or_insert_with(|| {
        serde_json::json!({
            "type": ["string", "null"],
            "description": "Optional open Auris Studio tab ID, project path, or title. Omit to use the active tab."
        })
    });
}

fn replace_file(tmp: &Path, dst: &Path) -> std::io::Result<()> {
    match std::fs::rename(tmp, dst) {
        Ok(()) => Ok(()),
        Err(error) if dst.exists() => {
            // On Windows, rename fails when the destination already exists.
            let _ = std::fs::remove_file(dst);
            std::fs::rename(tmp, dst).map_err(|_| error)
        }
        Err(error) => Err(error),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn endpoint_roundtrip_and_owned_cleanup() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("live-bridge.json");
        let ep1 = BridgeEndpoint {
            version: PROTOCOL_VERSION,
            pid: 1234,
            port: 41234,
            token: "secret-a".into(),
            app_version: "0.28.0".into(),
        };
        ep1.write_to(&path).unwrap();
        assert_eq!(BridgeEndpoint::read_from(&path).unwrap(), ep1);

        // Overwrite with a newer instance; the older instance must not delete it.
        let ep2 = BridgeEndpoint {
            version: PROTOCOL_VERSION,
            pid: 5678,
            port: 41235,
            token: "secret-b".into(),
            app_version: "0.28.0".into(),
        };
        ep2.write_to(&path).unwrap();
        ep1.remove_if_owned(&path);
        assert!(path.exists());
        assert_eq!(BridgeEndpoint::read_from(&path).unwrap(), ep2);

        ep2.remove_if_owned(&path);
        assert!(!path.exists());
    }

    #[test]
    fn constant_time_eq_checks_length_and_contents() {
        assert!(constant_time_eq(b"abcdef", b"abcdef"));
        assert!(!constant_time_eq(b"abcdef", b"abcdeg"));
        assert!(!constant_time_eq(b"abcdef", b"abcde"));
    }

    #[test]
    fn wire_json_line_roundtrips_requests_and_responses() {
        let mut buf = Vec::new();
        let req = WireRequest {
            token: "tok".into(),
            request: BridgeRequest::Transport {
                target: Some("win-1".into()),
                action: TransportAction::Play {
                    from_bar: Some(5.0),
                },
            },
        };
        write_json_line(&mut buf, &req).unwrap();
        let mut cursor = std::io::Cursor::new(buf);
        let decoded: WireRequest = read_json_line(&mut cursor).unwrap();
        assert_eq!(decoded.token, "tok");
        assert_eq!(decoded.request, req.request);

        let mut hb_buf = Vec::new();
        let hb_req = WireRequest {
            token: "tok".into(),
            request: BridgeRequest::Heartbeat {
                client_id: "mcp-1".into(),
                client_name: Some("Claude Desktop".into()),
                pid: Some(42),
                pinned_target: None,
            },
        };
        write_json_line(&mut hb_buf, &hb_req).unwrap();
        let mut hb_cursor = std::io::Cursor::new(hb_buf);
        let decoded_hb: WireRequest = read_json_line(&mut hb_cursor).unwrap();
        assert_eq!(decoded_hb.request, hb_req.request);
    }

    #[test]
    fn live_mcp_catalog_includes_desktop_tools_and_omits_panel_only_tools() {
        let defs = live_mcp_definitions();
        let names: Vec<&str> = defs.iter().map(|d| d.name.as_str()).collect();
        assert!(names.contains(&"live_launch"));
        assert!(names.contains(&"live_project"));
        assert!(names.contains(&"live_windows"));
        assert!(names.contains(&"live_context"));
        assert!(names.contains(&"live_transport"));
        assert!(names.contains(&"inspect_project"));
        assert!(names.contains(&"edit_notes"));
        assert!(names.contains(&"listen"));
        assert!(names.contains(&"tool_help"));
        for omitted in PANEL_ONLY_TOOLS {
            assert!(!names.contains(omitted), "should omit {omitted}");
        }
        let edit_notes = defs.iter().find(|d| d.name == "edit_notes").unwrap();
        assert!(edit_notes.parameters["properties"]["window"].is_object());
    }

    #[test]
    fn every_live_mcp_tool_has_an_explicit_safety_classification() {
        use auris_session::external_mcp::{LiveToolSafety, classify_known_live_tool};

        let defs = live_mcp_definitions();
        for def in &defs {
            assert!(
                classify_known_live_tool(&def.name).is_some(),
                "live MCP tool '{}' is missing from auris_session::external_mcp safety lists",
                def.name
            );
        }
        assert_eq!(
            classify_known_live_tool("inspect_project"),
            Some(LiveToolSafety::ReadOnly)
        );
        assert_eq!(
            classify_known_live_tool("edit_notes"),
            Some(LiveToolSafety::ReversibleEdit)
        );
        assert_eq!(
            classify_known_live_tool("live_project"),
            Some(LiveToolSafety::ExternalOrDisk)
        );
        assert_eq!(
            classify_known_live_tool("render"),
            Some(LiveToolSafety::ExternalOrDisk)
        );
    }

    #[test]
    fn live_project_args_validate_all_actions() {
        let (_, new_act) = LiveProjectArgs {
            window: None,
            action: "new".into(),
            path: None,
        }
        .into_action()
        .unwrap();
        assert_eq!(new_act, ProjectAction::New);

        assert!(
            LiveProjectArgs {
                window: None,
                action: "new".into(),
                path: Some("foo.auris".into()),
            }
            .into_action()
            .is_err()
        );

        let (_, save_as) = LiveProjectArgs {
            window: Some("tab-1".into()),
            action: "save_as".into(),
            path: Some("/tmp/Song.auris".into()),
        }
        .into_action()
        .unwrap();
        assert_eq!(
            save_as,
            ProjectAction::SaveAs {
                path: "/tmp/Song.auris".into()
            }
        );

        assert!(
            LiveProjectArgs {
                window: None,
                action: "save_as".into(),
                path: None,
            }
            .into_action()
            .is_err()
        );
    }
}
