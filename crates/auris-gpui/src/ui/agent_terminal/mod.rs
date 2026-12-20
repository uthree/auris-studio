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
use auris_i18n::Language;
use auris_session::ExternalAgentApp;
use auris_session::external_mcp::{
    default_antigravity_cli_settings_path, ensure_mcp_registered,
    ensure_opencode_live_permissions_at, resolve_antigravity_server_name,
    resolve_codex_server_name, resolve_opencode_server_name,
    write_antigravity_live_session_settings,
};
use gpui::{
    AnyElement, Bounds, Context, Entity, IntoElement, MouseButton, Pixels, Point, SharedString,
    Window, canvas, div, prelude::*, px,
};

use self::input::format_dropped_path;
use self::pty::{PtySession, TerminalPalette};
use self::view::TerminalView;
use crate::app::AurisApp;
use crate::external_agent::{
    ConfiguredCliPaths, LaunchPlan, build_launch_plan, find_antigravity_cli, find_claude_cli,
    find_codex_launcher, find_opencode_cli,
};
use crate::settings_window::SettingsTab;
use crate::ui::context_menu::{ContextMenu, MenuCommand};

/// Supported CLI coding agents that can run inside the embedded Agent terminal.
pub(crate) const EMBEDDED_CLI_AGENTS: [ExternalAgentApp; 4] = [
    ExternalAgentApp::AntigravityCli,
    ExternalAgentApp::ClaudeCodeCli,
    ExternalAgentApp::CodexCli,
    ExternalAgentApp::OpenCodeCli,
];

/// One live terminal tab inside the Agent panel.
pub(crate) struct TerminalTab {
    /// Stable monotonic ID for GPUI element IDs.
    pub(crate) id: u64,
    /// Which CLI coding agent was launched in this tab.
    pub(crate) cli: ExternalAgentApp,
    /// Human-readable short label shown in the tab strip.
    pub(crate) label: String,
    /// GPUI entity rendering this tab's PTY grid.
    pub(crate) view: Entity<TerminalView>,
}

/// Desktop-only state for the embedded CLI terminal hosted inside `Panel::Agent`.
pub(crate) struct AgentTerminalState {
    /// Currently chosen CLI agent to spawn when starting a new tab.
    pub(crate) selected_cli: ExternalAgentApp,
    /// Open terminal session tabs.
    pub(crate) tabs: Vec<TerminalTab>,
    /// Active tab index in `tabs`.
    pub(crate) active: Option<usize>,
    /// Next unique tab ID.
    pub(crate) next_id: u64,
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
            tabs: Vec::new(),
            active: None,
            next_id: 1,
            focused: false,
            last_error: None,
            drop_bounds: Rc::new(Cell::new(None)),
            workshop: WorkshopViewState::default(),
        }
    }
}

impl AgentTerminalState {
    /// Returns the currently selected terminal tab, if any.
    pub(crate) fn active_tab(&self) -> Option<&TerminalTab> {
        self.active.and_then(|idx| self.tabs.get(idx))
    }

    /// Returns whether at least one embedded CLI terminal tab is currently running.
    pub(crate) fn has_running_tab(&self, cx: &gpui::App) -> bool {
        self.tabs
            .iter()
            .any(|tab| !tab.view.read(cx).session().is_exited())
    }

    /// Returns whether the active terminal view (or any embedded workshop candidate terminal /
    /// workshop source-chat input) holds keyboard focus in `window`.
    pub(crate) fn is_active_focused(&self, window: &Window, cx: &gpui::App) -> bool {
        self.active_tab()
            .is_some_and(|tab| tab.view.read(cx).is_focused(window))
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

/// Filters out blank or raw executable-path titles that Windows ConPTY emits by default so
/// tabs keep their concise agent labels until the CLI sets a real session title.
fn is_meaningful_tab_title(raw: &str) -> bool {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return false;
    }
    let lower = trimmed.to_ascii_lowercase();
    !(lower.ends_with(".exe")
        || lower.ends_with(".cmd")
        || lower.ends_with(".bat")
        || lower.starts_with("c:\\")
        || lower.starts_with("d:\\")
        || trimmed.starts_with('/'))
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
        // Keep every open terminal view synchronized with the active Auris theme.
        let theme_snapshot = self.theme.clone();
        for tab in &self.agent_terminal.tabs {
            tab.view.update(cx, |view, _| {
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
        let has_active_tab = self.agent_terminal.active_tab().is_some();
        let can_undo = self.session.can_undo();
        let last_error = self.agent_terminal.last_error.clone();
        let drop_bounds_slot = Rc::clone(&self.agent_terminal.drop_bounds);

        let toolbar = self.render_terminal_toolbar(
            &cli_states,
            selected_cli,
            has_active_tab,
            can_undo,
            is_ja,
            cx,
        );
        let tab_strip = self.render_terminal_tabs(is_ja, cx);
        let main_area = if let Some(tab) = self.agent_terminal.active_tab() {
            let view = tab.view.clone();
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
                let cli_to_restart = tab.cli;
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
            .when(!self.agent_terminal.tabs.is_empty(), |el| {
                el.child(tab_strip)
            })
            .child(main_area)
            .into_any_element()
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
        has_active_tab: bool,
        can_undo: bool,
        is_ja: bool,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let theme = &self.theme;
        let selected_available = cli_states
            .iter()
            .find(|(cli, _)| *cli == selected_cli)
            .is_some_and(|(_, ok)| *ok);
        let new_label = if is_ja { "起動" } else { "Start" };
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

        let start_btn = div()
            .flex_shrink_0()
            .debug_selector(|| "agent-terminal-new".to_owned())
            .child(
                Button::new("agent-terminal-new", new_label)
                    .primary()
                    .size(ControlSize::Small)
                    .icon(IconName::Plus)
                    .disabled(!selected_available)
                    .on_click(cx.listener(|this, _, window, cx| {
                        let cli = this.agent_terminal.selected_cli;
                        this.agent_terminal_launch(cli, window, cx);
                    })),
            );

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
            .child(start_btn)
            .child(div().flex_1().min_w(px(4.0)))
            .children(workshop_btn)
            .child(popout_btn);

        let active_row = has_active_tab.then(|| {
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
                        .child(div().w(px(6.0)).h(px(6.0)).rounded_full().bg(theme.accent))
                        .child(
                            div()
                                .text_size(px(10.5))
                                .text_color(theme.text_faint)
                                .child("auris-live"),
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

    fn render_terminal_tabs(
        &self,
        is_ja: bool,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let theme = &self.theme;
        let active_idx = self.agent_terminal.active;
        let mut strip = div()
            .id("agent-terminal-tabs")
            .w_full()
            .flex_shrink_0()
            .px(px(6.0))
            .py(px(4.0))
            .bg(theme.surface_raised)
            .border_b_1()
            .border_color(theme.border_subtle)
            .overflow_x_scroll()
            .flex()
            .items_center()
            .gap(px(4.0));

        for (idx, tab) in self.agent_terminal.tabs.iter().enumerate() {
            let is_active = active_idx == Some(idx);
            let tab_id = tab.id;
            let title = tab
                .view
                .read(cx)
                .session()
                .title()
                .filter(|t| is_meaningful_tab_title(t))
                .unwrap_or_else(|| tab.label.clone());
            let exited = tab.view.read(cx).session().is_exited();
            let display_title = if exited {
                if is_ja {
                    format!("{title}（終了）")
                } else {
                    format!("{title} (ended)")
                }
            } else {
                title
            };
            let label_width = estimate_tab_label_width(&display_title);

            strip = strip.child(
                div()
                    .id(SharedString::from(format!("agent-term-tab-{tab_id}")))
                    .flex_shrink_0()
                    .px(px(8.0))
                    .py(px(3.0))
                    .rounded(px(5.0))
                    .bg(if is_active {
                        theme.surface_sunken
                    } else {
                        gpui::transparent_black()
                    })
                    .border_1()
                    .border_color(if is_active {
                        theme.border
                    } else {
                        gpui::transparent_black()
                    })
                    .flex()
                    .items_center()
                    .gap(px(6.0))
                    .cursor_pointer()
                    .hover(|s| {
                        if is_active {
                            s
                        } else {
                            s.bg(theme.surface_hover)
                        }
                    })
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(move |this, _, window, cx| {
                            if let Some(pos) =
                                this.agent_terminal.tabs.iter().position(|t| t.id == tab_id)
                            {
                                this.agent_terminal.active = Some(pos);
                                if let Some(active) = this.agent_terminal.active_tab() {
                                    active.view.read(cx).focus(window);
                                }
                                cx.notify();
                            }
                            cx.stop_propagation();
                        }),
                    )
                    .child(
                        div()
                            .w(px(6.0))
                            .h(px(6.0))
                            .flex_shrink_0()
                            .rounded_full()
                            .bg(if exited {
                                theme.text_faint
                            } else if is_active {
                                theme.accent
                            } else {
                                theme.accent.opacity(0.6)
                            }),
                    )
                    .child(
                        div()
                            .w(label_width)
                            .h(px(16.0))
                            .text_size(px(11.0))
                            .text_color(if is_active {
                                theme.text
                            } else {
                                theme.text_muted
                            })
                            .child(crate::ui::picker_label::bounded_picker_label(display_title)),
                    )
                    .child(
                        div()
                            .id(SharedString::from(format!("agent-term-close-{tab_id}")))
                            .flex_shrink_0()
                            .px(px(3.0))
                            .rounded(px(3.0))
                            .text_size(px(11.0))
                            .text_color(theme.text_faint)
                            .hover(|s| s.bg(theme.surface_hover).text_color(theme.text))
                            .on_mouse_down(
                                MouseButton::Left,
                                cx.listener(move |this, _, window, cx| {
                                    this.agent_terminal_close_tab(tab_id, window, cx);
                                    cx.stop_propagation();
                                }),
                            )
                            .child("×"),
                    ),
            );
        }

        strip = strip.child(
            div().flex_shrink_0().child(
                Button::icon_only("agent-term-quick-add", IconName::Plus)
                    .ghost()
                    .size(ControlSize::Small)
                    .tooltip(if is_ja {
                        "新しいターミナルタブを開く"
                    } else {
                        "Open another CLI tab"
                    })
                    .on_click(cx.listener(|this, _, window, cx| {
                        let cli = this.agent_terminal.selected_cli;
                        this.agent_terminal_launch(cli, window, cx);
                    })),
            ),
        );

        strip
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
            .justify_center()
            .child(card)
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
        ) {
            Ok(plan) => plan,
            Err(error) => {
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
            self.agent_terminal.last_error =
                Some(format!("{} is not a CLI agent", cli.display_name()));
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
                self.agent_terminal.last_error = Some(error);
                cx.notify();
                return;
            }
        };

        let theme = self.theme.clone();
        let view = cx.new(|cx| TerminalView::new(session, &theme, cx));
        let id = self.agent_terminal.next_id;
        self.agent_terminal.next_id += 1;
        let label = format!("{} #{id}", cli_short_label(cli));
        self.agent_terminal.tabs.push(TerminalTab {
            id,
            cli,
            label,
            view: view.clone(),
        });
        let idx = self.agent_terminal.tabs.len() - 1;
        self.agent_terminal.active = Some(idx);
        view.read(cx).focus(window);
        self.agent_terminal.focused = true;
        cx.notify();
    }

    fn agent_terminal_close_tab(
        &mut self,
        tab_id: u64,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(pos) = self.agent_terminal.tabs.iter().position(|t| t.id == tab_id) else {
            return;
        };
        self.agent_terminal.tabs.remove(pos);
        if self.agent_terminal.tabs.is_empty() {
            self.agent_terminal.active = None;
            self.agent_terminal.focused = false;
            window.focus(self.panes.handle(crate::app::Pane::Arrangement));
        } else {
            let next = pos.min(self.agent_terminal.tabs.len() - 1);
            self.agent_terminal.active = Some(next);
            if let Some(tab) = self.agent_terminal.active_tab() {
                tab.view.read(cx).focus(window);
            }
        }
        cx.notify();
    }

    /// Pastes a compact snapshot of the active selection and playhead into the active CLI prompt.
    pub(crate) fn agent_terminal_send_context(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(tab) = self.agent_terminal.active_tab() else {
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
        let view = tab.view.clone();
        view.read(cx).paste_text(&snippet);
        view.read(cx).focus(window);
        cx.notify();
    }

    /// Pastes a prompt or reference snippet into the active embedded CLI terminal tab if one is
    /// running, or copies it to the clipboard and opens the Agent panel so the user can launch a
    /// CLI session and paste it.
    pub(crate) fn agent_terminal_send_prompt(&mut self, text: &str, cx: &mut Context<Self>) {
        self.show_panel(crate::dock::Panel::Agent);
        if let Some(tab) = self.agent_terminal.active_tab() {
            let view = tab.view.clone();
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
        let Some(tab) = self.agent_terminal.active_tab() else {
            return false;
        };
        let joined = paths
            .iter()
            .map(|p| format_dropped_path(p))
            .collect::<Vec<_>>()
            .join(" ");
        let view = tab.view.clone();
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

/// Computes a bounded width for one tab's `bounded_picker_label` so short tab labels stay compact
/// while long UTF-8/Japanese titles ellipsize cleanly without widening the strip.
fn estimate_tab_label_width(title: &str) -> Pixels {
    let units: f32 = title
        .chars()
        .map(|ch| if ch.is_ascii() { 6.6 } else { 11.4 })
        .sum();
    px((units + 8.0).clamp(48.0, 148.0))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Mutex;

    #[test]
    fn exit_note_and_tab_label_width_behave_cleanly() {
        assert_eq!(
            localize_exit_note("Session ended", true),
            "セッションが終了しました"
        );
        assert_eq!(localize_exit_note("Session ended", false), "Session ended");
        assert!(estimate_tab_label_width("Codex #1") < px(100.0));
        assert_eq!(
            estimate_tab_label_width("非常に長い日本語のセッションタイトルが続く場合"),
            px(148.0)
        );
    }

    #[gpui::test]
    fn terminal_tab_claims_keys_and_receives_context_and_dropped_paths(
        cx: &mut gpui::TestAppContext,
    ) {
        let (app, cx) = crate::harness::open(cx);
        let sink = Arc::new(Mutex::new(Vec::<u8>::new()));
        let session = Arc::new(PtySession::headless_for_test(80, 24, Arc::clone(&sink)));

        app.update(cx, |this, cx| {
            this.panels.show(crate::dock::Panel::Agent);
            let theme = this.theme.clone();
            let view = cx.new(|cx| TerminalView::new(session, &theme, cx));
            this.agent_terminal.tabs.push(TerminalTab {
                id: 1,
                cli: ExternalAgentApp::AntigravityCli,
                label: "Antigravity #1".into(),
                view,
            });
            this.agent_terminal.active = Some(0);
            cx.notify();
        });
        crate::harness::paint(&app, cx);

        // Focus the terminal and verify DAW shortcuts are suppressed while typing.
        cx.update(|window, cx| {
            app.update(cx, |this, cx| {
                let view = this.agent_terminal.active_tab().unwrap().view.clone();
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
