//! The status bar and stable panel switches along the bottom of every editor window.
//!
//! This row carries an icon for every panel,
//! grouped by the dock it lives in — the left dock's at the left-hand end, the bottom dock's and
//! then the right dock's at the other. A press shows that panel, a press on the one already
//! showing shuts its dock, and a right-click offers to move it somewhere else.
//!
//! An icon for a panel that is *hidden* as well as for the one showing, which is the whole reason
//! the switches are here rather than on the panels themselves: a panel with no icon anywhere is a
//! panel with no way back except a menu nothing on screen mentions.

use auris_i18n::Key;

use gpui::{Context, IntoElement, MouseButton, Pixels, Point, div, prelude::*, px};

use crate::app::AurisApp;
use crate::dock::{Dock, Panel};
use crate::theme::{Metrics, Theme};
use crate::ui::context_menu::{ContextMenu, MenuCommand};
use crate::ui::widgets::{ButtonStyle, activity_indicator, button};

impl AurisApp {
    /// Renders the status bar.
    pub(crate) fn render_status_bar(
        &self,
        _width: Pixels,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let theme = self.theme.clone();
        let audio = self.session.audio_status();
        let engine = if audio.running {
            format!("{:.0} Hz · {} ch", audio.sample_rate, audio.channels)
        } else {
            self.t(Key::EngineSilent).to_string()
        };
        let background_fraction = self.background_command.as_ref().and_then(|state| {
            state.progress.as_ref().map(|progress| {
                f32::from_bits(progress.load(std::sync::atomic::Ordering::Relaxed)).clamp(0.0, 1.0)
            })
        });
        let background_running = self.background_command.is_some();
        let status = self
            .background_command
            .as_ref()
            .map(|state| state.label.clone())
            .unwrap_or_else(|| self.status.clone());
        div()
            .flex()
            .items_center()
            .gap_2()
            .h(Metrics::STATUS_HEIGHT)
            .px_2()
            // Status is a quiet chrome region; keep the editor canvas visually dominant.
            .bg(theme.surface)
            .border_t_1()
            .border_color(theme.border_subtle)
            .text_xs()
            .text_color(theme.text_muted)
            .child(self.dock_switches(Dock::Left, cx))
            .when(background_running, |bar| {
                bar.child(activity_indicator(
                    "background-command-activity",
                    theme.accent_text,
                ))
            })
            .child(
                div()
                    .flex_1()
                    .truncate()
                    // A failure was reported in the same pale grey as the sample rate beside it,
                    // in a row a user has no reason to be looking at.
                    .when(self.status_failed, |this| this.text_color(theme.danger))
                    .child(status),
            )
            .when(self.session.is_dirty(), |bar| {
                bar.child(
                    div()
                        .id("document-save-state")
                        .flex_shrink_0()
                        .max_w(px(140.0))
                        .truncate()
                        .child(self.t(Key::DocumentUnsaved))
                        .tooltip(self.tip(Key::DocumentUnsaved, "")),
                )
            })
            .children(self.soundfont_download.as_ref().map(|download| {
                div()
                    .id("soundfont-download")
                    .max_w(px(340.0))
                    .truncate()
                    .text_color(theme.accent_text)
                    .child(download.message(self.language()))
            }))
            .children(self.auto_sing.as_ref().map(|job| {
                let track = self
                    .project()
                    .track(job.track)
                    .map_or("", |track| track.name.as_str());
                div()
                    .id("synthesis-status")
                    .flex()
                    .items_center()
                    .gap_2()
                    .min_w_0()
                    .max_w_64()
                    .text_color(theme.accent_text)
                    .child(activity_indicator("synthesis-activity", theme.accent_text))
                    .child(
                        div()
                            .truncate()
                            .child(format!("{} · {track}", self.t(Key::TakeRendering))),
                    )
            }))
            .children(background_fraction.map(|fraction| {
                div()
                    .id("background-command-progress")
                    .debug_selector(|| "background-command-progress".to_owned())
                    .flex_shrink_0()
                    .text_color(theme.accent_text)
                    .child(format!("{:.0}%", fraction * 100.0))
            }))
            .when(background_running, |this| {
                this.child(button(
                    "background-command-cancel",
                    self.t(Key::Cancel),
                    ButtonStyle::Ghost,
                    false,
                    theme.danger,
                    &theme,
                    cx.listener(|this, _, window, cx| {
                        this.cancel_background_command();
                        window.focus(&this.focus);
                        cx.notify();
                    }),
                ))
            })
            // The standing offer when another writer changed the file under unsaved work:
            // the one button in the window that takes the disk's version deliberately.
            .when(self.external_change.is_some(), |this| {
                this.child(button(
                    "external-reload",
                    self.t(Key::AgentReload),
                    ButtonStyle::Normal,
                    true,
                    theme.warning,
                    &theme,
                    cx.listener(|this, _, window, cx| {
                        if let Some(path) = this.external_change.take() {
                            this.set_status(String::new());
                            this.reload_external_changes_at(path, cx);
                            window.focus(&this.focus);
                        }
                        cx.notify();
                    }),
                ))
            })
            .children(self.typing_readout(&theme))
            .children(self.live_mcp_readout(&theme, cx))
            .child(engine)
            // The bottom dock's switches before the right dock's, which is the order they sit in
            // going clockwise from the middle of the window.
            .child(self.dock_switches(Dock::Bottom, cx))
            .child(self.dock_switches(Dock::Right, cx))
    }

    /// Where the typing keyboard's hands are, while it is switched on.
    ///
    /// Nothing at all while it is off, which is the point: this is the only thing on screen that
    /// says the alphabet currently plays notes, and a readout that was always there would stop
    /// being read long before the day somebody wondered why `k` had stopped working.
    ///
    /// The octave and the velocity are shown because both are moved blind — `z` and `c` report
    /// themselves nowhere else, and a hand two octaves from where it thought it was is the usual
    /// reason a keyboard sounds wrong.
    fn typing_readout(&self, theme: &Theme) -> Option<impl IntoElement + use<>> {
        let keys = self.session.typing_keyboard();
        if !keys.enabled() {
            return None;
        }
        let velocity = (keys.velocity() * 127.0).round() as u32;
        // The wheel only when it is up, and the bend never: the wheel is a setting somebody made
        // and then forgot, which is exactly what a readout is for, and the bend is gone before
        // the eye reaches the bottom of the window.
        let wheel = if keys.wheel() > 0.0 {
            format!(" · ~{}", (keys.wheel() * 127.0).round() as u32)
        } else {
            String::new()
        };
        Some(
            div()
                .px_1()
                .rounded_sm()
                .bg(theme.surface_sunken)
                .text_color(theme.accent_text)
                .child(format!(
                    "{} · {} · {velocity}{wheel}",
                    self.t(Key::CmdMusicalTyping),
                    keys.octave_name(),
                )),
        )
    }

    /// Live MCP connection badge shown while an external agent is connected via `auris-live`.
    ///
    /// Hidden when no external client is connected so the status bar stays quiet during normal
    /// offline editing.
    fn live_mcp_readout(&self, theme: &Theme, cx: &gpui::App) -> Option<impl IntoElement + use<>> {
        let indicator = crate::live_bridge::indicator_state(cx)?;
        let label = if indicator.client_count > 1 {
            format!("MCP ({})", indicator.client_count)
        } else if let Some(name) = indicator.client_names.first() {
            format!("MCP · {name}")
        } else {
            "MCP".to_string()
        };
        let clients_text = if indicator.client_names.is_empty() {
            self.t(Key::LiveMcpUnknownClient).to_string()
        } else {
            indicator.client_names.join(", ")
        };
        let tooltip_key = if indicator.active {
            Key::LiveMcpActiveTooltip
        } else {
            Key::LiveMcpConnectedTooltip
        };
        let tooltip = self.t(tooltip_key).replace("{clients}", &clients_text);
        let marker = if indicator.active {
            activity_indicator("live-mcp-activity", theme.accent_text)
        } else {
            div()
                .flex_shrink_0()
                .size(px(6.0))
                .rounded_full()
                .bg(theme.playing)
                .into_any_element()
        };
        Some(
            div()
                .id("live-mcp-indicator")
                .debug_selector(|| "live-mcp-indicator".to_owned())
                .flex()
                .items_center()
                .gap_1()
                .flex_shrink_0()
                .max_w(px(180.0))
                .px_1p5()
                .rounded_sm()
                .bg(theme.surface_sunken)
                .text_color(if indicator.active {
                    theme.accent_text
                } else {
                    theme.text_muted
                })
                .child(marker)
                .child(div().truncate().child(label))
                .tooltip(crate::ui::tooltip::text_tip(tooltip)),
        )
    }

    /// The switches for every panel that lives in `dock`.
    pub(crate) fn dock_switches(
        &self,
        dock: Dock,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let theme = self.theme.clone();
        div().flex().items_center().gap(px(1.0)).children(
            self.panels
                .panels_in(dock)
                .map(|panel| self.panel_switch(panel, &theme, cx)),
        )
    }

    /// One panel's switch.
    fn panel_switch(
        &self,
        panel: Panel,
        theme: &Theme,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let open = self.panels.is_open(panel);
        let agent_running =
            panel == Panel::Agent && !open && self.agent_terminal.has_running_tab(cx);
        // The log is the one panel that is closed by default, so it is the one panel that has to
        // be able to say *look at me*. Nothing else on screen reports a warning, and a warning
        // nobody sees is the same as one that was never written: a font that could not be found,
        // a plugin substituted, a device that disappeared.
        let unread = match panel {
            Panel::Log if !open => crate::logbook::book().problems() > 0,
            _ => false,
        };
        // The linter's findings share the log's panel, so they share its switch: a problem in
        // the song is as easy to miss as a warning in the log, and more likely to be heard.
        let (errors, warnings, _) = self.lint.report.counts();
        let lint_mark =
            (panel == Panel::Log && !open && errors + warnings > 0).then_some(if errors > 0 {
                theme.danger
            } else {
                theme.warning
            });
        let open_problems = lint_mark.is_some() && !unread;
        let tooltip_label = self.t(self.shown_panel_label(panel)).to_string();
        let shortcut = self.keystroke_for(panel.command());

        let id = ("panel-switch", panel as usize);
        let command = atelier::Button::icon_only(id, panel.icon().source());
        div()
            .id(("panel-switch-frame", panel as usize))
            .relative()
            .flex()
            .flex_shrink_0()
            .child(
                command
                    .ghost()
                    .size(atelier::ControlSize::Small)
                    .radius(theme.atelier.shape.radius_sm)
                    .selected(open)
                    .on_click(cx.listener(move |this, _, _, cx| {
                        if open_problems {
                            this.lint.tab = crate::ui::lint::LogTab::Problems;
                        }
                        this.toggle_panel(panel);
                        cx.notify();
                    })),
            )
            .when(agent_running, |switch| {
                switch.child(
                    div()
                        .debug_selector(|| "agent-panel-state-running".to_owned())
                        .absolute()
                        .top(px(-1.0))
                        .right(px(-1.0))
                        .size(px(8.0))
                        .rounded_full()
                        .bg(theme.accent),
                )
            })
            .when_some(lint_mark.filter(|_| !unread), |switch, colour| {
                switch.child(
                    div()
                        .debug_selector(|| "lint-panel-mark".to_owned())
                        .absolute()
                        .top(px(-1.0))
                        .right(px(-1.0))
                        .size(px(7.0))
                        .rounded_full()
                        .bg(colour),
                )
            })
            .when(unread, |switch| {
                switch.child(
                    div()
                        .absolute()
                        .top_0()
                        .right_0()
                        .text_xs()
                        .text_color(theme.warning)
                        .child("!"),
                )
            })
            .tooltip(crate::ui::tooltip::tip_with_keys(tooltip_label, shortcut))
            // Where a panel is moved from. The switch is the one part of a hidden panel that is
            // still on screen, so it is the only thing a "put that over there" can be aimed at.
            .on_mouse_down(
                MouseButton::Right,
                Self::opens_menu(cx, move |this, at| this.panel_menu(panel, at)),
            )
    }

    /// The active editor's name without changing the saved dock-panel identity.
    fn shown_panel_label(&self, panel: Panel) -> Key {
        if panel == Panel::PianoRoll && self.editing_a_drum_clip() {
            Key::DrumEditor
        } else {
            panel.label()
        }
    }

    /// The menu a right-click on a panel's switch opens.
    fn panel_menu(&self, panel: Panel, anchor: Point<Pixels>) -> ContextMenu {
        let here = self.panels.dock(panel);
        let menu = Dock::ALL.into_iter().fold(
            ContextMenu::new(anchor, self.t(self.shown_panel_label(panel))),
            |menu, dock| {
                menu.toggle(
                    self.t(dock.label()),
                    MenuCommand::DockPanel { panel, dock },
                    dock == here && !self.panels.is_detached(panel),
                )
            },
        );
        // Only when there is something to hide. Offering it on a panel that is already away would
        // be a row that does nothing, next to three that say where it is.
        menu.separator().item_if(
            self.panels.is_open(panel),
            self.t(Key::HidePanel),
            MenuCommand::TogglePanel(panel),
        )
    }
}
