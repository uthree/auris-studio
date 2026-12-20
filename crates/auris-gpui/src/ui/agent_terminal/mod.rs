//! Embedded CLI coding-agent terminal inside the desktop Agent panel.
//!
//! Runs installed coding-agent CLIs (`agy`, `claude`, `codex`, `opencode`) directly inside
//! Auris Studio's Agent dock via an OS pseudo-terminal (`portable-pty`) and `alacritty_terminal`,
//! bound to the active project tab over `auris-mcp --live` with session-scoped auto-approval for
//! reversible edits.

mod input;
mod pty;
mod view;
mod workshop;

pub(crate) use workshop::WorkshopViewState;

use std::cell::Cell;
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::Arc;

use atelier::{Button, ControlSize, IconName};
use auris_i18n::{Key, Language};
use auris_session::external_mcp::{
    default_antigravity_cli_settings_path, ensure_mcp_registered,
    ensure_opencode_live_permissions_at, resolve_antigravity_server_name,
    resolve_codex_server_name, resolve_opencode_server_name,
    write_antigravity_live_session_settings,
};
use auris_session::{ExternalAgentApp, ReasoningEffort};
use gpui::{
    AnyElement, Bounds, Context, Entity, IntoElement, MouseButton, Pixels, Point, SharedString,
    Window, canvas, div, prelude::*, px,
};

use self::input::format_dropped_path;
use self::pty::{PtySession, TerminalPalette};
use self::view::TerminalView;
use crate::app::AurisApp;
use crate::external_agent::{
    ConfiguredCliPaths, LaunchPlan, build_launch_plan, cli_effort_choices, effective_cli_effort,
    find_antigravity_cli, find_claude_cli, find_codex_launcher, find_opencode_cli,
};
use crate::settings_window::SettingsTab;
use crate::ui::context_menu::{ContextMenu, MenuCommand};
use crate::ui::reasoning_options;

/// Supported CLI coding agents that can run inside the embedded Agent terminal.
pub(crate) const EMBEDDED_CLI_AGENTS: [ExternalAgentApp; 4] = [
    ExternalAgentApp::AntigravityCli,
    ExternalAgentApp::ClaudeCodeCli,
    ExternalAgentApp::CodexCli,
    ExternalAgentApp::OpenCodeCli,
];

/// One active embedded CLI terminal session inside the Agent panel.
pub(crate) struct TerminalSession {
    /// Which CLI coding agent was launched in this session.
    pub(crate) cli: ExternalAgentApp,
    /// GPUI entity rendering this session's PTY grid.
    pub(crate) view: Entity<TerminalView>,
}

/// Desktop-only state for the embedded CLI terminal hosted inside `Panel::Agent`.
pub(crate) struct AgentTerminalState {
    /// Currently chosen CLI agent to spawn when starting or switching the session.
    pub(crate) selected_cli: ExternalAgentApp,
    /// Active embedded CLI terminal session, if one has been started.
    pub(crate) session: Option<TerminalSession>,
    /// Whether the active `TerminalView` currently holds keyboard focus (synced each frame in
    /// `reconcile_focus` so `keys_are_claimed()` disables DAW shortcuts while typing).
    pub(crate) focused: bool,
    /// Last spawn error shown inline in the launcher area.
    pub(crate) last_error: Option<String>,
    /// Painted bounds of the terminal drop target for drag-and-drop path insertion.
    pub(crate) drop_bounds: Rc<Cell<Option<Bounds<Pixels>>>>,
    /// Full-window AI Workshop view state for this project tab.
    pub(crate) workshop: WorkshopViewState,
}

impl Default for AgentTerminalState {
    fn default() -> Self {
        Self {
            selected_cli: ExternalAgentApp::AntigravityCli,
            session: None,
            focused: false,
            last_error: None,
            drop_bounds: Rc::new(Cell::new(None)),
            workshop: WorkshopViewState::default(),
        }
    }
}

impl AgentTerminalState {
    /// Returns the active embedded CLI terminal session, if any.
    pub(crate) fn active_session(&self) -> Option<&TerminalSession> {
        self.session.as_ref()
    }

    /// Returns whether the embedded CLI terminal session is currently running.
    pub(crate) fn has_running_tab(&self, cx: &gpui::App) -> bool {
        self.session
            .as_ref()
            .is_some_and(|session| !session.view.read(cx).session().is_exited())
    }

    /// Returns whether the active terminal view (or any embedded workshop candidate terminal /
    /// workshop source-chat input) holds keyboard focus in `window`.
    pub(crate) fn is_active_focused(&self, window: &Window, cx: &gpui::App) -> bool {
        self.active_session()
            .is_some_and(|session| session.view.read(cx).is_focused(window))
            || self.workshop.is_candidate_terminal_focused(window, cx)
            || self.workshop.is_chat_input_focused(window)
    }

    /// Synchronizes `self.focused` with GPUI's live focus state and returns whether the terminal
    /// had focus before being hidden.
    pub(crate) fn sync_focus(&mut self, panel_open: bool, window: &Window, cx: &gpui::App) -> bool {
        let had_focus = self.is_active_focused(window, cx);
        if !panel_open {
            self.focused = false;
            return had_focus;
        }
        self.focused = had_focus;
        false
    }
}

/// Short button label for each embedded CLI agent.
fn cli_short_label(cli: ExternalAgentApp) -> &'static str {
    match cli {
        ExternalAgentApp::AntigravityCli => "Antigravity",
        ExternalAgentApp::ClaudeCodeCli => "Claude",
        ExternalAgentApp::CodexCli => "Codex",
        ExternalAgentApp::OpenCodeCli => "OpenCode",
        _ => cli.display_name(),
    }
}

/// Checks whether a CLI agent binary is currently resolvable with the user's configured paths.
fn is_cli_available(cli: ExternalAgentApp, paths: ConfiguredCliPaths<'_>) -> bool {
    match cli {
        ExternalAgentApp::AntigravityCli => find_antigravity_cli(paths.antigravity).is_ok(),
        ExternalAgentApp::ClaudeCodeCli => find_claude_cli(paths.claude).is_ok(),
        ExternalAgentApp::CodexCli => find_codex_launcher(paths.codex).is_ok(),
        ExternalAgentApp::OpenCodeCli => find_opencode_cli(paths.opencode).is_ok(),
        _ => false,
    }
}

impl AurisApp {
    /// Returns whether at least one supported CLI coding agent is installed/configured.
    pub(crate) fn any_cli_agent_available(&self) -> bool {
        let paths = ConfiguredCliPaths {
            codex: &self.settings.agent.codex_path,
            claude: &self.settings.agent.claude_path,
            antigravity: &self.settings.agent.antigravity_path,
            opencode: &self.settings.agent.opencode_path,
            t3: "",
        };
        EMBEDDED_CLI_AGENTS
            .into_iter()
            .any(|cli| is_cli_available(cli, paths))
    }

    /// Renders the desktop Agent dock panel hosting the embedded CLI coding-agent terminal.
    pub(crate) fn render_agent_panel(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        div()
            .id("agent-panel-root")
            .size_full()
            .flex()
            .flex_col()
            .child(self.render_agent_terminal_body(window, cx))
            .into_any_element()
    }

    fn render_agent_terminal_body(
        &mut self,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        // Keep the active terminal view synchronized with the active Auris theme.
        let theme_snapshot = self.theme.clone();
        if let Some(session) = &self.agent_terminal.session {
            session.view.update(cx, |view, _| {
                view.sync_theme(&theme_snapshot);
            });
        }

        let is_ja = self.language() == Language::Japanese;
        let paths = ConfiguredCliPaths {
            codex: &self.settings.agent.codex_path,
            claude: &self.settings.agent.claude_path,
            antigravity: &self.settings.agent.antigravity_path,
            opencode: &self.settings.agent.opencode_path,
            t3: "",
        };
        let cli_states: Vec<(ExternalAgentApp, bool)> = EMBEDDED_CLI_AGENTS
            .into_iter()
            .map(|cli| (cli, is_cli_available(cli, paths)))
            .collect();
        let selected_cli = self.agent_terminal.selected_cli;
        let active_session = self
            .agent_terminal
            .active_session()
            .map(|session| (session.cli, session.view.read(cx).session().is_exited()));
        let can_undo = self.session.can_undo();
        let last_error = self.agent_terminal.last_error.clone();
        let drop_bounds_slot = Rc::clone(&self.agent_terminal.drop_bounds);

        let toolbar = self.render_terminal_toolbar(
            &cli_states,
            selected_cli,
            active_session,
            can_undo,
            is_ja,
            cx,
        );
        let main_area = if let Some(session) = self.agent_terminal.active_session() {
            let view = session.view.clone();
            let exited_note = view.read(cx).session().exit_note();
            let mut container = div()
                .id("agent-terminal-host")
                .relative()
                .flex_1()
                .min_h_0()
                .flex()
                .flex_col()
                .overflow_hidden()
                .child(
                    canvas(
                        |_, _, _| (),
                        move |bounds, _, _, _| {
                            drop_bounds_slot.set(Some(bounds));
                        },
                    )
                    .absolute()
                    .inset_0(),
                )
                .child(div().flex_1().min_h_0().child(view));
            if let Some(note) = exited_note {
                let localized_note = localize_exit_note(&note, is_ja);
                let restart_label = if is_ja { "再起動" } else { "Restart" };
                let cli_to_restart = session.cli;
                container = container.child(
                    div()
                        .w_full()
                        .flex_shrink_0()
                        .px(px(10.0))
                        .py(px(6.0))
                        .bg(self.theme.surface_raised)
                        .border_t_1()
                        .border_color(self.theme.border_subtle)
                        .flex()
                        .flex_wrap()
                        .items_center()
                        .justify_between()
                        .gap(px(6.0))
                        .child(
                            div()
                                .text_size(px(11.5))
                                .text_color(self.theme.text_muted)
                                .child(localized_note),
                        )
                        .child(
                            Button::new("agent-terminal-restart", restart_label)
                                .primary()
                                .size(ControlSize::Small)
                                .icon(IconName::Refresh)
                                .on_click(cx.listener(move |this, _, window, cx| {
                                    this.agent_terminal_launch(cli_to_restart, window, cx);
                                })),
                        ),
                );
            }
            container.into_any_element()
        } else {
            self.agent_terminal.drop_bounds.set(None);
            self.render_terminal_empty_launcher(&cli_states, selected_cli, last_error, is_ja, cx)
        };

        div()
            .id("agent-terminal-panel")
            .debug_selector(|| "agent-panel".to_owned())
            .size_full()
            .flex()
            .flex_col()
            .bg(self.theme.surface)
            .overflow_hidden()
            .child(toolbar)
            .child(main_area)
            .into_any_element()
    }

    /// Updates the composer CLI reasoning effort and persists it to application settings.
    pub(crate) fn choose_composer_effort(
        &mut self,
        effort: ReasoningEffort,
        cx: &mut Context<Self>,
    ) {
        self.settings.agent.effort = effort;
        if let Err(error) = self.save_settings() {
            let message = crate::i18n::error_text(&error, self.language());
            self.agent_terminal.workshop.model_error = Some(message.clone());
            self.set_failed_status(message);
        }
        cx.notify();
    }

    /// Returns the compact button label for the composer effort dropdown given `cli`.
    pub(crate) fn composer_effort_button_label(
        &self,
        cli: ExternalAgentApp,
        is_ja: bool,
    ) -> String {
        let supported = !cli_effort_choices(cli).is_empty();
        if !supported {
            return if is_ja {
                "推論: CLI 既定".to_owned()
            } else {
                "Effort: CLI default".to_owned()
            };
        }
        let effective = effective_cli_effort(cli, self.settings.agent.effort);
        let short = self.t(reasoning_options::short_key(effective));
        if is_ja {
            format!("推論: {short}")
        } else {
            format!("Effort: {short}")
        }
    }

    /// Opens the composer CLI reasoning effort dropdown menu for `cli`.
    pub(crate) fn open_composer_effort_menu(&mut self, at: Point<Pixels>, cli: ExternalAgentApp) {
        let choices = cli_effort_choices(cli);
        if choices.is_empty() {
            return;
        }
        let current = effective_cli_effort(cli, self.settings.agent.effort);
        let mut menu = ContextMenu::new(at, self.t(Key::AgentEffort));
        for &effort in choices {
            menu = menu.toggle(
                self.t(reasoning_options::effort_key(effort)),
                MenuCommand::ComposerEffort(effort),
                effort == current,
            );
        }
        self.open_menu(menu);
    }

    fn open_agent_cli_menu(&mut self, at: Point<Pixels>, is_ja: bool) {
        let title = if is_ja {
            "内蔵 CLI エージェント"
        } else {
            "Embedded CLI Agent"
        };
        let paths = ConfiguredCliPaths {
            codex: &self.settings.agent.codex_path,
            claude: &self.settings.agent.claude_path,
            antigravity: &self.settings.agent.antigravity_path,
            opencode: &self.settings.agent.opencode_path,
            t3: "",
        };
        let selected = self.agent_terminal.selected_cli;
        let mut menu = ContextMenu::new(at, title);
        for cli in EMBEDDED_CLI_AGENTS {
            let available = is_cli_available(cli, paths);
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

    fn open_external_agent_menu(&mut self, at: Point<Pixels>, is_ja: bool) {
        let title = if is_ja {
            "外部エージェントで開く"
        } else {
            "Open in External Agent"
        };
        let menu = ContextMenu::new(at, title)
            .item(
                ExternalAgentApp::CodexDesktop.display_name(),
                MenuCommand::OpenExternalAgent(ExternalAgentApp::CodexDesktop),
            )
            .item(
                ExternalAgentApp::ClaudeDesktop.display_name(),
                MenuCommand::OpenExternalAgent(ExternalAgentApp::ClaudeDesktop),
            )
            .item(
                ExternalAgentApp::AntigravityDesktop.display_name(),
                MenuCommand::OpenExternalAgent(ExternalAgentApp::AntigravityDesktop),
            )
            .item(
                ExternalAgentApp::OpenCodeDesktop.display_name(),
                MenuCommand::OpenExternalAgent(ExternalAgentApp::OpenCodeDesktop),
            )
            .item(
                ExternalAgentApp::T3Code.display_name(),
                MenuCommand::OpenExternalAgent(ExternalAgentApp::T3Code),
            )
            .separator()
            .item(
                ExternalAgentApp::AntigravityCli.display_name(),
                MenuCommand::OpenExternalAgent(ExternalAgentApp::AntigravityCli),
            )
            .item(
                ExternalAgentApp::ClaudeCodeCli.display_name(),
                MenuCommand::OpenExternalAgent(ExternalAgentApp::ClaudeCodeCli),
            )
            .item(
                ExternalAgentApp::CodexCli.display_name(),
                MenuCommand::OpenExternalAgent(ExternalAgentApp::CodexCli),
            )
            .item(
                ExternalAgentApp::OpenCodeCli.display_name(),
                MenuCommand::OpenExternalAgent(ExternalAgentApp::OpenCodeCli),
            );
        self.open_menu(menu);
    }

    fn render_terminal_toolbar(
        &self,
        cli_states: &[(ExternalAgentApp, bool)],
        selected_cli: ExternalAgentApp,
        active_session: Option<(ExternalAgentApp, bool)>,
        can_undo: bool,
        is_ja: bool,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let theme = &self.theme;
        let selected_available = cli_states
            .iter()
            .find(|(cli, _)| *cli == selected_cli)
            .is_some_and(|(_, ok)| *ok);
        let send_ctx_label = if is_ja {
            "選択を送信"
        } else {
            "Send Context"
        };
        let send_ctx_tip = if is_ja {
            "選択中のトラック・クリップ・再生位置を実行中のターミナルへ送る"
        } else {
            "Paste the selected track, clip, and playhead context into the active terminal"
        };
        let undo_label = if is_ja { "元に戻す" } else { "Undo" };
        let workshop_label = if is_ja {
            "ワークショップ"
        } else {
            "Workshop"
        };
        let popout_label = if is_ja { "別窓" } else { "External" };
        let in_workshop = self.agent_terminal.workshop.active;

        let cli_picker = div()
            .flex_shrink_0()
            .debug_selector(|| "agent-cli-picker".to_owned())
            .child(
                Button::new("agent-cli-picker", cli_short_label(selected_cli))
                    .ghost()
                    .size(ControlSize::Small)
                    .icon_after(IconName::ChevronDown)
                    .on_click(cx.listener(move |this, event: &gpui::ClickEvent, _, cx| {
                        this.open_agent_cli_menu(event.position(), is_ja);
                        cx.notify();
                    })),
            );

        let effort_supported = !cli_effort_choices(selected_cli).is_empty();
        let effort_label = self.composer_effort_button_label(selected_cli, is_ja);
        let effort_tip = if !effort_supported {
            if is_ja {
                "OpenCode CLI は独立した effort オプションを持たないため CLI 側の設定が使われます"
            } else {
                "OpenCode CLI uses its own model variant config instead of a standalone effort flag"
            }
        } else if is_ja {
            "コンポーザー CLI の推論レベル（起動・再起動時に適用）"
        } else {
            "Composer CLI reasoning effort (applied on start or restart)"
        };
        let effort_picker = div()
            .flex_shrink_0()
            .debug_selector(|| "agent-effort-picker".to_owned())
            .child(
                Button::new("agent-effort-picker", effort_label)
                    .ghost()
                    .size(ControlSize::Small)
                    .icon_after(IconName::ChevronDown)
                    .tooltip(effort_tip)
                    .disabled(!effort_supported)
                    .on_click(cx.listener(move |this, event: &gpui::ClickEvent, _, cx| {
                        let cli = this.agent_terminal.selected_cli;
                        this.open_composer_effort_menu(event.position(), cli);
                        cx.notify();
                    })),
            );

        let (launch_label, launch_icon, launch_primary, launch_tip) = match active_session {
            None => (
                if is_ja { "起動" } else { "Start" },
                IconName::Plus,
                true,
                if is_ja {
                    "選択した CLI をこのパネル内で起動"
                } else {
                    "Start the selected CLI inside this panel"
                },
            ),
            Some((running_cli, _)) if running_cli != selected_cli => (
                if is_ja { "切替" } else { "Switch" },
                IconName::Refresh,
                true,
                if is_ja {
                    "現在のセッションを閉じて選択した CLI に切り替え"
                } else {
                    "Replace the running session with the selected CLI"
                },
            ),
            Some(_) => (
                if is_ja { "再起動" } else { "Restart" },
                IconName::Refresh,
                false,
                if is_ja {
                    "現在の CLI セッションを新しく起動し直す"
                } else {
                    "Restart the embedded CLI session"
                },
            ),
        };

        let mut launch_btn = Button::new("agent-terminal-new", launch_label)
            .size(ControlSize::Small)
            .icon(launch_icon)
            .tooltip(launch_tip)
            .disabled(!selected_available)
            .on_click(cx.listener(|this, _, window, cx| {
                let cli = this.agent_terminal.selected_cli;
                this.agent_terminal_launch(cli, window, cx);
            }));
        launch_btn = if launch_primary {
            launch_btn.primary()
        } else {
            launch_btn.ghost()
        };
        let start_btn = div()
            .flex_shrink_0()
            .debug_selector(|| "agent-terminal-new".to_owned())
            .child(launch_btn);

        let close_btn = active_session.map(|_| {
            div()
                .flex_shrink_0()
                .debug_selector(|| "agent-terminal-close".to_owned())
                .child(
                    Button::icon_only("agent-terminal-close", IconName::Close)
                        .ghost()
                        .size(ControlSize::Small)
                        .tooltip(if is_ja {
                            "現在のセッションを閉じてランチャーへ戻る"
                        } else {
                            "Close the active CLI session"
                        })
                        .on_click(cx.listener(|this, _, window, cx| {
                            this.agent_terminal_close_session(window, cx);
                        })),
                )
        });

        let workshop_btn = (!in_workshop).then(|| {
            div()
                .flex_shrink_0()
                .debug_selector(|| "agent-terminal-workshop".to_owned())
                .child(
                    Button::new("agent-terminal-workshop", workshop_label)
                        .ghost()
                        .size(ControlSize::Small)
                        .icon(IconName::Sparkles)
                        .on_click(cx.listener(|this, _, window, cx| {
                            this.open_cli_workshop(window, cx);
                        })),
                )
        });

        let popout_btn = div()
            .flex_shrink_0()
            .debug_selector(|| "agent-terminal-popout".to_owned())
            .child(
                Button::new("agent-terminal-popout", popout_label)
                    .ghost()
                    .size(ControlSize::Small)
                    .icon_after(IconName::ChevronDown)
                    .on_click(cx.listener(move |this, event: &gpui::ClickEvent, _, cx| {
                        this.open_external_agent_menu(event.position(), is_ja);
                        cx.notify();
                    })),
            );

        let header_row = div()
            .w_full()
            .min_w_0()
            .flex()
            .flex_wrap()
            .items_center()
            .gap(px(4.0))
            .child(cli_picker)
            .child(effort_picker)
            .child(start_btn)
            .children(close_btn)
            .child(div().flex_1().min_w(px(4.0)))
            .children(workshop_btn)
            .child(popout_btn);

        let active_row = active_session.map(|(running_cli, exited)| {
            let status_text = if exited {
                if is_ja {
                    format!("{} · 終了", cli_short_label(running_cli))
                } else {
                    format!("{} · ended", cli_short_label(running_cli))
                }
            } else {
                format!("{} · auris-live", cli_short_label(running_cli))
            };
            div()
                .w_full()
                .min_w_0()
                .pt(px(2.0))
                .border_t_1()
                .border_color(theme.border_subtle.opacity(0.6))
                .flex()
                .flex_wrap()
                .items_center()
                .gap(px(4.0))
                .child(
                    Button::new("agent-terminal-send-context", send_ctx_label)
                        .ghost()
                        .size(ControlSize::Small)
                        .icon(IconName::Notes)
                        .tooltip(send_ctx_tip)
                        .on_click(cx.listener(|this, _, window, cx| {
                            this.agent_terminal_send_context(window, cx);
                        })),
                )
                .child(
                    Button::new("agent-terminal-undo", undo_label)
                        .ghost()
                        .size(ControlSize::Small)
                        .icon(IconName::Undo)
                        .disabled(!can_undo)
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.undo();
                            cx.notify();
                        })),
                )
                .child(div().flex_1().min_w(px(4.0)))
                .child(
                    div()
                        .flex_shrink_0()
                        .flex()
                        .items_center()
                        .gap(px(5.0))
                        .px(px(6.0))
                        .py(px(2.0))
                        .rounded_full()
                        .bg(theme.surface_raised)
                        .border_1()
                        .border_color(theme.border_subtle)
                        .child(div().w(px(6.0)).h(px(6.0)).rounded_full().bg(if exited {
                            theme.text_faint
                        } else {
                            theme.accent
                        }))
                        .child(
                            div()
                                .text_size(px(10.5))
                                .text_color(theme.text_faint)
                                .child(status_text),
                        ),
                )
        });

        div()
            .id("agent-terminal-toolbar")
            .debug_selector(|| "agent-terminal-toolbar".to_owned())
            .w_full()
            .flex_shrink_0()
            .px(px(8.0))
            .py(px(6.0))
            .bg(theme.surface)
            .border_b_1()
            .border_color(theme.border_subtle)
            .flex()
            .flex_col()
            .gap(px(4.0))
            .child(header_row)
            .children(active_row)
    }

    fn render_terminal_empty_launcher(
        &self,
        cli_states: &[(ExternalAgentApp, bool)],
        selected_cli: ExternalAgentApp,
        last_error: Option<String>,
        is_ja: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let theme = &self.theme;
        let spacing = theme.atelier.spacing;
        let shape = theme.atelier.shape;
        let installed_count = cli_states.iter().filter(|(_, ok)| *ok).count();
        let selected_available = cli_states
            .iter()
            .find(|(cli, _)| *cli == selected_cli)
            .is_some_and(|(_, ok)| *ok);
        let heading = if is_ja {
            "内蔵 CLI エージェント"
        } else {
            "Embedded CLI Agent"
        };
        let description = if is_ja {
            "インストール済みの CLI エージェントをこのパネル内で起動し、開いているプロジェクトを auris-live MCP 経由でリアルタイム編集します。可逆な編集は Undo でき、保存や書き出しは許可制のまま維持されます。"
        } else {
            "Run an installed CLI agent right inside this panel to live-edit the open project over auris-live MCP. Document edits stay undoable while saving and exporting remain confirmation-gated."
        };
        let start_btn = if is_ja {
            format!("{} をこのパネルで起動", cli_short_label(selected_cli))
        } else {
            format!("Start {} Here", cli_short_label(selected_cli))
        };
        let none_hint = if is_ja {
            "対応する CLI が見つかりません。`agy` / `claude` / `codex` / `opencode` のいずれかをインストールするか、設定 → エージェントでパスを指定してください。"
        } else {
            "No supported CLI found on PATH. Install `agy`, `claude`, `codex`, or `opencode`, or configure its path in Settings → Agent."
        };

        let mut cli_grid = div().w_full().flex().flex_wrap().gap(px(6.0));
        for &(cli, available) in cli_states {
            let active = cli == selected_cli;
            let label = cli_short_label(cli);
            let status_text = if available {
                if is_ja { "利用可" } else { "Ready" }
            } else if is_ja {
                "未検出"
            } else {
                "Missing"
            };
            cli_grid = cli_grid.child(
                div()
                    .id(SharedString::from(format!("agent-cli-card-{label}")))
                    .flex_1()
                    .min_w(px(120.0))
                    .px(px(9.0))
                    .py(px(7.0))
                    .rounded(shape.radius_md)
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
                    .cursor_pointer()
                    .hover(|s| s.bg(theme.surface_hover))
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(move |this, _, _, cx| {
                            this.agent_terminal.selected_cli = cli;
                            this.agent_terminal.last_error = None;
                            cx.stop_propagation();
                            cx.notify();
                        }),
                    )
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap(px(6.0))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(6.0))
                            .child(
                                div()
                                    .w(px(6.0))
                                    .h(px(6.0))
                                    .flex_shrink_0()
                                    .rounded_full()
                                    .bg(if available {
                                        theme.accent
                                    } else {
                                        theme.text_faint.opacity(0.45)
                                    }),
                            )
                            .child(
                                div()
                                    .text_size(px(11.5))
                                    .text_color(if active {
                                        theme.accent_text
                                    } else if available {
                                        theme.text
                                    } else {
                                        theme.text_faint
                                    })
                                    .child(label),
                            ),
                    )
                    .child(
                        div()
                            .text_size(px(10.0))
                            .text_color(theme.text_faint)
                            .child(status_text),
                    ),
            );
        }

        let quick_links = div()
            .w_full()
            .pt(px(6.0))
            .border_t_1()
            .border_color(theme.border_subtle.opacity(0.6))
            .flex()
            .flex_wrap()
            .items_center()
            .justify_between()
            .gap(px(6.0))
            .child(
                Button::new(
                    "agent-empty-open-workshop",
                    if is_ja {
                        "AI ワークショップ"
                    } else {
                        "AI Workshop"
                    },
                )
                .ghost()
                .size(ControlSize::Small)
                .icon(IconName::Sparkles)
                .on_click(cx.listener(|this, _, window, cx| {
                    this.open_cli_workshop(window, cx);
                })),
            )
            .child(
                Button::new(
                    "agent-empty-open-external",
                    if is_ja {
                        "外部アプリで開く"
                    } else {
                        "External Apps"
                    },
                )
                .ghost()
                .size(ControlSize::Small)
                .icon_after(IconName::ChevronDown)
                .on_click(cx.listener(
                    move |this, event: &gpui::ClickEvent, _, cx| {
                        this.open_external_agent_menu(event.position(), is_ja);
                        cx.notify();
                    },
                )),
            );

        let mut card = div()
            .w_full()
            .max_w(px(360.0))
            .flex_shrink_0()
            .p(spacing.lg)
            .rounded(shape.radius_lg)
            .bg(theme.surface_raised)
            .border_1()
            .border_color(theme.border_subtle)
            .flex()
            .flex_col()
            .gap(spacing.md)
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(4.0))
                    .child(
                        div()
                            .text_size(theme.atelier.typography.size_md)
                            .font_weight(theme.atelier.typography.heading_weight)
                            .text_color(theme.text)
                            .child(heading),
                    )
                    .child(
                        div()
                            .text_size(theme.atelier.typography.size_sm)
                            .text_color(theme.text_muted)
                            .child(description),
                    ),
            )
            .child(cli_grid)
            .child(
                div()
                    .w_full()
                    .debug_selector(|| "agent-terminal-empty-start".to_owned())
                    .child(
                        Button::new("agent-terminal-empty-start", start_btn)
                            .primary()
                            .icon(IconName::Plus)
                            .disabled(!selected_available)
                            .on_click(cx.listener(move |this, _, window, cx| {
                                this.agent_terminal_launch(selected_cli, window, cx);
                            })),
                    ),
            )
            .child(quick_links);

        if installed_count == 0 {
            card = card.child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(6.0))
                    .child(
                        div()
                            .text_size(px(11.0))
                            .text_color(theme.warning)
                            .child(none_hint),
                    )
                    .child(
                        Button::new(
                            "agent-empty-open-settings",
                            if is_ja {
                                "エージェント設定を開く"
                            } else {
                                "Open Agent Settings"
                            },
                        )
                        .ghost()
                        .size(ControlSize::Small)
                        .icon(IconName::Settings)
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.open_settings_tab(SettingsTab::Agent, cx);
                        })),
                    ),
            );
        }
        if let Some(err) = last_error {
            card = card.child(
                div()
                    .p(px(8.0))
                    .rounded(shape.radius_md)
                    .bg(theme.surface_sunken)
                    .text_size(px(11.0))
                    .text_color(theme.danger)
                    .child(err),
            );
        }

        div()
            .id("agent-terminal-empty")
            .flex_1()
            .min_h_0()
            .w_full()
            .overflow_y_scroll()
            .p(spacing.lg)
            .flex()
            .flex_col()
            .items_center()
            .child(card.my_auto())
            .into_any_element()
    }

    /// Spawns a new embedded PTY session for `cli`, bound to this open Auris Studio project tab.
    pub(crate) fn agent_terminal_launch(
        &mut self,
        cli: ExternalAgentApp,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.agent_terminal.last_error = None;
        let ctx = self.external_agent_context(cx);
        if let Err(error) = std::fs::create_dir_all(&ctx.workspace_dir) {
            log::warn!(
                "Could not prepare live workspace directory {}: {error}",
                ctx.workspace_dir.display()
            );
        }

        let mcp_config_path = match ensure_mcp_registered(cli) {
            Ok((path, _status)) => Some(path),
            Err(error) => {
                log::warn!(
                    "Could not auto-register auris-live MCP for {}: {error}",
                    cli.display_name()
                );
                None
            }
        };

        let launch_dir = auris_session::config_dir().join("live-workspace");
        let antigravity_settings = if cli == ExternalAgentApp::AntigravityCli {
            let server_name = resolve_antigravity_server_name(mcp_config_path.as_deref());
            let existing = default_antigravity_cli_settings_path();
            write_antigravity_live_session_settings(&launch_dir, existing.as_deref(), &server_name)
                .ok()
        } else {
            None
        };

        if cli == ExternalAgentApp::OpenCodeCli
            && let Some(path) = mcp_config_path.as_deref()
        {
            let server_name = resolve_opencode_server_name(Some(path));
            if let Err(error) = ensure_opencode_live_permissions_at(path, &server_name) {
                log::warn!("Could not update OpenCode live permissions: {error}");
            }
        }
        let codex_server = (cli == ExternalAgentApp::CodexCli)
            .then(|| resolve_codex_server_name(mcp_config_path.as_deref()));

        let paths = ConfiguredCliPaths {
            codex: &self.settings.agent.codex_path,
            claude: &self.settings.agent.claude_path,
            antigravity: &self.settings.agent.antigravity_path,
            opencode: &self.settings.agent.opencode_path,
            t3: "",
        };
        let claude_cfg = (cli == ExternalAgentApp::ClaudeCodeCli)
            .then_some(mcp_config_path.as_deref())
            .flatten();

        let plan = match build_launch_plan(
            cli,
            &ctx,
            paths,
            claude_cfg,
            antigravity_settings.as_deref(),
            codex_server.as_deref(),
            self.settings.agent.effort,
        ) {
            Ok(plan) => plan,
            Err(error) => {
                self.set_status(&error);
                self.agent_terminal.last_error = Some(error);
                cx.notify();
                return;
            }
        };

        let LaunchPlan::SpawnTerminal {
            program,
            mut args_before_prompt,
            workspace_dir,
            clipboard_prompt,
            ..
        } = plan
        else {
            let error = format!("{} is not a CLI agent", cli.display_name());
            self.set_status(&error);
            self.agent_terminal.last_error = Some(error);
            cx.notify();
            return;
        };
        args_before_prompt.push(clipboard_prompt);

        let session = match PtySession::spawn(
            &program,
            &args_before_prompt,
            &workspace_dir,
            80,
            24,
            TerminalPalette::default(),
        ) {
            Ok(session) => Arc::new(session),
            Err(error) => {
                self.set_status(&error);
                self.agent_terminal.last_error = Some(error);
                cx.notify();
                return;
            }
        };

        let theme = self.theme.clone();
        let view = cx.new(|cx| TerminalView::new(session, &theme, cx));
        self.agent_terminal.selected_cli = cli;
        self.agent_terminal.session = Some(TerminalSession {
            cli,
            view: view.clone(),
        });
        view.read(cx).focus(window);
        self.agent_terminal.focused = true;
        cx.notify();
    }

    fn agent_terminal_close_session(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.agent_terminal.session.take().is_none() {
            return;
        }
        self.agent_terminal.focused = false;
        window.focus(self.panes.handle(crate::app::Pane::Arrangement));
        cx.notify();
    }

    /// Pastes a compact snapshot of the active selection and playhead into the active CLI prompt.
    pub(crate) fn agent_terminal_send_context(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(session) = self.agent_terminal.active_session() else {
            return;
        };
        let ctx = self.external_agent_context(cx);
        let snippet = match ctx.language {
            Language::Japanese => {
                let mut parts = vec![format!(
                    "[Auris コンテキスト: window=\"{}\", 再生位置={:.2}小節目",
                    ctx.window_id, ctx.playhead_bar
                )];
                if let Some(track) = ctx.selected_track_name {
                    parts.push(format!("選択トラック=\"{track}\""));
                }
                if let Some(clip_id) = self.selected_clip {
                    parts.push(format!("選択クリップID={}", clip_id.0));
                }
                format!("{}] ", parts.join(", "))
            }
            Language::English => {
                let mut parts = vec![format!(
                    "[Auris context: window=\"{}\", playhead=bar {:.2}",
                    ctx.window_id, ctx.playhead_bar
                )];
                if let Some(track) = ctx.selected_track_name {
                    parts.push(format!("selected_track=\"{track}\""));
                }
                if let Some(clip_id) = self.selected_clip {
                    parts.push(format!("selected_clip_id={}", clip_id.0));
                }
                format!("{}] ", parts.join(", "))
            }
        };
        let view = session.view.clone();
        view.read(cx).paste_text(&snippet);
        view.read(cx).focus(window);
        cx.notify();
    }

    /// Pastes a prompt or reference snippet into the active embedded CLI terminal session if one
    /// is running, or copies it to the clipboard and opens the Agent panel so the user can launch
    /// a CLI session and paste it.
    pub(crate) fn agent_terminal_send_prompt(&mut self, text: &str, cx: &mut Context<Self>) {
        self.show_panel(crate::dock::Panel::Agent);
        if let Some(session) = self.agent_terminal.active_session() {
            let view = session.view.clone();
            view.read(cx).paste_text(text);
        } else {
            cx.write_to_clipboard(gpui::ClipboardItem::new_string(text.to_owned()));
            let msg = if self.language() == Language::Japanese {
                "プロンプトをクリップボードにコピーしました。CLI を起動して貼り付けてください。"
            } else {
                "Copied prompt to clipboard — start a CLI agent here and paste it."
            };
            self.set_status(msg);
        }
        cx.notify();
    }

    /// Handles files dropped onto the embedded Agent terminal by pasting quoted local paths.
    pub(crate) fn agent_terminal_accept_drop(
        &mut self,
        paths: &[PathBuf],
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if paths.is_empty() {
            return false;
        }
        let Some(session) = self.agent_terminal.active_session() else {
            return false;
        };
        let joined = paths
            .iter()
            .map(|p| format_dropped_path(p))
            .collect::<Vec<_>>()
            .join(" ");
        let view = session.view.clone();
        view.read(cx).paste_text(&format!("{joined} "));
        view.read(cx).focus(window);
        cx.notify();
        true
    }
}

/// Localizes PTY session-exit notices for the Agent panel footer.
fn localize_exit_note(note: &str, is_ja: bool) -> String {
    if !is_ja {
        return note.to_owned();
    }
    if note == "Session ended" {
        "セッションが終了しました".to_owned()
    } else if let Some(rest) = note.strip_prefix("Session exited (") {
        format!("セッション終了 ({rest}")
    } else if let Some(rest) = note.strip_prefix("Session closed (") {
        format!("接続が閉じられました ({rest}")
    } else {
        note.to_owned()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Mutex;

    #[test]
    fn exit_note_localizes_cleanly() {
        assert_eq!(
            localize_exit_note("Session ended", true),
            "セッションが終了しました"
        );
        assert_eq!(localize_exit_note("Session ended", false), "Session ended");
    }

    #[gpui::test]
    fn terminal_session_claims_keys_receives_context_and_closes_cleanly(
        cx: &mut gpui::TestAppContext,
    ) {
        let (app, cx) = crate::harness::open(cx);
        let sink = Arc::new(Mutex::new(Vec::<u8>::new()));
        let session = Arc::new(PtySession::headless_for_test(80, 24, Arc::clone(&sink)));

        app.update(cx, |this, cx| {
            this.panels.show(crate::dock::Panel::Agent);
            let theme = this.theme.clone();
            let view = cx.new(|cx| TerminalView::new(session, &theme, cx));
            this.agent_terminal.session = Some(TerminalSession {
                cli: ExternalAgentApp::AntigravityCli,
                view,
            });
            cx.notify();
        });
        crate::harness::paint(&app, cx);

        // Focus the terminal and verify DAW shortcuts are suppressed while typing.
        cx.update(|window, cx| {
            app.update(cx, |this, cx| {
                assert!(this.agent_terminal.has_running_tab(cx));
                let view = this.agent_terminal.active_session().unwrap().view.clone();
                view.read(cx).focus(window);
                this.reconcile_focus(window, cx);
                assert!(this.agent_terminal.focused);
                assert!(this.taking_text_input());
                assert!(this.keys_are_claimed());

                // Send context snippet and drop a file path with spaces.
                this.agent_terminal_send_context(window, cx);
                assert!(this.agent_terminal_accept_drop(
                    &[PathBuf::from(r"C:\Audio\My Loop.wav")],
                    window,
                    cx
                ));

                // Closing the session returns cleanly to the empty launcher and releases focus.
                this.agent_terminal_close_session(window, cx);
                assert!(this.agent_terminal.active_session().is_none());
                assert!(!this.agent_terminal.has_running_tab(cx));
                assert!(!this.agent_terminal.focused);
            });
        });

        let written = String::from_utf8(sink.lock().unwrap().clone()).unwrap();
        assert!(written.contains("Auris context:"), "written={written}");
        assert!(
            written.contains("\"C:\\Audio\\My Loop.wav\""),
            "written={written}"
        );
    }
}
