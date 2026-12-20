//! Full-window AI Workshop view powered by the embedded CLI coding-agent terminal.
//!
//! Combines a compact, live-updating project mini-timeline and work-in-progress audition player
//! above the full-width embedded CLI terminal. Switching to the full DAW editor keeps the same
//! live `Session` and running CLI terminal tabs without interruption.

use std::cell::Cell;
use std::rc::Rc;

use atelier::{Button, ControlSize, IconName};
use auris_i18n::{Key, Language};
use auris_session::prelude::*;
use gpui::{
    AnyElement, Bounds, Context, Hsla, IntoElement, MouseButton, MouseDownEvent, Pixels,
    SharedString, Window, canvas, div, fill, point, prelude::*, px, size,
};

use super::{EMBEDDED_CLI_AGENTS, is_cli_available};
use crate::app::{AurisApp, Pane};
use crate::dock::Panel;
use crate::external_agent::ConfiguredCliPaths;

/// Width of the track-label column to the left of the compact mini-timeline canvas.
const MINI_HEADER_WIDTH: Pixels = px(124.0);
/// Height of the bar-number ruler at the top of the mini-timeline.
const MINI_RULER_HEIGHT: Pixels = px(18.0);
/// Height of each track row in the mini-timeline.
const MINI_ROW_HEIGHT: Pixels = px(22.0);
/// Maximum visible height of the scrollable mini-timeline track area.
const MINI_MAX_LANES_HEIGHT: Pixels = px(132.0);
/// Minimum timeline span shown in the mini-timeline (4 bars in 4/4).
const MIN_TIMELINE_TICKS: i64 = TICKS_PER_QUARTER * 16;

/// State owned by the CLI-based AI Workshop view on each project tab.
pub(crate) struct WorkshopViewState {
    /// Whether this tab is currently showing the full-window AI Workshop view.
    pub(crate) active: bool,
    /// Whether the compact multi-track mini-timeline is expanded below the player bar.
    pub(crate) timeline_expanded: bool,
    /// Last painted bounds of the mini-timeline canvas (used for click-to-seek).
    timeline_bounds: Rc<Cell<Option<Bounds<Pixels>>>>,
    /// Last painted bounds of the player scrubber track (used for click-to-seek).
    scrubber_bounds: Rc<Cell<Option<Bounds<Pixels>>>>,
}

impl Default for WorkshopViewState {
    fn default() -> Self {
        Self {
            active: false,
            timeline_expanded: true,
            timeline_bounds: Rc::new(Cell::new(None)),
            scrubber_bounds: Rc::new(Cell::new(None)),
        }
    }
}

/// One note rendered inside a compact mini-timeline clip.
struct MiniNote {
    start: i64,
    end: i64,
    pitch: u8,
}

/// One clip rendered on a mini-timeline track lane.
struct MiniClip {
    start: i64,
    end: i64,
    notes: Vec<MiniNote>,
}

/// Snapshot of one non-bus track for the mini-timeline canvas.
struct MiniTrackLane {
    id: TrackId,
    name: String,
    color: Hsla,
    muted: bool,
    clips: Vec<MiniClip>,
}

/// Formats `seconds` as `mm:ss` (clamped at zero).
pub(crate) fn format_clock(seconds: f64) -> String {
    let total = seconds.max(0.0).floor() as u64;
    let minutes = total / 60;
    let secs = total % 60;
    format!("{minutes:02}:{secs:02}")
}

/// Computes the total tick span displayed by the compact mini-timeline.
///
/// Rounds up to at least `MIN_TIMELINE_TICKS` (4 bars) and aligns to a whole bar boundary so the
/// ruler stays clean as clips grow.
pub(crate) fn workshop_timeline_end_ticks(project: &Project) -> Ticks {
    let raw = project.end_tick().0.max(MIN_TIMELINE_TICKS);
    let sig = project.signatures.signature_at(Ticks::ZERO);
    let bar_len = sig.ticks_per_bar().0.max(TICKS_PER_QUARTER);
    let bars = (raw + bar_len - 1) / bar_len;
    Ticks((bars.max(4)) * bar_len)
}

/// Maps a window-space X coordinate inside `bounds` to a playback tick in `0..=total_ticks`.
pub(crate) fn tick_for_x(x: Pixels, bounds: Bounds<Pixels>, total_ticks: Ticks) -> Ticks {
    let width = f32::from(bounds.size.width);
    if width <= 1.0 || total_ticks.0 <= 0 {
        return Ticks::ZERO;
    }
    let ratio = ((f32::from(x) - f32::from(bounds.origin.x)) / width).clamp(0.0, 1.0);
    Ticks((f64::from(ratio) * total_ticks.0 as f64).round() as i64)
}

/// Collects `(1-based bar number, start tick)` boundaries across `0..=end_tick`.
pub(crate) fn bar_ticks_in_range(signatures: &SignatureMap, end_tick: Ticks) -> Vec<(u32, Ticks)> {
    let mut bars = Vec::new();
    let mut tick = Ticks::ZERO;
    let mut bar = 1u32;
    while tick <= end_tick {
        bars.push((bar, tick));
        let step = signatures
            .signature_at(tick)
            .ticks_per_bar()
            .0
            .max(TICKS_PER_QUARTER);
        tick = Ticks(tick.0 + step);
        bar += 1;
        if bars.len() > 512 {
            break;
        }
    }
    bars
}

/// Extracts compact clip/note snapshots for every playable track in `project`.
fn collect_mini_lanes(project: &Project, theme: &crate::theme::Theme) -> Vec<MiniTrackLane> {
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
                            .map(|note| MiniNote {
                                start: start + note.start.0,
                                end: start + note.start.0 + note.length.0.max(1),
                                pitch: note.pitch,
                            })
                            .collect();
                        clips.push(MiniClip { start, end, notes });
                    }
                }
            }
            TrackKind::Audio(audio) => {
                for clip in &audio.clips {
                    let start = clip.start.0;
                    let end = (start + project.audio_clip_sounding_ticks(clip).0)
                        .max(start + TICKS_PER_QUARTER);
                    clips.push(MiniClip {
                        start,
                        end,
                        notes: Vec::new(),
                    });
                }
            }
            TrackKind::Bus => {}
        }
        lanes.push(MiniTrackLane {
            id: track.id,
            name: track.name.clone(),
            color,
            muted: track.mixer.mute,
            clips,
        });
    }
    lanes
}

impl AurisApp {
    /// Enters the CLI-powered AI Workshop view for the current project tab.
    pub(crate) fn open_cli_workshop(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.project_chooser = None;
        self.agent_terminal.workshop.active = true;
        self.show_panel(Panel::Agent);

        // On real desktop runs, auto-launch the selected (or first installed) CLI when entering an
        // empty workshop so the user can start conversing immediately. Keep headless unit tests
        // free of real child processes.
        if !cfg!(test) && self.agent_terminal.tabs.is_empty() {
            let paths = ConfiguredCliPaths {
                codex: &self.settings.agent.codex_path,
                claude: &self.settings.agent.claude_path,
                antigravity: &self.settings.agent.antigravity_path,
                opencode: &self.settings.agent.opencode_path,
                t3: "",
            };
            let chosen = if is_cli_available(self.agent_terminal.selected_cli, paths) {
                Some(self.agent_terminal.selected_cli)
            } else {
                EMBEDDED_CLI_AGENTS
                    .into_iter()
                    .find(|&cli| is_cli_available(cli, paths))
            };
            if let Some(cli) = chosen {
                self.agent_terminal.selected_cli = cli;
                self.agent_terminal_launch(cli, window, cx);
            }
        } else if let Some(tab) = self.agent_terminal.active_tab() {
            tab.view.read(cx).focus(window);
        }
        cx.notify();
    }

    /// Leaves the AI Workshop view into the full DAW editor while keeping the live session and
    /// active CLI terminal tabs open in the Agent dock panel.
    pub(crate) fn open_workshop_in_editor(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.agent_terminal.workshop.active = false;
        self.show_panel(Panel::Agent);
        self.focus_pane(Pane::Arrangement, window);
        cx.notify();
    }

    /// Returns from the AI Workshop to the start screen (preserving return-to-editor if dirty).
    pub(crate) fn leave_cli_workshop_to_start(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.session.stop();
        self.agent_terminal.workshop.active = false;
        if self.session.is_dirty() || self.session.path().is_some() {
            self.show_editor_start(window, cx);
        } else {
            self.show_project_chooser(window, cx);
        }
    }

    /// Renders the full-window CLI-powered AI Workshop view.
    pub(crate) fn render_cli_workshop(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        self.reconcile_focus(window, cx);

        let theme = self.theme.clone();
        let is_ja = self.language() == Language::Japanese;
        let project_tabs = self.render_project_tabs(window, cx);
        let prompt = self.render_prompt(window, cx);

        let title_text = {
            let doc = self.session.document_title();
            let base = self.t(Key::WorkshopTitle);
            if self.session.path().is_some() || self.session.is_dirty() {
                format!("{doc} — {base}")
            } else {
                base.to_string()
            }
        };
        let back_label = if is_ja { "スタート" } else { "Start" };
        let open_editor_label = if is_ja {
            "エディターで開く"
        } else {
            "Open in Editor"
        };

        let back_btn = Button::new("workshop-back", back_label)
            .ghost()
            .size(ControlSize::Small)
            .icon(IconName::ChevronLeft)
            .on_click(cx.listener(|this, _, window, cx| {
                this.leave_cli_workshop_to_start(window, cx);
            }));
        let editor_btn = Button::new("workshop-open-editor", open_editor_label)
            .primary()
            .size(ControlSize::Small)
            .on_click(cx.listener(|this, _, window, cx| {
                this.open_workshop_in_editor(window, cx);
            }));

        let titlebar = crate::titlebar::bar(
            window,
            &theme,
            crate::titlebar::Parts::new("song-workshop-title", title_text)
                .leading(
                    div()
                        .debug_selector(|| "song-back".to_owned())
                        .child(back_btn),
                )
                .trailing(
                    div()
                        .debug_selector(|| "workshop-open-editor".to_owned())
                        .pr(px(6.0))
                        .child(editor_btn),
                ),
            crate::titlebar::controls(
                window,
                &theme,
                cx.listener(|this, _, window, cx| this.close_project_window(window, cx)),
            ),
        );

        let preview_section = self.render_workshop_preview_section(is_ja, cx);
        let terminal_body = self.render_agent_terminal_body(window, cx);
        let status_strip = self.render_workshop_status_strip(is_ja);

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
            .on_drop(
                cx.listener(|this, paths: &gpui::ExternalPaths, window, cx| {
                    if this.agent_terminal_accept_drop(paths.paths(), window, cx) {
                        cx.stop_propagation();
                    } else {
                        this.accept_drop(paths.paths().to_vec(), this.playhead_ticks(), cx);
                    }
                }),
            )
            .on_action(
                cx.listener(|this, _: &crate::actions::SaveProject, window, cx| {
                    this.save(window, cx);
                }),
            )
            .on_action(
                cx.listener(|this, _: &crate::actions::SaveProjectAs, window, cx| {
                    this.save_as(window, cx);
                }),
            )
            .on_action(cx.listener(|this, _: &crate::actions::Undo, _, cx| {
                if !this.agent_terminal.focused {
                    this.undo();
                    cx.notify();
                }
            }))
            .on_action(cx.listener(|this, _: &crate::actions::Redo, _, cx| {
                if !this.agent_terminal.focused {
                    this.redo();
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
            .child(preview_section)
            .child(
                div()
                    .flex_1()
                    .min_h_0()
                    .w_full()
                    .flex()
                    .flex_col()
                    .child(terminal_body),
            )
            .child(status_strip)
            .children(crate::titlebar::resize_handles(window))
            .children(prompt)
            .into_any_element()
    }

    fn render_workshop_preview_section(
        &self,
        is_ja: bool,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let theme = self.theme.clone();
        let project = self.project();
        let playing = self.is_playing();
        let playhead = self.playhead_ticks();
        let total_ticks = workshop_timeline_end_ticks(project);
        let song_end_ticks = project.end_tick();
        let playhead_sec = project.tempo_map.ticks_to_seconds(playhead).0;
        let total_sec = project
            .tempo_map
            .ticks_to_seconds(song_end_ticks.max(Ticks(TICKS_PER_QUARTER * 4)))
            .0;
        let (bar, beat, _) = project.signatures.bar_beat_at(playhead);
        let bpm = project.tempo_map.bpm_at(playhead).round() as u32;
        let sig = project.signatures.signature_at(playhead);
        let key_name = String::from(project.harmony.key_at(playhead));
        let looping = project.loop_enabled;
        let loop_range = project.loop_region;
        let can_undo = self.session.can_undo();
        let can_redo = self.session.can_redo();
        let expanded = self.agent_terminal.workshop.timeline_expanded;

        let lanes = collect_mini_lanes(project, &theme);
        let track_count = lanes.len();
        let has_any_clips = lanes.iter().any(|lane| !lane.clips.is_empty());
        let progress_ratio = if total_ticks.0 > 0 {
            (playhead.0 as f32 / total_ticks.0 as f32).clamp(0.0, 1.0)
        } else {
            0.0
        };

        let scrubber_slot = Rc::clone(&self.agent_terminal.workshop.scrubber_bounds);
        let scrubber_for_click = Rc::clone(&self.agent_terminal.workshop.scrubber_bounds);

        let play_label = if playing {
            if is_ja { "一時停止" } else { "Pause" }
        } else if is_ja {
            "試聴再生"
        } else {
            "Play"
        };
        let rewind_label = if is_ja { "先頭" } else { "Start" };
        let loop_label = if is_ja { "ループ" } else { "Loop" };
        let undo_label = if is_ja { "戻す" } else { "Undo" };
        let redo_label = if is_ja { "やり直す" } else { "Redo" };
        let timeline_toggle_label = if expanded {
            if is_ja {
                "タイムラインを畳む"
            } else {
                "Hide Timeline"
            }
        } else if is_ja {
            "タイムラインを表示"
        } else {
            "Show Timeline"
        };

        let meta_summary = format!(
            "{bpm} BPM · {}/{} · {key_name} · {} {}",
            sig.numerator,
            sig.denominator,
            track_count,
            if is_ja { "トラック" } else { "tracks" }
        );
        let time_readout = format!(
            "{} / {}  Bar {}.{}",
            format_clock(playhead_sec),
            format_clock(total_sec),
            bar,
            beat
        );

        let player_row = div()
            .id("workshop-player-bar")
            .debug_selector(|| "workshop-player-bar".to_owned())
            .w_full()
            .px(px(12.0))
            .py(px(7.0))
            .flex()
            .flex_wrap()
            .items_center()
            .gap(px(8.0))
            .child(
                div()
                    .id("workshop-play")
                    .debug_selector(|| "workshop-play".to_owned())
                    .px(px(10.0))
                    .py(px(4.0))
                    .rounded(px(5.0))
                    .bg(if playing {
                        theme.accent
                    } else {
                        theme.surface_sunken
                    })
                    .border_1()
                    .border_color(if playing { theme.accent } else { theme.border })
                    .text_size(px(11.5))
                    .text_color(if playing {
                        theme.text_on_accent
                    } else {
                        theme.text
                    })
                    .cursor_pointer()
                    .hover(|s| {
                        if playing {
                            s.opacity(0.9)
                        } else {
                            s.bg(theme.surface_hover)
                        }
                    })
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(|this, _, _, cx| {
                            this.toggle_play(cx);
                            cx.stop_propagation();
                            cx.notify();
                        }),
                    )
                    .child(format!("{} {play_label}", if playing { "⏸" } else { "▶" })),
            )
            .child(
                div()
                    .id("workshop-rewind")
                    .px(px(8.0))
                    .py(px(4.0))
                    .rounded(px(5.0))
                    .border_1()
                    .border_color(theme.border_subtle)
                    .text_size(px(11.0))
                    .text_color(theme.text_muted)
                    .cursor_pointer()
                    .hover(|s| s.bg(theme.surface_hover).text_color(theme.text))
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(|this, _, _, cx| {
                            this.seek(Ticks::ZERO);
                            cx.stop_propagation();
                            cx.notify();
                        }),
                    )
                    .child(format!("⏮ {rewind_label}")),
            )
            .child(
                div()
                    .id("workshop-loop")
                    .px(px(8.0))
                    .py(px(4.0))
                    .rounded(px(5.0))
                    .border_1()
                    .border_color(if looping {
                        theme.accent
                    } else {
                        theme.border_subtle
                    })
                    .bg(if looping {
                        theme.accent_soft
                    } else {
                        gpui::transparent_black()
                    })
                    .text_size(px(11.0))
                    .text_color(if looping {
                        theme.accent_text
                    } else {
                        theme.text_muted
                    })
                    .cursor_pointer()
                    .hover(|s| s.bg(theme.surface_hover))
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(move |this, _, _, cx| {
                            this.session.set_loop_enabled(!looping);
                            cx.stop_propagation();
                            cx.notify();
                        }),
                    )
                    .child(loop_label),
            )
            // Compact scrubber bar + time readout
            .child(
                div()
                    .flex_1()
                    .min_w(px(180.0))
                    .flex()
                    .items_center()
                    .gap(px(8.0))
                    .child(
                        div()
                            .id("workshop-scrubber")
                            .debug_selector(|| "workshop-scrubber".to_owned())
                            .relative()
                            .flex_1()
                            .h(px(14.0))
                            .flex()
                            .items_center()
                            .cursor_pointer()
                            .on_mouse_down(
                                MouseButton::Left,
                                cx.listener(move |this, event: &MouseDownEvent, _, cx| {
                                    if let Some(bounds) = scrubber_for_click.get() {
                                        let target =
                                            tick_for_x(event.position.x, bounds, total_ticks);
                                        this.seek(target);
                                        cx.notify();
                                    }
                                    cx.stop_propagation();
                                }),
                            )
                            .child(
                                canvas(
                                    |_, _, _| (),
                                    move |bounds, _, _, _| {
                                        scrubber_slot.set(Some(bounds));
                                    },
                                )
                                .absolute()
                                .inset_0(),
                            )
                            .child(
                                div()
                                    .relative()
                                    .w_full()
                                    .h(px(5.0))
                                    .rounded_full()
                                    .bg(theme.surface_sunken)
                                    .overflow_hidden()
                                    .child(
                                        div()
                                            .h_full()
                                            .w(gpui::relative(progress_ratio))
                                            .bg(theme.accent),
                                    ),
                            ),
                    )
                    .child(
                        div()
                            .text_size(px(11.0))
                            .text_color(theme.text_muted)
                            .whitespace_nowrap()
                            .child(time_readout),
                    ),
            )
            .child(
                div()
                    .text_size(px(11.0))
                    .text_color(theme.text_faint)
                    .whitespace_nowrap()
                    .child(meta_summary),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(4.0))
                    .child(
                        div()
                            .id("workshop-undo")
                            .px(px(6.0))
                            .py(px(3.0))
                            .rounded(px(4.0))
                            .border_1()
                            .border_color(theme.border_subtle)
                            .text_size(px(11.0))
                            .text_color(if can_undo {
                                theme.text_muted
                            } else {
                                theme.text_faint
                            })
                            .when(can_undo, |el| {
                                el.cursor_pointer()
                                    .hover(|s| s.bg(theme.surface_hover).text_color(theme.text))
                                    .on_mouse_down(
                                        MouseButton::Left,
                                        cx.listener(|this, _, _, cx| {
                                            this.undo();
                                            cx.stop_propagation();
                                            cx.notify();
                                        }),
                                    )
                            })
                            .child(undo_label),
                    )
                    .child(
                        div()
                            .id("workshop-redo")
                            .px(px(6.0))
                            .py(px(3.0))
                            .rounded(px(4.0))
                            .border_1()
                            .border_color(theme.border_subtle)
                            .text_size(px(11.0))
                            .text_color(if can_redo {
                                theme.text_muted
                            } else {
                                theme.text_faint
                            })
                            .when(can_redo, |el| {
                                el.cursor_pointer()
                                    .hover(|s| s.bg(theme.surface_hover).text_color(theme.text))
                                    .on_mouse_down(
                                        MouseButton::Left,
                                        cx.listener(|this, _, _, cx| {
                                            this.redo();
                                            cx.stop_propagation();
                                            cx.notify();
                                        }),
                                    )
                            })
                            .child(redo_label),
                    )
                    .child(
                        div()
                            .id("workshop-toggle-timeline")
                            .debug_selector(|| "workshop-toggle-timeline".to_owned())
                            .px(px(7.0))
                            .py(px(3.0))
                            .rounded(px(4.0))
                            .border_1()
                            .border_color(theme.border_subtle)
                            .text_size(px(11.0))
                            .text_color(theme.text_muted)
                            .cursor_pointer()
                            .hover(|s| s.bg(theme.surface_hover).text_color(theme.text))
                            .on_mouse_down(
                                MouseButton::Left,
                                cx.listener(|this, _, _, cx| {
                                    this.agent_terminal.workshop.timeline_expanded =
                                        !this.agent_terminal.workshop.timeline_expanded;
                                    cx.stop_propagation();
                                    cx.notify();
                                }),
                            )
                            .child(timeline_toggle_label),
                    ),
            );

        let mini_timeline = expanded.then(|| {
            self.render_workshop_mini_timeline(
                lanes,
                has_any_clips,
                total_ticks,
                playhead,
                looping.then_some(loop_range).flatten(),
                is_ja,
                cx,
            )
        });

        div()
            .id("workshop-preview-section")
            .debug_selector(|| "workshop-preview-section".to_owned())
            .w_full()
            .flex_shrink_0()
            .bg(theme.surface_raised)
            .border_b_1()
            .border_color(theme.border_subtle)
            .flex()
            .flex_col()
            .child(player_row)
            .children(mini_timeline)
    }

    #[expect(
        clippy::too_many_arguments,
        reason = "compact snapshot bundle for the workshop mini-timeline"
    )]
    fn render_workshop_mini_timeline(
        &self,
        lanes: Vec<MiniTrackLane>,
        has_any_clips: bool,
        total_ticks: Ticks,
        playhead: Ticks,
        loop_range: Option<(Ticks, Ticks)>,
        is_ja: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let theme = self.theme.clone();
        if !has_any_clips {
            let empty_text = if is_ja {
                "ミニタイムライン: まだクリップがありません — 下の CLI エージェントに作りたい曲を伝えると、進行中のトラックとノートがここにリアルタイム表示されます。"
            } else {
                "Mini-timeline: no clips yet — describe your song to the CLI agent below and live tracks & notes will appear here as it composes."
            };
            return div()
                .id("workshop-mini-timeline-empty")
                .debug_selector(|| "workshop-mini-timeline".to_owned())
                .w_full()
                .px(px(12.0))
                .py(px(6.0))
                .border_t_1()
                .border_color(theme.border_subtle)
                .bg(theme.surface_sunken)
                .text_size(px(11.0))
                .text_color(theme.text_faint)
                .child(empty_text)
                .into_any_element();
        }

        let project = self.project();
        let bars = bar_ticks_in_range(&project.signatures, total_ticks);
        let section_spans = project.sections.spans_in(Ticks::ZERO, total_ticks);
        let has_sections = !section_spans.is_empty();

        // Section jump strip (only when the song defines sections).
        let section_bar = has_sections.then(|| {
            let mut strip = div()
                .relative()
                .w_full()
                .h(px(20.0))
                .border_b_1()
                .border_color(theme.border_subtle);
            for (idx, span) in section_spans.into_iter().enumerate() {
                let left = (span.start.0 as f32 / total_ticks.0 as f32).clamp(0.0, 1.0);
                let width = ((span.end.0 - span.start.0).max(0) as f32 / total_ticks.0 as f32)
                    .clamp(0.02, 1.0 - left);
                let active = playhead >= span.start && playhead < span.end;
                let seek_to = span.start;
                let label = if project.sections.repeats(&span.label) > 1 {
                    format!("{} {}", span.label, span.instance)
                } else {
                    span.label
                };
                strip = strip.child(
                    div()
                        .id(("workshop-section", idx))
                        .absolute()
                        .left(gpui::relative(left))
                        .w(gpui::relative(width))
                        .h_full()
                        .px(px(4.0))
                        .flex()
                        .items_center()
                        .border_r_1()
                        .border_color(theme.border_subtle)
                        .bg(if active {
                            theme.accent_soft
                        } else {
                            theme.surface
                        })
                        .text_size(px(10.0))
                        .text_color(if active {
                            theme.accent_text
                        } else {
                            theme.text_muted
                        })
                        .overflow_hidden()
                        .whitespace_nowrap()
                        .cursor_pointer()
                        .hover(|s| s.bg(theme.surface_hover))
                        .on_mouse_down(
                            MouseButton::Left,
                            cx.listener(move |this, _, _, cx| {
                                this.seek(seek_to);
                                cx.stop_propagation();
                                cx.notify();
                            }),
                        )
                        .child(label),
                );
            }
            div()
                .w_full()
                .flex()
                .child(
                    div()
                        .w(MINI_HEADER_WIDTH)
                        .flex_shrink_0()
                        .h(px(20.0))
                        .px(px(8.0))
                        .flex()
                        .items_center()
                        .border_r_1()
                        .border_b_1()
                        .border_color(theme.border_subtle)
                        .text_size(px(10.0))
                        .text_color(theme.text_faint)
                        .child(if is_ja { "セクション" } else { "Sections" }),
                )
                .child(div().flex_1().min_w_0().child(strip))
        });

        let lane_count = lanes.len();
        let total_lanes_height = MINI_ROW_HEIGHT * lane_count as f32;
        let visible_height = total_lanes_height.min(MINI_MAX_LANES_HEIGHT);

        let mut headers = div()
            .w(MINI_HEADER_WIDTH)
            .flex_shrink_0()
            .flex()
            .flex_col()
            .border_r_1()
            .border_color(theme.border_subtle);
        for (idx, lane) in lanes.iter().enumerate() {
            let track_id = lane.id;
            let muted = lane.muted;
            let dot_color = if muted {
                lane.color.opacity(0.35)
            } else {
                lane.color
            };
            headers = headers.child(
                div()
                    .id(("workshop-mini-track", idx))
                    .w_full()
                    .h(MINI_ROW_HEIGHT)
                    .px(px(8.0))
                    .flex()
                    .items_center()
                    .gap(px(5.0))
                    .border_b_1()
                    .border_color(theme.border_subtle.opacity(0.5))
                    .cursor_pointer()
                    .hover(|s| s.bg(theme.surface_hover))
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(move |this, _, _, cx| {
                            this.toggle_mute(track_id);
                            cx.stop_propagation();
                            cx.notify();
                        }),
                    )
                    .child(
                        div()
                            .size(px(7.0))
                            .rounded_full()
                            .bg(dot_color)
                            .flex_shrink_0(),
                    )
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .overflow_hidden()
                            .text_ellipsis()
                            .whitespace_nowrap()
                            .text_size(px(10.5))
                            .text_color(if muted {
                                theme.text_faint
                            } else {
                                theme.text_muted
                            })
                            .child(lane.name.clone()),
                    )
                    .when(muted, |row| {
                        row.child(
                            div()
                                .text_size(px(9.5))
                                .text_color(theme.warning)
                                .child("M"),
                        )
                    }),
            );
        }

        let bounds_slot = Rc::clone(&self.agent_terminal.workshop.timeline_bounds);
        let bounds_for_click = Rc::clone(&self.agent_terminal.workshop.timeline_bounds);
        let grid_subtle = theme.border_subtle;
        let grid_strong = theme.border;
        let accent = theme.accent;
        let loop_fill = theme.accent.opacity(0.10);
        let ruler_bars = bars.clone();

        // Compact bar-number ruler above the lanes.
        let bar_step = if ruler_bars.len() > 48 {
            8
        } else if ruler_bars.len() > 24 {
            4
        } else if ruler_bars.len() > 12 {
            2
        } else {
            1
        };
        let mut ruler = div()
            .id("workshop-mini-ruler")
            .relative()
            .flex_1()
            .min_w_0()
            .h(MINI_RULER_HEIGHT)
            .bg(theme.surface)
            .border_b_1()
            .border_color(theme.border_subtle)
            .cursor_pointer()
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |this, event: &MouseDownEvent, _, cx| {
                    if let Some(bounds) = bounds_for_click.get() {
                        let target = tick_for_x(event.position.x, bounds, total_ticks);
                        this.seek(target);
                        cx.notify();
                    }
                    cx.stop_propagation();
                }),
            );
        for &(bar_num, bar_tick) in &ruler_bars {
            if (bar_num - 1) % bar_step != 0 || bar_tick >= total_ticks {
                continue;
            }
            let ratio = (bar_tick.0 as f32 / total_ticks.0 as f32).clamp(0.0, 0.98);
            ruler = ruler.child(
                div()
                    .absolute()
                    .left(gpui::relative(ratio))
                    .top_0()
                    .bottom_0()
                    .pl(px(3.0))
                    .flex()
                    .items_center()
                    .text_size(px(9.5))
                    .text_color(theme.text_faint)
                    .child(bar_num.to_string()),
            );
        }

        let bounds_for_lane_click = Rc::clone(&self.agent_terminal.workshop.timeline_bounds);
        let lanes_canvas = div()
            .id("workshop-mini-canvas")
            .relative()
            .flex_1()
            .min_w_0()
            .h(total_lanes_height)
            .bg(theme.surface_sunken)
            .cursor_pointer()
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |this, event: &MouseDownEvent, _, cx| {
                    if let Some(bounds) = bounds_for_lane_click.get() {
                        let target = tick_for_x(event.position.x, bounds, total_ticks);
                        this.seek(target);
                        cx.notify();
                    }
                    cx.stop_propagation();
                }),
            )
            .child(
                canvas(
                    |_, _, _| (),
                    move |bounds, _, window, _| {
                        bounds_slot.set(Some(bounds));
                        let total = total_ticks.0.max(1) as f32;
                        let x_of = |tick: i64| -> Pixels {
                            bounds.origin.x
                                + bounds.size.width * (tick as f32 / total).clamp(0.0, 1.0)
                        };

                        // Loop region tint.
                        if let Some((ls, le)) = loop_range
                            && le.0 > ls.0
                        {
                            let lx0 = x_of(ls.0);
                            let lx1 = x_of(le.0);
                            window.paint_quad(fill(
                                Bounds::new(
                                    point(lx0, bounds.origin.y),
                                    size((lx1 - lx0).max(px(1.0)), bounds.size.height),
                                ),
                                loop_fill,
                            ));
                        }

                        // Bar grid lines.
                        for &(bar_num, bar_tick) in &bars {
                            if bar_tick.0 <= 0 || bar_tick >= total_ticks {
                                continue;
                            }
                            let gx = x_of(bar_tick.0);
                            let color = if (bar_num - 1) % 4 == 0 {
                                grid_strong.opacity(0.6)
                            } else {
                                grid_subtle.opacity(0.45)
                            };
                            window.paint_quad(fill(
                                Bounds::new(
                                    point(gx, bounds.origin.y),
                                    size(px(1.0), bounds.size.height),
                                ),
                                color,
                            ));
                        }

                        // Track rows, clips, and mini piano-roll notes.
                        for (row_idx, lane) in lanes.iter().enumerate() {
                            let row_y = bounds.origin.y + MINI_ROW_HEIGHT * row_idx as f32;
                            window.paint_quad(fill(
                                Bounds::new(
                                    point(bounds.origin.x, row_y + MINI_ROW_HEIGHT - px(1.0)),
                                    size(bounds.size.width, px(1.0)),
                                ),
                                grid_subtle.opacity(0.35),
                            ));

                            let clip_alpha = if lane.muted { 0.14 } else { 0.28 };
                            let note_alpha = if lane.muted { 0.35 } else { 0.90 };
                            let clip_fill = lane.color.opacity(clip_alpha);
                            let note_fill = lane.color.opacity(note_alpha);

                            let (min_pitch, max_pitch) = lane
                                .clips
                                .iter()
                                .flat_map(|c| c.notes.iter().map(|n| n.pitch))
                                .fold((127u8, 0u8), |(lo, hi), p| (lo.min(p), hi.max(p)));
                            let pitch_span = max_pitch.saturating_sub(min_pitch).max(12) as f32;
                            let pad_y = px(3.0);
                            let inner_h = (MINI_ROW_HEIGHT - pad_y * 2.0).max(px(4.0));

                            for clip in &lane.clips {
                                let x0 = x_of(clip.start);
                                let x1 = x_of(clip.end);
                                let clip_w = (x1 - x0).max(px(2.0));
                                window.paint_quad(fill(
                                    Bounds::new(
                                        point(x0, row_y + px(2.0)),
                                        size(clip_w, MINI_ROW_HEIGHT - px(4.0)),
                                    ),
                                    clip_fill,
                                ));
                                for note in &clip.notes {
                                    let nx0 = x_of(note.start);
                                    let nx1 = x_of(note.end);
                                    let nw = (nx1 - nx0).max(px(1.5));
                                    let norm =
                                        (max_pitch.saturating_sub(note.pitch) as f32) / pitch_span;
                                    let ny = row_y + pad_y + inner_h * norm.clamp(0.0, 0.9);
                                    window.paint_quad(fill(
                                        Bounds::new(point(nx0, ny), size(nw, px(2.0))),
                                        note_fill,
                                    ));
                                }
                            }
                        }

                        // Live playhead line.
                        let px_x = x_of(playhead.0);
                        window.paint_quad(fill(
                            Bounds::new(
                                point(px_x, bounds.origin.y),
                                size(px(1.5), bounds.size.height),
                            ),
                            accent,
                        ));
                    },
                )
                .size_full(),
            );

        div()
            .id("workshop-mini-timeline")
            .debug_selector(|| "workshop-mini-timeline".to_owned())
            .w_full()
            .border_t_1()
            .border_color(theme.border_subtle)
            .flex()
            .flex_col()
            .children(section_bar)
            .child(
                div()
                    .w_full()
                    .flex()
                    .child(
                        div()
                            .w(MINI_HEADER_WIDTH)
                            .flex_shrink_0()
                            .h(MINI_RULER_HEIGHT)
                            .px(px(8.0))
                            .flex()
                            .items_center()
                            .bg(theme.surface)
                            .border_r_1()
                            .border_b_1()
                            .border_color(theme.border_subtle)
                            .text_size(px(9.5))
                            .text_color(theme.text_faint)
                            .child(if is_ja { "トラック" } else { "Tracks" }),
                    )
                    .child(ruler),
            )
            .child(
                div()
                    .id("workshop-mini-lanes-scroll")
                    .w_full()
                    .h(visible_height)
                    .overflow_y_scroll()
                    .flex()
                    .child(headers)
                    .child(lanes_canvas),
            )
            .into_any_element()
    }

    fn render_workshop_status_strip(&self, is_ja: bool) -> impl IntoElement + use<> {
        let theme = &self.theme;
        let text: SharedString = if !self.status.is_empty() {
            self.status.clone().into()
        } else if is_ja {
            "ライブ接続待機中 · 編集はすべて元に戻せます".into()
        } else {
            "Live bridge ready · All score edits remain undoable".into()
        };
        let color = if self.status_failed {
            theme.danger
        } else {
            theme.text_faint
        };
        div()
            .id("workshop-status-strip")
            .w_full()
            .px(px(12.0))
            .py(px(4.0))
            .bg(theme.surface_raised)
            .border_t_1()
            .border_color(theme.border_subtle)
            .text_size(px(11.0))
            .text_color(color)
            .overflow_hidden()
            .text_ellipsis()
            .whitespace_nowrap()
            .child(text)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::harness::{click, open, paint};

    #[test]
    fn format_clock_handles_zero_and_minutes() {
        assert_eq!(format_clock(-1.5), "00:00");
        assert_eq!(format_clock(0.0), "00:00");
        assert_eq!(format_clock(12.9), "00:12");
        assert_eq!(format_clock(125.2), "02:05");
    }

    #[test]
    fn tick_for_x_maps_and_clamps_bounds() {
        let bounds = Bounds::new(point(px(100.0), px(0.0)), size(px(400.0), px(40.0)));
        let total = Ticks(TICKS_PER_QUARTER * 16);
        assert_eq!(tick_for_x(px(50.0), bounds, total), Ticks::ZERO);
        assert_eq!(tick_for_x(px(300.0), bounds, total), Ticks(total.0 / 2));
        assert_eq!(tick_for_x(px(600.0), bounds, total), total);
    }

    #[test]
    fn timeline_end_ticks_and_bars_scale_with_project_length() {
        let mut project = Project::new("Workshop", 48_000.0);
        assert_eq!(
            workshop_timeline_end_ticks(&project),
            Ticks(MIN_TIMELINE_TICKS)
        );
        let bars = bar_ticks_in_range(&project.signatures, Ticks(MIN_TIMELINE_TICKS));
        assert_eq!(bars.first(), Some(&(1, Ticks::ZERO)));
        assert_eq!(bars.last(), Some(&(5, Ticks(MIN_TIMELINE_TICKS))));

        let track = project.add_instrument_track("Lead", SAMPLER_ID);
        let clip = project
            .add_midi_clip(
                track,
                "Lead 1",
                Ticks(TICKS_PER_QUARTER * 20),
                Ticks(TICKS_PER_QUARTER * 8),
            )
            .unwrap();
        project.midi_clip_mut(clip).unwrap().notes.push(Note::new(
            64,
            Ticks::ZERO,
            Ticks(TICKS_PER_QUARTER),
        ));
        assert_eq!(
            workshop_timeline_end_ticks(&project),
            Ticks(TICKS_PER_QUARTER * 28)
        );
    }

    #[gpui::test]
    fn choosing_ai_opens_cli_workshop_with_mini_timeline_and_switches_to_editor(
        cx: &mut gpui::TestAppContext,
    ) {
        let (app, cx) = open(cx);
        cx.update(|window, cx| {
            app.update(cx, |this, cx| this.show_project_chooser(window, cx));
        });
        paint(&app, cx);
        click("chooser-ai", cx);
        click("chooser-confirm", cx);
        paint(&app, cx);

        app.read_with(cx, |this, _| {
            assert!(this.project_chooser.is_none());
            assert!(this.agent_terminal.workshop.active);
        });
        assert!(cx.debug_bounds("cli-workshop-root").is_some());
        assert!(cx.debug_bounds("song-workshop-title").is_some());
        assert!(cx.debug_bounds("workshop-player-bar").is_some());
        assert!(cx.debug_bounds("workshop-mini-timeline").is_some());

        // Add a clip so the mini-timeline renders live track lanes and responds to toggle.
        app.update(cx, |this, cx| {
            let track = this
                .session
                .add_instrument_track("Piano", SAMPLER_ID)
                .unwrap();
            let clip = this
                .session
                .add_midi_clip(track, "Piano 1", Ticks::ZERO, Ticks(TICKS_PER_QUARTER * 4))
                .unwrap();
            this.session
                .add_note(
                    clip,
                    Note::new(60, Ticks::ZERO, Ticks(TICKS_PER_QUARTER * 2)),
                )
                .unwrap();
            cx.notify();
        });
        paint(&app, cx);
        assert!(cx.debug_bounds("workshop-mini-timeline").is_some());

        // Collapsing and re-expanding the mini-timeline toggles its state.
        click("workshop-toggle-timeline", cx);
        paint(&app, cx);
        app.read_with(cx, |this, _| {
            assert!(!this.agent_terminal.workshop.timeline_expanded);
        });

        // Handing off to the full editor keeps the live project and opens the Agent panel.
        click("workshop-open-editor", cx);
        paint(&app, cx);
        app.read_with(cx, |this, _| {
            assert!(!this.agent_terminal.workshop.active);
            assert!(this.panels.is_open(Panel::Agent));
            assert!(
                this.project()
                    .tracks
                    .iter()
                    .any(|track| track.name == "Piano")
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
