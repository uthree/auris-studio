//! Multi-candidate AI Workshop powered by the `auris-agent` director chat and parallel
//! embedded CLI subagents.
//!
//! Architecture (B-1):
//! - **Source chat (Director)**: reuses `auris_agent::workshop::Workshop` in external-composer
//!   mode (`Workshop::start_external_composers`) for lightweight conversational planning,
//!   multiple-choice questions, persistent threads, star ratings, and preference learning.
//! - **Parallel candidate subagents (2–3 by default)**: each director `Direction` spawns an
//!   isolated headless `Entity<AurisApp>` registered on `live_bridge` (`workshop-c<id>`) and a
//!   dedicated embedded CLI PTY session (`agy` / `claude` / `codex` / `opencode`) with
//!   `AURIS_LIVE_DEFAULT_WINDOW=workshop-c<id>`.
//! - **Candidate cards**: replace the legacy tool-usage log with each subagent's live embedded
//!   `TerminalView`, paired with a live compact mini-timeline and work-in-progress audition
//!   player (`preview_player::PlayerState`).

use std::cell::Cell;
use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::Arc;
use std::sync::atomic::AtomicBool;
use std::sync::mpsc;
use std::time::{Duration, Instant};

use atelier::{Button, ControlSize, IconName, TextInputEvent};
use auris_agent::workshop::{
    Command as WorkshopCommand, ExternalCandidate, Preview, Snapshot, Workshop,
};
use auris_i18n::{Key, Language};
use auris_session::prelude::*;
use auris_session::workshop::{Document, Feedback, ModelChoice, Store};
use auris_session::{AgentPreferences, ExternalAgentApp, ReasoningEffort, SongIdea, WorkshopDraft};
use gpui::{
    AnyElement, Bounds, Context, Entity, Hsla, IntoElement, MouseButton, MouseDownEvent, Pixels,
    Point, SharedString, Window, canvas, div, fill, point, prelude::*, px, size,
};

use super::cli_short_label;
use super::pty::{PtySession, TerminalPalette};
use super::view::TerminalView;
use crate::app::{AurisApp, Pane};
use crate::dock::Panel;
use crate::external_agent::{cli_effort_choices, is_cli_available};
use crate::settings_window::SettingsTab;
use crate::ui::context_menu::{ContextMenu, MenuCommand, MenuEntry};
use crate::ui::model_search::{ModelOption, cloud_notice, parse_model_list};
use crate::ui::preview_player::PlayerState;
use crate::ui::text_input::MirroredInput;

/// Maximum column width for the workshop transcript and composer.
const COLUMN_WIDTH: Pixels = px(1120.0);
/// Width of the collapsible workshop thread sidebar.
const SIDEBAR_WIDTH: Pixels = px(220.0);
/// Minimum interval between automatic background draft audition renders per candidate.
const DRAFT_RENDER_INTERVAL: Duration = Duration::from_secs(12);
/// Height of each track lane inside a candidate card's compact mini-timeline.
const CARD_LANE_HEIGHT: Pixels = px(14.0);
/// Maximum height of the mini-timeline inside one candidate card.
const CARD_TIMELINE_MAX_HEIGHT: Pixels = px(84.0);
/// Minimum timeline span shown on a candidate's mini-timeline (4 bars in 4/4).
const MIN_TIMELINE_TICKS: i64 = TICKS_PER_QUARTER * 16;
/// Fixed reasoning effort for the AI Workshop director so planning stays responsive while the
/// user's effort setting governs only composer CLIs.
const WORKSHOP_DIRECTOR_EFFORT: ReasoningEffort = ReasoningEffort::Medium;

/// Strips trailing ellipsis characters from menu/action labels used as window titles.
fn title_of(label: &str) -> String {
    label.trim_end_matches(['…', '.']).to_owned()
}

/// Computes the explicit transcript column width so GPUI/Taffy measures wrapped text accurately
/// inside a vertical scroll viewport without shrinking or overlapping sibling blocks.
fn transcript_width(body: Pixels, inset: Pixels) -> Pixels {
    (body - inset * 2.0).max(px(0.0)).min(COLUMN_WIDTH)
}

/// Look up API credentials only through a locally discovered route.
fn matching_api_model<'a>(
    models: &'a [ModelOption],
    choice: &ModelChoice,
) -> Option<&'a ModelOption> {
    models.iter().find(|m| {
        m.name == choice.model
            && m.connection.as_ref().is_some_and(|route| {
                route.backend == "rig"
                    && (choice.provider.is_empty() || choice.provider == route.provider)
            })
    })
}

/// Picks a live fallback model when the remembered model is no longer served by its provider.
fn fallback_model(models: &[ModelOption], prefs: &AgentPreferences) -> Option<usize> {
    if prefs.model.trim().is_empty()
        || models.is_empty()
        || models.iter().any(|model| model.matches(prefs))
    {
        return None;
    }
    models
        .iter()
        .position(|model| {
            model
                .connection
                .as_ref()
                .is_some_and(|route| route.matches(prefs))
        })
        .or(Some(0))
}

/// One live candidate subagent owned by the desktop AI Workshop.
pub(crate) struct LiveCandidateRunner {
    /// Target ID registered on `live_bridge` (e.g. `workshop-c1`).
    target_id: String,
    /// Dedicated headless project owner edited over `auris-live`.
    app: Entity<AurisApp>,
    /// Embedded PTY terminal rendering this subagent's live CLI session.
    terminal: Option<Entity<TerminalView>>,
    /// Which CLI agent was spawned for this candidate.
    cli: ExternalAgentApp,
    /// Candidate artifact directory (`.../candidates/<id>`).
    folder: PathBuf,
    /// Creative direction metadata used when finalizing `SongCandidate`.
    title: String,
    description: String,
    /// Whether the embedded terminal panel inside the candidate card is visible.
    terminal_expanded: bool,
    /// Whether the embedded terminal uses the taller height preset.
    terminal_tall: bool,
    /// Last `Session::revision()` submitted to background draft audition rendering.
    last_rendered_revision: u64,
    /// Timestamp of the last draft render start (throttled to avoid saturating CPU).
    last_render_started: Option<Instant>,
    /// Whether a background draft render or finalization job is currently in flight.
    rendering: bool,
    /// Set once finalization has been triggered after the CLI process exits.
    finalized: bool,
    /// Nonfatal spawn error shown inside the candidate card.
    spawn_error: Option<String>,
    /// Cancellation flag shared with background render/finalization jobs.
    cancel: Arc<AtomicBool>,
}

/// Per-candidate audition playback state kept across live and completed rounds.
#[derive(Default)]
struct CandidateAudition {
    player: PlayerState,
    prepared: Option<Arc<AudioBuffer>>,
    prepared_rate: f64,
    prepared_revision: u64,
    scrubber_bounds: Rc<Cell<Option<Bounds<Pixels>>>>,
}

/// Desktop AI Workshop state stored inside `AgentTerminalState` (one per project tab).
pub(crate) struct WorkshopViewState {
    /// Whether this project tab is currently showing the full-window AI Workshop view.
    pub(crate) active: bool,
    /// Whether the thread sidebar is open.
    sidebar_open: bool,
    /// Active director provider/model preferences (synchronized with `settings.agent`).
    pub(crate) preferences: AgentPreferences,
    /// Whether `preferences` has been initialized from `settings.agent`.
    preferences_loaded: bool,
    /// Models discovered across all installed/configured providers for the dropdown picker.
    pub(crate) models: Vec<ModelOption>,
    /// Composer CLI remembered for the open conversation.
    terminal_composer: Option<ExternalAgentApp>,
    /// In-flight background model discovery channel.
    model_receiver: Option<mpsc::Receiver<Result<String, String>>>,
    /// Latest nonfatal model discovery error shown in the composer.
    pub(super) model_error: Option<String>,
    /// Background workshop director owner (external-composer mode).
    runtime: Option<Workshop>,
    /// Latest durable snapshot from `runtime`.
    snapshot: Option<Snapshot>,
    /// Startup error if the workshop store could not be opened.
    startup_error: Option<String>,
    /// Simplified source-chat text input (Atelier `TextInput` with full IME support).
    chat_input: Option<MirroredInput>,
    /// Mirrored draft text for the source chat input.
    pub(crate) chat_draft: String,
    /// Active multiple-choice selections keyed by `(thread_id, message_index, picked_indices)`.
    choice_picks: Option<(String, usize, Vec<usize>)>,
    /// Currently running or recently run CLI subagent runners, keyed by candidate ID.
    runners: BTreeMap<u64, LiveCandidateRunner>,
    /// Candidate IDs already launched in this thread so we never spawn duplicates.
    launched_ids: BTreeSet<u64>,
    /// Per-candidate audition playback state, keyed by candidate ID.
    auditions: BTreeMap<u64, CandidateAudition>,
    /// Candidate ID currently playing audio (only one plays at a time for clean A/B comparison).
    playing_candidate: Option<u64>,
    /// Scroll handle for the conversation & candidate stream.
    scroll: gpui::ScrollHandle,
    /// Whether the workshop director was planning on the previous poll tick.
    was_planning: bool,
    /// Whether any workshop candidate subagent was generating on the previous poll tick.
    was_generating_candidates: bool,
}

impl Default for WorkshopViewState {
    fn default() -> Self {
        Self {
            active: false,
            sidebar_open: false,
            preferences: AgentPreferences::default(),
            preferences_loaded: false,
            models: Vec::new(),
            terminal_composer: None,
            model_receiver: None,
            model_error: None,
            runtime: None,
            snapshot: None,
            startup_error: None,
            chat_input: None,
            chat_draft: String::new(),
            choice_picks: None,
            runners: BTreeMap::new(),
            launched_ids: BTreeSet::new(),
            auditions: BTreeMap::new(),
            playing_candidate: None,
            scroll: gpui::ScrollHandle::new(),
            was_planning: false,
            was_generating_candidates: false,
        }
    }
}

impl WorkshopViewState {
    /// Returns whether the workshop director is planning or any candidate subagent is running.
    fn busy(&self) -> bool {
        self.snapshot.as_ref().is_some_and(|s| s.planning)
            || self.runners.values().any(|r| !r.finalized)
    }

    fn restore_models(&mut self, doc: &Document, defaults: &AgentPreferences) {
        self.preferences = defaults.clone();
        if let Some(choice) = &doc.director_model {
            self.preferences.backend.clone_from(&choice.backend);
            self.preferences.model.clone_from(&choice.model);
            if matches!(choice.backend.as_str(), "" | "rig") {
                // Reuse only locally configured routes. Older logs have no API dialect.
                if let Some(model) = matching_api_model(&self.models, choice) {
                    model.apply_to(&mut self.preferences);
                } else if !choice.provider.is_empty() && choice.provider != defaults.provider {
                    self.preferences.provider.clone_from(&choice.provider);
                    self.preferences.url.clear();
                    self.preferences.api_key_env.clear();
                }
            }
        }
        self.terminal_composer = doc.composer_model.as_ref().and_then(|choice| {
            ExternalAgentApp::subagent_apps()
                .find(|cli| cli.cli_path_key() == Some(choice.backend.as_str()))
        });
    }

    /// Returns whether any embedded candidate terminal inside the workshop currently holds focus.
    pub(crate) fn is_candidate_terminal_focused(&self, window: &Window, cx: &gpui::App) -> bool {
        self.active
            && self.runners.values().any(|runner| {
                runner
                    .terminal
                    .as_ref()
                    .is_some_and(|view| view.read(cx).is_focused(window))
            })
    }

    /// Returns whether the workshop's source-chat input currently holds focus.
    pub(crate) fn is_chat_input_focused(&self, window: &Window) -> bool {
        self.active
            && self
                .chat_input
                .as_ref()
                .is_some_and(|input| input.is_focused(window))
    }

    /// Stops all live candidate runners and unregisters their `live_bridge` targets.
    fn clear_runners(&mut self, cx: &mut gpui::App) {
        for (_, runner) in std::mem::take(&mut self.runners) {
            runner
                .cancel
                .store(true, std::sync::atomic::Ordering::Release);
            crate::live_bridge::unregister_workshop_target(&runner.target_id, cx);
        }
        self.launched_ids.clear();
    }

    /// Stops every candidate audition player.
    fn stop_all_auditions(&mut self) {
        for audition in self.auditions.values_mut() {
            audition.player.stop();
        }
        self.playing_candidate = None;
    }
}

/// Formats `seconds` as `mm:ss` (clamped at zero).
pub(crate) fn format_clock(seconds: f64) -> String {
    let total = seconds.max(0.0).floor() as u64;
    format!("{:02}:{:02}", total / 60, total % 60)
}

/// Computes the total tick span displayed by a candidate's compact mini-timeline.
pub(crate) fn workshop_timeline_end_ticks(project: &Project) -> Ticks {
    let raw = project.end_tick().0.max(MIN_TIMELINE_TICKS);
    let sig = project.signatures.signature_at(Ticks::ZERO);
    let bar_len = sig.ticks_per_bar().0.max(TICKS_PER_QUARTER);
    let bars = (raw + bar_len - 1) / bar_len;
    Ticks(bars.max(4) * bar_len)
}

/// Maps a window-space X coordinate inside `bounds` to a playback time in `0..=duration_seconds`.
pub(crate) fn seconds_for_x(x: Pixels, bounds: Bounds<Pixels>, duration_seconds: f64) -> f64 {
    let width = f32::from(bounds.size.width);
    if width <= 1.0 || duration_seconds <= 0.0 {
        return 0.0;
    }
    let ratio = ((f32::from(x) - f32::from(bounds.origin.x)) / width).clamp(0.0, 1.0);
    f64::from(ratio) * duration_seconds
}

/// Builds the starter prompt handed to one parallel CLI subagent in the AI Workshop.
fn build_candidate_cli_prompt(candidate: &ExternalCandidate, target_id: &str) -> String {
    format!(
        "You are an independent music-composition subagent working on ONE candidate inside Auris Studio's AI Workshop.\n\
         Your isolated live project target is `{target_id}` (pinned via AURIS_LIVE_DEFAULT_WINDOW, so every `auris-live` MCP tool automatically edits ONLY your candidate project; you may also pass `window: \"{target_id}\"` explicitly if a tool accepts a window argument).\n\
         Do NOT call `live_launch` or `live_project`; Auris Workshop saves and renders your candidate automatically.\n\
         \n\
         Candidate: {title}\n\
         Summary: {summary}\n\
         \n\
         Assignment:\n\
         {assignment}\n\
         \n\
         Workflow (FreeHand):\n\
         1. Inspect the project (`inspect_project`) and available instruments/voices (`search_instruments` / `list_voices`).\n\
         2. Compose freely: set tempo/key/sections/harmony, create tracks, write clips and notes, shape dynamics and mix.\n\
         3. Use `listen` or `lint_project` to check your work and refine until the arrangement sounds cohesive and complete.\n\
         4. When finished, summarize what you created in 2-3 concise sentences and exit cleanly.",
        title = candidate.title,
        summary = candidate.description,
        assignment = candidate.assignment,
    )
}

/// One clip rendered inside a candidate card's mini-timeline.
struct CardMiniClip {
    start: i64,
    end: i64,
    notes: Vec<(i64, i64, u8)>,
}

/// Lightweight note-lane snapshot rendered inside one candidate card.
struct CardMiniLane {
    color: Hsla,
    clips: Vec<CardMiniClip>,
}

fn collect_card_mini_lanes(project: &Project, theme: &crate::theme::Theme) -> Vec<CardMiniLane> {
    let mut lanes = Vec::new();
    for track in &project.tracks {
        if matches!(track.kind, TrackKind::Bus) {
            continue;
        }
        let color = theme.track_color(track.color.0);
        let mut clips = Vec::new();
        match &track.kind {
            TrackKind::Instrument(_) | TrackKind::Drum(_) | TrackKind::Singer(_) => {
                if let Some(note_clips) = track.kind.note_clips() {
                    for clip in note_clips {
                        let start = clip.start.0;
                        let end = clip.sounding_end().0.max(start + TICKS_PER_QUARTER / 4);
                        let notes = clip
                            .notes
                            .iter()
                            .map(|note| {
                                (
                                    start + note.start.0,
                                    start + note.start.0 + note.length.0.max(1),
                                    note.pitch,
                                )
                            })
                            .collect();
                        clips.push(CardMiniClip { start, end, notes });
                    }
                }
            }
            TrackKind::Audio(audio) => {
                for clip in &audio.clips {
                    let start = clip.start.0;
                    let end = (start + project.audio_clip_sounding_ticks(clip).0)
                        .max(start + TICKS_PER_QUARTER);
                    clips.push(CardMiniClip {
                        start,
                        end,
                        notes: Vec::new(),
                    });
                }
            }
            TrackKind::Bus => {}
        }
        if !clips.is_empty() {
            lanes.push(CardMiniLane { color, clips });
        }
    }
    lanes
}

impl AurisApp {
    /// Returns director preferences for AI Workshop planning/conversation with reasoning effort
    /// fixed to [`WORKSHOP_DIRECTOR_EFFORT`] so composer-effort changes never slow down the
    /// director.
    fn workshop_director_preferences(&self) -> AgentPreferences {
        let mut prefs = self.agent_terminal.workshop.preferences.clone();
        prefs.effort = WORKSHOP_DIRECTOR_EFFORT;
        prefs
    }

    /// Ensures the workshop director runtime, preferences, model discovery, and chat input entity
    /// are initialized.
    fn ensure_workshop_initialized(&mut self, cx: &mut Context<Self>) {
        if !self.agent_terminal.workshop.preferences_loaded {
            self.agent_terminal.workshop.preferences = self.settings.agent.clone();
            self.agent_terminal.workshop.preferences_loaded = true;
            if !cfg!(test) {
                self.agent_terminal.workshop.model_receiver = Some(
                    auris_agent::discover_models_background(self.settings.agent.clone()),
                );
            }
        }
        if self.agent_terminal.workshop.chat_input.is_none() {
            let input = MirroredInput::new(cx, |this, event, text, cx| {
                this.agent_terminal.workshop.chat_draft = text;
                if matches!(event, TextInputEvent::Submit) {
                    this.workshop_submit_chat(cx);
                }
                cx.notify();
            });
            self.agent_terminal.workshop.chat_input = Some(input);
        }
        if self.agent_terminal.workshop.runtime.is_none()
            && self.agent_terminal.workshop.startup_error.is_none()
            && !cfg!(test)
        {
            match Workshop::start_external_composers(Store::library(), self.settings.clone()) {
                Ok(runtime) => self.agent_terminal.workshop.runtime = Some(runtime),
                Err(error) => self.agent_terminal.workshop.startup_error = Some(error),
            }
        }
    }

    /// Selects a discovered director model (and its provider route) from the workshop dropdown and
    /// persists the choice into application settings.
    pub(crate) fn choose_cli_workshop_model(&mut self, index: usize, cx: &mut Context<Self>) {
        if self.agent_terminal.workshop.busy() {
            return;
        }
        let Some(model) = self.agent_terminal.workshop.models.get(index).cloned() else {
            return;
        };
        if model.connection.is_some() {
            let prefs = &self.agent_terminal.workshop.preferences;
            let endpoint = auris_session::AgentEndpoint {
                provider: prefs.provider.clone(),
                url: prefs.url.clone(),
                api_key_env: prefs.api_key_env.clone(),
            };
            self.agent_terminal
                .workshop
                .preferences
                .discovery_endpoint
                .get_or_insert(endpoint);
        }
        model.apply_to(&mut self.agent_terminal.workshop.preferences);
        let chosen = self.agent_terminal.workshop.preferences.clone();
        if let Some(runtime) = &self.agent_terminal.workshop.runtime {
            runtime.send(WorkshopCommand::DirectorModel(ModelChoice {
                backend: chosen.backend.clone(),
                provider: chosen.provider.clone(),
                model: chosen.model.clone(),
            }));
        }
        self.settings.agent.backend = chosen.backend;
        self.settings.agent.provider = chosen.provider;
        self.settings.agent.url = chosen.url;
        self.settings.agent.api_key_env = chosen.api_key_env;
        self.settings.agent.discovery_endpoint = chosen.discovery_endpoint;
        self.settings.agent.model = chosen.model;
        self.settings.agent.thinking = chosen.thinking;
        self.settings.agent.fast_mode = chosen.fast_mode;
        // Keep the user's composer CLI effort untouched when switching the director model.
        self.agent_terminal.workshop.preferences.effort = self.settings.agent.effort;
        if let Err(error) = self.save_settings() {
            self.agent_terminal.workshop.model_error =
                Some(crate::i18n::error_text(&error, self.language()));
        } else {
            self.agent_terminal.workshop.model_error = None;
        }
        cx.notify();
    }

    /// Re-scans available providers and models for the AI Workshop director dropdown.
    pub(crate) fn refresh_cli_workshop_models(&mut self, cx: &mut Context<Self>) {
        if self.agent_terminal.workshop.busy() {
            return;
        }
        if !self.agent_terminal.workshop.preferences.is_configured() {
            self.agent_terminal.workshop.preferences = self.settings.agent.clone();
        }
        self.agent_terminal.workshop.model_receiver =
            Some(auris_agent::discover_models_background(
                self.agent_terminal.workshop.preferences.clone(),
            ));
        self.agent_terminal.workshop.model_error = None;
        cx.notify();
    }

    fn workshop_model_menu(&mut self, at: Point<Pixels>) {
        let mut menu = ContextMenu::new(at, self.t(Key::AgentModelLabel));
        let prefs = self.agent_terminal.workshop.preferences.clone();
        let models = self.agent_terminal.workshop.models.clone();
        for (index, model) in models.iter().enumerate() {
            menu = menu.toggle(
                model.picker_label(&prefs),
                MenuCommand::WorkshopModel(index),
                model.matches(&prefs),
            );
        }
        if !models.is_empty() {
            menu = menu.separator();
        }
        menu = menu.item(
            self.t(Key::WorkshopRefreshModels),
            MenuCommand::WorkshopRefreshModels,
        );
        self.open_menu(menu);
    }

    fn workshop_subagent_cli_menu(&mut self, at: Point<Pixels>, is_ja: bool) {
        let title = if is_ja {
            "サブエージェント CLI"
        } else {
            "Subagent CLI"
        };
        let paths = self.settings.agent.cli_paths();
        let selected = self.selected_workshop_cli();
        let mut menu = ContextMenu::new(at, title);
        for cli in ExternalAgentApp::subagent_apps() {
            let available = is_cli_available(cli, &paths);
            let label = if available {
                cli.display_name().to_string()
            } else if is_ja {
                format!("{}（未検出）", cli.display_name())
            } else {
                format!("{} (not found)", cli.display_name())
            };
            menu = menu.toggle(
                label,
                MenuCommand::WorkshopSubagentCli(cli),
                cli == selected,
            );
        }
        self.open_menu(menu);
    }

    /// Opens the multi-candidate AI Workshop view for this project tab.
    pub(crate) fn open_cli_workshop(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.project_chooser = None;
        self.agent_terminal.workshop.active = true;
        if !self.agent_terminal.workshop.busy() {
            if self.agent_terminal.workshop.snapshot.is_none() {
                self.agent_terminal.workshop.preferences = self.settings.agent.clone();
            }
            self.agent_terminal.workshop.preferences_loaded = true;
            if self.agent_terminal.workshop.models.is_empty()
                && self.agent_terminal.workshop.model_receiver.is_none()
                && !cfg!(test)
            {
                self.agent_terminal.workshop.model_receiver = Some(
                    auris_agent::discover_models_background(self.settings.agent.clone()),
                );
            }
        }
        self.ensure_workshop_initialized(cx);
        if let Some(input) = &self.agent_terminal.workshop.chat_input {
            window.focus(input.focus_handle());
        }
        cx.notify();
    }

    /// Leaves the AI Workshop view into the full DAW editor without discarding the current project.
    pub(crate) fn open_workshop_in_editor(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.agent_terminal.workshop.stop_all_auditions();
        self.session.stop_output_preview();
        self.agent_terminal.workshop.active = false;
        self.show_panel(Panel::Agent);
        self.focus_pane(Pane::Arrangement, window);
        cx.notify();
    }

    /// Returns from the AI Workshop to the start screen.
    pub(crate) fn leave_cli_workshop_to_start(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.agent_terminal.workshop.stop_all_auditions();
        self.session.stop_output_preview();
        self.agent_terminal.workshop.active = false;
        if self.session.is_dirty() || self.session.path().is_some() {
            self.show_editor_start(window, cx);
        } else {
            self.show_project_chooser(window, cx);
        }
    }

    /// Polls the workshop director snapshot, spawns pending parallel CLI subagents, refreshes
    /// work-in-progress audition audio, and finalizes exited subagent candidates.
    pub(crate) fn poll_cli_workshop(&mut self, cx: &mut Context<Self>) {
        if !self.agent_terminal.workshop.active {
            return;
        }
        // 0. Drain background provider/model discovery results.
        if let Some(answer) = self
            .agent_terminal
            .workshop
            .model_receiver
            .as_ref()
            .and_then(|rx| rx.try_recv().ok())
        {
            self.agent_terminal.workshop.model_receiver = None;
            if self.menu.as_ref().is_some_and(|menu| {
                menu.entries.iter().any(|entry| {
                    matches!(
                        entry,
                        MenuEntry::Item(item)
                            if matches!(
                                item.command,
                                MenuCommand::WorkshopModel(_) | MenuCommand::WorkshopRefreshModels
                            )
                    )
                })
            }) {
                self.menu = None;
            }
            match answer.and_then(|text| parse_model_list(&text)) {
                Ok(models) => {
                    if !self.agent_terminal.workshop.busy()
                        && self
                            .agent_terminal
                            .workshop
                            .snapshot
                            .as_ref()
                            .is_none_or(|s| s.document.director_model.is_none())
                        && let Some(index) =
                            fallback_model(&models, &self.agent_terminal.workshop.preferences)
                    {
                        models[index].apply_to(&mut self.agent_terminal.workshop.preferences);
                    }
                    let state = &mut self.agent_terminal.workshop;
                    if let Some(choice) = state
                        .snapshot
                        .as_ref()
                        .and_then(|s| s.document.director_model.as_ref())
                        && matches!(choice.backend.as_str(), "" | "rig")
                        && state.preferences.model == choice.model
                        && state.preferences.backend == choice.backend
                        && let Some(model) = matching_api_model(&models, choice)
                    {
                        model.apply_to(&mut state.preferences);
                    }
                    state.models = models;
                    self.agent_terminal.workshop.model_error = None;
                }
                Err(error) => {
                    self.agent_terminal.workshop.model_error = Some(error);
                }
            }
            cx.notify();
        }

        // 1. Drain latest director snapshot.
        let mut switched_thread = false;
        let latest = self
            .agent_terminal
            .workshop
            .runtime
            .as_ref()
            .and_then(Workshop::poll);
        if let Some(snapshot) = latest {
            switched_thread = self
                .agent_terminal
                .workshop
                .snapshot
                .as_ref()
                .is_some_and(|prev| prev.document.thread_id != snapshot.document.thread_id);
            if switched_thread {
                self.agent_terminal.workshop.stop_all_auditions();
                self.session.stop_output_preview();
                self.agent_terminal.workshop.clear_runners(cx);
                self.agent_terminal.workshop.choice_picks = None;
                self.agent_terminal.workshop.was_planning = false;
                self.agent_terminal.workshop.was_generating_candidates = false;
            }
            if switched_thread || self.agent_terminal.workshop.snapshot.is_none() {
                self.agent_terminal
                    .workshop
                    .restore_models(&snapshot.document, &self.settings.agent);
                self.agent_terminal.workshop.model_error = None;
            }
            self.agent_terminal.workshop.snapshot = Some(snapshot);
        }

        // 2. Spawn embedded CLI subagents for any newly delegated external candidates.
        let pending_to_spawn: Vec<ExternalCandidate> = self
            .agent_terminal
            .workshop
            .snapshot
            .as_ref()
            .map(|snap| {
                snap.external_pending
                    .values()
                    .filter(|cand| !self.agent_terminal.workshop.launched_ids.contains(&cand.id))
                    .cloned()
                    .collect()
            })
            .unwrap_or_default();

        for candidate in pending_to_spawn {
            self.agent_terminal
                .workshop
                .launched_ids
                .insert(candidate.id);
            self.spawn_workshop_candidate_runner(candidate, cx);
        }

        // 3. Synchronize playing state with live audio preview.
        if let Some(playing_id) = self.agent_terminal.workshop.playing_candidate
            && self
                .agent_terminal
                .workshop
                .auditions
                .get(&playing_id)
                .is_some_and(|audition| !audition.player.active())
        {
            self.agent_terminal.workshop.playing_candidate = None;
        }

        // 4. Refresh background draft auditions & detect completed/exited CLI subagents.
        let runner_ids: Vec<u64> = self
            .agent_terminal
            .workshop
            .runners
            .keys()
            .copied()
            .collect();
        for id in runner_ids {
            self.poll_single_candidate_runner(id, cx);
        }

        // 5. Emit a desktop notification when planning or candidate generation finishes while
        // the window is unfocused.
        let planning = self
            .agent_terminal
            .workshop
            .snapshot
            .as_ref()
            .is_some_and(|snap| snap.planning);
        let generating = self
            .agent_terminal
            .workshop
            .runners
            .values()
            .any(|runner| !runner.finalized || runner.rendering)
            || self
                .agent_terminal
                .workshop
                .snapshot
                .as_ref()
                .is_some_and(|snap| !snap.external_pending.is_empty());
        let was_planning = self.agent_terminal.workshop.was_planning;
        let was_generating = self.agent_terminal.workshop.was_generating_candidates;
        self.agent_terminal.workshop.was_planning = planning;
        self.agent_terminal.workshop.was_generating_candidates = generating;

        if !switched_thread {
            if was_generating && !generating {
                let title = self.t(Key::NotifyWorkshopDoneTitle).to_owned();
                let body = self.t(Key::NotifyWorkshopDoneBody).to_owned();
                self.notify_background_task(title, body, cx);
            } else if was_planning && !planning && !generating {
                let title = self.t(Key::NotifyWorkshopDoneTitle).to_owned();
                let body = self.t(Key::NotifyWorkshopReplyBody).to_owned();
                self.notify_background_task(title, body, cx);
            }
        }
    }

    fn spawn_workshop_candidate_runner(
        &mut self,
        candidate: ExternalCandidate,
        cx: &mut Context<Self>,
    ) {
        let id = candidate.id;
        let target_id = format!("workshop-c{id}");
        let cli = self.resolve_workshop_cli();
        if self.agent_terminal.workshop.terminal_composer.is_none() {
            self.choose_workshop_composer(cli);
        }

        // Create an isolated headless project owner for this candidate.
        let candidate_app = cx.new(AurisApp::new_workshop_candidate);
        if let Some(parent) = &candidate.parent
            && parent.is_file()
        {
            let parent_path = parent.clone();
            candidate_app.update(cx, |app, _| {
                if let Err(error) = app.session.open(&parent_path) {
                    log::warn!(
                        "Could not load parent candidate {}: {error}",
                        parent_path.display()
                    );
                }
            });
        }
        crate::live_bridge::register_workshop_target(
            target_id.clone(),
            candidate_app.downgrade(),
            cx,
        );

        let (terminal, spawn_error) = if cfg!(test) {
            (None, None)
        } else {
            match self.spawn_candidate_cli_terminal(&candidate, &target_id, cli, cx) {
                Ok(view) => (Some(view), None),
                Err(error) => (None, Some(error)),
            }
        };

        let mut runner = LiveCandidateRunner {
            target_id,
            app: candidate_app,
            terminal,
            cli,
            folder: candidate.folder.clone(),
            title: candidate.title.clone(),
            description: candidate.description.clone(),
            terminal_expanded: true,
            terminal_tall: false,
            last_rendered_revision: 0,
            last_render_started: None,
            rendering: false,
            finalized: false,
            spawn_error: spawn_error.clone(),
            cancel: Arc::new(AtomicBool::new(false)),
        };

        if let Some(error) = spawn_error {
            runner.finalized = true;
            if let Some(runtime) = &self.agent_terminal.workshop.runtime {
                runtime.send(WorkshopCommand::ExternalCandidateFailed { id, error });
            }
        }
        self.agent_terminal.workshop.runners.insert(id, runner);
        cx.notify();
    }

    pub(crate) fn choose_workshop_composer(&mut self, cli: ExternalAgentApp) {
        self.agent_terminal.workshop.terminal_composer = Some(cli);
        if let Some(runtime) = &self.agent_terminal.workshop.runtime {
            runtime.send(WorkshopCommand::ComposerModel(ModelChoice {
                backend: cli.cli_path_key().unwrap_or_default().into(),
                ..Default::default()
            }));
        }
    }

    fn selected_workshop_cli(&self) -> ExternalAgentApp {
        self.agent_terminal
            .workshop
            .terminal_composer
            .unwrap_or(self.agent_terminal.selected_cli)
    }

    fn resolve_workshop_cli(&self) -> ExternalAgentApp {
        if let Some(cli) = self.agent_terminal.workshop.terminal_composer {
            return cli;
        }
        let paths = self.settings.agent.cli_paths();
        if is_cli_available(self.agent_terminal.selected_cli, &paths) {
            self.agent_terminal.selected_cli
        } else {
            ExternalAgentApp::subagent_apps()
                .find(|&cli| is_cli_available(cli, &paths))
                .unwrap_or(self.agent_terminal.selected_cli)
        }
    }

    fn spawn_candidate_cli_terminal(
        &self,
        candidate: &ExternalCandidate,
        target_id: &str,
        cli: ExternalAgentApp,
        cx: &mut Context<Self>,
    ) -> Result<Entity<TerminalView>, String> {
        // Use the single shared Auris live workspace directory rather than a brand-new folder per
        // candidate: every candidate edits its own in-memory project via `AURIS_LIVE_DEFAULT_WINDOW`,
        // so creating throwaway directories only triggers unnecessary workspace-trust checks.
        let workspace_dir = auris_session::config_dir().join("live-workspace");
        std::fs::create_dir_all(&workspace_dir)
            .map_err(|error| format!("Could not prepare live workspace: {error}"))?;

        let prompt = build_candidate_cli_prompt(candidate, target_id);
        let plan = self.prepare_workshop_subagent_launch(cli, &workspace_dir, target_id, prompt)?;

        let session = Arc::new(PtySession::spawn_with_env(
            &plan.program,
            &plan.args,
            &workspace_dir,
            78,
            18,
            TerminalPalette::default(),
            &[("AURIS_LIVE_DEFAULT_WINDOW", target_id)],
        )?);
        let theme = self.theme.clone();
        Ok(cx.new(|cx| TerminalView::new(session, &theme, cx)))
    }

    fn poll_single_candidate_runner(&mut self, id: u64, cx: &mut Context<Self>) {
        let Some(runner) = self.agent_terminal.workshop.runners.get(&id) else {
            return;
        };
        if runner.rendering || runner.finalized {
            return;
        }
        let exited = runner
            .terminal
            .as_ref()
            .is_some_and(|view| view.read(cx).session().is_exited());
        let (revision, has_playable_notes) = runner.app.read_with(cx, |app, _| {
            let playable = app.project().tracks.iter().any(|t| {
                t.kind
                    .note_clips()
                    .is_some_and(|clips| clips.iter().any(|c| !c.notes.is_empty()))
            });
            (app.session.revision(), playable)
        });

        if exited {
            self.finalize_candidate_runner(id, cx);
            return;
        }

        let due = runner
            .last_render_started
            .is_none_or(|t| t.elapsed() >= DRAFT_RENDER_INTERVAL);
        if has_playable_notes && revision != runner.last_rendered_revision && due {
            self.trigger_candidate_draft_render(id, revision, cx);
        }
    }

    fn trigger_candidate_draft_render(&mut self, id: u64, revision: u64, cx: &mut Context<Self>) {
        let Some(runner) = self.agent_terminal.workshop.runners.get_mut(&id) else {
            return;
        };
        runner.rendering = true;
        runner.last_rendered_revision = revision;
        runner.last_render_started = Some(Instant::now());
        let cancel = Arc::clone(&runner.cancel);
        let candidate_app = runner.app.clone();

        let (mut job, sections, tracks) = candidate_app.update(cx, |app, _| {
            (
                app.session.render_job_at(Some(22_050.0)),
                app.session.audition_sections(),
                app.session.audition_tracks(),
            )
        });

        cx.spawn(async move |this, cx| {
            let rendered = cx
                .background_executor()
                .spawn(async move {
                    let mut progress = RenderProgress::default().cancelled_by(&cancel);
                    job.render_audition(22_050.0, false, &mut progress)
                        .map_err(|e| e.to_string())
                })
                .await;
            let _ = this.update(cx, |this, cx| {
                if let Some(runner) = this.agent_terminal.workshop.runners.get_mut(&id) {
                    runner.rendering = false;
                }
                if let Ok((audio, loop_start)) = rendered
                    && audio.peak() > 1e-8
                {
                    let timeline = Arc::new(
                        auris_session::AuditionTimeline::from_audio(&audio, sections)
                            .with_tracks(tracks)
                            .with_loop_start(loop_start),
                    );
                    let preview = Preview {
                        revision,
                        audio: Arc::new(audio),
                        timeline,
                    };
                    if let Some(runtime) = &this.agent_terminal.workshop.runtime {
                        runtime.send(WorkshopCommand::ExternalCandidatePreview { id, preview });
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// Saves the candidate's live project to its workshop folder, renders its final audition, and
    /// marks the candidate complete on the director.
    pub(crate) fn finalize_candidate_runner(&mut self, id: u64, cx: &mut Context<Self>) {
        let Some(runner) = self.agent_terminal.workshop.runners.get_mut(&id) else {
            return;
        };
        if runner.finalized || runner.rendering {
            return;
        }
        runner.rendering = true;
        runner.finalized = true;
        let folder = runner.folder.clone();
        let idea = SongIdea {
            title: runner.title.clone(),
            description: runner.description.clone(),
            tempo: 120.0,
            key: "C major".to_string(),
            density: 0.5,
            lead: "piano".to_string(),
        };
        let cancel = Arc::clone(&runner.cancel);
        let candidate_app = runner.app.clone();

        // Save the candidate's document on the foreground thread, then render its final audition
        // off the UI thread so playback and typing never hitch.
        let saved_doc = candidate_app.update(cx, |app, _| -> Result<PathBuf, String> {
            std::fs::create_dir_all(&folder).map_err(|e| e.to_string())?;
            app.session
                .save_as_replacing(&folder.join("song.auris"))
                .map_err(|e| e.to_string())?;
            Ok(folder.join("song/song.auris"))
        });

        let doc_path = match saved_doc {
            Ok(path) => path,
            Err(error) => {
                if let Some(runner) = self.agent_terminal.workshop.runners.get_mut(&id) {
                    runner.rendering = false;
                }
                if let Some(runtime) = &self.agent_terminal.workshop.runtime {
                    runtime.send(WorkshopCommand::ExternalCandidateFailed { id, error });
                }
                cx.notify();
                return;
            }
        };

        cx.spawn(async move |this, cx| {
            let outcome = cx
                .background_executor()
                .spawn(async move {
                    let mut session = Session::new(auris_session::SessionOptions::headless())
                        .map_err(|e| e.to_string())?;
                    session.open(&doc_path).map_err(|e| e.to_string())?;
                    session.finish_workshop_candidate(&folder, idea, &cancel)
                })
                .await;
            let _ = this.update(cx, |this, cx| {
                if let Some(runner) = this.agent_terminal.workshop.runners.get_mut(&id) {
                    runner.rendering = false;
                }
                if let Some(runtime) = &this.agent_terminal.workshop.runtime {
                    match outcome {
                        Ok(song) => {
                            runtime.send(WorkshopCommand::ExternalCandidateComplete {
                                id,
                                candidate: Arc::new(song),
                            });
                        }
                        Err(error) => {
                            runtime.send(WorkshopCommand::ExternalCandidateFailed { id, error });
                        }
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// Submits the source-chat draft to the director model, letting the director decide how many
    /// candidate directions to propose.
    pub(crate) fn workshop_submit_chat(&mut self, cx: &mut Context<Self>) {
        let text = self.agent_terminal.workshop.chat_draft.trim().to_owned();
        if text.is_empty() {
            return;
        }
        self.ensure_workshop_initialized(cx);
        let prefs = self.workshop_director_preferences();
        if !prefs.is_configured() {
            self.agent_terminal.workshop.model_error = Some(
                if self.language() == Language::Japanese {
                    "ディレクターのモデルが未選択です。下のドロップダウンからモデルを選ぶか、設定画面でプロバイダーを設定してください。".to_string()
                } else {
                    "No director model selected. Choose a model from the dropdown below or configure a provider in Settings.".to_string()
                },
            );
            cx.notify();
            return;
        }
        if let Some(runtime) = &self.agent_terminal.workshop.runtime {
            let mut prefs = prefs;
            prefs.max_tool_calls = prefs.max_tool_calls.or(Some(500));
            runtime.send(WorkshopCommand::Send(text, Box::new(prefs), Vec::new()));
            self.agent_terminal.workshop.chat_draft.clear();
            self.agent_terminal.workshop.model_error = None;
        }
        cx.notify();
    }

    /// Toggles audition playback for candidate `id` (stopping any other playing candidate).
    fn workshop_toggle_audition(&mut self, id: u64, cx: &mut Context<Self>) {
        // If already playing this candidate, pause/resume in place.
        if self.agent_terminal.workshop.playing_candidate == Some(id)
            && let Some(audition) = self.agent_terminal.workshop.auditions.get(&id)
            && audition.player.toggle_pause()
        {
            cx.notify();
            return;
        }

        // Stop any other playing candidate.
        if self.agent_terminal.workshop.playing_candidate != Some(id) {
            self.agent_terminal.workshop.stop_all_auditions();
            self.session.stop_output_preview();
        }

        // Locate the latest audio buffer (completed candidate preferred, otherwise draft preview).
        let source: Option<(Arc<AudioBuffer>, Option<f64>, u64)> = self
            .agent_terminal
            .workshop
            .snapshot
            .as_ref()
            .and_then(|snap| {
                if let Some(song) = snap.candidates.get(&id) {
                    Some((
                        Arc::clone(&song.audio),
                        song.timeline.loop_start_seconds,
                        u64::MAX,
                    ))
                } else {
                    snap.previews.get(&id).map(|preview| {
                        (
                            Arc::clone(&preview.audio),
                            preview.timeline.loop_start_seconds,
                            preview.revision,
                        )
                    })
                }
            });
        let Some((audio, loop_start, rev)) = source else {
            return;
        };
        if !self.acquire_audio(cx) {
            return;
        }
        let target_rate = self.session.sample_rate();
        let audition = self
            .agent_terminal
            .workshop
            .auditions
            .entry(id)
            .or_default();
        let needs_prepare = audition.prepared.is_none()
            || (audition.prepared_rate - target_rate).abs() > 1.0
            || audition.prepared_revision != rev;
        if needs_prepare {
            match auris_session::prepare_looping_output_preview(&audio, target_rate, loop_start) {
                Ok(buf) => {
                    audition.prepared = Some(buf);
                    audition.prepared_rate = target_rate;
                    audition.prepared_revision = rev;
                }
                Err(error) => {
                    self.set_failed_status(crate::i18n::error_text(&error, self.language()));
                    cx.notify();
                    return;
                }
            }
        }
        let Some(prepared) = audition.prepared.clone() else {
            return;
        };
        let duration = prepared.duration_seconds();
        let mut options = audition.player.options(duration);
        options.loop_start_seconds = loop_start;
        match self.session.play_output_preview_with(prepared, options) {
            Ok(status) => {
                audition.player.start(status);
                self.agent_terminal.workshop.playing_candidate = Some(id);
            }
            Err(error) => {
                self.set_failed_status(crate::i18n::error_text(&error, self.language()));
            }
        }
        cx.notify();
    }

    /// Seeks candidate `id`'s audition player to `seconds`.
    fn workshop_seek_audition(&mut self, id: u64, seconds: f64, cx: &mut Context<Self>) {
        let audition = self
            .agent_terminal
            .workshop
            .auditions
            .entry(id)
            .or_default();
        audition.player.seek(seconds.max(0.0));
        cx.notify();
    }

    /// Stops one running candidate subagent (or all when `id` is `None`).
    fn workshop_stop_candidate(&mut self, id: Option<u64>, cx: &mut Context<Self>) {
        if let Some(target) = id {
            if let Some(runner) = self.agent_terminal.workshop.runners.remove(&target) {
                runner
                    .cancel
                    .store(true, std::sync::atomic::Ordering::Release);
                crate::live_bridge::unregister_workshop_target(&runner.target_id, cx);
            }
        } else {
            self.agent_terminal.workshop.clear_runners(cx);
        }
        if let Some(runtime) = &self.agent_terminal.workshop.runtime {
            runtime.send(WorkshopCommand::Stop(id));
        }
        cx.notify();
    }

    /// Adopts candidate `id` into the main editor session and transitions to the full DAW editor.
    pub(crate) fn workshop_adopt_candidate(
        &mut self,
        id: u64,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.agent_terminal.workshop.stop_all_auditions();
        self.session.stop_output_preview();

        // 1. Prefer a finalized `SongCandidate` from the director snapshot.
        let completed = self
            .agent_terminal
            .workshop
            .snapshot
            .as_ref()
            .and_then(|snap| snap.candidates.get(&id).cloned());
        let adopt_result = if let Some(song) = completed {
            self.session.adopt_song_candidate(&song)
        } else if let Some(runner) = self.agent_terminal.workshop.runners.get(&id) {
            // 2. Otherwise save the live candidate's current work-in-progress score and adopt it.
            let folder = runner.folder.clone();
            let save_res = runner.app.update(cx, |app, _| {
                let _ = std::fs::create_dir_all(&folder);
                app.session.save_as_replacing(&folder.join("song.auris"))
            });
            match save_res {
                Ok(_) => WorkshopDraft::load(&folder.join("song/song.auris"))
                    .and_then(|draft| self.session.adopt_workshop_draft(draft)),
                Err(error) => Err(error),
            }
        } else {
            return;
        };

        match adopt_result {
            Ok(()) => {
                self.resync_selection();
                self.reset_view();
                self.agent_terminal.workshop.active = false;
                self.show_panel(Panel::Agent);
                self.focus_pane(Pane::Arrangement, window);
            }
            Err(error) => {
                self.set_failed_status(crate::i18n::error_text(&error, self.language()));
            }
        }
        cx.notify();
    }

    /// Records a 1..=5 star rating for candidate `id` on the workshop director.
    fn workshop_rate_candidate(&mut self, id: u64, rating: u8, cx: &mut Context<Self>) {
        let Some(thread_id) = self
            .agent_terminal
            .workshop
            .snapshot
            .as_ref()
            .map(|s| s.document.thread_id.clone())
        else {
            return;
        };
        let comment = self
            .agent_terminal
            .workshop
            .snapshot
            .as_ref()
            .and_then(|s| {
                s.document
                    .rounds
                    .iter()
                    .flat_map(|r| &r.candidates)
                    .find(|c| c.id == id)
                    .and_then(|c| c.feedback.as_ref())
                    .map(|f| f.comment.clone())
            })
            .unwrap_or_default();
        if let Some(runtime) = &self.agent_terminal.workshop.runtime {
            runtime.send(WorkshopCommand::Feedback(
                thread_id,
                id,
                Feedback { rating, comment },
            ));
        }
        cx.notify();
    }

    /// Tells the director to continue iterating from completed candidate `id`.
    fn workshop_select_to_continue(&mut self, id: u64, cx: &mut Context<Self>) {
        let prefs = self.agent_terminal.workshop.preferences.clone();
        if !prefs.is_configured() {
            return;
        }
        let message = if self.language() == Language::Japanese {
            "この候補をベースにさらに詰めていきたいです。次に試すと良さそうな方向性を提案してください。".to_string()
        } else {
            "I'd like to continue developing this candidate. Suggest concrete next steps."
                .to_string()
        };
        if let Some(runtime) = &self.agent_terminal.workshop.runtime {
            runtime.send(WorkshopCommand::Select(id, Box::new(prefs), message));
        }
        cx.notify();
    }

    /// Renders the full-window B-1 AI Workshop view (simplified director chat + parallel CLI
    /// subagent candidate cards with live terminals, mini-timelines, and audition players).
    pub(crate) fn render_cli_workshop(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        self.ensure_workshop_initialized(cx);
        self.reconcile_focus(window, cx);

        // Keep every live candidate terminal synchronized with the active Auris theme.
        let theme_snapshot = self.theme.clone();
        for runner in self.agent_terminal.workshop.runners.values() {
            if let Some(view) = &runner.terminal {
                view.update(cx, |v, _| v.sync_theme(&theme_snapshot));
            }
        }

        let theme = self.theme.clone();
        let spacing = theme.atelier.spacing;
        let is_ja = self.language() == Language::Japanese;
        let project_tabs = self.render_project_tabs(window, cx);
        let prompt = self.render_prompt(window, cx);
        let menu = self
            .render_context_menu(window, cx)
            .map(IntoElement::into_any_element);

        let body_width = Some(self.agent_terminal.workshop.scroll.bounds().size.width)
            .filter(|w| *w > px(0.0))
            .unwrap_or_else(|| {
                let sidebar_w = if self.agent_terminal.workshop.sidebar_open {
                    SIDEBAR_WIDTH
                } else {
                    px(0.0)
                };
                (window.viewport_size().width - sidebar_w).max(px(320.0))
            });
        let column = transcript_width(body_width, spacing.xxl);

        let titlebar = self.render_workshop_titlebar(window, is_ja, cx);
        let sidebar = self
            .agent_terminal
            .workshop
            .sidebar_open
            .then(|| self.render_workshop_sidebar(is_ja, cx));
        let stream = self.render_workshop_stream(column, is_ja, cx);
        let composer = self.render_workshop_composer(window, column, is_ja, cx);

        div()
            .id("cli-workshop-root")
            .debug_selector(|| "cli-workshop-root".to_owned())
            .relative()
            .size_full()
            .flex()
            .flex_col()
            .bg(theme.surface)
            .text_color(theme.text)
            .font(theme.font.clone())
            .text_sm()
            .track_focus(&self.focus)
            .key_context(self.window_context())
            .on_key_down(cx.listener(|this, event: &gpui::KeyDownEvent, window, cx| {
                if this.menu_key(event, window, cx) {
                    cx.stop_propagation();
                    cx.notify();
                }
            }))
            .on_action(
                cx.listener(|this, _: &crate::actions::OpenSettings, _, cx| {
                    this.open_settings(cx);
                    cx.notify();
                }),
            )
            .on_action(cx.listener(|this, _: &crate::actions::Quit, window, cx| {
                this.quit_asking(window, cx)
            }))
            .on_action(
                cx.listener(|this, _: &crate::actions::NextProjectTab, _, cx| {
                    this.cycle_project_tab(true, cx)
                }),
            )
            .on_action(
                cx.listener(|this, _: &crate::actions::PreviousProjectTab, _, cx| {
                    this.cycle_project_tab(false, cx)
                }),
            )
            .on_action(
                cx.listener(|this, _: &crate::actions::CloseProjectTab, _, cx| {
                    this.close_project_tab(cx)
                }),
            )
            .child(titlebar)
            .children(project_tabs)
            .child(
                div()
                    .flex_1()
                    .min_h_0()
                    .w_full()
                    .flex()
                    .children(sidebar)
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .min_h_0()
                            .flex()
                            .flex_col()
                            .child(stream)
                            .child(composer),
                    ),
            )
            .children(menu)
            .children(prompt)
            .children(crate::titlebar::resize_handles(window))
            .into_any_element()
    }

    fn render_workshop_titlebar(
        &self,
        window: &Window,
        is_ja: bool,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let theme = &self.theme;
        let back_label = if is_ja { "スタート" } else { "Start" };
        let threads_label = if is_ja { "履歴" } else { "Threads" };
        let open_editor_label = if is_ja { "エディター" } else { "Editor" };
        let sidebar_open = self.agent_terminal.workshop.sidebar_open;

        let back_btn = Button::new("workshop-back", back_label)
            .ghost()
            .size(ControlSize::Small)
            .icon(IconName::ChevronLeft)
            .on_click(cx.listener(|this, _, window, cx| {
                this.leave_cli_workshop_to_start(window, cx);
            }));
        let threads_btn = Button::new("workshop-threads-toggle", threads_label)
            .ghost()
            .size(ControlSize::Small)
            .selected(sidebar_open)
            .on_click(cx.listener(|this, _, _, cx| {
                this.agent_terminal.workshop.sidebar_open =
                    !this.agent_terminal.workshop.sidebar_open;
                cx.notify();
            }));
        let editor_btn = Button::new("workshop-open-editor", open_editor_label)
            .ghost()
            .size(ControlSize::Small)
            .on_click(cx.listener(|this, _, window, cx| {
                this.open_workshop_in_editor(window, cx);
            }));

        crate::titlebar::bar(
            window,
            theme,
            crate::titlebar::Parts::new(
                "song-workshop-title",
                title_of(self.t(Key::WorkshopTitle)),
            )
            .leading(
                div()
                    .flex()
                    .items_center()
                    .gap(px(4.0))
                    .child(
                        div()
                            .debug_selector(|| "song-back".to_owned())
                            .child(back_btn),
                    )
                    .child(threads_btn),
            )
            .trailing(
                div()
                    .pr(px(6.0))
                    .debug_selector(|| "workshop-open-editor".to_owned())
                    .child(editor_btn),
            ),
            crate::titlebar::controls(
                window,
                theme,
                cx.listener(|this, _, window, cx| this.close_project_window(window, cx)),
            ),
        )
    }

    fn render_workshop_sidebar(
        &self,
        is_ja: bool,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let theme = &self.theme;
        let active_id = self
            .agent_terminal
            .workshop
            .snapshot
            .as_ref()
            .map(|s| s.document.thread_id.clone());
        let threads: Vec<_> = self
            .agent_terminal
            .workshop
            .snapshot
            .as_ref()
            .map(|s| s.threads.iter().filter(|t| !t.archived).cloned().collect())
            .unwrap_or_default();

        let new_label = if is_ja { "新しい曲" } else { "New Song" };
        let mut list = div()
            .id("workshop-thread-list")
            .flex_1()
            .min_h_0()
            .w_full()
            .overflow_y_scroll()
            .flex()
            .flex_col()
            .gap(px(2.0));
        for (idx, thread) in threads.into_iter().enumerate() {
            let selected = active_id.as_deref() == Some(thread.id.as_str());
            let thread_id = thread.id.clone();
            let title = if thread.title.trim().is_empty() {
                if is_ja {
                    "無題の曲".to_string()
                } else {
                    "Untitled Song".to_string()
                }
            } else {
                thread.title
            };
            list = list.child(
                div()
                    .id(("workshop-thread", idx))
                    .w_full()
                    .min_w_0()
                    .flex_shrink_0()
                    .flex()
                    .items_center()
                    .px(px(8.0))
                    .py(px(6.0))
                    .rounded(px(5.0))
                    .bg(if selected {
                        theme.accent_soft
                    } else {
                        gpui::transparent_black()
                    })
                    .text_size(px(12.0))
                    .text_color(if selected {
                        theme.accent_text
                    } else {
                        theme.text_muted
                    })
                    .cursor_pointer()
                    .hover(|s| s.bg(theme.surface_hover))
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(move |this, _, _, cx| {
                            if let Some(runtime) = &this.agent_terminal.workshop.runtime {
                                runtime.send(WorkshopCommand::OpenThread(thread_id.clone()));
                            }
                            cx.stop_propagation();
                            cx.notify();
                        }),
                    )
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .h(px(18.0))
                            .child(crate::ui::picker_label::bounded_picker_label(title)),
                    ),
            );
        }

        div()
            .id("workshop-sidebar")
            .w(SIDEBAR_WIDTH)
            .flex_shrink_0()
            .h_full()
            .p(px(10.0))
            .bg(theme.surface_raised)
            .border_r_1()
            .border_color(theme.border_subtle)
            .flex()
            .flex_col()
            .gap(px(10.0))
            .child(
                div().w_full().flex_shrink_0().child(
                    Button::new("workshop-new-thread", new_label)
                        .primary()
                        .icon(IconName::Plus)
                        .on_click(cx.listener(|this, _, _, cx| {
                            if let Some(runtime) = &this.agent_terminal.workshop.runtime {
                                runtime.send(WorkshopCommand::NewThread);
                            }
                            cx.notify();
                        })),
                ),
            )
            .child(list)
    }

    fn render_workshop_stream(
        &self,
        column: Pixels,
        is_ja: bool,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let theme = &self.theme;
        let spacing = theme.atelier.spacing;
        let shape = theme.atelier.shape;
        let snapshot = self.agent_terminal.workshop.snapshot.as_ref();
        let startup_error = self.agent_terminal.workshop.startup_error.clone();
        let runtime_error = snapshot.and_then(|s| s.error.clone());
        let planning = snapshot.is_some_and(|s| s.planning);
        let thread_id = snapshot
            .map(|s| s.document.thread_id.clone())
            .unwrap_or_default();

        let mut transcript = div()
            .debug_selector(|| "song-workshop-transcript".into())
            .w(column)
            .mx_auto()
            .py(spacing.lg)
            .flex()
            .flex_col()
            .gap(spacing.xl);

        if let Some(err) = startup_error.or(runtime_error) {
            transcript = transcript.child(
                div()
                    .w_full()
                    .min_w_0()
                    .flex_shrink_0()
                    .p(spacing.md)
                    .rounded(shape.radius_md)
                    .bg(theme.surface_raised)
                    .border_1()
                    .border_color(theme.danger)
                    .text_size(theme.atelier.typography.size_sm)
                    .text_color(theme.danger)
                    .child(err),
            );
        }

        let has_messages = snapshot.is_some_and(|s| !s.document.messages.is_empty());
        let has_rounds = snapshot.is_some_and(|s| !s.document.rounds.is_empty());

        if !has_messages && !has_rounds {
            let cli_name = cli_short_label(self.selected_workshop_cli());
            let heading = if is_ja {
                "複数の候補曲を聴き比べながら作る AI ワークショップ"
            } else {
                "AI Workshop — Compose & Compare Parallel Candidates"
            };
            let body = if is_ja {
                format!(
                    "下のチャットで作りたい曲のイメージを相談すると、ディレクターがリクエストに応じた方向性を起案し、{cli_name} CLI サブエージェントが並列で候補曲を作曲します。各候補カードではライブターミナル表示と途中経過プレイヤー＆ミニタイムラインで聴き比べ、気に入った案をエディターへ採用できます。"
                )
            } else {
                format!(
                    "Describe your song below. The director plans creative directions tailored to your request and spawns parallel {cli_name} CLI subagents. Watch each candidate's live terminal, audition work-in-progress mixes and mini-timelines side by side, then adopt your favorite into the DAW editor."
                )
            };
            transcript = transcript.child(
                div()
                    .id("workshop-welcome-card")
                    .debug_selector(|| "workshop-welcome-card".to_owned())
                    .w_full()
                    .min_w_0()
                    .flex_shrink_0()
                    .mt(spacing.lg)
                    .p(spacing.lg)
                    .rounded(shape.radius_lg)
                    .bg(theme.surface_raised)
                    .border_1()
                    .border_color(theme.border_subtle)
                    .flex()
                    .flex_col()
                    .gap(spacing.sm)
                    .child(
                        div()
                            .flex_shrink_0()
                            .text_size(theme.atelier.typography.size_lg)
                            .font_weight(theme.atelier.typography.heading_weight)
                            .text_color(theme.text)
                            .child(heading),
                    )
                    .child(
                        div()
                            .flex_shrink_0()
                            .text_size(theme.atelier.typography.size_md)
                            .text_color(theme.text_muted)
                            .child(body),
                    ),
            );
        } else if let Some(snap) = snapshot {
            let msg_count = snap.document.messages.len();
            for (msg_idx, msg) in snap.document.messages.iter().enumerate() {
                let is_last = msg_idx + 1 == msg_count;
                let entry = crate::ui::agent_messages::workshop_message(
                    ("song-workshop-message", msg_idx),
                    msg.user,
                    msg.text.clone(),
                );
                let message_block = if msg.user {
                    div()
                        .debug_selector(move || format!("workshop-message-row-{msg_idx}"))
                        .w_full()
                        .min_w_0()
                        .flex_shrink_0()
                        .child(entry)
                } else {
                    div()
                        .debug_selector(move || format!("workshop-message-row-{msg_idx}"))
                        .w_full()
                        .min_w_0()
                        .flex_shrink_0()
                        .px(spacing.lg)
                        .py(spacing.md)
                        .rounded(shape.radius_lg)
                        .bg(theme.surface_raised)
                        .border_1()
                        .border_color(theme.border_subtle)
                        .child(entry)
                };
                transcript = transcript.child(message_block);

                if !msg.user
                    && is_last
                    && !planning
                    && let Some(card) = &msg.choices
                {
                    transcript = transcript.child(
                        div()
                            .w_full()
                            .min_w_0()
                            .flex_shrink_0()
                            .px(spacing.lg)
                            .py(spacing.md)
                            .rounded(shape.radius_lg)
                            .bg(theme.surface_raised)
                            .border_1()
                            .border_color(theme.border_subtle)
                            .child(
                                self.render_workshop_choices(&thread_id, msg_idx, card, is_ja, cx),
                            ),
                    );
                }

                // Render any candidate rounds attached right after this message.
                for (round_idx, round) in snap
                    .document
                    .rounds
                    .iter()
                    .enumerate()
                    .filter(|(_, r)| r.after_message == msg_idx + 1)
                {
                    transcript = transcript
                        .child(self.render_workshop_round(snap, round_idx, round, is_ja, cx));
                }
            }

            // Catch any rounds whose `after_message` sits at 0 or past `messages.len()`.
            for (round_idx, round) in snap
                .document
                .rounds
                .iter()
                .enumerate()
                .filter(|(_, r)| r.after_message == 0 || r.after_message > msg_count)
            {
                transcript =
                    transcript.child(self.render_workshop_round(snap, round_idx, round, is_ja, cx));
            }
        }

        if planning {
            let label = if is_ja {
                "ディレクターが方向性を考えています…"
            } else {
                "Director is planning candidate directions…"
            };
            transcript = transcript.child(
                div()
                    .w_full()
                    .min_w_0()
                    .flex_shrink_0()
                    .px(spacing.lg)
                    .py(spacing.md)
                    .rounded(shape.radius_lg)
                    .bg(theme.surface_raised)
                    .border_1()
                    .border_color(theme.border_subtle)
                    .text_size(theme.atelier.typography.size_sm)
                    .text_color(theme.text_muted)
                    .child(label),
            );
        }

        div()
            .id("workshop-stream")
            .debug_selector(|| "workshop-stream".to_owned())
            .flex_1()
            .min_h_0()
            .w_full()
            .overflow_y_scroll()
            .track_scroll(&self.agent_terminal.workshop.scroll)
            .child(
                div().w_full().px(spacing.xxl).child(
                    atelier::SelectionScope::new("song-workshop-selection")
                        .scroll(&self.agent_terminal.workshop.scroll)
                        .child(transcript),
                ),
            )
    }

    fn render_workshop_choices(
        &self,
        thread_id: &str,
        msg_idx: usize,
        card: &auris_session::choices::ChoiceCard,
        is_ja: bool,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let theme = &self.theme;
        let picked: Vec<usize> = self
            .agent_terminal
            .workshop
            .choice_picks
            .as_ref()
            .filter(|(t, idx, _)| t == thread_id && *idx == msg_idx)
            .map(|(_, _, p)| p.clone())
            .unwrap_or_default();
        let multiple = card.multiple;

        let mut options_row = div().flex().flex_wrap().gap(px(6.0));
        for (opt_idx, opt) in card.options.iter().enumerate() {
            let active = picked.contains(&opt_idx);
            let tid = thread_id.to_owned();
            options_row = options_row.child(
                div()
                    .id(("workshop-choice", opt_idx))
                    .px(px(9.0))
                    .py(px(4.0))
                    .rounded(px(5.0))
                    .border_1()
                    .border_color(if active {
                        theme.accent
                    } else {
                        theme.border_subtle
                    })
                    .bg(if active {
                        theme.accent_soft
                    } else {
                        theme.surface
                    })
                    .text_size(px(11.5))
                    .text_color(if active {
                        theme.accent_text
                    } else {
                        theme.text
                    })
                    .cursor_pointer()
                    .hover(|s| s.bg(theme.surface_hover))
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(move |this, _, _, cx| {
                            if !multiple {
                                if let Some(runtime) = &this.agent_terminal.workshop.runtime {
                                    runtime.send(WorkshopCommand::AnswerChoice(
                                        tid.clone(),
                                        msg_idx,
                                        vec![opt_idx],
                                        Box::new(this.workshop_director_preferences()),
                                    ));
                                }
                                this.agent_terminal.workshop.choice_picks = None;
                            } else {
                                let entry = this
                                    .agent_terminal
                                    .workshop
                                    .choice_picks
                                    .get_or_insert_with(|| (tid.clone(), msg_idx, Vec::new()));
                                if entry.0 != tid || entry.1 != msg_idx {
                                    *entry = (tid.clone(), msg_idx, Vec::new());
                                }
                                if let Some(pos) = entry.2.iter().position(|&v| v == opt_idx) {
                                    entry.2.remove(pos);
                                } else {
                                    entry.2.push(opt_idx);
                                }
                            }
                            cx.stop_propagation();
                            cx.notify();
                        }),
                    )
                    .child(opt.label.clone()),
            );
        }

        let mut box_el = div()
            .pt(px(4.0))
            .flex()
            .flex_col()
            .gap(px(6.0))
            .child(
                div()
                    .text_size(px(11.5))
                    .text_color(theme.text_muted)
                    .child(card.question.clone()),
            )
            .child(options_row);

        if multiple && !picked.is_empty() {
            let tid = thread_id.to_owned();
            let chosen = picked.clone();
            let submit_label = if is_ja {
                "選んだ方向で進める"
            } else {
                "Send Selected"
            };
            box_el = box_el.child(
                div().flex().child(
                    div()
                        .id("workshop-choice-submit")
                        .px(px(10.0))
                        .py(px(4.0))
                        .rounded(px(5.0))
                        .bg(theme.accent)
                        .text_color(theme.text_on_accent)
                        .text_size(px(11.5))
                        .cursor_pointer()
                        .on_mouse_down(
                            MouseButton::Left,
                            cx.listener(move |this, _, _, cx| {
                                if let Some(runtime) = &this.agent_terminal.workshop.runtime {
                                    runtime.send(WorkshopCommand::AnswerChoice(
                                        tid.clone(),
                                        msg_idx,
                                        chosen.clone(),
                                        Box::new(this.workshop_director_preferences()),
                                    ));
                                }
                                this.agent_terminal.workshop.choice_picks = None;
                                cx.stop_propagation();
                                cx.notify();
                            }),
                        )
                        .child(submit_label),
                ),
            );
        }
        box_el
    }

    fn render_workshop_round(
        &self,
        snapshot: &Snapshot,
        round_idx: usize,
        round: &auris_session::workshop::Round,
        is_ja: bool,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let spacing = self.theme.atelier.spacing;
        let mut grid = div()
            .id(("song-candidates", round_idx))
            .debug_selector(move || format!("song-candidates-{round_idx}"))
            .w_full()
            .min_w_0()
            .flex_shrink_0()
            .overflow_x_scroll()
            .flex()
            .items_start()
            .gap(spacing.md);
        for candidate in &round.candidates {
            grid = grid.child(self.render_workshop_candidate_card(snapshot, candidate, is_ja, cx));
        }
        grid
    }

    fn render_workshop_candidate_card(
        &self,
        snapshot: &Snapshot,
        candidate: &auris_session::workshop::Candidate,
        is_ja: bool,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let theme = self.theme.clone();
        let id = candidate.id;
        let runner = self.agent_terminal.workshop.runners.get(&id);
        let running = snapshot.progress.contains_key(&id) || runner.is_some_and(|r| !r.finalized);
        let ready = candidate.ready || snapshot.candidates.contains_key(&id);
        let error = candidate
            .error
            .clone()
            .or_else(|| runner.and_then(|r| r.spawn_error.clone()));

        let elapsed_secs = candidate.production.seconds
            + snapshot
                .running_since
                .get(&id)
                .map_or(0.0, |started| started.elapsed().as_secs_f64());
        let badge_text = if ready {
            if is_ja {
                "完了".to_string()
            } else {
                "Ready".to_string()
            }
        } else if running {
            let cli_tag = runner.map(|r| cli_short_label(r.cli)).unwrap_or("CLI");
            if is_ja {
                format!("{cli_tag} 制作中 {}", format_clock(elapsed_secs))
            } else {
                format!("{cli_tag} Composing {}", format_clock(elapsed_secs))
            }
        } else if error.is_some() {
            if is_ja {
                "停止/エラー".to_string()
            } else {
                "Stopped".to_string()
            }
        } else if is_ja {
            "待機中".to_string()
        } else {
            "Pending".to_string()
        };
        let badge_color = if ready {
            theme.accent
        } else if running {
            theme.warning
        } else if error.is_some() {
            theme.danger
        } else {
            theme.text_faint
        };

        // Audition audio & timeline (completed or work-in-progress preview).
        let completed_song = snapshot.candidates.get(&id);
        let draft_preview = snapshot.previews.get(&id);
        let audio_duration = completed_song
            .map(|s| s.timeline.duration_seconds)
            .or_else(|| draft_preview.map(|p| p.timeline.duration_seconds))
            .unwrap_or(0.0);
        let has_audio = audio_duration > 0.0;
        let is_playing = self.agent_terminal.workshop.playing_candidate == Some(id)
            && self
                .agent_terminal
                .workshop
                .auditions
                .get(&id)
                .is_some_and(|a| a.player.playing());
        let display = self
            .agent_terminal
            .workshop
            .auditions
            .get(&id)
            .map(|a| a.player.display(audio_duration, Some(audio_duration)));
        let (elapsed_str, total_str, frac) = match display {
            Some(d) => {
                let frac = d.fraction().clamp(0.0, 1.0);
                (d.elapsed, d.total, frac)
            }
            None => (format_clock(0.0), format_clock(audio_duration), 0.0),
        };
        let scrubber_bounds = self
            .agent_terminal
            .workshop
            .auditions
            .get(&id)
            .map(|a| Rc::clone(&a.scrubber_bounds))
            .unwrap_or_else(|| Rc::new(Cell::new(None)));
        let scrubber_for_click = Rc::clone(&scrubber_bounds);

        // Live mini-timeline lanes from the candidate's live `Session` (if running) or completed
        // `AuditionTimeline`.
        let live_mini = runner.map(|r| {
            r.app.read_with(cx, |app, _| {
                let project = app.project();
                let total_ticks = workshop_timeline_end_ticks(project);
                let lanes = collect_card_mini_lanes(project, &theme);
                (total_ticks, lanes)
            })
        });

        // Header row.
        let mut header_actions = div().flex().items_center().gap(px(4.0));
        if !running && !ready {
            header_actions = header_actions.child(
                div()
                    .id(("workshop-cand-retry", id as usize))
                    .debug_selector(move || format!("workshop-cand-retry-{id}"))
                    .px(px(6.0))
                    .py(px(2.0))
                    .rounded(px(4.0))
                    .border_1()
                    .border_color(theme.border_subtle)
                    .text_size(px(10.5))
                    .text_color(theme.text_muted)
                    .cursor_pointer()
                    .hover(|s| s.bg(theme.surface_hover).text_color(theme.text))
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(move |this, _, _, cx| {
                            this.agent_terminal.workshop.launched_ids.remove(&id);
                            if let Some(runner) = this.agent_terminal.workshop.runners.remove(&id) {
                                runner
                                    .cancel
                                    .store(true, std::sync::atomic::Ordering::Release);
                                crate::live_bridge::unregister_workshop_target(
                                    &runner.target_id,
                                    cx,
                                );
                            }
                            let prefs = this.workshop_director_preferences();
                            if let Some(runtime) = &this.agent_terminal.workshop.runtime {
                                runtime.send(WorkshopCommand::Retry(id, Box::new(prefs)));
                            }
                            cx.stop_propagation();
                            cx.notify();
                        }),
                    )
                    .child(if is_ja { "再試行" } else { "Retry" }),
            );
        }
        if running {
            header_actions = header_actions
                .child(
                    div()
                        .id(("workshop-cand-finish", id as usize))
                        .px(px(6.0))
                        .py(px(2.0))
                        .rounded(px(4.0))
                        .border_1()
                        .border_color(theme.border_subtle)
                        .text_size(px(10.5))
                        .text_color(theme.text_muted)
                        .cursor_pointer()
                        .hover(|s| s.bg(theme.surface_hover).text_color(theme.text))
                        .on_mouse_down(
                            MouseButton::Left,
                            cx.listener(move |this, _, _, cx| {
                                this.finalize_candidate_runner(id, cx);
                                cx.stop_propagation();
                            }),
                        )
                        .child(if is_ja { "確定" } else { "Finish" }),
                )
                .child(
                    div()
                        .id(("workshop-cand-stop", id as usize))
                        .px(px(6.0))
                        .py(px(2.0))
                        .rounded(px(4.0))
                        .border_1()
                        .border_color(theme.border_subtle)
                        .text_size(px(10.5))
                        .text_color(theme.danger)
                        .cursor_pointer()
                        .hover(|s| s.bg(theme.surface_hover))
                        .on_mouse_down(
                            MouseButton::Left,
                            cx.listener(move |this, _, _, cx| {
                                this.workshop_stop_candidate(Some(id), cx);
                                cx.stop_propagation();
                            }),
                        )
                        .child(if is_ja { "停止" } else { "Stop" }),
                );
        }

        let header = div()
            .w_full()
            .min_w_0()
            .flex_shrink_0()
            .flex()
            .items_start()
            .justify_between()
            .gap(px(6.0))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .gap(px(6.0))
                    .child(
                        div()
                            .min_w_0()
                            .text_size(theme.atelier.typography.size_md)
                            .font_weight(theme.atelier.typography.heading_weight)
                            .text_color(theme.text)
                            .child(atelier::SelectableText::new(
                                SharedString::from(format!("workshop-title-{id}")),
                                candidate.direction.title.clone(),
                            )),
                    )
                    .child(
                        div()
                            .flex_shrink_0()
                            .px(px(6.0))
                            .py(px(1.0))
                            .rounded_full()
                            .bg(badge_color.opacity(0.15))
                            .text_size(px(10.0))
                            .text_color(badge_color)
                            .whitespace_nowrap()
                            .child(badge_text),
                    ),
            )
            .child(header_actions);

        // Audition player bar inside the card.
        let player_bar = div()
            .id(("workshop-cand-player", id as usize))
            .w_full()
            .flex_shrink_0()
            .px(px(8.0))
            .py(px(6.0))
            .rounded(px(6.0))
            .bg(theme.surface_sunken)
            .border_1()
            .border_color(theme.border_subtle)
            .flex()
            .items_center()
            .gap(px(8.0))
            .child(
                div()
                    .id(("workshop-cand-play", id as usize))
                    .px(px(8.0))
                    .py(px(3.0))
                    .rounded(px(4.0))
                    .bg(if is_playing {
                        theme.accent
                    } else {
                        theme.surface_raised
                    })
                    .border_1()
                    .border_color(if is_playing {
                        theme.accent
                    } else {
                        theme.border_subtle
                    })
                    .text_size(px(11.0))
                    .text_color(if !has_audio {
                        theme.text_faint
                    } else if is_playing {
                        theme.text_on_accent
                    } else {
                        theme.text
                    })
                    .when(has_audio, |el| {
                        el.cursor_pointer().hover(|s| s.opacity(0.9)).on_mouse_down(
                            MouseButton::Left,
                            cx.listener(move |this, _, _, cx| {
                                this.workshop_toggle_audition(id, cx);
                                cx.stop_propagation();
                            }),
                        )
                    })
                    .child(if is_playing { "⏸" } else { "▶" }),
            )
            .child(
                div()
                    .id(("workshop-cand-scrub", id as usize))
                    .relative()
                    .flex_1()
                    .h(px(14.0))
                    .flex()
                    .items_center()
                    .when(has_audio, |el| {
                        el.cursor_pointer().on_mouse_down(
                            MouseButton::Left,
                            cx.listener(move |this, event: &MouseDownEvent, _, cx| {
                                if let Some(bounds) = scrubber_for_click.get() {
                                    let secs =
                                        seconds_for_x(event.position.x, bounds, audio_duration);
                                    this.workshop_seek_audition(id, secs, cx);
                                }
                                cx.stop_propagation();
                            }),
                        )
                    })
                    .child(
                        canvas(
                            |_, _, _| (),
                            move |bounds, _, _, _| {
                                scrubber_bounds.set(Some(bounds));
                            },
                        )
                        .absolute()
                        .inset_0(),
                    )
                    .child(
                        div()
                            .w_full()
                            .h(px(5.0))
                            .rounded_full()
                            .bg(theme.surface)
                            .overflow_hidden()
                            .child(div().h_full().w(gpui::relative(frac)).bg(theme.accent)),
                    ),
            )
            .child(
                div()
                    .text_size(px(10.5))
                    .text_color(theme.text_faint)
                    .whitespace_nowrap()
                    .child(if has_audio {
                        format!("{elapsed_str} / {total_str}")
                    } else if running {
                        if is_ja {
                            "試聴準備中…".to_string()
                        } else {
                            "Rendering draft…".to_string()
                        }
                    } else if is_ja {
                        "音声なし".to_string()
                    } else {
                        "No audio".to_string()
                    }),
            );

        // Compact live mini-timeline inside the card.
        let mini_timeline_el =
            live_mini
                .filter(|(_, lanes)| !lanes.is_empty())
                .map(|(total_ticks, lanes)| {
                    let row_count = lanes.len();
                    let height =
                        (CARD_LANE_HEIGHT * row_count as f32).min(CARD_TIMELINE_MAX_HEIGHT);
                    let grid_color = theme.border_subtle.opacity(0.45);
                    let playhead_frac = frac;
                    let accent = theme.accent;
                    div()
                        .w_full()
                        .h(height)
                        .rounded(px(5.0))
                        .bg(theme.surface_sunken)
                        .border_1()
                        .border_color(theme.border_subtle)
                        .overflow_hidden()
                        .child(
                            canvas(
                                |_, _, _| (),
                                move |bounds, _, window, _| {
                                    let total = total_ticks.0.max(1) as f32;
                                    let row_h =
                                        (bounds.size.height / row_count.max(1) as f32).max(px(6.0));
                                    let x_of = |tick: i64| -> Pixels {
                                        bounds.origin.x
                                            + bounds.size.width
                                                * (tick as f32 / total).clamp(0.0, 1.0)
                                    };
                                    for (row_idx, lane) in lanes.iter().enumerate() {
                                        let row_y = bounds.origin.y + row_h * row_idx as f32;
                                        window.paint_quad(fill(
                                            Bounds::new(
                                                point(bounds.origin.x, row_y + row_h - px(1.0)),
                                                size(bounds.size.width, px(1.0)),
                                            ),
                                            grid_color,
                                        ));
                                        let clip_fill = lane.color.opacity(0.28);
                                        let note_fill = lane.color.opacity(0.92);
                                        let (min_p, max_p) = lane
                                            .clips
                                            .iter()
                                            .flat_map(|c| c.notes.iter().map(|&(_, _, p)| p))
                                            .fold((127u8, 0u8), |(lo, hi), p| {
                                                (lo.min(p), hi.max(p))
                                            });
                                        let span = max_p.saturating_sub(min_p).max(12) as f32;
                                        for clip in &lane.clips {
                                            let x0 = x_of(clip.start);
                                            let x1 = x_of(clip.end);
                                            window.paint_quad(fill(
                                                Bounds::new(
                                                    point(x0, row_y + px(1.0)),
                                                    size(
                                                        (x1 - x0).max(px(2.0)),
                                                        (row_h - px(2.0)).max(px(2.0)),
                                                    ),
                                                ),
                                                clip_fill,
                                            ));
                                            for &(ns, ne, pitch) in &clip.notes {
                                                let nx0 = x_of(ns);
                                                let nx1 = x_of(ne);
                                                let norm =
                                                    (max_p.saturating_sub(pitch) as f32) / span;
                                                let ny = row_y
                                                    + px(1.5)
                                                    + (row_h - px(3.0)).max(px(2.0))
                                                        * norm.clamp(0.0, 0.85);
                                                window.paint_quad(fill(
                                                    Bounds::new(
                                                        point(nx0, ny),
                                                        size((nx1 - nx0).max(px(1.5)), px(1.5)),
                                                    ),
                                                    note_fill,
                                                ));
                                            }
                                        }
                                    }
                                    if has_audio && playhead_frac > 0.0 {
                                        let px_x =
                                            bounds.origin.x + bounds.size.width * playhead_frac;
                                        window.paint_quad(fill(
                                            Bounds::new(
                                                point(px_x, bounds.origin.y),
                                                size(px(1.5), bounds.size.height),
                                            ),
                                            accent,
                                        ));
                                    }
                                },
                            )
                            .size_full(),
                        )
                });

        // Embedded live CLI terminal replacing the legacy tool-usage log inside the card.
        let terminal_section = runner.and_then(|r| {
            let view = r.terminal.clone()?;
            let expanded = r.terminal_expanded;
            let tall = r.terminal_tall;
            let toggle_text = if expanded {
                if is_ja {
                    "ターミナルを畳む"
                } else {
                    "Hide Terminal"
                }
            } else if is_ja {
                "ターミナルを表示"
            } else {
                "Show Terminal"
            };
            let height_text = if tall {
                if is_ja { "縮小" } else { "Compact" }
            } else if is_ja {
                "拡大"
            } else {
                "Expand"
            };
            let term_height = if tall { px(380.0) } else { px(210.0) };
            Some(
                div()
                    .w_full()
                    .rounded(px(6.0))
                    .border_1()
                    .border_color(theme.border_subtle)
                    .overflow_hidden()
                    .flex()
                    .flex_col()
                    .child(
                        div()
                            .w_full()
                            .px(px(8.0))
                            .py(px(4.0))
                            .bg(theme.surface)
                            .border_b_1()
                            .border_color(theme.border_subtle)
                            .flex()
                            .items_center()
                            .justify_between()
                            .child(
                                div()
                                    .text_size(px(10.5))
                                    .text_color(theme.text_faint)
                                    .child(format!(
                                        "{} CLI ({})",
                                        cli_short_label(r.cli),
                                        r.target_id
                                    )),
                            )
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap(px(6.0))
                                    .when(expanded, |row| {
                                        row.child(
                                            div()
                                                .id(("workshop-term-height", id as usize))
                                                .text_size(px(10.5))
                                                .text_color(theme.text_muted)
                                                .cursor_pointer()
                                                .hover(|s| s.text_color(theme.text))
                                                .on_mouse_down(
                                                    MouseButton::Left,
                                                    cx.listener(move |this, _, _, cx| {
                                                        if let Some(r) = this
                                                            .agent_terminal
                                                            .workshop
                                                            .runners
                                                            .get_mut(&id)
                                                        {
                                                            r.terminal_tall = !r.terminal_tall;
                                                        }
                                                        cx.stop_propagation();
                                                        cx.notify();
                                                    }),
                                                )
                                                .child(height_text),
                                        )
                                    })
                                    .child(
                                        div()
                                            .id(("workshop-term-toggle", id as usize))
                                            .text_size(px(10.5))
                                            .text_color(theme.text_muted)
                                            .cursor_pointer()
                                            .hover(|s| s.text_color(theme.text))
                                            .on_mouse_down(
                                                MouseButton::Left,
                                                cx.listener(move |this, _, _, cx| {
                                                    if let Some(r) = this
                                                        .agent_terminal
                                                        .workshop
                                                        .runners
                                                        .get_mut(&id)
                                                    {
                                                        r.terminal_expanded = !r.terminal_expanded;
                                                    }
                                                    cx.stop_propagation();
                                                    cx.notify();
                                                }),
                                            )
                                            .child(toggle_text),
                                    ),
                            ),
                    )
                    .when(expanded, |box_el| {
                        box_el.child(div().w_full().h(term_height).child(view))
                    }),
            )
        });

        // Rating stars + Adopt / Continue buttons.
        let current_rating = candidate.feedback.as_ref().map_or(0, |f| f.rating);
        let mut stars = div().flex().items_center().gap(px(2.0));
        for star in 1u8..=5 {
            let filled = star <= current_rating;
            stars = stars.child(
                div()
                    .id((
                        SharedString::from(format!("workshop-star-{id}")),
                        star as usize,
                    ))
                    .px(px(2.0))
                    .text_size(px(13.0))
                    .text_color(if filled {
                        theme.warning
                    } else {
                        theme.text_faint
                    })
                    .cursor_pointer()
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(move |this, _, _, cx| {
                            this.workshop_rate_candidate(id, star, cx);
                            cx.stop_propagation();
                        }),
                    )
                    .child(if filled { "★" } else { "☆" }),
            );
        }

        let can_adopt = ready || runner.is_some();
        let adopt_label = if is_ja {
            "エディターで開く"
        } else {
            "Open in Editor"
        };
        let continue_label = if is_ja {
            "この案で続ける"
        } else {
            "Continue"
        };

        let footer = div()
            .w_full()
            .flex_shrink_0()
            .pt(px(2.0))
            .flex()
            .flex_wrap()
            .items_center()
            .justify_between()
            .gap(px(6.0))
            .child(stars)
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(5.0))
                    .when(
                        ready && self.agent_terminal.workshop.preferences.is_configured(),
                        |row| {
                            row.child(
                                div()
                                    .id(("workshop-continue", id as usize))
                                    .px(px(8.0))
                                    .py(px(3.0))
                                    .rounded(px(5.0))
                                    .border_1()
                                    .border_color(theme.border_subtle)
                                    .text_size(px(11.0))
                                    .text_color(theme.text_muted)
                                    .cursor_pointer()
                                    .hover(|s| s.bg(theme.surface_hover).text_color(theme.text))
                                    .on_mouse_down(
                                        MouseButton::Left,
                                        cx.listener(move |this, _, _, cx| {
                                            this.workshop_select_to_continue(id, cx);
                                            cx.stop_propagation();
                                        }),
                                    )
                                    .child(continue_label),
                            )
                        },
                    )
                    .child(
                        div()
                            .id(("workshop-adopt", id as usize))
                            .debug_selector(move || format!("workshop-adopt-{id}"))
                            .px(px(9.0))
                            .py(px(3.0))
                            .rounded(px(5.0))
                            .bg(if can_adopt {
                                theme.accent
                            } else {
                                theme.surface_sunken
                            })
                            .text_size(px(11.0))
                            .text_color(if can_adopt {
                                theme.text_on_accent
                            } else {
                                theme.text_faint
                            })
                            .when(can_adopt, |el| {
                                el.cursor_pointer().on_mouse_down(
                                    MouseButton::Left,
                                    cx.listener(move |this, _, window, cx| {
                                        this.workshop_adopt_candidate(id, window, cx);
                                        cx.stop_propagation();
                                    }),
                                )
                            })
                            .child(adopt_label),
                    ),
            );

        div()
            .id(("workshop-card", id as usize))
            .debug_selector(move || format!("workshop-card-{id}"))
            .flex_1()
            .min_w(px(300.0))
            .flex_shrink_0()
            .p(theme.atelier.spacing.md)
            .rounded(theme.atelier.shape.radius_lg)
            .bg(theme.surface_raised)
            .border_1()
            .border_color(if running {
                theme.accent.opacity(0.45)
            } else {
                theme.border_subtle
            })
            .flex()
            .flex_col()
            .gap(theme.atelier.spacing.sm)
            .child(header)
            .when(!candidate.direction.description.trim().is_empty(), |card| {
                card.child(
                    div()
                        .w_full()
                        .min_w_0()
                        .flex_shrink_0()
                        .text_size(theme.atelier.typography.size_sm)
                        .text_color(theme.text_muted)
                        .child(atelier::SelectableText::new(
                            SharedString::from(format!("workshop-concept-{id}")),
                            candidate.direction.description.clone(),
                        )),
                )
            })
            .child(player_bar)
            .children(mini_timeline_el.map(|el| el.flex_shrink_0()))
            .children(terminal_section.map(|el| el.flex_shrink_0()))
            .when_some(error, |card, err| {
                card.child(
                    div()
                        .w_full()
                        .min_w_0()
                        .flex_shrink_0()
                        .px(px(8.0))
                        .py(px(5.0))
                        .rounded(px(5.0))
                        .bg(theme.surface_sunken)
                        .text_size(px(11.0))
                        .text_color(theme.danger)
                        .child(err),
                )
            })
            .child(footer)
    }

    fn render_workshop_composer(
        &self,
        window: &Window,
        column: Pixels,
        is_ja: bool,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let theme = &self.theme;
        let spacing = theme.atelier.spacing;
        let prefs = &self.agent_terminal.workshop.preferences;
        let draft = self.agent_terminal.workshop.chat_draft.clone();
        let busy = self.agent_terminal.workshop.busy();
        let planning = self
            .agent_terminal
            .workshop
            .snapshot
            .as_ref()
            .is_some_and(|s| s.planning);
        let can_send = !draft.trim().is_empty() && !planning && prefs.is_configured();
        let fetching_models = self.agent_terminal.workshop.model_receiver.is_some();

        let model_label = self
            .agent_terminal
            .workshop
            .models
            .iter()
            .find(|m| m.matches(prefs))
            .map(|m| m.label())
            .unwrap_or_else(|| {
                if !prefs.model.is_empty() {
                    let conn = auris_agent::ModelConnection::from_preferences(prefs);
                    format!("{} ({})", prefs.model, conn.label())
                } else if fetching_models {
                    self.t(Key::AgentModelsFetching).to_string()
                } else {
                    self.t(Key::AgentChooseModel).to_string()
                }
            });

        let subagent_label = if is_ja {
            format!(
                "サブエージェント: {}",
                cli_short_label(self.selected_workshop_cli())
            )
        } else {
            format!(
                "Subagent: {}",
                cli_short_label(self.selected_workshop_cli())
            )
        };

        let input_el = self.agent_terminal.workshop.chat_input.as_ref().map(|mi| {
            let focused = mi.is_focused(window);
            let input = mi.sync(&draft, cx);
            let placeholder = if is_ja {
                "作りたい曲のイメージ・ジャンル・テンポ・雰囲気を入力…"
            } else {
                "Describe the song you want to compose (genre, mood, tempo, instruments)…"
            };
            atelier::TextField::new()
                .id("workshop-chat-input")
                .placeholder(placeholder)
                .empty(draft.is_empty())
                .focused(focused)
                .child(input)
        });

        let model_dropdown = div().min_w_0().max_w(px(360.0)).overflow_hidden().child(
            Button::new("workshop-model", model_label)
                .ghost()
                .size(ControlSize::Small)
                .icon_after(IconName::ChevronDown)
                .disabled(busy)
                .on_click(cx.listener(|this, event: &gpui::ClickEvent, _, cx| {
                    this.workshop_model_menu(event.position());
                    cx.notify();
                })),
        );

        let subagent_cli = self.selected_workshop_cli();
        let effort_supported = !cli_effort_choices(subagent_cli).is_empty();
        let effort_label = self.composer_effort_button_label(subagent_cli, is_ja);
        let effort_tip = if !effort_supported {
            if is_ja {
                "この CLI は独立した effort オプションを持たないため CLI 側の設定が使われます"
            } else {
                "This CLI uses its own model config instead of a standalone effort flag"
            }
        } else if is_ja {
            "作曲サブエージェントの推論レベル（ディレクターは中固定）"
        } else {
            "Composer subagent reasoning effort (director stays fixed at Medium)"
        };

        let subagent_dropdown = div().min_w_0().flex_shrink_0().child(
            Button::new("workshop-subagent-cli", subagent_label)
                .ghost()
                .size(ControlSize::Small)
                .icon_after(IconName::ChevronDown)
                .on_click(cx.listener(move |this, event: &gpui::ClickEvent, _, cx| {
                    this.workshop_subagent_cli_menu(event.position(), is_ja);
                    cx.notify();
                })),
        );

        let effort_dropdown = div().min_w_0().flex_shrink_0().child(
            Button::new("workshop-composer-effort", effort_label)
                .ghost()
                .size(ControlSize::Small)
                .icon_after(IconName::ChevronDown)
                .tooltip(effort_tip)
                .disabled(!effort_supported)
                .on_click(cx.listener(move |this, event: &gpui::ClickEvent, _, cx| {
                    let cli = this.selected_workshop_cli();
                    this.open_composer_effort_menu(event.position(), cli);
                    cx.notify();
                })),
        );

        let settings_btn = Button::icon_only("workshop-model-settings", IconName::Settings)
            .ghost()
            .size(ControlSize::Small)
            .tooltip(self.t(Key::AgentConfigure))
            .on_click(cx.listener(|this, _, _, cx| {
                this.open_settings_tab(SettingsTab::Agent, cx);
            }));

        let stop_btn = busy.then(|| {
            Button::new("workshop-stop-all", self.t(Key::WorkshopCancel))
                .ghost()
                .size(ControlSize::Small)
                .icon(IconName::Stop)
                .on_click(cx.listener(|this, _, _, cx| {
                    this.workshop_stop_candidate(None, cx);
                }))
        });

        let send_btn = Button::new("workshop-send", self.t(Key::WorkshopSend))
            .primary()
            .size(ControlSize::Small)
            .disabled(!can_send)
            .on_click(cx.listener(|this, _, _, cx| {
                this.workshop_submit_chat(cx);
            }));

        let controls_row = div()
            .w_full()
            .min_w_0()
            .flex()
            .flex_wrap()
            .items_center()
            .gap(spacing.xs)
            .child(model_dropdown)
            .child(subagent_dropdown)
            .child(effort_dropdown)
            .child(settings_btn)
            .child(div().flex_1())
            .children(stop_btn)
            .child(send_btn);

        let notice = cloud_notice(prefs, self.language());
        let model_error = self.agent_terminal.workshop.model_error.clone();

        let bar = div()
            .w(column)
            .mx_auto()
            .py(spacing.sm)
            .flex()
            .flex_col()
            .gap(spacing.xs)
            .child(div().w_full().min_w_0().children(input_el))
            .children(notice)
            .child(controls_row)
            .when_some(model_error, |col, err| {
                col.child(
                    div()
                        .w_full()
                        .text_size(theme.atelier.typography.size_xs)
                        .text_color(theme.danger)
                        .child(err),
                )
            });

        div()
            .id("workshop-composer")
            .debug_selector(|| "workshop-composer".to_owned())
            .w_full()
            .flex_shrink_0()
            .px(spacing.xxl)
            .bg(theme.surface_raised)
            .border_t_1()
            .border_color(theme.border_subtle)
            .child(bar)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::harness::{click, open, paint};
    use auris_session::workshop::{Candidate, Direction, Message, Round};

    #[test]
    fn format_clock_title_of_and_seconds_for_x_work_cleanly() {
        assert_eq!(format_clock(-1.0), "00:00");
        assert_eq!(format_clock(65.4), "01:05");
        assert_eq!(title_of("AIワークショップ..."), "AIワークショップ");
        assert_eq!(title_of("AI Workshop…"), "AI Workshop");
        let bounds = Bounds::new(point(px(10.0), px(0.0)), size(px(200.0), px(10.0)));
        assert_eq!(seconds_for_x(px(0.0), bounds, 30.0), 0.0);
        assert_eq!(seconds_for_x(px(110.0), bounds, 30.0), 15.0);
        assert_eq!(seconds_for_x(px(300.0), bounds, 30.0), 30.0);
    }

    #[gpui::test]
    fn workshop_opens_from_chooser_starts_parallel_candidates_and_adopts_into_editor(
        cx: &mut gpui::TestAppContext,
    ) {
        let (app, cx) = open(cx);
        let temp = tempfile::tempdir().unwrap();
        let store = Store::new(temp.path().to_path_buf());
        let runtime = Workshop::start_external_composers(store, Default::default()).unwrap();

        cx.update(|window, cx| {
            app.update(cx, |this, cx| {
                this.agent_terminal.workshop.runtime = Some(runtime);
                this.show_project_chooser(window, cx);
            });
        });
        paint(&app, cx);
        click("chooser-ai", cx);
        click("chooser-confirm", cx);
        paint(&app, cx);

        app.read_with(cx, |this, _| {
            assert!(this.agent_terminal.workshop.active);
        });
        assert!(cx.debug_bounds("cli-workshop-root").is_some());
        assert!(cx.debug_bounds("workshop-composer").is_some());
        assert!(cx.debug_bounds("workshop-model").is_some());
        assert!(cx.debug_bounds("workshop-subagent-cli").is_some());

        // Start a director-decided 2-candidate external round.
        app.update(cx, |this, _| {
            let directions = vec![
                Direction {
                    title: "Take A".into(),
                    description: "Melodic synthwave".into(),
                    instructions: "Compose take A".into(),
                    sources: Vec::new(),
                    inputs: Vec::new(),
                    protected_tracks: Vec::new(),
                },
                Direction {
                    title: "Take B".into(),
                    description: "Driving bassline".into(),
                    instructions: "Compose take B".into(),
                    sources: Vec::new(),
                    inputs: Vec::new(),
                    protected_tracks: Vec::new(),
                },
            ];
            this.agent_terminal.workshop.runtime.as_ref().unwrap().send(
                WorkshopCommand::StartExternalRound {
                    user_message: "Bright synthwave intro".into(),
                    directions,
                },
            );
        });

        // Wait briefly for the background workshop thread to publish the external_pending round.
        let deadline = Instant::now() + Duration::from_secs(5);
        loop {
            app.update(cx, |this, cx| this.poll_cli_workshop(cx));
            let count = app.read_with(cx, |this, _| this.agent_terminal.workshop.runners.len());
            if count == 2 {
                break;
            }
            assert!(Instant::now() < deadline, "expected 2 parallel runners");
            std::thread::sleep(Duration::from_millis(20));
        }
        paint(&app, cx);
        assert!(cx.debug_bounds("workshop-card-1").is_some());
        assert!(cx.debug_bounds("workshop-card-2").is_some());

        // Edit candidate 1's isolated headless session directly (as a CLI subagent would via
        // `auris-live` with `AURIS_LIVE_DEFAULT_WINDOW=workshop-c1`).
        app.update(cx, |this, cx| {
            let runner_app = this.agent_terminal.workshop.runners[&1].app.clone();
            runner_app.update(cx, |cand, _| {
                let track = cand
                    .session
                    .add_instrument_track("Workshop Lead", SAMPLER_ID)
                    .unwrap();
                let clip = cand
                    .session
                    .add_midi_clip(track, "Hook", Ticks::ZERO, Ticks(TICKS_PER_QUARTER * 4))
                    .unwrap();
                cand.session
                    .add_note(
                        clip,
                        Note::new(64, Ticks::ZERO, Ticks(TICKS_PER_QUARTER * 2)),
                    )
                    .unwrap();
            });
        });
        paint(&app, cx);

        // Adopt candidate 1 into the main DAW editor.
        click("workshop-adopt-1", cx);
        paint(&app, cx);
        app.read_with(cx, |this, _| {
            assert!(!this.agent_terminal.workshop.active);
            assert!(this.panels.is_open(Panel::Agent));
            assert!(
                this.project()
                    .tracks
                    .iter()
                    .any(|t| t.name == "Workshop Lead")
            );
        });
    }

    #[gpui::test]
    fn workshop_messages_do_not_overlap_cards_and_support_selection_copy(
        cx: &mut gpui::TestAppContext,
    ) {
        let (app, cx) = open(cx);
        cx.update(|window, cx| {
            app.update(cx, |this, cx| {
                this.open_cli_workshop(window, cx);
                let mut doc = auris_session::workshop::Document::default();
                doc.messages.push(Message {
                    user: true,
                    text: "内蔵音源のピアノだけでクラシックっぽい曲を作ってみて。".into(),
                    attachments: Vec::new(),
                    references: Vec::new(),
                    choices: None,
                });
                doc.messages.push(Message {
                    user: false,
                    text: "内蔵音源のピアノだけを使ったクラシック調の独奏曲を、時代感や表現の異なる3つの方向性で制作します。\n\n1. 黄昏のノクターン — ロマン派風の叙情的な夜想曲。柔らかな分散和音の上を歌うように流れる旋律と、情熱的に高揚する中間部のコントラストを味わえる一曲です。\n2. 陽だまりのソナチネ — モーツァルト風の明るく端正な古典派ソナチネ。軽快な伴奏と歯切れよい旋律で明快に聴かせます。\n3. 嵐の夜のプレリュード — ベートーヴェン風の劇的な短調ピアノ独奏曲。重厚な低音のうねりと緊迫した動機から嵐のように高揚します。".into(),
                    attachments: Vec::new(),
                    references: Vec::new(),
                    choices: None,
                });
                doc.rounds.push(Round {
                    after_message: 2,
                    candidates: (1u64..=3)
                        .map(|id| Candidate {
                            id,
                            parent: None,
                            ready: true,
                            error: None,
                            direction: Direction {
                                title: format!("Candidate {id}"),
                                description: format!("Description for candidate {id}"),
                                instructions: "Compose".into(),
                                sources: Vec::new(),
                                inputs: Vec::new(),
                                protected_tracks: Vec::new(),
                            },
                            feedback: None,
                            tools: Default::default(),
                            production: Default::default(),
                            recoveries: 0,
                            issues: Vec::new(),
                        })
                        .collect(),
                });
                this.agent_terminal.workshop.snapshot = Some(Snapshot {
                    document: doc,
                    threads: Vec::new(),
                    preferences: Default::default(),
                    planning: false,
                    progress: Default::default(),
                    status: Default::default(),
                    running_since: Default::default(),
                    live_timings: Default::default(),
                    tool_failures: Default::default(),
                    previews: Default::default(),
                    preview_errors: Default::default(),
                    candidates: Default::default(),
                    checkpoints: Default::default(),
                    working: Default::default(),
                    composition: Default::default(),
                    handled: 0,
                    external_pending: Default::default(),
                    error: None,
                });
            });
        });
        paint(&app, cx);

        // Director reply must sit strictly above every candidate card (no vertical overlap).
        let msg_bounds = cx
            .debug_bounds("workshop-message-row-1")
            .expect("director message row drawn");
        for selector in ["workshop-card-1", "workshop-card-2", "workshop-card-3"] {
            let card_bounds = cx.debug_bounds(selector).expect("candidate card drawn");
            assert!(
                msg_bounds.bottom() <= card_bounds.top(),
                "director message bottom {:?} overlapped {selector} top {:?}",
                msg_bounds.bottom(),
                card_bounds.top()
            );
        }

        // Selecting a user message and dragging into the director reply copies both on secondary-c.
        let from = cx
            .debug_bounds("song-workshop-message-0-text")
            .expect("user message text drawn");
        let to = (0..8)
            .rev()
            .find_map(|n| cx.debug_bounds(format!("song-workshop-message-1-block-{n}").leak()))
            .expect("director answer block drawn");
        let start = from.origin + point(px(0.5), px(0.5));
        let end = to.bottom_right() - point(px(0.5), px(0.5));
        crate::harness::press(cx, start);
        paint(&app, cx);
        crate::harness::drag_to(cx, end);
        paint(&app, cx);
        crate::harness::release(cx, end);
        paint(&app, cx);
        cx.simulate_keystrokes("secondary-c");
        cx.update(|_, cx| {
            let copied = cx
                .read_from_clipboard()
                .and_then(|c| c.text())
                .unwrap_or_default();
            assert!(
                copied.contains("内蔵音源のピアノだけでクラシックっぽい曲を作ってみて。"),
                "copied text should contain user message: {copied:?}"
            );
            assert!(
                copied.contains("黄昏のノクターン") && copied.contains("嵐の夜のプレリュード"),
                "copied text should contain director reply: {copied:?}"
            );
        });

        // Candidate card titles are also selectable and copyable.
        crate::harness::select_text(&app, cx, "workshop-title-1");
        cx.simulate_keystrokes("secondary-c");
        cx.update(|_, cx| {
            assert_eq!(
                cx.read_from_clipboard().and_then(|c| c.text()).as_deref(),
                Some("Candidate 1")
            );
        });
    }

    #[test]
    fn switching_conversations_restores_both_pickers_without_changing_defaults() {
        let mut state = WorkshopViewState::default();
        let defaults = AgentPreferences {
            backend: "codex".into(),
            model: "current".into(),
            ..Default::default()
        };
        let saved = Document {
            director_model: Some(ModelChoice {
                backend: "claude".into(),
                model: "director".into(),
                ..Default::default()
            }),
            ..Default::default()
        };
        state.restore_models(&saved, &defaults);
        assert_eq!(state.preferences.model, "director");
        assert_eq!(state.preferences.backend, "claude");
        state.restore_models(
            &Document {
                composer_model: Some(ModelChoice {
                    backend: "codex".into(),
                    ..Default::default()
                }),
                ..Default::default()
            },
            &defaults,
        );
        assert_eq!(state.terminal_composer, Some(ExternalAgentApp::CodexCli));
        assert_eq!(state.preferences.model, "current");
        state.restore_models(&saved, &defaults);
        assert!(state.terminal_composer.is_none());
    }

    #[gpui::test]
    fn workshop_model_and_subagent_dropdowns_update_selection_and_persist(
        cx: &mut gpui::TestAppContext,
    ) {
        let (app, cx) = open(cx);
        cx.update(|window, cx| {
            app.update(cx, |this, cx| {
                this.open_cli_workshop(window, cx);
                this.agent_terminal.workshop.models = vec![
                    ModelOption {
                        name: "claude-opus".into(),
                        display_name: Some("Claude Opus".into()),
                        connection: Some(auris_agent::ModelConnection {
                            backend: "claude".into(),
                            provider: "ollama".into(),
                            ..Default::default()
                        }),
                        ..Default::default()
                    },
                    ModelOption {
                        name: "gpt-5".into(),
                        display_name: Some("GPT-5".into()),
                        connection: Some(auris_agent::ModelConnection {
                            backend: "codex".into(),
                            provider: "ollama".into(),
                            ..Default::default()
                        }),
                        ..Default::default()
                    },
                ];
            });
        });
        paint(&app, cx);

        click("workshop-model", cx);
        paint(&app, cx);
        crate::harness::choose(&app, cx, &MenuCommand::WorkshopModel(1));
        paint(&app, cx);
        app.read_with(cx, |this, _| {
            assert_eq!(this.agent_terminal.workshop.preferences.model, "gpt-5");
            assert_eq!(this.agent_terminal.workshop.preferences.backend, "codex");
            assert_eq!(this.settings.agent.model, "gpt-5");
            assert_eq!(this.settings.agent.backend, "codex");
            assert_eq!(this.settings_baseline.borrow().agent.model, "gpt-5");
        });

        click("workshop-subagent-cli", cx);
        paint(&app, cx);
        crate::harness::choose(
            &app,
            cx,
            &MenuCommand::WorkshopSubagentCli(ExternalAgentApp::CodexCli),
        );
        paint(&app, cx);
        app.read_with(cx, |this, _| {
            assert_eq!(this.selected_workshop_cli(), ExternalAgentApp::CodexCli);
        });

        // Choosing composer effort persists to settings while keeping director effort fixed.
        click("workshop-composer-effort", cx);
        paint(&app, cx);
        crate::harness::choose(
            &app,
            cx,
            &MenuCommand::ComposerEffort(ReasoningEffort::High),
        );
        paint(&app, cx);
        app.read_with(cx, |this, _| {
            assert_eq!(this.settings.agent.effort, ReasoningEffort::High);
            assert_eq!(
                this.settings_baseline.borrow().agent.effort,
                ReasoningEffort::High
            );
            assert_eq!(
                this.workshop_director_preferences().effort,
                WORKSHOP_DIRECTOR_EFFORT
            );
        });

        // Switching the director model must not overwrite the user's composer effort setting.
        click("workshop-model", cx);
        paint(&app, cx);
        crate::harness::choose(&app, cx, &MenuCommand::WorkshopModel(0));
        paint(&app, cx);
        app.read_with(cx, |this, _| {
            assert_eq!(this.settings.agent.model, "claude-opus");
            assert_eq!(this.settings.agent.effort, ReasoningEffort::High);
            assert_eq!(
                this.workshop_director_preferences().effort,
                WORKSHOP_DIRECTOR_EFFORT
            );
        });
    }

    #[gpui::test]
    fn workshop_back_returns_to_start_screen(cx: &mut gpui::TestAppContext) {
        let (app, cx) = open(cx);
        cx.update(|window, cx| {
            app.update(cx, |this, cx| this.open_cli_workshop(window, cx));
        });
        paint(&app, cx);
        assert!(app.read_with(cx, |this, _| this.agent_terminal.workshop.active));

        click("song-back", cx);
        paint(&app, cx);
        app.read_with(cx, |this, _| {
            assert!(!this.agent_terminal.workshop.active);
            assert!(this.project_chooser.is_some());
        });
    }
}
