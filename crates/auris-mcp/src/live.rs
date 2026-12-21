//! Live desktop MCP frontend (`auris-mcp --live`).
//!
//! Proxies MCP tool calls over stdio to the currently running Auris Studio desktop window via
//! [`auris_toolbox::live_bridge::BridgeClient`]. Every edit lands immediately in the open window
//! as one ordinary Undo step, while realtime playback, selection context and audio listening
//! stay synchronized with the desktop UI.

use std::sync::atomic::{AtomicU64, Ordering as AtomicOrdering};
use std::sync::{Arc, Mutex};

use auris_session::external_mcp::{LiveToolSafety, live_tool_safety};
use auris_toolbox as toolbox;
use auris_toolbox::live_bridge::{
    BridgeClient, BridgeCommandOutput, BridgePayload, BridgeRequest, LIVE_MCP_INSTRUCTIONS,
    LiveContextArgs, LiveLaunchArgs, LiveProjectArgs, LiveTransportArgs, LiveWindowsArgs,
    PRESENCE_HEARTBEAT_INTERVAL, is_live_desktop_tool, is_panel_only_tool, live_mcp_definitions,
};
use rmcp::model::{
    CallToolRequestParams, CallToolResponse, CallToolResult, ContentBlock, ErrorData,
    Implementation, InitializeRequestParams, InitializeResult, ListToolsResult,
    PaginatedRequestParams, ServerCapabilities, ServerConfig, Tool, ToolAnnotations,
};
use rmcp::service::RequestContext;
use rmcp::{RoleServer, ServerHandler};
use serde_json::{Map, Value};

static NEXT_CLIENT_SEQ: AtomicU64 = AtomicU64::new(1);

#[derive(Debug)]
struct PresenceState {
    client_id: String,
    client_name: Mutex<Option<String>>,
    pinned_target: Option<String>,
}

impl PresenceState {
    fn new() -> Self {
        let seq = NEXT_CLIENT_SEQ.fetch_add(1, AtomicOrdering::Relaxed);
        Self {
            client_id: format!("mcp-{}-{seq}", std::process::id()),
            client_name: Mutex::new(None),
            pinned_target: default_window_target(),
        }
    }

    fn set_client_name(&self, name: Option<String>) {
        if let Ok(mut guard) = self.client_name.lock() {
            *guard = name;
        }
    }

    fn heartbeat_request(&self) -> BridgeRequest {
        let client_name = self.client_name.lock().ok().and_then(|guard| guard.clone());
        BridgeRequest::Heartbeat {
            client_id: self.client_id.clone(),
            client_name,
            pid: Some(std::process::id()),
            pinned_target: self.pinned_target.clone(),
        }
    }

    fn disconnect_request(&self) -> BridgeRequest {
        BridgeRequest::Disconnect {
            client_id: self.client_id.clone(),
        }
    }
}

/// Background heartbeat loop guard for a live MCP session.
pub(crate) struct PresenceGuard {
    client: BridgeClient,
    presence: Arc<PresenceState>,
    task: tokio::task::JoinHandle<()>,
}

impl PresenceGuard {
    /// Stops periodic heartbeats and notifies Auris Studio that this MCP client disconnected.
    pub(crate) async fn stop(self) {
        self.task.abort();
        let client = self.client;
        let request = self.presence.disconnect_request();
        let _ = tokio::task::spawn_blocking(move || {
            let _ = client.send_presence(request);
        })
        .await;
    }
}

/// MCP server handler that drives a live Auris Studio desktop window through the local bridge.
#[derive(Clone, Debug)]
pub(crate) struct LiveAurisMcp {
    client: BridgeClient,
    groups: toolbox::ToolGroups,
    presence: Arc<PresenceState>,
}

impl LiveAurisMcp {
    /// Creates a live MCP handler backed by `client` and filtered by `groups`.
    pub(crate) fn new(client: BridgeClient, groups: toolbox::ToolGroups) -> Self {
        Self {
            client,
            groups,
            presence: Arc::new(PresenceState::new()),
        }
    }

    /// Starts a lightweight periodic heartbeat loop so Auris Studio can show a live MCP
    /// connection indicator even while the external agent is idle between tool calls.
    pub(crate) fn start_presence_loop(&self) -> PresenceGuard {
        let client = self.client.clone();
        let presence = Arc::clone(&self.presence);
        let task = tokio::spawn(async move {
            let mut interval = tokio::time::interval(PRESENCE_HEARTBEAT_INTERVAL);
            interval.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
            loop {
                interval.tick().await;
                let client = client.clone();
                let request = presence.heartbeat_request();
                let _ = tokio::task::spawn_blocking(move || {
                    let _ = client.send_presence(request);
                })
                .await;
            }
        });
        PresenceGuard {
            client: self.client.clone(),
            presence: Arc::clone(&self.presence),
            task,
        }
    }

    fn spawn_heartbeat(&self) {
        let client = self.client.clone();
        let request = self.presence.heartbeat_request();
        tokio::task::spawn_blocking(move || {
            let _ = client.send_presence(request);
        });
    }

    fn allowed_definitions(&self) -> Vec<toolbox::live_agent::Definition> {
        live_mcp_definitions()
            .into_iter()
            .filter(|def| is_live_desktop_tool(&def.name) || self.groups.allows(&def.name))
            .collect()
    }
}

impl ServerHandler for LiveAurisMcp {
    fn get_info(&self) -> ServerConfig {
        let mut info = ServerConfig::default();
        info.capabilities = ServerCapabilities::builder().enable_tools().build();
        info.server_info = Implementation::new(env!("CARGO_PKG_NAME"), env!("CARGO_PKG_VERSION"));
        info.instructions = Some(LIVE_MCP_INSTRUCTIONS.to_string());
        info
    }

    async fn initialize(
        &self,
        request: InitializeRequestParams,
        context: RequestContext<RoleServer>,
    ) -> Result<InitializeResult, ErrorData> {
        let reported_name = request
            .client_info
            .title
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .or_else(|| {
                let name = request.client_info.name.trim();
                (!name.is_empty()).then_some(name)
            })
            .map(str::to_string);
        self.presence.set_client_name(reported_name);
        self.spawn_heartbeat();
        context.peer.set_peer_info(request.clone());
        self.negotiate_initialize(&request)
    }

    async fn list_tools(
        &self,
        _request: Option<PaginatedRequestParams>,
        _context: RequestContext<RoleServer>,
    ) -> Result<ListToolsResult, ErrorData> {
        let tools = self
            .allowed_definitions()
            .into_iter()
            .map(|mut def| {
                toolbox::compact_parameters(&mut def.parameters);
                let annotations = live_tool_annotations(&def.name);
                Tool::new(
                    def.name,
                    toolbox::concise_description(&def.description),
                    def.parameters.as_object().expect("object schema").clone(),
                )
                .annotate(annotations)
            })
            .collect();
        Ok(ListToolsResult {
            tools,
            ..Default::default()
        })
    }

    async fn call_tool(
        &self,
        request: CallToolRequestParams,
        _context: RequestContext<RoleServer>,
    ) -> Result<CallToolResponse, ErrorData> {
        let name = request.name.to_string();
        if is_panel_only_tool(&name) {
            return Ok(CallToolResult::error(vec![ContentBlock::text(format!(
                "Tool {name} is only available inside Auris Studio's built-in side panel."
            ))])
            .into());
        }
        if !is_live_desktop_tool(&name) && !self.groups.allows(&name) {
            return Ok(CallToolResult::error(vec![ContentBlock::text(format!(
                "Tool {name} is disabled. Enable group '{}' in AURIS_MCP_TOOL_GROUPS and restart the server.",
                toolbox::tool_group(&name)
            ))])
            .into());
        }

        let arguments = Value::Object(request.arguments.unwrap_or_default());
        let catalog = self.allowed_definitions();
        let known = catalog.iter().any(|def| def.name == name);
        let client = self.client.clone();
        let call_name = name.clone();
        let call_args = arguments.clone();

        let outcome = tokio::task::spawn_blocking(move || {
            dispatch_live_tool(&client, &catalog, &call_name, call_args)
        })
        .await
        .map_err(|error| ErrorData::internal_error(error.to_string(), None))?;

        let result = match outcome {
            Ok(blocks) => Ok(CallToolResponse::Complete(CallToolResult::success(blocks))),
            Err(error) => Ok(CallToolResponse::Complete(CallToolResult::error(vec![
                ContentBlock::text(error),
            ]))),
        };
        recover_live_argument_error(result, &name, known)
    }
}

/// Maps a live tool name to MCP [`ToolAnnotations`] reflecting its Undo reversibility and
/// external side-effect boundary.
fn live_tool_annotations(name: &str) -> ToolAnnotations {
    match live_tool_safety(name) {
        LiveToolSafety::ReadOnly => ToolAnnotations::new()
            .read_only(true)
            .destructive(false)
            .idempotent(true)
            .open_world(false),
        LiveToolSafety::ReversibleEdit => ToolAnnotations::new()
            .read_only(false)
            .destructive(false)
            .open_world(false),
        LiveToolSafety::ExternalOrDisk => ToolAnnotations::new()
            .read_only(false)
            .destructive(true)
            .open_world(true),
    }
}

/// Live-mode counterpart of `recover_argument_error`: never consults the saved-file schema
/// (which requires `project`), since `toolbox::live_agent::command` already attaches the exact
/// live field hint.
fn recover_live_argument_error(
    result: Result<CallToolResponse, ErrorData>,
    name: &str,
    known: bool,
) -> Result<CallToolResponse, ErrorData> {
    let guidance = || {
        format!(
            "Call tool_help with name '{name}' for exact fields and examples, then correct the arguments."
        )
    };
    match result {
        Err(error) if known && error.code == rmcp::model::ErrorCode::INVALID_PARAMS => {
            Ok(CallToolResult::error(vec![ContentBlock::text(format!(
                "Invalid arguments for {name}: {}. {}",
                error.message,
                guidance()
            ))])
            .into())
        }
        Ok(CallToolResponse::Complete(mut result))
            if known
                && result.is_error == Some(true)
                && result
                    .content
                    .iter()
                    .filter_map(|content| content.as_text())
                    .any(|content| content.text.starts_with("Invalid arguments")) =>
        {
            result.content.push(ContentBlock::text(guidance()));
            Ok(result.into())
        }
        other => other,
    }
}

/// Optional environment variable set on isolated workshop subagent CLIs so every live MCP tool
/// call automatically targets that candidate's headless session without touching user windows.
const DEFAULT_WINDOW_ENV: &str = "AURIS_LIVE_DEFAULT_WINDOW";

fn default_window_target() -> Option<String> {
    std::env::var(DEFAULT_WINDOW_ENV)
        .ok()
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
}

fn dispatch_live_tool(
    client: &BridgeClient,
    catalog: &[toolbox::live_agent::Definition],
    name: &str,
    arguments: Value,
) -> Result<Vec<ContentBlock>, String> {
    if let Some(reference_result) =
        toolbox::runtime::call_live_reference_in(name, arguments.clone(), catalog)
    {
        return reference_result.map(|text| vec![ContentBlock::text(text)]);
    }

    let pinned_window = default_window_target();

    match name {
        "live_launch" => {
            if let Some(target) = &pinned_window {
                return Err(format!(
                    "live_launch is disabled inside a workshop candidate session pinned to '{target}'. Edit the assigned project directly."
                ));
            }
            let args: LiveLaunchArgs = serde_json::from_value(arguments)
                .map_err(|error| format!("Invalid arguments for live_launch: {error}"))?;
            let timeout_secs = args.timeout_seconds.unwrap_or(15).clamp(2, 60);
            let project_path = args
                .project
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(std::path::PathBuf::from);
            let launched = client.launch_desktop(
                project_path.as_deref(),
                args.new_project,
                std::time::Duration::from_secs(timeout_secs),
            )?;
            let text =
                serde_json::to_string_pretty(&launched).map_err(|error| error.to_string())?;
            return Ok(vec![ContentBlock::text(text)]);
        }
        "live_project" => {
            if let Some(target) = &pinned_window {
                return Err(format!(
                    "live_project is disabled inside a workshop candidate session pinned to '{target}'. Auris Workshop saves the candidate automatically."
                ));
            }
            let args: LiveProjectArgs = serde_json::from_value(arguments)
                .map_err(|error| format!("Invalid arguments for live_project: {error}"))?;
            let (target, action) = args.into_action()?;
            let payload = client.call(BridgeRequest::Project { target, action })?;
            let BridgePayload::Context { context } = payload else {
                return Err("Unexpected response from Auris live bridge".into());
            };
            let text = serde_json::to_string_pretty(&context).map_err(|error| error.to_string())?;
            return Ok(vec![ContentBlock::text(text)]);
        }
        "live_windows" => {
            let _: LiveWindowsArgs = serde_json::from_value(arguments)
                .map_err(|error| format!("Invalid arguments for live_windows: {error}"))?;
            let payload = client.call(BridgeRequest::ListWindows)?;
            let BridgePayload::Windows { windows } = payload else {
                return Err("Unexpected response from Auris live bridge".into());
            };
            let text = serde_json::to_string_pretty(&serde_json::json!({ "windows": windows }))
                .map_err(|error| error.to_string())?;
            return Ok(vec![ContentBlock::text(text)]);
        }
        "live_context" => {
            let args: LiveContextArgs = serde_json::from_value(arguments)
                .map_err(|error| format!("Invalid arguments for live_context: {error}"))?;
            let payload = client.call(BridgeRequest::GetContext {
                target: args.window.or(pinned_window),
            })?;
            let BridgePayload::Context { context } = payload else {
                return Err("Unexpected response from Auris live bridge".into());
            };
            let text = serde_json::to_string_pretty(&context).map_err(|error| error.to_string())?;
            return Ok(vec![ContentBlock::text(text)]);
        }
        "live_transport" => {
            let args: LiveTransportArgs = serde_json::from_value(arguments)
                .map_err(|error| format!("Invalid arguments for live_transport: {error}"))?;
            let (target, action) = args.into_action()?;
            let payload = client.call(BridgeRequest::Transport {
                target: target.or(pinned_window),
                action,
            })?;
            let BridgePayload::Context { context } = payload else {
                return Err("Unexpected response from Auris live bridge".into());
            };
            let text = serde_json::to_string_pretty(&context).map_err(|error| error.to_string())?;
            return Ok(vec![ContentBlock::text(text)]);
        }
        _ => {}
    }

    let (target, stripped) = extract_window_target(arguments)?;
    let target = target.or(pinned_window);
    let command = translate_live_command(name, &stripped)?;
    let command_json = serde_json::to_value(&command).map_err(|error| error.to_string())?;
    let payload = client.call(BridgeRequest::ExecuteCommand {
        target,
        command: command_json,
    })?;
    let BridgePayload::Command { output, .. } = payload else {
        return Err("Unexpected response from Auris live bridge".into());
    };
    present_command_output(name, output)
}

fn extract_window_target(arguments: Value) -> Result<(Option<String>, Value), String> {
    let mut map: Map<String, Value> = match arguments {
        Value::Object(map) => map,
        Value::Null => Map::new(),
        _ => return Err("Invalid arguments: expected a JSON object".into()),
    };
    let target = match map.remove("window") {
        None | Some(Value::Null) => None,
        Some(Value::String(s)) => {
            let trimmed = s.trim();
            if trimmed.is_empty() {
                None
            } else {
                Some(trimmed.to_string())
            }
        }
        Some(_) => {
            return Err("Invalid arguments: window must be a string or omitted".into());
        }
    };
    Ok((target, Value::Object(map)))
}

fn translate_live_command(
    name: &str,
    args: &Value,
) -> Result<auris_session::live_agent::Command, String> {
    if name == "edit_notes" {
        let parsed: toolbox::score_input::Args = serde_json::from_value(args.clone())
            .map_err(|error| format!("Invalid arguments for edit_notes: {error}"))?;
        return parsed.command();
    }
    if name == toolbox::live_agent::transcription_import::NAME {
        let parsed: toolbox::live_agent::transcription_import::Args =
            serde_json::from_value(args.clone())
                .map_err(|error| format!("Invalid arguments for {name}: {error}"))?;
        return parsed.command(&auris_session::AnalysisControl::default());
    }
    match toolbox::live_agent::command(name, args)? {
        Some(command) => Ok(command),
        None => Err(format!("Unknown live tool: {name}")),
    }
}

fn present_command_output(
    name: &str,
    output: BridgeCommandOutput,
) -> Result<Vec<ContentBlock>, String> {
    match output {
        BridgeCommandOutput::Text { text } => {
            if name == "modulation_spectrum" {
                let report = serde_json::from_str(&text).map_err(|error| error.to_string())?;
                let presented = toolbox::modulation::present(&report)?;
                Ok(vec![
                    ContentBlock::text(presented.text),
                    ContentBlock::image(presented.png, "image/png"),
                ])
            } else {
                Ok(vec![ContentBlock::text(text)])
            }
        }
        BridgeCommandOutput::Inspection { report } => {
            let report = serde_json::from_value(report).map_err(|error| error.to_string())?;
            let presented = toolbox::audio_inspection::present(&report)?;
            Ok(vec![
                ContentBlock::text(presented.text),
                ContentBlock::image(presented.png, "image/png"),
            ])
        }
        BridgeCommandOutput::Audition { audition } => {
            let audition: auris_session::audio_audition::Audition =
                serde_json::from_value(audition).map_err(|error| error.to_string())?;
            let mut blocks = vec![ContentBlock::text(audition.text())];
            for clip in &audition.clips {
                blocks.push(ContentBlock::text(audition.caption(clip)));
                blocks.push(ContentBlock::audio(clip.wav_base64.clone(), "audio/wav"));
            }
            Ok(blocks)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use auris_session::{Session, SessionOptions};
    use auris_toolbox::live_bridge::{
        BridgeEndpoint, BridgeErrorCode, BridgeResponse, LiveEditorContext, LiveWindowInfo,
        PROTOCOL_VERSION, WireRequest, constant_time_eq, read_json_line, write_json_line,
    };
    use rmcp::ServiceExt;
    use std::net::TcpListener;
    use std::sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    };

    /// In-process mock desktop bridge backed by a real headless `Session`.
    struct MockDesktopBridge {
        endpoint_file: std::path::PathBuf,
        shutdown: Arc<AtomicBool>,
        presence_events: Arc<Mutex<Vec<BridgeRequest>>>,
        addr: std::net::SocketAddr,
        thread: Option<std::thread::JoinHandle<()>>,
        _dir: tempfile::TempDir,
    }

    impl MockDesktopBridge {
        fn start() -> Self {
            let dir = tempfile::tempdir().unwrap();
            let endpoint_file = dir.path().join("live-bridge.json");
            let listener = TcpListener::bind(("127.0.0.1", 0)).unwrap();
            let addr = listener.local_addr().unwrap();
            let token = "test-live-mcp-token-0123456789".to_string();
            let endpoint = BridgeEndpoint {
                version: PROTOCOL_VERSION,
                pid: std::process::id(),
                port: addr.port(),
                token: token.clone(),
                app_version: env!("CARGO_PKG_VERSION").into(),
            };
            endpoint.write_to(&endpoint_file).unwrap();

            let shutdown = Arc::new(AtomicBool::new(false));
            let thread_shutdown = shutdown.clone();
            let presence_events = Arc::new(Mutex::new(Vec::new()));
            let thread_presence = Arc::clone(&presence_events);
            let thread = std::thread::spawn(move || {
                let mut sess = Session::new(SessionOptions::headless()).unwrap();
                let _ = sess.set_audio_suspended(true);
                while !thread_shutdown.load(Ordering::Acquire) {
                    let Ok((mut stream, _)) = listener.accept() else {
                        break;
                    };
                    if thread_shutdown.load(Ordering::Acquire) {
                        break;
                    }
                    let wire: WireRequest = match read_json_line(&mut stream) {
                        Ok(w) => w,
                        Err(_) => continue,
                    };
                    if !constant_time_eq(wire.token.as_bytes(), token.as_bytes()) {
                        let _ = write_json_line(
                            &mut stream,
                            &BridgeResponse::err(BridgeErrorCode::Unauthorized, "bad token"),
                        );
                        continue;
                    }
                    let response = match wire.request {
                        BridgeRequest::Ping => BridgeResponse::ok(BridgePayload::Pong {
                            app_version: env!("CARGO_PKG_VERSION").into(),
                            window_count: 1,
                        }),
                        req @ (BridgeRequest::Heartbeat { .. }
                        | BridgeRequest::Disconnect { .. }) => {
                            thread_presence.lock().unwrap().push(req);
                            BridgeResponse::ok(BridgePayload::Ack)
                        }
                        BridgeRequest::ListWindows => {
                            let info = mock_window_info(&sess);
                            BridgeResponse::ok(BridgePayload::Windows {
                                windows: vec![info],
                            })
                        }
                        BridgeRequest::FocusWindow { .. } => {
                            let info = mock_window_info(&sess);
                            BridgeResponse::ok(BridgePayload::Windows {
                                windows: vec![info],
                            })
                        }
                        BridgeRequest::Project { action, .. } => {
                            use auris_toolbox::live_bridge::ProjectAction;
                            let res = match action {
                                ProjectAction::New => {
                                    sess.new_project_with_track("Track 1");
                                    Ok(())
                                }
                                ProjectAction::Open { path } => sess
                                    .open(std::path::Path::new(&path))
                                    .map(|_| ())
                                    .map_err(|e| e.to_string()),
                                ProjectAction::Save => {
                                    if let Some(p) = sess.path().map(|p| p.to_path_buf()) {
                                        sess.save(&p).map_err(|e| e.to_string())
                                    } else {
                                        Err("Project has no path yet".into())
                                    }
                                }
                                ProjectAction::SaveAs { path } => sess
                                    .save_as(std::path::Path::new(&path))
                                    .map(|_| ())
                                    .map_err(|e| e.to_string()),
                            };
                            match res {
                                Ok(()) => BridgeResponse::ok(BridgePayload::Context {
                                    context: mock_context(&sess),
                                }),
                                Err(err) => BridgeResponse::err(BridgeErrorCode::Failed, err),
                            }
                        }
                        BridgeRequest::GetContext { .. } => {
                            let context = mock_context(&sess);
                            BridgeResponse::ok(BridgePayload::Context { context })
                        }
                        BridgeRequest::Transport { action, .. } => {
                            if let auris_toolbox::live_bridge::TransportAction::Seek { bar } =
                                action
                            {
                                let tick = sess.project().signatures.bar_start(bar.max(1.0) as u32);
                                sess.seek(tick);
                            }
                            BridgeResponse::ok(BridgePayload::Context {
                                context: mock_context(&sess),
                            })
                        }
                        BridgeRequest::ExecuteCommand { command, .. } => {
                            let parsed: auris_session::live_agent::Command =
                                serde_json::from_value(command).unwrap();
                            if let Some(req) = parsed.listening_request() {
                                let job = sess.begin_listening_request(&req).unwrap();
                                let res = job.run(&AtomicBool::new(false)).unwrap();
                                let audition = sess.continue_listening(res).unwrap();
                                BridgeResponse::ok(BridgePayload::Command {
                                    output: BridgeCommandOutput::Audition {
                                        audition: serde_json::to_value(audition).unwrap(),
                                    },
                                    revision: sess.revision(),
                                    window_id: "tab-1".into(),
                                })
                            } else {
                                match sess.agent_command_locked(parsed, None, &[]) {
                                    Ok(text) => BridgeResponse::ok(BridgePayload::Command {
                                        output: BridgeCommandOutput::Text { text },
                                        revision: sess.revision(),
                                        window_id: "tab-1".into(),
                                    }),
                                    Err(err) => BridgeResponse::err(BridgeErrorCode::Failed, err),
                                }
                            }
                        }
                    };
                    let _ = write_json_line(&mut stream, &response);
                }
            });

            Self {
                endpoint_file,
                shutdown,
                presence_events,
                addr,
                thread: Some(thread),
                _dir: dir,
            }
        }
    }

    impl Drop for MockDesktopBridge {
        fn drop(&mut self) {
            self.shutdown.store(true, Ordering::Release);
            let _ = std::net::TcpStream::connect(self.addr);
            if let Some(handle) = self.thread.take() {
                let _ = handle.join();
            }
        }
    }

    fn mock_window_info(sess: &Session) -> LiveWindowInfo {
        let tick = sess.playhead();
        let bar = sess.project().signatures.bar_of(tick) as f64;
        LiveWindowInfo {
            window_id: "tab-1".into(),
            title: "Untitled".into(),
            project_path: sess.path().map(|p| p.to_string_lossy().into_owned()),
            dirty: sess.is_dirty(),
            active: true,
            choosing_project: false,
            opening: false,
            playing: sess.is_playing(),
            playhead_bar: bar,
            playhead_tick: tick.raw(),
            tempo_bpm: sess.project().tempo_map.bpm_at(tick),
            revision: sess.revision(),
            track_count: sess.project().tracks.len(),
        }
    }

    fn mock_context(sess: &Session) -> LiveEditorContext {
        LiveEditorContext {
            window: mock_window_info(sess),
            selected_track: None,
            selected_track_name: None,
            selected_clip: None,
            selected_clip_name: None,
            selected_clips: Vec::new(),
            selected_notes_count: 0,
            user_dragging: false,
            can_undo: sess.can_undo(),
            can_redo: sess.can_redo(),
        }
    }

    #[tokio::test]
    async fn live_mcp_roundtrips_windows_edits_transport_and_audio_listening() {
        let mock = MockDesktopBridge::start();
        let client_cfg = BridgeClient::with_endpoint_file(mock.endpoint_file.clone());
        let (server_transport, client_transport) = tokio::io::duplex(64 * 1024);
        let server = tokio::spawn(async move {
            LiveAurisMcp::new(client_cfg, toolbox::ToolGroups::default())
                .serve(server_transport)
                .await
                .unwrap()
                .waiting()
                .await
                .unwrap();
        });
        let client = ().serve(client_transport).await.unwrap();

        // Tools include desktop live tools + live session tools, excluding panel-only ones.
        let listed = client.list_tools(None).await.unwrap();
        assert!(listed.tools.iter().any(|t| t.name == "live_windows"));
        assert!(listed.tools.iter().any(|t| t.name == "live_transport"));
        assert!(listed.tools.iter().any(|t| t.name == "setup_tracks"));
        assert!(!listed.tools.iter().any(|t| t.name == "production_record"));

        let ann = |tool_name: &str| {
            listed
                .tools
                .iter()
                .find(|t| t.name == tool_name)
                .and_then(|t| t.annotations.as_ref())
                .unwrap_or_else(|| panic!("missing annotations on {tool_name}"))
        };
        assert_eq!(ann("live_windows").read_only_hint, Some(true));
        assert_eq!(ann("live_windows").destructive_hint, Some(false));
        assert_eq!(ann("setup_tracks").read_only_hint, Some(false));
        assert_eq!(ann("setup_tracks").destructive_hint, Some(false));
        assert_eq!(ann("live_project").read_only_hint, Some(false));
        assert_eq!(ann("live_project").destructive_hint, Some(true));
        assert_eq!(ann("render").destructive_hint, Some(true));

        // 1. live_windows
        let windows_res = client
            .call_tool(CallToolRequestParams::new("live_windows"))
            .await
            .unwrap();
        assert_ne!(windows_res.is_error, Some(true));
        let windows_json: Value =
            serde_json::from_str(&windows_res.content[0].as_text().unwrap().text).unwrap();
        assert_eq!(windows_json["windows"][0]["window_id"], "tab-1");

        // 2. setup_tracks with optional window field stripped cleanly before command validation
        let setup_res = client
            .call_tool(
                CallToolRequestParams::new("setup_tracks").with_arguments(
                    serde_json::json!({
                        "window": "tab-1",
                        "tracks": [{
                            "name": "Lead",
                            "kind": "instrument",
                            "clips": [{ "name": "Hook", "start_bar": 1, "bars": 2 }]
                        }]
                    })
                    .as_object()
                    .unwrap()
                    .clone(),
                ),
            )
            .await
            .unwrap();
        assert_ne!(setup_res.is_error, Some(true), "{setup_res:?}");

        // 3. live_transport seek
        let seek_res = client
            .call_tool(
                CallToolRequestParams::new("live_transport").with_arguments(
                    serde_json::json!({ "action": "seek", "bar": 3.0 })
                        .as_object()
                        .unwrap()
                        .clone(),
                ),
            )
            .await
            .unwrap();
        assert_ne!(seek_res.is_error, Some(true), "{seek_res:?}");
        let ctx_json: Value =
            serde_json::from_str(&seek_res.content[0].as_text().unwrap().text).unwrap();
        assert_eq!(ctx_json["window"]["playhead_bar"], 3.0);

        // 4. listen returns native MCP audio/wav block
        let listen_res = client
            .call_tool(
                CallToolRequestParams::new("listen").with_arguments(
                    serde_json::json!({ "start_bar": 1, "bars": 1 })
                        .as_object()
                        .unwrap()
                        .clone(),
                ),
            )
            .await
            .unwrap();
        assert_ne!(listen_res.is_error, Some(true), "{listen_res:?}");
        let listen_val = serde_json::to_value(&listen_res).unwrap();
        assert_eq!(listen_val["content"][2]["type"], "audio");
        assert_eq!(listen_val["content"][2]["mimeType"], "audio/wav");

        // 5. live_launch (already running) & live_project save_as/save round-trip
        let launch_res = client
            .call_tool(CallToolRequestParams::new("live_launch"))
            .await
            .unwrap();
        assert_ne!(launch_res.is_error, Some(true), "{launch_res:?}");
        let launch_json: Value =
            serde_json::from_str(&launch_res.content[0].as_text().unwrap().text).unwrap();
        assert_eq!(launch_json["already_running"], true);

        let save_dir = tempfile::tempdir().unwrap();
        let save_target = save_dir.path().join("McpLiveSong.auris");
        let save_as_res = client
            .call_tool(
                CallToolRequestParams::new("live_project").with_arguments(
                    serde_json::json!({
                        "action": "save_as",
                        "path": save_target.to_string_lossy()
                    })
                    .as_object()
                    .unwrap()
                    .clone(),
                ),
            )
            .await
            .unwrap();
        assert_ne!(save_as_res.is_error, Some(true), "{save_as_res:?}");
        let saved_ctx: Value =
            serde_json::from_str(&save_as_res.content[0].as_text().unwrap().text).unwrap();
        let saved_path = saved_ctx["window"]["project_path"].as_str().unwrap();
        assert!(std::path::Path::new(saved_path).is_file());

        // 6. Invalid live arguments never ask for saved-file `project` field
        let bad_read = client
            .call_tool(
                CallToolRequestParams::new("read_notes").with_arguments(
                    serde_json::json!({ "clip": 1 })
                        .as_object()
                        .unwrap()
                        .clone(),
                ),
            )
            .await
            .unwrap();
        assert_eq!(bad_read.is_error, Some(true));
        let bad_text: String = bad_read
            .content
            .iter()
            .filter_map(|c| c.as_text())
            .map(|t| t.text.as_str())
            .collect::<Vec<_>>()
            .join("\n");
        assert!(!bad_text.contains("arguments.project"), "{bad_text}");
        assert!(bad_text.contains("tool_help"), "{bad_text}");

        // 7. tool_help works locally for live_transport too
        let help_res = client
            .call_tool(
                CallToolRequestParams::new("tool_help").with_arguments(
                    serde_json::json!({ "name": "live_transport" })
                        .as_object()
                        .unwrap()
                        .clone(),
                ),
            )
            .await
            .unwrap();
        assert_ne!(help_res.is_error, Some(true));

        client.cancel().await.unwrap();
        server.await.unwrap();
    }

    #[tokio::test]
    async fn live_mcp_sends_heartbeat_on_initialize_and_disconnect_on_stop() {
        let mock = MockDesktopBridge::start();
        let client_cfg = BridgeClient::with_endpoint_file(mock.endpoint_file.clone());
        let (server_transport, client_transport) = tokio::io::duplex(64 * 1024);
        let server = tokio::spawn(async move {
            let handler = LiveAurisMcp::new(client_cfg, toolbox::ToolGroups::default());
            let presence = handler.start_presence_loop();
            let running = handler.serve(server_transport).await.unwrap();
            running.waiting().await.unwrap();
            presence.stop().await;
        });
        let client = ().serve(client_transport).await.unwrap();
        let _ = client.list_tools(None).await.unwrap();
        client.cancel().await.unwrap();
        server.await.unwrap();

        let events = mock.presence_events.lock().unwrap().clone();
        assert!(
            events
                .iter()
                .any(|req| matches!(req, BridgeRequest::Heartbeat { .. })),
            "expected at least one Heartbeat event, got: {events:?}"
        );
        assert!(
            events
                .iter()
                .any(|req| matches!(req, BridgeRequest::Disconnect { .. })),
            "expected a Disconnect event on shutdown, got: {events:?}"
        );
    }

    #[tokio::test]
    async fn live_mcp_starts_cleanly_and_reports_actionable_error_when_desktop_is_not_running() {
        let dir = tempfile::tempdir().unwrap();
        let missing = dir.path().join("missing-bridge.json");
        let (server_transport, client_transport) = tokio::io::duplex(16 * 1024);
        let server = tokio::spawn(async move {
            LiveAurisMcp::new(
                BridgeClient::with_endpoint_file(missing),
                toolbox::ToolGroups::default(),
            )
            .serve(server_transport)
            .await
            .unwrap()
            .waiting()
            .await
            .unwrap();
        });
        let client = ().serve(client_transport).await.unwrap();
        let res = client
            .call_tool(CallToolRequestParams::new("live_windows"))
            .await
            .unwrap();
        assert_eq!(res.is_error, Some(true));
        let msg = &res.content[0].as_text().unwrap().text;
        assert!(msg.contains("Auris Studio is not running"), "{msg}");
        client.cancel().await.unwrap();
        server.await.unwrap();
    }
}
