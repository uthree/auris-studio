//! Persistent loopback bridge that lets external MCP clients (`auris-mcp --live`) inspect,
//! edit and play the currently open Auris Studio project window in real time.
//!
//! The desktop starts a loopback TCP listener on `127.0.0.1:0` at launch, writes its port and
//! random per-instance bearer token to `live-bridge.json`, and drains incoming calls on the
//! GPUI foreground thread so every edit is an ordinary Undo step with immediate UI redraw.

use std::net::{SocketAddr, TcpListener, TcpStream};
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::mpsc::{self, Receiver, SyncSender, TryRecvError};
use std::time::{Duration, Instant};

use auris_agent::live_bridge::{
    BridgeCommandOutput, BridgeEndpoint, BridgeErrorCode, BridgePayload, BridgeRequest,
    BridgeResponse, LiveEditorContext, LiveWindowInfo, PRESENCE_TTL, PROTOCOL_VERSION,
    ProjectAction, REQUEST_TIMEOUT, TransportAction, WireRequest, constant_time_eq,
    is_panel_only_tool, read_json_line, write_json_line,
};
use auris_i18n::Key;
use auris_session::agent_policy::{Decision, Operation};
use auris_session::live_agent::{AgentJob, AgentResult, AgentStep, Command};
use auris_session::prelude::*;
use gpui::{App, Entity, EntityId, Global};

use crate::app::AurisApp;

/// Poll interval for draining bridge requests on the GPUI foreground thread.
const BRIDGE_POLL_INTERVAL: Duration = Duration::from_millis(20);
/// Maximum concurrent client socket handlers accepted at once.
const MAX_CONCURRENT_CLIENTS: usize = 8;
/// Read timeout for receiving one client request envelope.
const CLIENT_READ_TIMEOUT: Duration = Duration::from_secs(10);
/// How long a live request waits for an in-progress mouse drag before returning `Busy`.
const DRAG_WAIT_LIMIT: Duration = Duration::from_secs(2);
/// Idle window after the last external MCP tool call before sealing the grouped agent request
/// (and recording its single post-agent version in version history).
const MCP_BURST_IDLE_TIMEOUT: Duration = Duration::from_secs(15);
/// Brief window after any external MCP tool call during which the status bar shows active state.
const MCP_ACTIVE_INDICATOR_WINDOW: Duration = Duration::from_secs(2);

/// Presence record for one connected `auris-mcp --live` client process.
struct ConnectedMcpClient {
    client_name: Option<String>,
    pid: Option<u32>,
    pinned_target: Option<String>,
    last_seen: Instant,
}

/// Snapshot of external `auris-live` MCP client presence for the status bar indicator.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct LiveMcpIndicator {
    /// Deduplicated display names of connected external MCP clients.
    pub(crate) client_names: Vec<String>,
    /// Total number of connected external MCP client processes.
    pub(crate) client_count: usize,
    /// Whether an external MCP request is currently running or recently active.
    pub(crate) active: bool,
}

/// Tracks one open external MCP editing burst on a project window so dozens of consecutive tool
/// calls in one agent turn share a single `BeforeAgent` / `Agent` version pair and Undo group.
struct ActiveMcpBurst {
    entity: gpui::WeakEntity<AurisApp>,
    last_activity: Instant,
    last_revision: u64,
    in_flight_jobs: usize,
}

struct IncomingCall {
    request: BridgeRequest,
    reply: SyncSender<BridgeResponse>,
}

enum PendingWork {
    DeferredDrag {
        request: BridgeRequest,
        reply: SyncSender<BridgeResponse>,
        started_at: Instant,
    },
    AgentJob {
        project: Entity<AurisApp>,
        action_name: String,
        revision: u64,
        owns_agent_request: bool,
        cancel: Arc<AtomicBool>,
        receiver: Receiver<Result<AgentResult, String>>,
        reply: SyncSender<BridgeResponse>,
    },
    SoundSearch {
        project: Entity<AurisApp>,
        cancel: Arc<AtomicBool>,
        receiver: Receiver<Result<String, String>>,
        reply: SyncSender<BridgeResponse>,
    },
    Inspection {
        project: Entity<AurisApp>,
        cancel: Arc<AtomicBool>,
        receiver: Receiver<Result<serde_json::Value, String>>,
        reply: SyncSender<BridgeResponse>,
    },
    Listening {
        project: Entity<AurisApp>,
        revision: u64,
        cancel: Arc<AtomicBool>,
        receiver: Receiver<Result<auris_session::audio_audition::ListeningResult, String>>,
        reply: SyncSender<BridgeResponse>,
    },
}

impl PendingWork {
    fn cancel_and_fail(self, message: &str) {
        match self {
            Self::DeferredDrag { reply, .. } => {
                let _ = reply.send(BridgeResponse::err(BridgeErrorCode::Failed, message));
            }
            Self::AgentJob { cancel, reply, .. }
            | Self::SoundSearch { cancel, reply, .. }
            | Self::Inspection { cancel, reply, .. }
            | Self::Listening { cancel, reply, .. } => {
                cancel.store(true, Ordering::Release);
                let _ = reply.send(BridgeResponse::err(BridgeErrorCode::Failed, message));
            }
        }
    }
}

struct LiveBridgeState {
    incoming: Receiver<IncomingCall>,
    pending: Vec<PendingWork>,
    bursts: std::collections::HashMap<EntityId, ActiveMcpBurst>,
    clients: std::collections::BTreeMap<String, ConnectedMcpClient>,
    last_tool_activity: Option<Instant>,
    last_indicator: Option<LiveMcpIndicator>,
    shutdown: Arc<AtomicBool>,
    endpoint: BridgeEndpoint,
    endpoint_path: PathBuf,
    listener_addr: SocketAddr,
    listener_thread: Option<std::thread::JoinHandle<()>>,
}

impl Global for LiveBridgeState {}

/// Headless workshop candidate projects registered for live MCP routing under explicit target IDs
/// (for example `workshop-c1`). Kept in its own global so registration works even before or
/// without a running TCP bridge in headless tests.
#[derive(Default)]
struct WorkshopBridgeTargets {
    targets: std::collections::BTreeMap<String, gpui::WeakEntity<AurisApp>>,
}

impl Global for WorkshopBridgeTargets {}

/// Registers a headless workshop candidate `entity` under an explicit live MCP target ID.
pub(crate) fn register_workshop_target(
    target_id: String,
    entity: gpui::WeakEntity<AurisApp>,
    cx: &mut App,
) {
    if !cx.has_global::<WorkshopBridgeTargets>() {
        cx.set_global(WorkshopBridgeTargets::default());
    }
    cx.global_mut::<WorkshopBridgeTargets>()
        .targets
        .insert(target_id, entity);
}

/// Removes a previously registered workshop candidate target from live MCP routing.
pub(crate) fn unregister_workshop_target(target_id: &str, cx: &mut App) {
    if cx.has_global::<WorkshopBridgeTargets>() {
        cx.global_mut::<WorkshopBridgeTargets>()
            .targets
            .remove(target_id);
    }
}

impl LiveBridgeState {
    fn stop(&mut self) {
        if !self.shutdown.swap(true, Ordering::AcqRel) {
            // Wake the blocking `TcpListener::accept` cleanly.
            let _ = TcpStream::connect_timeout(&self.listener_addr, Duration::from_millis(200));
        }
        if let Some(handle) = self.listener_thread.take() {
            let _ = handle.join();
        }
        for work in self.pending.drain(..) {
            work.cancel_and_fail("Auris Studio is shutting down");
        }
        self.clients.clear();
        self.last_tool_activity = None;
        self.last_indicator = None;
        self.endpoint.remove_if_owned(&self.endpoint_path);
    }
}

impl Drop for LiveBridgeState {
    fn drop(&mut self) {
        self.stop();
    }
}

/// Starts the persistent desktop live bridge at the default discovery path and attaches its
/// foreground poll loop to `cx`. Failure is logged and never blocks application startup.
pub(crate) fn install(cx: &mut App) {
    let path = BridgeEndpoint::default_path();
    match install_at(path, cx) {
        Ok(endpoint) => {
            log::info!(
                "Auris live MCP bridge listening on 127.0.0.1:{}",
                endpoint.port
            );
        }
        Err(error) => {
            log::warn!("Could not start Auris live MCP bridge: {error}");
        }
    }
}

/// Starts the persistent desktop live bridge writing its discovery file to `endpoint_path`.
pub(crate) fn install_at(endpoint_path: PathBuf, cx: &mut App) -> Result<BridgeEndpoint, String> {
    if cx.has_global::<LiveBridgeState>() {
        return Ok(cx.global::<LiveBridgeState>().endpoint.clone());
    }
    let listener = TcpListener::bind(("127.0.0.1", 0))
        .map_err(|error| format!("bind 127.0.0.1:0 failed: {error}"))?;
    let listener_addr = listener
        .local_addr()
        .map_err(|error| format!("local_addr failed: {error}"))?;
    let token = auris_agent::live_bridge_token();
    let endpoint = BridgeEndpoint {
        version: PROTOCOL_VERSION,
        pid: std::process::id(),
        port: listener_addr.port(),
        token: token.clone(),
        app_version: env!("CARGO_PKG_VERSION").to_string(),
    };
    endpoint
        .write_to(&endpoint_path)
        .map_err(|error| format!("write {}: {error}", endpoint_path.display()))?;

    let shutdown = Arc::new(AtomicBool::new(false));
    let (tx, rx) = mpsc::channel::<IncomingCall>();
    let thread_shutdown = shutdown.clone();
    let listener_thread = std::thread::Builder::new()
        .name("auris-live-bridge".into())
        .spawn(move || accept_loop(listener, token, tx, thread_shutdown))
        .map_err(|error| format!("spawn bridge thread failed: {error}"))?;

    cx.set_global(LiveBridgeState {
        incoming: rx,
        pending: Vec::new(),
        bursts: std::collections::HashMap::new(),
        clients: std::collections::BTreeMap::new(),
        last_tool_activity: None,
        last_indicator: None,
        shutdown,
        endpoint: endpoint.clone(),
        endpoint_path,
        listener_addr,
        listener_thread: Some(listener_thread),
    });

    cx.spawn(async move |cx| {
        loop {
            let keep_going = cx
                .update(|cx| {
                    if !cx.has_global::<LiveBridgeState>() {
                        return false;
                    }
                    poll(cx);
                    !cx.global::<LiveBridgeState>()
                        .shutdown
                        .load(Ordering::Acquire)
                })
                .unwrap_or(false);
            if !keep_going {
                break;
            }
            cx.background_executor().timer(BRIDGE_POLL_INTERVAL).await;
        }
    })
    .detach();

    Ok(endpoint)
}

/// Shuts down the live bridge and removes its discovery file if still owned by this process.
pub(crate) fn shutdown(cx: &mut App) {
    flush_all_mcp_bursts(cx);
    if cx.has_global::<LiveBridgeState>() {
        cx.global_mut::<LiveBridgeState>().stop();
    }
}

/// Removes an active MCP edit burst for `entity_id` without re-entering `entity.update`.
///
/// Callers that already hold `&mut AurisApp` (such as `AurisApp::save`) call this and then
/// invoke `self.session.end_agent_request()` when it returns `true`.
pub(crate) fn take_mcp_burst(entity_id: EntityId, cx: &mut App) -> bool {
    if !cx.has_global::<LiveBridgeState>() {
        return false;
    }
    cx.global_mut::<LiveBridgeState>()
        .bursts
        .remove(&entity_id)
        .is_some()
}

/// Seals any active MCP edit burst on `entity_id`, recording its post-agent version immediately.
fn flush_mcp_burst(entity_id: EntityId, cx: &mut App) {
    if !cx.has_global::<LiveBridgeState>() {
        return;
    }
    let Some(burst) = cx.global_mut::<LiveBridgeState>().bursts.remove(&entity_id) else {
        return;
    };
    if let Some(entity) = burst.entity.upgrade() {
        entity.update(cx, |view, _| {
            if view.session.revision() == burst.last_revision {
                view.session.end_agent_request();
            } else {
                view.session.discard_agent_request();
            }
        });
    }
}

/// Seals every open MCP edit burst across all windows (used on shutdown and tests).
fn flush_all_mcp_bursts(cx: &mut App) {
    if !cx.has_global::<LiveBridgeState>() {
        return;
    }
    let ids: Vec<EntityId> = cx
        .global::<LiveBridgeState>()
        .bursts
        .keys()
        .copied()
        .collect();
    for id in ids {
        flush_mcp_burst(id, cx);
    }
}

/// Keeps an open MCP edit burst alive while the external agent performs read-only inspection,
/// listening, or search calls between edits in the same turn.
fn touch_mcp_burst(entity_id: EntityId, cx: &mut App) {
    if !cx.has_global::<LiveBridgeState>() {
        return;
    }
    if let Some(burst) = cx
        .global_mut::<LiveBridgeState>()
        .bursts
        .get_mut(&entity_id)
    {
        burst.last_activity = Instant::now();
    }
}

/// Joins an existing MCP edit burst for `entity` or starts a new one (opening exactly one
/// `BeforeAgent` version for the whole sequence of tool calls).
fn enter_mcp_burst(entity: &Entity<AurisApp>, is_async_job: bool, cx: &mut App) {
    let id = entity.entity_id();
    let current_rev = entity.read(cx).session.revision();
    let needs_reset = cx.has_global::<LiveBridgeState>()
        && cx
            .global::<LiveBridgeState>()
            .bursts
            .get(&id)
            .is_some_and(|burst| burst.in_flight_jobs == 0 && burst.last_revision != current_rev);
    if needs_reset {
        flush_mcp_burst(id, cx);
    }

    let already_open = cx.has_global::<LiveBridgeState>()
        && cx.global::<LiveBridgeState>().bursts.contains_key(&id);
    if !already_open {
        entity.update(cx, |view, _| {
            view.session.begin_agent_request("MCP");
        });
        if cx.has_global::<LiveBridgeState>() {
            cx.global_mut::<LiveBridgeState>().bursts.insert(
                id,
                ActiveMcpBurst {
                    entity: entity.downgrade(),
                    last_activity: Instant::now(),
                    last_revision: current_rev,
                    in_flight_jobs: usize::from(is_async_job),
                },
            );
        }
    } else if cx.has_global::<LiveBridgeState>()
        && let Some(burst) = cx.global_mut::<LiveBridgeState>().bursts.get_mut(&id)
    {
        burst.last_activity = Instant::now();
        if is_async_job {
            burst.in_flight_jobs += 1;
        }
    }
}

/// Records the new document revision after one MCP step completes inside a burst.
fn record_mcp_burst_step(
    entity_id: EntityId,
    new_revision: u64,
    finished_async_job: bool,
    cx: &mut App,
) {
    if !cx.has_global::<LiveBridgeState>() {
        return;
    }
    if let Some(burst) = cx
        .global_mut::<LiveBridgeState>()
        .bursts
        .get_mut(&entity_id)
    {
        burst.last_revision = new_revision;
        burst.last_activity = Instant::now();
        if finished_async_job {
            burst.in_flight_jobs = burst.in_flight_jobs.saturating_sub(1);
        }
    }
}

/// Closes any MCP edit burst whose idle window has elapsed or whose document was edited manually.
fn poll_mcp_bursts(cx: &mut App) {
    if !cx.has_global::<LiveBridgeState>() {
        return;
    }
    let now = Instant::now();
    let candidates: Vec<(EntityId, gpui::WeakEntity<AurisApp>, u64, bool)> = cx
        .global::<LiveBridgeState>()
        .bursts
        .iter()
        .filter(|(_, burst)| burst.in_flight_jobs == 0)
        .map(|(&id, burst)| {
            (
                id,
                burst.entity.clone(),
                burst.last_revision,
                now.duration_since(burst.last_activity) >= MCP_BURST_IDLE_TIMEOUT,
            )
        })
        .collect();

    for (id, weak, last_revision, timed_out) in candidates {
        let Some(entity) = weak.upgrade() else {
            if cx.has_global::<LiveBridgeState>() {
                cx.global_mut::<LiveBridgeState>().bursts.remove(&id);
            }
            continue;
        };
        let human_changed = entity.read(cx).session.revision() != last_revision;
        if timed_out || human_changed {
            flush_mcp_burst(id, cx);
        }
    }
}

/// Returns the current external `auris-live` MCP connection indicator state, or `None` when no
/// external client is connected or active.
pub(crate) fn indicator_state(cx: &App) -> Option<LiveMcpIndicator> {
    if !cx.has_global::<LiveBridgeState>() {
        return None;
    }
    compute_indicator(cx.global::<LiveBridgeState>(), Instant::now())
}

fn is_workshop_target(target: Option<&str>) -> bool {
    target
        .map(str::trim)
        .is_some_and(|t| t.starts_with("workshop-"))
}

/// Normalizes an MCP `clientInfo` name into a compact, human-readable label.
pub(crate) fn friendly_mcp_client_name(raw: &str) -> String {
    let trimmed = raw.trim();
    match trimmed.to_ascii_lowercase().as_str() {
        "claude-ai" | "claude-desktop" | "claude desktop" => "Claude Desktop".to_string(),
        "claude-code" | "claude code" => "Claude Code".to_string(),
        "codex" | "codex-desktop" | "codex-cli" | "openai-codex" => "Codex".to_string(),
        "t3-code" | "t3" | "t3 code" => "T3 Code".to_string(),
        "antigravity" | "agy" | "antigravity-acp" => "Antigravity".to_string(),
        "opencode" | "open-code" => "OpenCode".to_string(),
        _ => trimmed.to_string(),
    }
}

fn compute_indicator(state: &LiveBridgeState, now: Instant) -> Option<LiveMcpIndicator> {
    let mut client_count = 0usize;
    let mut client_names = Vec::new();
    for client in state.clients.values() {
        if is_workshop_target(client.pinned_target.as_deref()) {
            continue;
        }
        if now.duration_since(client.last_seen) >= PRESENCE_TTL {
            continue;
        }
        client_count += 1;
        if let Some(raw_name) = client.client_name.as_deref() {
            let friendly = friendly_mcp_client_name(raw_name);
            if !friendly.is_empty() && !client_names.contains(&friendly) {
                client_names.push(friendly);
            }
        }
    }
    let active = !state.pending.is_empty()
        || !state.bursts.is_empty()
        || state
            .last_tool_activity
            .is_some_and(|last| now.duration_since(last) < MCP_ACTIVE_INDICATOR_WINDOW);
    if client_count == 0 && !active {
        return None;
    }
    Some(LiveMcpIndicator {
        client_names,
        client_count,
        active,
    })
}

fn record_external_tool_activity(target: Option<&str>, cx: &mut App) {
    if is_workshop_target(target) || !cx.has_global::<LiveBridgeState>() {
        return;
    }
    cx.global_mut::<LiveBridgeState>().last_tool_activity = Some(Instant::now());
}

fn refresh_indicator_and_notify(cx: &mut App) {
    if !cx.has_global::<LiveBridgeState>() {
        return;
    }
    let now = Instant::now();
    let changed = {
        let state = cx.global_mut::<LiveBridgeState>();
        state
            .clients
            .retain(|_, client| now.duration_since(client.last_seen) < PRESENCE_TTL);
        let next = compute_indicator(state, now);
        if state.last_indicator != next {
            state.last_indicator = next;
            true
        } else {
            false
        }
    };
    if changed {
        for (entity, _) in crate::project_windows::open_projects_with_active(cx) {
            entity.update(cx, |_, cx| cx.notify());
        }
    }
}

/// Drains one round of pending worker completions and incoming loopback calls on the GPUI thread.
pub(crate) fn poll(cx: &mut App) {
    if !cx.has_global::<LiveBridgeState>() {
        return;
    }
    let pending = std::mem::take(&mut cx.global_mut::<LiveBridgeState>().pending);
    let mut still_pending = Vec::new();
    for work in pending {
        if let Some(remaining) = poll_pending_work(work, cx) {
            still_pending.push(remaining);
        }
    }

    let mut incoming = Vec::new();
    {
        let state = cx.global_mut::<LiveBridgeState>();
        while let Ok(call) = state.incoming.try_recv() {
            incoming.push(call);
        }
    }

    for call in incoming {
        if let Some(work) = handle_request(call.request, call.reply, cx) {
            still_pending.push(work);
        }
    }

    if cx.has_global::<LiveBridgeState>() {
        cx.global_mut::<LiveBridgeState>()
            .pending
            .extend(still_pending);
    }
    poll_mcp_bursts(cx);
    refresh_indicator_and_notify(cx);
}

fn accept_loop(
    listener: TcpListener,
    token: String,
    tx: mpsc::Sender<IncomingCall>,
    shutdown: Arc<AtomicBool>,
) {
    let active_clients = Arc::new(AtomicUsize::new(0));
    while !shutdown.load(Ordering::Acquire) {
        let Ok((stream, _peer)) = listener.accept() else {
            if shutdown.load(Ordering::Acquire) {
                break;
            }
            std::thread::sleep(Duration::from_millis(20));
            continue;
        };
        if shutdown.load(Ordering::Acquire) {
            break;
        }
        if active_clients.load(Ordering::Acquire) >= MAX_CONCURRENT_CLIENTS {
            let mut stream = stream;
            let _ = write_json_line(
                &mut stream,
                &BridgeResponse::err(
                    BridgeErrorCode::Busy,
                    "Too many concurrent Auris live bridge requests",
                ),
            );
            continue;
        }
        active_clients.fetch_add(1, Ordering::AcqRel);
        let token = token.clone();
        let tx = tx.clone();
        let active = active_clients.clone();
        let _ = std::thread::Builder::new()
            .name("auris-live-bridge-client".into())
            .spawn(move || {
                handle_connection(stream, &token, &tx);
                active.fetch_sub(1, Ordering::AcqRel);
            });
    }
}

fn handle_connection(mut stream: TcpStream, expected_token: &str, tx: &mpsc::Sender<IncomingCall>) {
    let _ = stream.set_nodelay(true);
    let _ = stream.set_read_timeout(Some(CLIENT_READ_TIMEOUT));
    let _ = stream.set_write_timeout(Some(CLIENT_READ_TIMEOUT));
    let wire: WireRequest = match read_json_line(&mut stream) {
        Ok(wire) => wire,
        Err(error) => {
            let _ = write_json_line(
                &mut stream,
                &BridgeResponse::err(
                    BridgeErrorCode::InvalidRequest,
                    format!("Malformed bridge request: {error}"),
                ),
            );
            return;
        }
    };
    if !constant_time_eq(wire.token.as_bytes(), expected_token.as_bytes()) {
        let _ = write_json_line(
            &mut stream,
            &BridgeResponse::err(BridgeErrorCode::Unauthorized, "Invalid bridge token"),
        );
        return;
    }
    let (reply_tx, reply_rx) = mpsc::sync_channel(1);
    if tx
        .send(IncomingCall {
            request: wire.request,
            reply: reply_tx,
        })
        .is_err()
    {
        let _ = write_json_line(
            &mut stream,
            &BridgeResponse::err(
                BridgeErrorCode::Failed,
                "Auris Studio live bridge is shutting down",
            ),
        );
        return;
    }
    let response = match reply_rx.recv_timeout(REQUEST_TIMEOUT) {
        Ok(response) => response,
        Err(mpsc::RecvTimeoutError::Timeout) => BridgeResponse::err(
            BridgeErrorCode::Failed,
            "Live bridge request timed out waiting for Auris Studio",
        ),
        Err(mpsc::RecvTimeoutError::Disconnected) => BridgeResponse::err(
            BridgeErrorCode::Failed,
            "Auris Studio closed before completing the request",
        ),
    };
    let _ = write_json_line(&mut stream, &response);
}

fn set_live_mcp_status(view: &mut AurisApp, key: Key, action: &str) {
    view.set_status(view.t(key).replace("{action}", action));
}

pub(crate) fn window_id_string(id: EntityId) -> String {
    format!("tab-{}", id.as_u64())
}

fn project_info(entity: &Entity<AurisApp>, active: bool, cx: &App) -> LiveWindowInfo {
    let view = entity.read(cx);
    let playhead = view.playhead_ticks();
    let project = view.session.project();
    let playhead_bar = tick_to_bar(&project.signatures, playhead);
    let tempo_bpm = project.tempo_map.bpm_at(playhead);
    LiveWindowInfo {
        window_id: window_id_string(entity.entity_id()),
        title: view.window_title(),
        project_path: view
            .session
            .path()
            .map(|path| path.to_string_lossy().into_owned()),
        dirty: view.session.is_dirty(),
        active,
        choosing_project: view.project_chooser.is_some(),
        opening: view.opening_project.is_some(),
        playing: view.is_playing(),
        playhead_bar,
        playhead_tick: playhead.raw(),
        tempo_bpm,
        revision: view.session.revision(),
        track_count: project.tracks.len(),
    }
}

fn project_context(entity: &Entity<AurisApp>, active: bool, cx: &App) -> LiveEditorContext {
    let window = project_info(entity, active, cx);
    let view = entity.read(cx);
    let project = view.session.project();
    let selected_track_name = view.selected_track.and_then(|id| {
        project
            .tracks
            .iter()
            .find(|track| track.id == id)
            .map(|track| track.name.clone())
    });
    let selected_clip_name = view.selected_clip.and_then(|id| {
        view.session
            .midi_clip(id)
            .map(|clip| clip.name.clone())
            .or_else(|| {
                project.tracks.iter().find_map(|track| {
                    track.kind.as_audio().and_then(|audio| {
                        audio
                            .clips
                            .iter()
                            .find(|clip| clip.id == id)
                            .map(|clip| clip.name.clone())
                    })
                })
            })
    });
    LiveEditorContext {
        window,
        selected_track: view.selected_track.map(|id| id.0),
        selected_track_name,
        selected_clip: view.selected_clip.map(|id| id.0),
        selected_clip_name,
        selected_clips: view.selected_clips.iter().map(|id| id.0).collect(),
        selected_notes_count: view.selected_notes.len(),
        user_dragging: view.drag.is_some(),
        can_undo: view.session.can_undo(),
        can_redo: view.session.can_redo(),
    }
}

fn resolve_target(
    target: Option<&str>,
    cx: &App,
) -> Result<(Entity<AurisApp>, bool), (BridgeErrorCode, String)> {
    if let Some(query) = target.map(str::trim).filter(|s| !s.is_empty())
        && cx.has_global::<WorkshopBridgeTargets>()
        && let Some(weak) = cx.global::<WorkshopBridgeTargets>().targets.get(query)
        && let Some(entity) = weak.upgrade()
    {
        return Ok((entity, false));
    }

    let open = crate::project_windows::open_projects_with_active(cx);
    if open.is_empty() {
        return Err((
            BridgeErrorCode::NoOpenProject,
            "No Auris Studio project window is open".into(),
        ));
    }
    let Some(query) = target.map(str::trim).filter(|s| !s.is_empty()) else {
        if let Some((entity, _)) = open
            .iter()
            .find(|(entity, active)| *active && entity.read(cx).project_chooser.is_none())
        {
            return Ok((entity.clone(), true));
        }
        if let Some((entity, _)) = open
            .iter()
            .find(|(entity, _)| entity.read(cx).project_chooser.is_none())
        {
            return Ok((entity.clone(), false));
        }
        let (entity, active) = open.iter().find(|(_, active)| *active).unwrap_or(&open[0]);
        return Ok((entity.clone(), *active));
    };

    // Exact tab ID match first.
    for (entity, active) in &open {
        if window_id_string(entity.entity_id()) == query {
            return Ok((entity.clone(), *active));
        }
    }
    // Canonical path match next.
    let query_path = std::fs::canonicalize(query).unwrap_or_else(|_| PathBuf::from(query));
    let mut path_matches = Vec::new();
    for (entity, active) in &open {
        if let Some(existing) = entity.read(cx).session.path() {
            let existing_canon =
                std::fs::canonicalize(existing).unwrap_or_else(|_| existing.to_path_buf());
            if existing_canon == query_path
                || existing.to_string_lossy().eq_ignore_ascii_case(query)
            {
                path_matches.push((entity.clone(), *active));
            }
        }
    }
    if path_matches.len() == 1 {
        return Ok(path_matches.remove(0));
    }
    if path_matches.len() > 1 {
        return Err((
            BridgeErrorCode::AmbiguousTarget,
            format!(
                "Multiple open tabs match path '{query}'; pass an exact window_id from live_windows"
            ),
        ));
    }

    // Case-insensitive title / filename match.
    let needle = query.to_lowercase();
    let mut title_matches = Vec::new();
    for (entity, active) in &open {
        let title = entity.read(cx).window_title().to_lowercase();
        if title == needle || title.contains(&needle) {
            title_matches.push((entity.clone(), *active));
        }
    }
    match title_matches.len() {
        1 => Ok(title_matches.remove(0)),
        0 => Err((
            BridgeErrorCode::NoOpenProject,
            format!(
                "No open Auris Studio tab matched '{query}'; call live_windows to list open tabs"
            ),
        )),
        _ => Err((
            BridgeErrorCode::AmbiguousTarget,
            format!(
                "Multiple open tabs matched '{query}'; pass an exact window_id from live_windows"
            ),
        )),
    }
}

fn handle_request(
    request: BridgeRequest,
    reply: SyncSender<BridgeResponse>,
    cx: &mut App,
) -> Option<PendingWork> {
    match request {
        BridgeRequest::Ping => {
            let count = crate::project_windows::open_projects_with_active(cx).len();
            let _ = reply.send(BridgeResponse::ok(BridgePayload::Pong {
                app_version: env!("CARGO_PKG_VERSION").to_string(),
                window_count: count,
            }));
            None
        }
        BridgeRequest::Heartbeat {
            client_id,
            client_name,
            pid,
            pinned_target,
        } => {
            if cx.has_global::<LiveBridgeState>() {
                let state = cx.global_mut::<LiveBridgeState>();
                let normalized_name = client_name
                    .map(|s| s.trim().to_string())
                    .filter(|s| !s.is_empty());
                let entry = state
                    .clients
                    .entry(client_id)
                    .or_insert_with(|| ConnectedMcpClient {
                        client_name: None,
                        pid,
                        pinned_target: pinned_target.clone(),
                        last_seen: Instant::now(),
                    });
                if normalized_name.is_some() {
                    entry.client_name = normalized_name;
                }
                if pid.is_some() {
                    entry.pid = pid;
                }
                if pinned_target.is_some() {
                    entry.pinned_target = pinned_target;
                }
                entry.last_seen = Instant::now();
            }
            let _ = reply.send(BridgeResponse::ok(BridgePayload::Ack));
            None
        }
        BridgeRequest::Disconnect { client_id } => {
            if cx.has_global::<LiveBridgeState>() {
                cx.global_mut::<LiveBridgeState>()
                    .clients
                    .remove(&client_id);
            }
            let _ = reply.send(BridgeResponse::ok(BridgePayload::Ack));
            None
        }
        BridgeRequest::ListWindows => {
            record_external_tool_activity(None, cx);
            let windows = crate::project_windows::open_projects_with_active(cx)
                .into_iter()
                .map(|(entity, active)| project_info(&entity, active, cx))
                .collect();
            let _ = reply.send(BridgeResponse::ok(BridgePayload::Windows { windows }));
            None
        }
        BridgeRequest::FocusWindow { target } => {
            record_external_tool_activity(target.as_deref(), cx);
            match resolve_target(target.as_deref(), cx) {
                Ok((entity, _active)) => {
                    crate::project_windows::activate(&entity, cx);
                    let windows = crate::project_windows::open_projects_with_active(cx)
                        .into_iter()
                        .map(|(item, active)| project_info(&item, active, cx))
                        .collect();
                    let _ = reply.send(BridgeResponse::ok(BridgePayload::Windows { windows }));
                    None
                }
                Err((code, message)) => {
                    let _ = reply.send(BridgeResponse::err(code, message));
                    None
                }
            }
        }
        BridgeRequest::Project { target, action } => {
            record_external_tool_activity(target.as_deref(), cx);
            let response = handle_project_action(target.as_deref(), action, cx);
            let _ = reply.send(response);
            None
        }
        BridgeRequest::GetContext { target } => {
            record_external_tool_activity(target.as_deref(), cx);
            match resolve_target(target.as_deref(), cx) {
                Ok((entity, active)) => {
                    let context = project_context(&entity, active, cx);
                    let _ = reply.send(BridgeResponse::ok(BridgePayload::Context { context }));
                    None
                }
                Err((code, message)) => {
                    let _ = reply.send(BridgeResponse::err(code, message));
                    None
                }
            }
        }
        BridgeRequest::Transport { target, action } => {
            record_external_tool_activity(target.as_deref(), cx);
            let (entity, active) = match resolve_target(target.as_deref(), cx) {
                Ok(found) => found,
                Err((code, message)) => {
                    let _ = reply.send(BridgeResponse::err(code, message));
                    return None;
                }
            };
            let result = entity.update(
                cx,
                |view, cx| -> Result<(Option<Ticks>, Option<bool>), String> {
                    match &action {
                        TransportAction::Play { from_bar } => {
                            let sought = if let Some(bar) = *from_bar {
                                let tick = bar_to_tick(&view.session.project().signatures, bar)?;
                                view.seek(tick);
                                view.reveal_playhead();
                                Some(tick)
                            } else {
                                None
                            };
                            if !view.is_playing() {
                                if !view.acquire_audio(cx) {
                                    return Err(
                                        "Could not acquire audio output for this window".into()
                                    );
                                }
                                view.session.play();
                            }
                            set_live_mcp_status(view, Key::LiveMcpApplied, "play");
                            cx.notify();
                            Ok((sought, Some(true)))
                        }
                        TransportAction::Stop => {
                            view.session.stop();
                            set_live_mcp_status(view, Key::LiveMcpApplied, "stop");
                            cx.notify();
                            Ok((None, Some(false)))
                        }
                        TransportAction::Seek { bar } => {
                            let tick = bar_to_tick(&view.session.project().signatures, *bar)?;
                            view.seek(tick);
                            view.reveal_playhead();
                            set_live_mcp_status(view, Key::LiveMcpApplied, "seek");
                            cx.notify();
                            Ok((Some(tick), None))
                        }
                    }
                },
            );
            match result {
                Ok((sought, requested_playing)) => {
                    let mut context = project_context(&entity, active, cx);
                    // Audio-thread atomics update on the next callback; report the just-applied
                    // seek/transport state immediately so callers never see stale values.
                    if let Some(tick) = sought {
                        context.window.playhead_tick = tick.raw();
                        context.window.playhead_bar =
                            tick_to_bar(&entity.read(cx).session.project().signatures, tick);
                    }
                    if let Some(playing) = requested_playing {
                        context.window.playing = playing;
                    }
                    let _ = reply.send(BridgeResponse::ok(BridgePayload::Context { context }));
                }
                Err(message) => {
                    let _ = reply.send(BridgeResponse::err(BridgeErrorCode::Failed, message));
                }
            }
            None
        }
        BridgeRequest::ExecuteCommand { target, command } => {
            record_external_tool_activity(target.as_deref(), cx);
            dispatch_command(target, command, reply, None, cx)
        }
    }
}

fn handle_project_action(
    target: Option<&str>,
    action: ProjectAction,
    cx: &mut App,
) -> BridgeResponse {
    let check_policy = |entity: &Entity<AurisApp>, action: &ProjectAction, cx: &App| {
        let mode = entity.read(cx).settings.agent.policy.mode;
        let is_mutating = matches!(
            action,
            ProjectAction::New | ProjectAction::Save | ProjectAction::SaveAs { .. }
        );
        if is_mutating
            && matches!(
                mode,
                auris_session::agent_policy::Mode::ReadOnly
                    | auris_session::agent_policy::Mode::Plan
            )
        {
            return Err(BridgeResponse::err(
                BridgeErrorCode::Denied,
                format!(
                    "Auris Studio permission mode is '{}', which blocks project creation and saving",
                    mode.name()
                ),
            ));
        }
        Ok(())
    };

    match action {
        ProjectAction::New => {
            if let Ok((existing, _)) = resolve_target(target, cx)
                && let Err(denied) = check_policy(&existing, &ProjectAction::New, cx)
            {
                return denied;
            }
            // If the front tab is just showing the start chooser with an unmodified empty project,
            // reuse it cleanly instead of leaving a dead start-screen tab behind.
            if let Ok((existing, active)) = resolve_target(target, cx) {
                let reusable = existing.read(cx).project_chooser.is_some()
                    && existing.read(cx).session.path().is_none()
                    && !existing.read(cx).session.is_dirty();
                if reusable {
                    existing.update(cx, |view, cx| {
                        view.project_chooser = None;
                        view.new_project();
                        set_live_mcp_status(view, Key::LiveMcpApplied, "new");
                        cx.notify();
                    });
                    crate::project_windows::activate(&existing, cx);
                    return BridgeResponse::ok(BridgePayload::Context {
                        context: project_context(&existing, active, cx),
                    });
                }
            }

            // Prefer adding a fresh tab in an existing ProjectTabs window.
            let tabs_window = cx
                .active_window()
                .and_then(|window| window.downcast::<crate::project_tabs::ProjectTabs>())
                .or_else(|| {
                    cx.windows()
                        .into_iter()
                        .find_map(|window| window.downcast::<crate::project_tabs::ProjectTabs>())
                });
            if let Some(handle) = tabs_window {
                let created = handle.update(cx, |tabs, window, cx| {
                    let entity = tabs.add_empty(window, cx);
                    crate::termination::activate(window, cx);
                    entity
                });
                match created {
                    Ok(entity) => {
                        entity.update(cx, |view, cx| {
                            set_live_mcp_status(view, Key::LiveMcpApplied, "new");
                            cx.notify();
                        });
                        return BridgeResponse::ok(BridgePayload::Context {
                            context: project_context(&entity, true, cx),
                        });
                    }
                    Err(error) => {
                        return BridgeResponse::err(
                            BridgeErrorCode::Failed,
                            format!("Could not create project tab: {error}"),
                        );
                    }
                }
            }

            // Fallback for single-window headless test harness where AurisApp is the root view.
            match resolve_target(target, cx) {
                Ok((entity, active)) => {
                    entity.update(cx, |view, cx| {
                        view.project_chooser = None;
                        view.new_project();
                        set_live_mcp_status(view, Key::LiveMcpApplied, "new");
                        cx.notify();
                    });
                    BridgeResponse::ok(BridgePayload::Context {
                        context: project_context(&entity, active, cx),
                    })
                }
                Err((code, message)) => BridgeResponse::err(code, message),
            }
        }
        ProjectAction::Open { path } => {
            let requested = resolve_absolute_path(&path);
            if !requested.exists() {
                return BridgeResponse::err(
                    BridgeErrorCode::Failed,
                    format!("Project file does not exist: {}", requested.display()),
                );
            }
            let identity = std::fs::canonicalize(&requested).unwrap_or_else(|_| requested.clone());

            // Focus the existing tab if this document is already open.
            for (entity, _) in crate::project_windows::open_projects_with_active(cx) {
                let already = entity.read(cx).session.path().is_some_and(|existing| {
                    std::fs::canonicalize(existing).unwrap_or_else(|_| existing.to_path_buf())
                        == identity
                });
                if already {
                    crate::project_windows::activate(&entity, cx);
                    return BridgeResponse::ok(BridgePayload::Context {
                        context: project_context(&entity, true, cx),
                    });
                }
            }

            // Reuse a start-screen tab if one is active, otherwise add a new tab (or open in the
            // standalone AurisApp window).
            let chosen = if let Ok((existing, _)) = resolve_target(target, cx)
                && existing.read(cx).project_chooser.is_some()
                && existing.read(cx).session.path().is_none()
                && !existing.read(cx).session.is_dirty()
            {
                existing
            } else if let Some(handle) = cx
                .active_window()
                .and_then(|window| window.downcast::<crate::project_tabs::ProjectTabs>())
                .or_else(|| {
                    cx.windows()
                        .into_iter()
                        .find_map(|window| window.downcast::<crate::project_tabs::ProjectTabs>())
                })
            {
                match handle.update(cx, |tabs, window, cx| tabs.add_empty(window, cx)) {
                    Ok(entity) => entity,
                    Err(error) => {
                        return BridgeResponse::err(
                            BridgeErrorCode::Failed,
                            format!("Could not add tab for project: {error}"),
                        );
                    }
                }
            } else {
                match resolve_target(target, cx) {
                    Ok((entity, _)) => entity,
                    Err((code, message)) => return BridgeResponse::err(code, message),
                }
            };

            let opened = chosen.update(cx, |view, cx| -> Result<(), String> {
                view.project_chooser = None;
                view.reset_drum_analysis();
                view.session
                    .open(&requested)
                    .map_err(|error| error.to_string())?;
                view.resync_selection();
                view.cancel_auto_sing();
                view.invalidate_sung_previews();
                set_live_mcp_status(view, Key::LiveMcpApplied, "open");
                cx.notify();
                Ok(())
            });
            match opened {
                Ok(()) => {
                    crate::project_windows::activate(&chosen, cx);
                    BridgeResponse::ok(BridgePayload::Context {
                        context: project_context(&chosen, true, cx),
                    })
                }
                Err(error) => BridgeResponse::err(BridgeErrorCode::Failed, error),
            }
        }
        ProjectAction::Save => {
            let (entity, active) = match resolve_target(target, cx) {
                Ok(found) => found,
                Err((code, message)) => return BridgeResponse::err(code, message),
            };
            if let Err(denied) = check_policy(&entity, &ProjectAction::Save, cx) {
                return denied;
            }
            flush_mcp_burst(entity.entity_id(), cx);
            let saved = entity.update(cx, |view, cx| -> Result<(), String> {
                let Some(path) = view.session.path().map(std::path::Path::to_path_buf) else {
                    return Err(
                        "This project has not been saved yet; call live_project with action 'save_as' and a destination path"
                            .into(),
                    );
                };
                view.session
                    .save(&path)
                    .map_err(|error| error.to_string())?;
                set_live_mcp_status(view, Key::LiveMcpApplied, "save");
                cx.notify();
                Ok(())
            });
            match saved {
                Ok(()) => BridgeResponse::ok(BridgePayload::Context {
                    context: project_context(&entity, active, cx),
                }),
                Err(error) => BridgeResponse::err(BridgeErrorCode::Failed, error),
            }
        }
        ProjectAction::SaveAs { path } => {
            let (entity, active) = match resolve_target(target, cx) {
                Ok(found) => found,
                Err((code, message)) => return BridgeResponse::err(code, message),
            };
            if let Err(denied) =
                check_policy(&entity, &ProjectAction::SaveAs { path: path.clone() }, cx)
            {
                return denied;
            }
            flush_mcp_burst(entity.entity_id(), cx);
            let dest = resolve_absolute_path(&path);
            let saved = entity.update(cx, |view, cx| -> Result<(), String> {
                view.session
                    .save_as(&dest)
                    .map_err(|error| error.to_string())?;
                view.project_chooser = None;
                set_live_mcp_status(view, Key::LiveMcpApplied, "save_as");
                cx.notify();
                Ok(())
            });
            match saved {
                Ok(()) => BridgeResponse::ok(BridgePayload::Context {
                    context: project_context(&entity, active, cx),
                }),
                Err(error) => BridgeResponse::err(BridgeErrorCode::Failed, error),
            }
        }
    }
}

fn resolve_absolute_path(raw: &str) -> PathBuf {
    let path = PathBuf::from(raw);
    std::path::absolute(&path).unwrap_or(path)
}

fn dispatch_command(
    target: Option<String>,
    command: serde_json::Value,
    reply: SyncSender<BridgeResponse>,
    drag_started: Option<Instant>,
    cx: &mut App,
) -> Option<PendingWork> {
    let action_name = command["action"].as_str().unwrap_or_default().to_string();
    if is_panel_only_tool(&action_name) {
        let _ = reply.send(BridgeResponse::err(
            BridgeErrorCode::InvalidRequest,
            format!("{action_name} is not available through the external live MCP bridge"),
        ));
        return None;
    }

    let (entity, _active) = match resolve_target(target.as_deref(), cx) {
        Ok(found) => found,
        Err((code, message)) => {
            let _ = reply.send(BridgeResponse::err(code, message));
            return None;
        }
    };

    // Never collide with a human drag's in-progress undo transaction.
    if entity.read(cx).drag.is_some() {
        let started_at = drag_started.unwrap_or_else(Instant::now);
        if started_at.elapsed() >= DRAG_WAIT_LIMIT {
            let _ = reply.send(BridgeResponse::err(
                BridgeErrorCode::Busy,
                "The user is currently dragging in Auris Studio; retry after the gesture finishes",
            ));
            return None;
        }
        return Some(PendingWork::DeferredDrag {
            request: BridgeRequest::ExecuteCommand { target, command },
            reply,
            started_at,
        });
    }

    let operation =
        match Operation::parse("edit_project", &serde_json::json!({ "command": command })) {
            Ok(op) => op,
            Err(error) => {
                let _ = reply.send(BridgeResponse::err(BridgeErrorCode::InvalidRequest, error));
                return None;
            }
        };

    // Enforce explicit ReadOnly/Plan locks and deny rules; external MCP clients own confirmation UX.
    if let Decision::Deny(reason) = entity.read(cx).settings.agent.policy.decide(&operation) {
        let _ = reply.send(BridgeResponse::err(BridgeErrorCode::Denied, reason));
        return None;
    }

    let parsed: Command = match serde_json::from_value(command.clone()) {
        Ok(parsed) => parsed,
        Err(error) => {
            let _ = reply.send(BridgeResponse::err(
                BridgeErrorCode::InvalidRequest,
                error.to_string(),
            ));
            return None;
        }
    };

    let should_tag_history = operation.mutating && !matches!(parsed, Command::History { .. });
    if !should_tag_history {
        touch_mcp_burst(entity.entity_id(), cx);
    }

    if parsed.needs_worker() {
        let mut owns_agent_request = false;
        if should_tag_history {
            enter_mcp_burst(&entity, true, cx);
            owns_agent_request = true;
        }
        let started = entity.update(cx, |view, cx| {
            if operation.mutating {
                view.cancel_auto_sing();
                view.project_chooser = None;
            }
            let revision = view.session.revision();
            match view.session.begin_agent_job(parsed, view.settings.clone()) {
                Ok(job) => {
                    set_live_mcp_status(view, Key::LiveMcpRunning, &action_name);
                    cx.notify();
                    Ok::<_, (u64, String)>((revision, owns_agent_request, job))
                }
                Err(error) => Err((revision, error)),
            }
        });
        return match started {
            Ok((revision, owns_agent_request, job)) => match spawn_job_thread(job) {
                Ok((cancel, receiver)) => Some(PendingWork::AgentJob {
                    project: entity,
                    action_name,
                    revision,
                    owns_agent_request,
                    cancel,
                    receiver,
                    reply,
                }),
                Err(error) => {
                    if owns_agent_request {
                        record_mcp_burst_step(entity.entity_id(), revision, true, cx);
                    }
                    let _ = reply.send(BridgeResponse::err(BridgeErrorCode::Failed, error));
                    None
                }
            },
            Err((revision, error)) => {
                if owns_agent_request {
                    record_mcp_burst_step(entity.entity_id(), revision, true, cx);
                }
                let _ = reply.send(BridgeResponse::err(BridgeErrorCode::Failed, error));
                None
            }
        };
    }

    if let Command::SearchInstruments { request, refresh } = parsed {
        let job = entity.update(cx, |view, _| {
            view.session.sound_library_job(&view.settings.plugin_paths)
        });
        let cancel = Arc::new(AtomicBool::new(false));
        let worker_cancel = cancel.clone();
        let (sender, receiver) = mpsc::channel();
        if let Err(error) = std::thread::Builder::new()
            .name("auris-bridge-sound-search".into())
            .spawn(move || {
                let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                    job.run_cancellable(request, refresh, &worker_cancel)
                }))
                .unwrap_or_else(|_| Err("Sound search worker panicked".into()));
                let _ = sender.send(result);
            })
        {
            let _ = reply.send(BridgeResponse::err(
                BridgeErrorCode::Failed,
                error.to_string(),
            ));
            return None;
        }
        return Some(PendingWork::SoundSearch {
            project: entity,
            cancel,
            receiver,
            reply,
        });
    }

    if let Some(request) = parsed.listening_request() {
        let started = entity.update(cx, |view, cx| {
            let revision = view.session.revision();
            let job = view.session.begin_listening_request(&request)?;
            set_live_mcp_status(view, Key::LiveMcpRunning, "listen");
            cx.notify();
            Ok::<_, String>((revision, job))
        });
        return match started {
            Ok((revision, job)) => {
                let cancel = Arc::new(AtomicBool::new(false));
                let worker_cancel = cancel.clone();
                let (sender, receiver) = mpsc::channel();
                if let Err(error) = std::thread::Builder::new()
                    .name("auris-bridge-listening".into())
                    .spawn(move || {
                        let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                            job.run(&worker_cancel)
                        }))
                        .unwrap_or_else(|_| {
                            Err("Audio listening worker stopped unexpectedly".into())
                        });
                        let _ = sender.send(result);
                    })
                {
                    let _ = reply.send(BridgeResponse::err(
                        BridgeErrorCode::Failed,
                        error.to_string(),
                    ));
                    return None;
                }
                Some(PendingWork::Listening {
                    project: entity,
                    revision,
                    cancel,
                    receiver,
                    reply,
                })
            }
            Err(error) => {
                let _ = reply.send(BridgeResponse::err(BridgeErrorCode::Failed, error));
                None
            }
        };
    }

    if let Some(request) = parsed.inspection_request() {
        let started = entity.update(cx, |view, _| view.session.audio_inspection_job(&request));
        return match started {
            Ok(job) => {
                let cancel = Arc::new(AtomicBool::new(false));
                let worker_cancel = cancel.clone();
                let (sender, receiver) = mpsc::channel();
                if let Err(error) = std::thread::Builder::new()
                    .name("auris-bridge-inspection".into())
                    .spawn(move || {
                        let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                            job.run(&worker_cancel).and_then(|report| {
                                serde_json::to_value(report).map_err(|e| e.to_string())
                            })
                        }))
                        .unwrap_or_else(|_| Err("Audio inspection worker panicked".into()));
                        let _ = sender.send(result);
                    })
                {
                    let _ = reply.send(BridgeResponse::err(
                        BridgeErrorCode::Failed,
                        error.to_string(),
                    ));
                    return None;
                }
                Some(PendingWork::Inspection {
                    project: entity,
                    cancel,
                    receiver,
                    reply,
                })
            }
            Err(error) => {
                let _ = reply.send(BridgeResponse::err(BridgeErrorCode::Failed, error));
                None
            }
        };
    }

    // Ordinary synchronous live command: joins the window's active MCP edit burst so consecutive
    // tool calls share one `BeforeAgent` / `Agent` version pair and Undo group.
    let window_id = window_id_string(entity.entity_id());
    if should_tag_history {
        enter_mcp_burst(&entity, false, cx);
    }
    let outcome = entity.update(cx, |view, cx| {
        let revision = view.session.revision();
        let result = view
            .session
            .agent_command_locked(parsed, None, &view.settings.plugin_paths);
        let new_revision = view.session.revision();
        if new_revision != revision {
            view.project_chooser = None;
            view.resync_selection();
            view.cancel_auto_sing();
            view.invalidate_sung_previews();
            view.reset_drum_analysis();
            set_live_mcp_status(view, Key::LiveMcpApplied, &action_name);
            cx.notify();
        }
        (result, new_revision)
    });
    if should_tag_history {
        record_mcp_burst_step(entity.entity_id(), outcome.1, false, cx);
    }
    match outcome {
        (Ok(text), revision) => {
            let _ = reply.send(BridgeResponse::ok(BridgePayload::Command {
                output: BridgeCommandOutput::Text { text },
                revision,
                window_id,
            }));
        }
        (Err(error), _) => {
            let _ = reply.send(BridgeResponse::err(BridgeErrorCode::Failed, error));
        }
    }
    None
}

fn poll_pending_work(work: PendingWork, cx: &mut App) -> Option<PendingWork> {
    match work {
        PendingWork::DeferredDrag {
            request: BridgeRequest::ExecuteCommand { target, command },
            reply,
            started_at,
        } => dispatch_command(target, command, reply, Some(started_at), cx),
        PendingWork::DeferredDrag { request, reply, .. } => handle_request(request, reply, cx),
        PendingWork::AgentJob {
            project,
            action_name,
            revision,
            owns_agent_request,
            cancel,
            receiver,
            reply,
        } => {
            let outcome = match receiver.try_recv() {
                Ok(outcome) => outcome,
                Err(TryRecvError::Empty) => {
                    return Some(PendingWork::AgentJob {
                        project,
                        action_name,
                        revision,
                        owns_agent_request,
                        cancel,
                        receiver,
                        reply,
                    });
                }
                Err(TryRecvError::Disconnected) => {
                    Err("Background agent worker stopped unexpectedly".into())
                }
            };
            let window_id = window_id_string(project.entity_id());
            enum Next {
                Spawn(AgentJob, u64),
                Done(Result<String, String>, u64),
            }
            let next = project.update(cx, |view, cx| {
                let current_rev = view.session.revision();
                if current_rev != revision {
                    return Next::Done(
                        Err("The project changed while the live bridge operation was running; inspect again and retry".into()),
                        current_rev,
                    );
                }
                let step = outcome.and_then(|res| {
                    view.session.continue_agent_job_locked(res, None, &cancel)
                });
                let after_rev = view.session.revision();
                if after_rev != current_rev {
                    view.project_chooser = None;
                    view.resync_selection();
                    view.cancel_auto_sing();
                    view.invalidate_sung_previews();
                    view.reset_drum_analysis();
                    cx.notify();
                }
                match step {
                    Ok(AgentStep::Work(job)) => Next::Spawn(job, after_rev),
                    Ok(AgentStep::Done(text)) => {
                        set_live_mcp_status(view, Key::LiveMcpApplied, &action_name);
                        cx.notify();
                        Next::Done(Ok(text), after_rev)
                    }
                    Err(error) => Next::Done(Err(error), after_rev),
                }
            });
            match next {
                Next::Spawn(job, next_rev) => match spawn_job_thread(job) {
                    Ok((next_cancel, next_rx)) => {
                        if owns_agent_request {
                            record_mcp_burst_step(project.entity_id(), next_rev, false, cx);
                        }
                        Some(PendingWork::AgentJob {
                            project,
                            action_name,
                            revision: next_rev,
                            owns_agent_request,
                            cancel: next_cancel,
                            receiver: next_rx,
                            reply,
                        })
                    }
                    Err(error) => {
                        if owns_agent_request {
                            record_mcp_burst_step(project.entity_id(), next_rev, true, cx);
                        }
                        let _ = reply.send(BridgeResponse::err(BridgeErrorCode::Failed, error));
                        None
                    }
                },
                Next::Done(Ok(text), final_rev) => {
                    if owns_agent_request {
                        record_mcp_burst_step(project.entity_id(), final_rev, true, cx);
                    }
                    let _ = reply.send(BridgeResponse::ok(BridgePayload::Command {
                        output: BridgeCommandOutput::Text { text },
                        revision: final_rev,
                        window_id,
                    }));
                    None
                }
                Next::Done(Err(error), final_rev) => {
                    if owns_agent_request {
                        record_mcp_burst_step(project.entity_id(), final_rev, true, cx);
                    }
                    let _ = reply.send(BridgeResponse::err(BridgeErrorCode::Failed, error));
                    None
                }
            }
        }
        PendingWork::SoundSearch {
            project,
            cancel,
            receiver,
            reply,
        } => {
            let outcome = match receiver.try_recv() {
                Ok(outcome) => outcome,
                Err(TryRecvError::Empty) => {
                    return Some(PendingWork::SoundSearch {
                        project,
                        cancel,
                        receiver,
                        reply,
                    });
                }
                Err(TryRecvError::Disconnected) => Err("Sound search worker stopped".into()),
            };
            let window_id = window_id_string(project.entity_id());
            let revision = project.read(cx).session.revision();
            match outcome {
                Ok(text) => {
                    let _ = reply.send(BridgeResponse::ok(BridgePayload::Command {
                        output: BridgeCommandOutput::Text { text },
                        revision,
                        window_id,
                    }));
                }
                Err(error) => {
                    let _ = reply.send(BridgeResponse::err(BridgeErrorCode::Failed, error));
                }
            }
            None
        }
        PendingWork::Inspection {
            project,
            cancel,
            receiver,
            reply,
        } => {
            let outcome = match receiver.try_recv() {
                Ok(outcome) => outcome,
                Err(TryRecvError::Empty) => {
                    return Some(PendingWork::Inspection {
                        project,
                        cancel,
                        receiver,
                        reply,
                    });
                }
                Err(TryRecvError::Disconnected) => Err("Audio inspection worker stopped".into()),
            };
            let window_id = window_id_string(project.entity_id());
            let revision = project.read(cx).session.revision();
            match outcome {
                Ok(report) => {
                    let _ = reply.send(BridgeResponse::ok(BridgePayload::Command {
                        output: BridgeCommandOutput::Inspection { report },
                        revision,
                        window_id,
                    }));
                }
                Err(error) => {
                    let _ = reply.send(BridgeResponse::err(BridgeErrorCode::Failed, error));
                }
            }
            None
        }
        PendingWork::Listening {
            project,
            revision,
            cancel,
            receiver,
            reply,
        } => {
            let outcome = match receiver.try_recv() {
                Ok(outcome) => outcome,
                Err(TryRecvError::Empty) => {
                    return Some(PendingWork::Listening {
                        project,
                        revision,
                        cancel,
                        receiver,
                        reply,
                    });
                }
                Err(TryRecvError::Disconnected) => Err("Audio listening worker stopped".into()),
            };
            let window_id = window_id_string(project.entity_id());
            let final_outcome: Result<(serde_json::Value, u64), String> =
                project.update(cx, |view, cx| {
                    if view.session.revision() != revision {
                        return Err(
                            "The project changed while listen was rendering; retry listen".into(),
                        );
                    }
                    let audition = outcome.and_then(|res| view.session.continue_listening(res))?;
                    let value = serde_json::to_value(audition).map_err(|e| e.to_string())?;
                    set_live_mcp_status(view, Key::LiveMcpApplied, "listen");
                    cx.notify();
                    Ok((value, view.session.revision()))
                });
            match final_outcome {
                Ok((audition, rev)) => {
                    let _ = reply.send(BridgeResponse::ok(BridgePayload::Command {
                        output: BridgeCommandOutput::Audition { audition },
                        revision: rev,
                        window_id,
                    }));
                }
                Err(error) => {
                    let _ = reply.send(BridgeResponse::err(BridgeErrorCode::Failed, error));
                }
            }
            None
        }
    }
}

type JobHandle = (Arc<AtomicBool>, Receiver<Result<AgentResult, String>>);

fn spawn_job_thread(job: AgentJob) -> Result<JobHandle, String> {
    let cancel = Arc::new(AtomicBool::new(false));
    let worker_cancel = cancel.clone();
    let (sender, receiver) = mpsc::channel();
    std::thread::Builder::new()
        .name("auris-bridge-job".into())
        .spawn(move || {
            let result =
                std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| job.run(&worker_cancel)))
                    .unwrap_or_else(|_| Err("Live bridge worker panicked".into()));
            let _ = sender.send(result);
        })
        .map_err(|error| error.to_string())?;
    Ok((cancel, receiver))
}

pub(crate) fn tick_to_bar(signatures: &SignatureMap, tick: Ticks) -> f64 {
    let tick = tick.max_zero();
    let bar = signatures.bar_of(tick);
    let floor = signatures.bar_floor(tick);
    let per_bar = signatures.signature_at(floor).ticks_per_bar().raw().max(1) as f64;
    let bar_f = bar as f64 + (tick.raw() - floor.raw()) as f64 / per_bar;
    (bar_f * 1000.0).round() / 1000.0
}

fn bar_to_tick(signatures: &SignatureMap, bar: f64) -> Result<Ticks, String> {
    if !bar.is_finite() || bar < 1.0 {
        return Err("bar must be a finite number >= 1.0".into());
    }
    let whole = bar.floor() as u32;
    let frac = bar - whole as f64;
    let start = signatures.bar_start(whole);
    let per_bar = signatures.signature_at(start).ticks_per_bar().raw() as f64;
    Ok(start + Ticks((frac * per_bar).round() as i64))
}

#[cfg(test)]
mod tests {
    use super::*;
    use auris_agent::live_bridge::BridgeClient;
    use gpui::TestAppContext;

    fn drive_bridge_call(
        client: &BridgeClient,
        request: BridgeRequest,
        cx: &mut TestAppContext,
    ) -> Result<BridgePayload, String> {
        let client = client.clone();
        let (tx, rx) = mpsc::channel();
        let handle = std::thread::spawn(move || {
            let _ = tx.send(client.call(request));
        });
        let deadline = Instant::now() + Duration::from_secs(10);
        let outcome = loop {
            cx.update(poll);
            if let Ok(result) = rx.try_recv() {
                break result;
            }
            assert!(Instant::now() < deadline, "bridge call timed out in test");
            std::thread::sleep(Duration::from_millis(10));
        };
        handle.join().unwrap();
        outcome
    }

    #[gpui::test]
    fn live_bridge_edits_open_window_with_undo_transport_and_policy(cx: &mut TestAppContext) {
        let (app, cx_win) = crate::harness::open(cx);
        let dir = tempfile::tempdir().unwrap();
        let endpoint_file = dir.path().join("live-bridge.json");
        let endpoint = cx_win.update(|_, cx| install_at(endpoint_file.clone(), cx).unwrap());
        let client = BridgeClient::with_endpoint_file(endpoint_file.clone());

        // 1. Ping & ListWindows.
        let pong = drive_bridge_call(&client, BridgeRequest::Ping, cx).unwrap();
        assert!(matches!(
            pong,
            BridgePayload::Pong {
                window_count: 1,
                ..
            }
        ));

        let listed = drive_bridge_call(&client, BridgeRequest::ListWindows, cx).unwrap();
        let BridgePayload::Windows { windows } = listed else {
            panic!("expected Windows payload");
        };
        assert_eq!(windows.len(), 1);
        assert!(windows[0].active);
        let initial_tracks = windows[0].track_count;

        // 2. Execute a mutating live edit (setup_tracks) -> updates open window + 1 Undo step.
        let setup_cmd = serde_json::json!({
            "action": "setup_tracks",
            "tracks": [{
                "name": "External Synth",
                "kind": "instrument",
                "clips": [{ "name": "Hook", "start_bar": 1, "bars": 2 }]
            }]
        });
        let edited = drive_bridge_call(
            &client,
            BridgeRequest::ExecuteCommand {
                target: None,
                command: setup_cmd,
            },
            cx,
        )
        .unwrap();
        assert!(matches!(edited, BridgePayload::Command { .. }));

        let after_tracks = app.read_with(cx, |view, _| view.session.project().tracks.len());
        assert_eq!(after_tracks, initial_tracks + 1);
        assert!(app.read_with(cx, |view, _| view.session.can_undo()));

        // The external agent can also inspect and reverse its own edit via `history`.
        let BridgePayload::Command {
            output: BridgeCommandOutput::Text { text: hist_text },
            ..
        } = drive_bridge_call(
            &client,
            BridgeRequest::ExecuteCommand {
                target: None,
                command: serde_json::json!({
                    "action": "history",
                    "operation": { "kind": "read" }
                }),
            },
            cx,
        )
        .unwrap()
        else {
            panic!("expected history text");
        };
        let hist_json: serde_json::Value = serde_json::from_str(&hist_text).unwrap();
        let group = hist_json["undo"]["available_group"]
            .as_u64()
            .expect("external MCP edit must carry an undoable agent_group");
        let rev = hist_json["revision"].as_u64().unwrap();
        drive_bridge_call(
            &client,
            BridgeRequest::ExecuteCommand {
                target: None,
                command: serde_json::json!({
                    "action": "history",
                    "operation": { "kind": "undo", "group": group, "expected_revision": rev }
                }),
            },
            cx,
        )
        .unwrap();
        assert_eq!(
            app.read_with(cx, |view, _| view.session.project().tracks.len()),
            initial_tracks
        );
        assert!(app.read_with(cx, |view, _| view.session.can_redo()));

        // 3. Transport seek moves playhead and reflects in live_context.
        let moved = drive_bridge_call(
            &client,
            BridgeRequest::Transport {
                target: None,
                action: TransportAction::Seek { bar: 5.0 },
            },
            cx,
        )
        .unwrap();
        let BridgePayload::Context { context } = moved else {
            panic!("expected Context payload");
        };
        assert!((context.window.playhead_bar - 5.0).abs() < 0.01);

        // 4. ReadOnly policy blocks mutations while still allowing reads.
        app.update(cx, |view, _| {
            view.settings.agent.policy.mode = auris_session::agent_policy::Mode::ReadOnly;
        });
        let denied = drive_bridge_call(
            &client,
            BridgeRequest::ExecuteCommand {
                target: None,
                command: serde_json::json!({
                    "action": "add_track",
                    "name": "Blocked",
                    "kind": "instrument"
                }),
            },
            cx,
        );
        assert!(denied.is_err());

        let inspected = drive_bridge_call(
            &client,
            BridgeRequest::ExecuteCommand {
                target: None,
                command: serde_json::json!({ "action": "inspect" }),
            },
            cx,
        );
        assert!(inspected.is_ok());

        // 5. Wrong bearer token is rejected.
        let mut raw = TcpStream::connect(endpoint.addr()).unwrap();
        write_json_line(
            &mut raw,
            &WireRequest {
                token: "wrong-token".into(),
                request: BridgeRequest::Ping,
            },
        )
        .unwrap();
        let unauthorized: BridgeResponse = read_json_line(&mut raw).unwrap();
        assert!(matches!(
            unauthorized,
            BridgeResponse::Err {
                code: BridgeErrorCode::Unauthorized,
                ..
            }
        ));

        // 6. Clean shutdown removes the discovery file.
        cx.update(shutdown);
        assert!(!endpoint_file.exists());
    }

    #[gpui::test]
    fn live_bridge_targets_specific_tab_and_runs_async_listen_worker(cx: &mut TestAppContext) {
        let (tabs, cx_win) = crate::harness::open_tabs(cx);
        let dir = tempfile::tempdir().unwrap();
        let endpoint_file = dir.path().join("live-bridge-tabs.json");
        let (first_tab, second_tab) = cx_win.update(|window, cx| {
            tabs.update(cx, |tabs, cx| {
                tabs.add(None, window, cx);
            });
            let _endpoint = install_at(endpoint_file.clone(), cx).unwrap();
            let tabs_ref = tabs.read(cx);
            (tabs_ref.projects[0].clone(), tabs_ref.projects[1].clone())
        });
        let client = BridgeClient::with_endpoint_file(endpoint_file.clone());

        let BridgePayload::Windows { windows } =
            drive_bridge_call(&client, BridgeRequest::ListWindows, cx).unwrap()
        else {
            panic!("expected Windows payload");
        };
        assert_eq!(windows.len(), 2);

        let tab1_id = window_id_string(first_tab.entity_id());
        let tab2_id = window_id_string(second_tab.entity_id());
        let tab1_tracks_before = first_tab.read_with(cx, |v, _| v.session.project().tracks.len());
        let tab2_tracks_before = second_tab.read_with(cx, |v, _| v.session.project().tracks.len());

        // Explicitly target tab 1 even though tab 2 is active.
        drive_bridge_call(
            &client,
            BridgeRequest::ExecuteCommand {
                target: Some(tab1_id.clone()),
                command: serde_json::json!({
                    "action": "setup_tracks",
                    "tracks": [{
                        "name": "Tab One Lead",
                        "kind": "instrument",
                        "clips": [{ "name": "Phrase", "start_bar": 1, "bars": 1 }]
                    }]
                }),
            },
            cx,
        )
        .unwrap();

        assert_eq!(
            first_tab.read_with(cx, |v, _| v.session.project().tracks.len()),
            tab1_tracks_before + 1
        );
        assert_eq!(
            second_tab.read_with(cx, |v, _| v.session.project().tracks.len()),
            tab2_tracks_before
        );

        // Async worker command (`listen`) renders audio off-thread and returns Audition JSON.
        let listened = drive_bridge_call(
            &client,
            BridgeRequest::ExecuteCommand {
                target: Some(tab1_id),
                command: serde_json::json!({
                    "action": "listen",
                    "start_bar": 1,
                    "bars": 1
                }),
            },
            cx,
        )
        .unwrap();
        let BridgePayload::Command {
            output: BridgeCommandOutput::Audition { audition },
            ..
        } = listened
        else {
            panic!("expected Audition output from listen");
        };
        let parsed: auris_session::audio_audition::Audition =
            serde_json::from_value(audition).unwrap();
        assert!(!parsed.clips.is_empty());
        assert_eq!(&parsed.clips[0].wav().unwrap()[..4], b"RIFF");

        // Context query against tab 2 still reflects its own clean state.
        let BridgePayload::Context { context } = drive_bridge_call(
            &client,
            BridgeRequest::GetContext {
                target: Some(tab2_id),
            },
            cx,
        )
        .unwrap() else {
            panic!("expected Context");
        };
        assert_eq!(context.window.track_count, tab2_tracks_before);

        cx.update(shutdown);
        assert!(!endpoint_file.exists());
    }

    #[gpui::test]
    fn live_bridge_creates_saves_and_reopens_projects(cx: &mut TestAppContext) {
        let (tabs, cx_win) = crate::harness::open_tabs(cx);
        let dir = tempfile::tempdir().unwrap();
        let endpoint_file = dir.path().join("live-bridge-project.json");
        let _endpoint = cx_win.update(|_, cx| install_at(endpoint_file.clone(), cx).unwrap());
        let client = BridgeClient::with_endpoint_file(endpoint_file.clone());

        // 1. Create a new blank project tab.
        let BridgePayload::Context { context: created } = drive_bridge_call(
            &client,
            BridgeRequest::Project {
                target: None,
                action: ProjectAction::New,
            },
            cx,
        )
        .unwrap() else {
            panic!("expected Context from Project::New");
        };
        assert!(!created.window.choosing_project);
        assert!(created.window.project_path.is_none());
        let tab_id = created.window.window_id.clone();

        // 2. Add a track, then save_as into a new project folder.
        drive_bridge_call(
            &client,
            BridgeRequest::ExecuteCommand {
                target: Some(tab_id.clone()),
                command: serde_json::json!({
                    "action": "setup_tracks",
                    "tracks": [{ "name": "Saved Synth", "kind": "instrument" }]
                }),
            },
            cx,
        )
        .unwrap();

        let requested_save = dir.path().join("BridgeSong.auris");
        let BridgePayload::Context { context: saved } = drive_bridge_call(
            &client,
            BridgeRequest::Project {
                target: Some(tab_id.clone()),
                action: ProjectAction::SaveAs {
                    path: requested_save.to_string_lossy().into_owned(),
                },
            },
            cx,
        )
        .unwrap() else {
            panic!("expected Context from Project::SaveAs");
        };
        let saved_path = PathBuf::from(saved.window.project_path.as_ref().unwrap());
        assert!(saved_path.is_file());
        assert!(!saved.window.dirty);

        // 3. Edit again and save in place.
        drive_bridge_call(
            &client,
            BridgeRequest::ExecuteCommand {
                target: Some(tab_id.clone()),
                command: serde_json::json!({
                    "action": "add_track",
                    "name": "Second Track",
                    "kind": "instrument"
                }),
            },
            cx,
        )
        .unwrap();
        let BridgePayload::Context { context: resaved } = drive_bridge_call(
            &client,
            BridgeRequest::Project {
                target: Some(tab_id),
                action: ProjectAction::Save,
            },
            cx,
        )
        .unwrap() else {
            panic!("expected Context from Project::Save");
        };
        assert!(!resaved.window.dirty);
        let active_status = tabs.read_with(cx, |t, cx| t.active().read(cx).status.clone());
        assert!(
            active_status.contains("save"),
            "expected live MCP status after save, got: {active_status:?}"
        );

        // 4. Opening the already-open project focuses its tab rather than duplicating it.
        let tab_count_before = tabs.read_with(cx, |t, _| t.projects.len());
        let BridgePayload::Context { context: reopened } = drive_bridge_call(
            &client,
            BridgeRequest::Project {
                target: None,
                action: ProjectAction::Open {
                    path: saved_path.to_string_lossy().into_owned(),
                },
            },
            cx,
        )
        .unwrap() else {
            panic!("expected Context from Project::Open");
        };
        assert_eq!(reopened.window.window_id, resaved.window.window_id);
        assert_eq!(
            tabs.read_with(cx, |t, _| t.projects.len()),
            tab_count_before
        );

        cx.update(shutdown);
        assert!(!endpoint_file.exists());
    }

    #[gpui::test]
    fn live_bridge_groups_consecutive_mcp_edits_into_one_version_pair(cx: &mut TestAppContext) {
        let (tabs, cx_win) = crate::harness::open_tabs(cx);
        let dir = tempfile::tempdir().unwrap();
        let endpoint_file = dir.path().join("live-bridge-versions.json");
        let _endpoint = cx_win.update(|_, cx| install_at(endpoint_file.clone(), cx).unwrap());
        let client = BridgeClient::with_endpoint_file(endpoint_file.clone());

        // Create and save a project so version history is active on disk.
        let BridgePayload::Context { context: created } = drive_bridge_call(
            &client,
            BridgeRequest::Project {
                target: None,
                action: ProjectAction::New,
            },
            cx,
        )
        .unwrap() else {
            panic!("expected Context");
        };
        let tab_id = created.window.window_id;
        let save_dest = dir.path().join("BurstSong.auris");
        drive_bridge_call(
            &client,
            BridgeRequest::Project {
                target: Some(tab_id.clone()),
                action: ProjectAction::SaveAs {
                    path: save_dest.to_string_lossy().into_owned(),
                },
            },
            cx,
        )
        .unwrap();

        // Make an unsaved human edit before the MCP burst so `BeforeAgent` captures it distinctly
        // from the `Save` baseline.
        tabs.update(cx, |t, cx| {
            t.active().update(cx, |view, _| {
                view.session.add_bus_track("Human Bus");
            });
        });

        // Issue four consecutive mutating MCP edits with an inspect in between.
        for name in ["Piano", "Bass", "Strings", "Drums"] {
            drive_bridge_call(
                &client,
                BridgeRequest::ExecuteCommand {
                    target: Some(tab_id.clone()),
                    command: serde_json::json!({
                        "action": "add_track",
                        "name": name,
                        "kind": "instrument"
                    }),
                },
                cx,
            )
            .unwrap();
            drive_bridge_call(
                &client,
                BridgeRequest::ExecuteCommand {
                    target: Some(tab_id.clone()),
                    command: serde_json::json!({ "action": "inspect" }),
                },
                cx,
            )
            .unwrap();
        }

        // Flushing (same as idle timeout / save / shutdown) seals the burst into one pair.
        cx.update(flush_all_mcp_bursts);
        let versions = tabs.read_with(cx, |t, cx| t.active().read(cx).session.versions().unwrap());
        let reasons: Vec<_> = versions
            .iter()
            .map(|v| (v.reason, v.author.clone(), v.note.clone()))
            .collect();
        let note = Some("MCP".to_owned());
        assert_eq!(
            reasons,
            vec![
                (
                    auris_session::versions::Reason::Save,
                    auris_session::versions::Author::Person,
                    None
                ),
                (
                    auris_session::versions::Reason::BeforeAgent,
                    auris_session::versions::Author::Person,
                    note.clone()
                ),
                (
                    auris_session::versions::Reason::Agent,
                    auris_session::versions::Author::Agent,
                    note
                ),
            ]
        );
        assert_eq!(versions[2].summary.tracks.added, 4);

        cx.update(shutdown);
        assert!(!endpoint_file.exists());
    }

    #[gpui::test]
    fn live_bridge_tracks_external_mcp_presence_and_ignores_workshop_targets(
        cx: &mut TestAppContext,
    ) {
        let (_app, cx_win) = crate::harness::open(cx);
        let dir = tempfile::tempdir().unwrap();
        let endpoint_file = dir.path().join("live-bridge-presence.json");
        let _endpoint = cx_win.update(|_, cx| install_at(endpoint_file.clone(), cx).unwrap());
        let client = BridgeClient::with_endpoint_file(endpoint_file.clone());

        assert_eq!(cx.read(indicator_state), None);

        // Workshop subagents pinned to `workshop-*` should not trigger the external agent badge.
        let ack = drive_bridge_call(
            &client,
            BridgeRequest::Heartbeat {
                client_id: "workshop-agent".into(),
                client_name: Some("codex".into()),
                pid: Some(100),
                pinned_target: Some("workshop-c1".into()),
            },
            cx,
        )
        .unwrap();
        assert_eq!(ack, BridgePayload::Ack);
        assert_eq!(cx.read(indicator_state), None);

        // An external GUI agent connects via auris-live MCP.
        drive_bridge_call(
            &client,
            BridgeRequest::Heartbeat {
                client_id: "gui-1".into(),
                client_name: Some("claude-ai".into()),
                pid: Some(200),
                pinned_target: None,
            },
            cx,
        )
        .unwrap();
        assert_eq!(
            cx.read(indicator_state),
            Some(LiveMcpIndicator {
                client_names: vec!["Claude Desktop".into()],
                client_count: 1,
                active: false,
            })
        );

        // A second external client connects.
        drive_bridge_call(
            &client,
            BridgeRequest::Heartbeat {
                client_id: "gui-2".into(),
                client_name: Some("t3-code".into()),
                pid: Some(201),
                pinned_target: None,
            },
            cx,
        )
        .unwrap();
        let two = cx.read(indicator_state).unwrap();
        assert_eq!(two.client_count, 2);
        assert_eq!(two.client_names, vec!["Claude Desktop", "T3 Code"]);
        assert!(!two.active);

        // Disconnecting both clears the indicator immediately.
        drive_bridge_call(
            &client,
            BridgeRequest::Disconnect {
                client_id: "gui-1".into(),
            },
            cx,
        )
        .unwrap();
        drive_bridge_call(
            &client,
            BridgeRequest::Disconnect {
                client_id: "gui-2".into(),
            },
            cx,
        )
        .unwrap();
        assert_eq!(cx.read(indicator_state), None);

        cx.update(shutdown);
        assert!(!endpoint_file.exists());
    }
}
